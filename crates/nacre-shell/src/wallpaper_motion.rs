// SPDX-License-Identifier: GPL-3.0-only
//! B0046: motion (video) wallpaper control. The decoder lives in the separate
//! `bead-wallpaper-video` process; this module is the Nacre edge that decides what it plays
//! and when it may run. Nacre knowledge is confined here: the `wallpaper.active` motion member
//! (see `wallpaper::parse_motion`) and the `wallpaper-picker` settings (`motionMode`,
//! `paused`, `pauseCovered`). The generic pieces (policy, protocol, supervisor) are in
//! `bead-wallpaper`; the renderer binary has no Nacre ids.
use bead::{
    backends::{Backend, Snapshot as Windows},
    core::source::Source,
    services::Snapshot as Services,
};
use bead_wallpaper::{
    policy::{Config, Group, Inputs},
    protocol::{Command, Decoder, Event},
    supervisor,
};
use serde_json::Value as Json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Pseudo-output used when the compositor adapter lists none: the renderer treats `*` as
/// every output.
const ANY: &str = "*";
const RENDERER: &str = "bead-wallpaper-video";
static PICKER_OPEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_picker_open(open: bool) {
    if PICKER_OPEN.swap(open, Ordering::AcqRel) && !open {
        crate::wallpaper_warm::poke();
    }
}
pub(crate) fn picker_open() -> bool {
    PICKER_OPEN.load(Ordering::Acquire)
}

/// Row 83 (3a): while a panel slides, a wallpaper fades or a workspace switches, the video holds its frame so
/// the animation has the GPU to itself (owner trace 2026-11-26: a playing video keeps the iGPU clocked low and
/// slides miss flips; with a still wallpaper they don't). It is Bead's Hold, as a user pause: the frame stays,
/// the decoder is kept, so play resumes at once when the hold ends.
static HOLD: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
/// Wakes the controller for a new hold (its loop otherwise looks every 250 ms, a whole slide).
static POKE: std::sync::Mutex<Option<mpsc::Sender<Msg>>> = std::sync::Mutex::new(None);
/// niri's default workspace switch (a critically damped spring) settles in about this long.
const WORKSPACE_SWITCH_HOLD: Duration = Duration::from_millis(350);

/// Hold the video for `duration` from now; the longest pending hold wins.
pub(crate) fn hold_for(duration: Duration) {
    extend(
        &mut HOLD.lock().unwrap_or_else(|p| p.into_inner()),
        Instant::now() + duration,
    );
    if let Some(poke) = POKE.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let _ = poke.send(Msg::Poke);
    }
}
fn extend(hold: &mut Option<Instant>, until: Instant) {
    if hold.is_none_or(|current| current < until) {
        *hold = Some(until);
    }
}
pub(crate) fn held_until(now: Instant) -> Option<Instant> {
    HOLD.lock()
        .unwrap_or_else(|p| p.into_inner())
        .filter(|until| *until > now)
}
/// A hold freezes every output like a user pause.
/// The source the renderer gets now. A new video waits until a hold (a Line to light fade, a slide) is over:
/// spawning its renderer and bringing up EGL/VAAPI in a fade's first frames made it miss vblanks (Bead's trace,
/// 4 of 10 still-to-video fades). Its poster is its first frame, so the later start is unseen. An old video
/// hides at once, as before, so the fade shows.
fn source_now<T: PartialEq>(wanted: Option<T>, current: &Option<T>, held: bool) -> Option<T> {
    if held && wanted.is_some() && wanted != *current {
        None
    } else {
        wanted
    }
}
fn with_hold(mut map: BTreeMap<String, Inputs>, held: bool) -> BTreeMap<String, Inputs> {
    if held {
        for inputs in map.values_mut() {
            inputs.user_paused = true;
        }
    }
    map
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Full,
    Battery,
    Still,
}
/// `wallpaper-picker` keys with Nacre's defaults; wrong types fall back like the QML.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Prefs {
    mode: Mode,
    paused: bool,
    pause_covered: bool,
    battery_saver: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            mode: Mode::Full,
            paused: false,
            pause_covered: true,
            battery_saver: false,
        }
    }
}
impl Prefs {
    /// `store` is the published `SettingsStore` document.
    fn decode(store: &Json) -> Self {
        let data = store.get("data").unwrap_or(&Json::Null);
        Self {
            mode: match data.get("motionMode").and_then(Json::as_str) {
                Some("battery") => Mode::Battery,
                Some("still") => Mode::Still,
                _ => Mode::Full,
            },
            paused: data.get("paused").and_then(Json::as_bool) == Some(true),
            pause_covered: data.get("pauseCovered").and_then(Json::as_bool) != Some(false),
            battery_saver: false,
        }
    }
    fn policy(&self) -> Config {
        Config {
            pause_on_battery: self.mode == Mode::Battery,
            pause_when_covered: self.pause_covered,
            ..Config::default()
        }
    }
}

pub(crate) fn battery_saver_enabled(power: &Json) -> bool {
    crate::prefs::battery_saver_active(power, true)
}

/// A visible preview is not covered by windows behind the dashboard. Battery,
/// explicit pause, still mode and session suspension apply just as on desktop.
pub(crate) fn preview_allowed(
    store: &Json,
    services: &Services,
    reduced: bool,
    saver_on_battery: bool,
) -> bool {
    let prefs = Prefs::decode(store);
    !reduced
        && !prefs.paused
        && prefs.mode != Mode::Still
        && !saver_on_battery
        && !(prefs.mode == Mode::Battery && services.battery.on_battery)
        && !services.session.locked
        && !services.session.sleeping
}

/// QML `NacreWallpaperScene`: an output is covered when a window of its active workspace is
/// fullscreen or (with `pauseCovered`) not floating; fullscreen also hides it entirely.
/// A locked or sleeping session hides every output.
fn covered_for_overview(covered: bool, overview_open: bool) -> bool {
    covered && !overview_open
}

/// QML `pickerOpen`: Strand's desktop peek, like the niri overview, takes the windows off the
/// wallpaper, so while either is open they neither cover nor fullscreen-hide it.
fn windows_away(picker_open: bool, overview: Option<&Arc<dyn Source>>) -> bool {
    picker_open
        || overview
            .is_some_and(|source| source.snapshot().data["overviewOpen"].as_bool() == Some(true))
}

fn inputs(
    windows: &Windows,
    services: &Services,
    prefs: Prefs,
    overview_open: bool,
) -> BTreeMap<String, Inputs> {
    let base = Inputs {
        on_battery: services.battery.on_battery,
        user_paused: prefs.paused,
        stopped: prefs.mode == Mode::Still || (prefs.battery_saver && services.battery.on_battery),
        hidden: services.session.locked || services.session.sleeping,
        ..Inputs::default()
    };
    if windows.outputs.is_empty() {
        return BTreeMap::from([(ANY.to_owned(), base)]);
    }
    windows
        .outputs
        .iter()
        .map(|output| {
            let active: Vec<_> = windows
                .workspaces
                .iter()
                .filter(|w| {
                    w.active && (w.output.as_ref() == Some(&output.id) || w.output.is_none())
                })
                .map(|w| &w.id)
                .collect();
            let on_output = windows.windows.iter().filter(|w| {
                w.workspace.as_ref().is_some_and(|ws| active.contains(&ws))
                    && w.output.as_ref().is_none_or(|o| *o == output.id)
            });
            let (mut covered, mut fullscreen) = (false, false);
            for window in on_output {
                let full = window.fullscreen == Some(true);
                fullscreen |= full;
                covered |= full || !window.floating;
            }
            let mut input = base;
            input.hidden |= fullscreen && !overview_open;
            input.covered = covered_for_overview(covered, overview_open);
            (output.name.clone(), input)
        })
        .collect()
}

/// B0193 `pause_on` fullscreen/lock for the desktop widget layer: the output has a fullscreen
/// window on its active workspace, or the session is locked or sleeping (the same derivation
/// that hides the motion wallpaper).
pub(crate) fn output_hidden(
    windows: &Windows,
    services: &Services,
    output: &str,
    overview_open: bool,
) -> bool {
    let all = inputs(windows, services, Prefs::default(), false);
    all.get(output)
        .or_else(|| all.get(ANY))
        .is_some_and(|input| covered_for_overview(input.hidden, overview_open))
}

fn event_wait(wait: Duration, source_active: bool) -> Duration {
    if source_active {
        wait.min(Duration::from_millis(250))
    } else {
        wait
    }
}

enum Msg {
    Poke,
    Stop,
}
pub(crate) struct Deps {
    pub wallpaper: Arc<crate::wallpaper::Consumer>,
    /// `settings.store.wallpaper-picker`; absent means Nacre's defaults.
    pub picker: Option<Arc<dyn Source>>,
    /// `settings.store.power`; absent means battery saver is disabled.
    pub power: Option<Arc<dyn Source>>,
    pub backend: Option<Arc<dyn Backend>>,
    /// Daemon `session.state` (lock and sleep); absent means unlocked and awake.
    pub session: Option<Arc<dyn Source>>,
    /// Daemon `battery` topic; absent means on AC.
    pub battery: Option<Arc<dyn Source>>,
    /// Niri overview state; absent on compositors without an overview.
    pub overview: Option<Arc<dyn Source>>,
}
pub(crate) struct Controller {
    stop: mpsc::Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
    _subscriptions: Vec<Box<dyn std::any::Any + Send>>,
}
impl Controller {
    /// `None` when the renderer binary is not installed next to the shell.
    pub(crate) fn start(deps: Deps) -> Option<Self> {
        let renderer = std::env::current_exe().ok()?.with_file_name(RENDERER);
        if !renderer.is_file() {
            eprintln!("WALLPAPER_VIDEO_DISABLED code=renderer_missing");
            return None;
        }
        Self::start_with(deps, move || {
            let mut command = bead::services::process::command(&renderer);
            command.arg("--hwdec=vaapi");
            command
        })
    }
    fn start_with(
        deps: Deps,
        renderer: impl Fn() -> std::process::Command + Send + 'static,
    ) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        *POKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(sender.clone());
        let poke = {
            let sender = sender.clone();
            Arc::new(move || {
                let _ = sender.send(Msg::Poke);
            }) as Arc<dyn Fn() + Send + Sync>
        };
        let mut subscriptions: Vec<Box<dyn std::any::Any + Send>> = Vec::new();
        if let Some(watched) = deps.wallpaper.watch_motion(poke.clone()) {
            for sub in watched {
                subscriptions.push(Box::new(sub));
            }
        }
        if let Some(picker) = &deps.picker {
            let poke = poke.clone();
            if let Ok(sub) = picker.subscribe(Arc::new(move |_| poke())) {
                subscriptions.push(Box::new(sub));
            }
        }
        if let Some(power) = &deps.power {
            let poke = poke.clone();
            if let Ok(sub) = power.subscribe(Arc::new(move |_| poke())) {
                subscriptions.push(Box::new(sub));
            }
        }
        if let Some(backend) = &deps.backend {
            let poke = poke.clone();
            subscriptions.push(Box::new(backend.subscribe(Box::new(move |_| poke()))));
        }
        for source in [&deps.session, &deps.battery].into_iter().flatten() {
            let poke = poke.clone();
            if let Ok(sub) = source.subscribe(Arc::new(move |_| poke())) {
                subscriptions.push(Box::new(sub));
            }
        }
        if let Some(overview) = &deps.overview {
            let poke = poke.clone();
            if let Ok(sub) = overview.subscribe(Arc::new(move |_| poke())) {
                subscriptions.push(Box::new(sub));
            }
        }
        let supervisor =
            supervisor::Supervisor::start(supervisor::Config::new(renderer), log_event);
        let thread = std::thread::Builder::new()
            .name("wallpaper-motion".into())
            .spawn(move || run(deps, supervisor, receiver))
            .ok()?;
        Some(Self {
            stop: sender,
            thread: Some(thread),
            _subscriptions: subscriptions,
        })
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self._subscriptions.clear();
        let _ = self.stop.send(Msg::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn log_event(event: Event) {
    match event {
        Event::Ready { pid } => println!("WALLPAPER_VIDEO_READY pid={pid}"),
        Event::FirstFrame { output } => {
            bead::core::profile::mark("wallpaper_video_first_frame");
            println!("WALLPAPER_VIDEO_FIRST_FRAME output={output}");
        }
        Event::Hwdec { mode } => println!("WALLPAPER_VIDEO_HWDEC mode={mode}"),
        Event::Error { message } => eprintln!("WALLPAPER_VIDEO_ERROR {message}"),
    }
}

fn run(deps: Deps, supervisor: supervisor::Supervisor, receiver: mpsc::Receiver<Msg>) {
    let start = Instant::now();
    let mut group = Group::default();
    let mut source = None;
    let mut sent: Option<(Decoder, Vec<String>)> = None;
    let mut renderer_state = None;
    let mut active_workspaces = None;
    loop {
        let mut prefs = deps
            .picker
            .as_ref()
            .map_or_else(Prefs::default, |p| Prefs::decode(&p.snapshot().data));
        prefs.battery_saver = deps
            .power
            .as_ref()
            .is_some_and(|power| battery_saver_enabled(&power.snapshot().data));
        let wanted = deps.wallpaper.motion();
        let held = held_until(Instant::now());
        let target = source_now(wanted.clone(), &source, held.is_some());
        let deferred = held.filter(|_| target != wanted);
        if target != source {
            supervisor.send(Command::Source {
                source: target.clone(),
            });
            source = target;
            sent = None;
            group = Group::default();
        }
        let status = supervisor.status();
        let picker_open = PICKER_OPEN.load(Ordering::Acquire);
        supervisor.keep_warm(picker_open);
        let warm = status.pid.is_some();
        let reason = if picker_open {
            "picker_open"
        } else if source.is_some() {
            "video_active"
        } else {
            "static_idle"
        };
        if renderer_state != Some(warm) {
            println!(
                "WALLPAPER_VIDEO_RENDERER state={} reason={reason}",
                if warm { "warm" } else { "released" }
            );
            renderer_state = Some(warm);
        }
        let mut wait = Duration::from_secs(3600);
        if source.is_some() {
            let windows = deps
                .backend
                .as_ref()
                .map(|b| b.snapshot())
                .unwrap_or_default();
            let mut services = Services::default();
            if let Some(battery) = &deps.battery {
                services.battery.on_battery =
                    battery.snapshot().data["on_battery"].as_bool() == Some(true);
            }
            if let Some(session) = &deps.session {
                let state = crate::desktop::session_state(&session.snapshot().data);
                services.session.locked = state.locked;
                services.session.sleeping = state.sleeping;
            }
            // The compositor reports a workspace switch as it starts its animation.
            let active: Vec<_> = windows
                .workspaces
                .iter()
                .filter(|workspace| workspace.active)
                .map(|workspace| workspace.id.clone())
                .collect();
            if active_workspaces
                .as_ref()
                .is_some_and(|last| *last != active)
            {
                hold_for(WORKSPACE_SWITCH_HOLD);
            }
            active_workspaces = Some(active);
            let hold = held_until(Instant::now());
            let now = start.elapsed().as_millis() as u64;
            let decision = group.step(
                &prefs.policy(),
                &with_hold(
                    inputs(
                        &windows,
                        &services,
                        prefs,
                        windows_away(picker_open, deps.overview.as_ref()),
                    ),
                    hold.is_some(),
                ),
                now,
            );
            let state = (
                decision.decoder,
                decision.render.into_iter().collect::<Vec<_>>(),
            );
            if sent.as_ref() != Some(&state) {
                supervisor.send(Command::State {
                    decoder: state.0,
                    render: state.1.clone(),
                });
                sent = Some(state);
            }
            if let Some(deadline) = decision.deadline {
                wait = Duration::from_millis(deadline.saturating_sub(now) + 1);
            }
            if let Some(until) = hold {
                wait = wait.min(
                    until.saturating_duration_since(Instant::now()) + Duration::from_millis(1),
                );
            }
        }
        // This loop also times the scheduled rotation's warm hold (it wakes on every wallpaper topic change).
        if let Some(rotation) = deps.wallpaper.warm_rotation() {
            wait = wait.min(rotation);
        }
        if let Some(until) = deferred {
            wait = wait
                .min(until.saturating_duration_since(Instant::now()) + Duration::from_millis(1));
        }
        match receiver.recv_timeout(event_wait(wait, source.is_some())) {
            Ok(Msg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Poke) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // Coalesce queued window events without delaying a poster/source handoff.
        while let Ok(message) = receiver.try_recv() {
            if matches!(message, Msg::Stop) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bead::backends::{Id, Output, Window, Workspace};
    use serde_json::json;

    fn output(name: &str) -> Output {
        Output {
            id: Id(name.into()),
            name: name.into(),
            width: 1920,
            height: 1080,
            scale: 1.0,
            refresh_mhz: 60000,
            x: 0,
            y: 0,
            focused: false,
        }
    }
    fn workspace(id: &str, on: &str, active: bool) -> Workspace {
        Workspace {
            id: Id(id.into()),
            name: id.into(),
            index: 1,
            output: Some(Id(on.into())),
            active,
            focused: false,
            urgent: false,
            fixed_slot: false,
            visiting: false,
        }
    }
    fn window(ws: &str, floating: bool, fullscreen: Option<bool>) -> Window {
        Window {
            id: Id(format!("w-{ws}-{floating}")),
            title: String::new(),
            app_id: String::new(),
            workspace: Some(Id(ws.into())),
            output: None,
            focused: false,
            floating,
            fullscreen,
            urgent: false,
        }
    }
    fn desktop() -> Windows {
        Windows {
            outputs: vec![output("A"), output("B")],
            workspaces: vec![
                workspace("a1", "A", true),
                workspace("a2", "A", false),
                workspace("b1", "B", true),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn preview_follows_motion_power_and_session_policy() {
        let mut services = Services::default();
        let full = json!({"data":{"motionMode":"full","pauseCovered":true}});
        assert!(preview_allowed(&full, &services, false, false));
        assert!(!preview_allowed(&full, &services, true, false));
        assert!(!preview_allowed(&full, &services, false, true));
        for data in [json!({"paused":true}), json!({"motionMode":"still"})] {
            assert!(!preview_allowed(
                &json!({"data":data}),
                &services,
                false,
                false
            ));
        }
        services.battery.on_battery = true;
        assert!(preview_allowed(&full, &services, false, false));
        assert!(!preview_allowed(
            &json!({"data":{"motionMode":"battery"}}),
            &services,
            false,
            false
        ));
        services.battery.on_battery = false;
        assert!(preview_allowed(
            &json!({"data":{"motionMode":"battery"}}),
            &services,
            false,
            false
        ));
        services.session.locked = true;
        assert!(!preview_allowed(&full, &services, false, false));
        services.session.locked = false;
        services.session.sleeping = true;
        assert!(!preview_allowed(&full, &services, false, false));
    }

    #[test]
    fn prefs_follow_the_qml_defaults_and_ignore_wrong_types() {
        assert_eq!(Prefs::decode(&Json::Null), Prefs::default());
        let store = json!({"store":"wallpaper-picker","data":{"motionMode":"battery","paused":true,"pauseCovered":false}});
        assert_eq!(
            Prefs::decode(&store),
            Prefs {
                mode: Mode::Battery,
                paused: true,
                pause_covered: false,
                battery_saver: false,
            }
        );
        let wrong = json!({"data":{"motionMode":3,"paused":"yes","pauseCovered":"no"}});
        assert_eq!(Prefs::decode(&wrong), Prefs::default());
        assert!(!battery_saver_enabled(
            &json!({"data":{"saver":{"enabled":"yes"}}})
        ));
        assert!(battery_saver_enabled(
            &json!({"data":{"saver":{"enabled":true}}})
        ));
        assert!(
            Prefs {
                mode: Mode::Battery,
                ..Prefs::default()
            }
            .policy()
            .pause_on_battery
        );
        assert!(!Prefs::default().policy().pause_on_battery);
    }

    #[test]
    fn static_idle_waits_for_events_instead_of_polling() {
        let idle = Duration::from_secs(3600);
        assert_eq!(event_wait(idle, false), idle);
        assert_eq!(event_wait(idle, true), Duration::from_millis(250));
    }

    #[test]
    fn tiled_and_fullscreen_windows_cover_only_their_own_outputs_active_workspace() {
        let mut windows = desktop();
        windows.windows = vec![
            window("a1", false, None),
            window("a2", false, None),
            window("b1", true, None),
        ];
        let map = inputs(&windows, &Services::default(), Prefs::default(), false);
        assert!(map["A"].covered && !map["A"].hidden);
        assert!(!map["B"].covered, "a floating window does not cover");
        windows.windows.push(window("b1", true, Some(true)));
        let map = inputs(&windows, &Services::default(), Prefs::default(), false);
        assert!(
            map["B"].covered && map["B"].hidden,
            "fullscreen hides the output"
        );
        windows.windows = vec![window("a2", false, None)];
        let map = inputs(&windows, &Services::default(), Prefs::default(), false);
        assert!(
            !map["A"].covered,
            "a window on an inactive workspace is not covering"
        );
    }

    #[test]
    fn overview_keeps_covered_wallpaper_animating_then_restores_pause() {
        let mut windows = desktop();
        windows.windows.push(window("a1", false, Some(true)));
        let services = Services::default();

        let covered = inputs(&windows, &services, Prefs::default(), false);
        assert!(covered["A"].covered && covered["A"].hidden);
        let overview = inputs(&windows, &services, Prefs::default(), true);
        assert!(!overview["A"].covered);
        assert!(!overview["A"].hidden);
        let closed = inputs(&windows, &services, Prefs::default(), false);
        assert!(closed["A"].covered && closed["A"].hidden);
    }

    /// Live 2026-11-22: a video picked in Strand showed only its poster, because the peeked
    /// (faded) windows still counted as covering. The open picker plays it, like the QML.
    #[test]
    fn strand_peek_plays_a_covered_wallpaper_but_a_lock_still_hides_it() {
        let mut windows = desktop();
        windows.windows.push(window("a1", false, None));
        windows.windows.push(window("b1", false, Some(true)));
        let overview = |open: bool| -> Arc<dyn Source> {
            Arc::new(bead_test::source::FakeSource::new(json!({"overviewOpen": open})).unwrap())
        };
        let closed = overview(false);
        let prefs = Prefs::default();
        let decide = |services: &Services, picker_open: bool| {
            let away = windows_away(picker_open, Some(&closed));
            Group::default().step(&prefs.policy(), &inputs(&windows, services, prefs, away), 0)
        };
        let desk = decide(&Services::default(), false);
        assert_eq!(desk.decoder, Decoder::Pause);
        assert!(
            desk.render.is_empty(),
            "covered and fullscreen outputs hold"
        );
        let peek = decide(&Services::default(), true);
        assert_eq!(peek.decoder, Decoder::Play);
        assert_eq!(peek.render.iter().collect::<Vec<_>>(), ["A", "B"]);
        let mut locked = Services::default();
        locked.session.locked = true;
        assert_eq!(decide(&locked, true).decoder, Decoder::Pause, "lock hides");
        assert!(windows_away(false, Some(&overview(true))));
        assert!(!windows_away(false, Some(&closed)) && !windows_away(false, None));
    }

    #[test]
    fn session_battery_and_settings_flow_into_every_output() {
        let mut services = Services::default();
        services.battery.on_battery = true;
        services.session.locked = true;
        let prefs = Prefs {
            mode: Mode::Still,
            paused: true,
            pause_covered: true,
            battery_saver: false,
        };
        let map = inputs(&desktop(), &services, prefs, false);
        for input in map.values() {
            assert!(input.on_battery && input.hidden && input.user_paused && input.stopped);
        }
        let none = inputs(
            &Windows::default(),
            &Services::default(),
            Prefs::default(),
            false,
        );
        assert_eq!(none.keys().collect::<Vec<_>>(), [ANY]);
    }

    #[test]
    fn battery_saver_stops_motion_only_on_battery_and_restores_on_ac() {
        let mut services = Services::default();
        let prefs = Prefs {
            battery_saver: true,
            ..Prefs::default()
        };
        services.battery.on_battery = true;
        assert!(
            inputs(&desktop(), &services, prefs, false)
                .values()
                .all(|i| i.stopped)
        );
        services.battery.on_battery = false;
        assert!(
            inputs(&desktop(), &services, prefs, false)
                .values()
                .all(|i| !i.stopped)
        );
        let disabled = Prefs::default();
        services.battery.on_battery = true;
        assert!(
            inputs(&desktop(), &services, disabled, false)
                .values()
                .all(|i| !i.stopped)
        );
    }

    /// B0193: the desktop widget layer pauses (pause_on fullscreen/lock) exactly while the
    /// output has a fullscreen window or the session is locked; a tiled window does not.
    #[test]
    fn widgets_pause_on_fullscreen_or_lock_per_output() {
        let mut windows = desktop();
        let services = Services::default();
        assert!(!output_hidden(&windows, &services, "A", false));
        windows.windows.push(window("a1", false, Some(false)));
        assert!(
            !output_hidden(&windows, &services, "A", false),
            "tiled is not covered"
        );
        windows.windows.push(window("a2", true, Some(true)));
        assert!(
            !output_hidden(&windows, &services, "A", false),
            "inactive workspace"
        );
        windows.windows.push(window("b1", false, Some(true)));
        assert!(output_hidden(&windows, &services, "B", false));
        assert!(
            !output_hidden(&windows, &services, "B", true),
            "visible desktop widgets resume in the overview"
        );
        assert!(
            !output_hidden(&windows, &services, "A", false),
            "other output stays live"
        );
        let mut locked = Services::default();
        locked.session.locked = true;
        assert!(
            output_hidden(&desktop(), &locked, "A", false)
                && output_hidden(&desktop(), &locked, "B", false)
        );
        locked.session.locked = false;
        locked.session.sleeping = true;
        assert!(output_hidden(&desktop(), &locked, "A", false));
        assert!(!output_hidden(
            &Windows::default(),
            &Services::default(),
            "A",
            false
        ));
    }

    /// The whole Nacre edge over a real daemon connection: a published motion member starts
    /// the renderer with the source and a play state; clearing it stops the source.
    #[tokio::test(flavor = "current_thread")]
    async fn published_motion_drives_the_renderer_and_clearing_it_stops_it() {
        use nacre_protocol::{Message, framing};
        use std::os::unix::fs::PermissionsExt;
        use tokio::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("bead-motion-wire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, b"clip").unwrap();
        std::fs::set_permissions(&clip, std::fs::Permissions::from_mode(0o600)).unwrap();
        let identity = nacre_protocol::wallpaper::WallpaperFileIdentity::from_metadata(
            &std::fs::metadata(&clip).unwrap(),
        );
        let pair = json!({"revision":1,"palette_revision":1,"path":clip,"file_identity":identity,
            "presentation":"crop","motion":{"kind":"video","path":clip,"file_identity":identity},
            "palette":{"mode":"dark","colours":{"background":"#101820","onSurface":"#f0f4f8","primary":"#22aa88"}}});
        let with_motion = json!({"available":true,"stale":false,"revision":1,
            "outputs":{"DP-1":pair.clone(),"DP-2":pair.clone()},"current":pair});
        // Patches are merge patches: null removes the member.
        let without = json!({"current": {"motion": null}});
        let socket = dir.join("daemon.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (clear_tx, clear_rx) = tokio::sync::oneshot::channel::<()>();
        let (snapshot_tx, snapshot_rx) = tokio::sync::oneshot::channel::<()>();
        let (outputs_tx, outputs_rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut reader = framing::Reader::new(tokio::io::BufReader::new(read));
            assert!(matches!(
                reader.next().await.unwrap().unwrap(),
                Message::Hello { .. }
            ));
            let mut methods = nacre_protocol::core_methods();
            methods.insert(
                "wallpaper.activate".into(),
                nacre_protocol::Method {
                    v: 1,
                    class: nacre_protocol::Capability::Desktop,
                    timeout: 1000,
                    params: json!({"type": "object"}),
                    result: json!({}),
                },
            );
            framing::write(
                &mut write,
                &Message::Welcome {
                    proto: 1,
                    min: 1,
                    boot: "00000000-0000-4000-8000-000000000046".into(),
                    // Every topic the consumer asks for, as the daemon advertises them: with one missing, its
                    // client asks daemon.status 50 ms in, this fake never answers, and after 1 s the client drops
                    // the connection (a test that ran past it under suite load lost its source and never played).
                    topics: BTreeMap::from([
                        ("daemon".into(), 1),
                        ("wallpaper.active".into(), 1),
                        (crate::prefs::WALLPAPER_PICKER.into(), 1),
                    ]),
                    methods,
                    frame_ms: Some(16),
                },
            )
            .await
            .unwrap();
            assert!(matches!(
                reader.next().await.unwrap().unwrap(),
                Message::Sub { .. }
            ));
            framing::write(
                &mut write,
                &Message::Snap {
                    topic: "wallpaper.active".into(),
                    seq: 0,
                    data: {
                        let mut initial = with_motion.clone();
                        initial["outputs"] = json!({});
                        initial
                    },
                },
            )
            .await
            .unwrap();
            snapshot_tx.send(()).unwrap();
            let _ = outputs_rx.await;
            framing::write(
                &mut write,
                &Message::Patch {
                    topic: "wallpaper.active".into(),
                    base: 0,
                    seq: 1,
                    data: json!({"outputs":with_motion["outputs"]}),
                },
            )
            .await
            .unwrap();
            let _ = clear_rx.await;
            framing::write(
                &mut write,
                &Message::Patch {
                    topic: "wallpaper.active".into(),
                    base: 1,
                    seq: 2,
                    data: without,
                },
            )
            .await
            .unwrap();
            while reader.next().await.is_ok_and(|m| m.is_some()) {}
        });
        let socket_for_client = socket.clone();
        let wallpaper = tokio::task::spawn_blocking(move || {
            crate::wallpaper::Consumer::start(socket_for_client).unwrap()
        })
        .await
        .unwrap();
        let log = dir.join("renderer.log");
        let log_for_command = log.clone();
        let controller = Controller::start_with(
            Deps {
                wallpaper: wallpaper.clone(),
                picker: None,
                power: None,
                backend: None,
                session: None,
                battery: None,
                overview: None,
            },
            move || {
                let mut p = std::process::Command::new("sh");
                p.arg("-c")
                    .arg("cat >> \"$1\"")
                    .arg("sh")
                    .arg(&log_for_command);
                p
            },
        )
        .unwrap();
        let seen = |needle: &'static str| {
            let log = log.clone();
            async move {
                for _ in 0..200 {
                    if std::fs::read_to_string(&log).is_ok_and(|text| text.contains(needle)) {
                        return true;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                false
            }
        };
        snapshot_rx.await.unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            wallpaper.motion().is_none(),
            "a published source without known outputs is not ready"
        );
        assert!(
            !std::fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("\"kind\":\"video\""),
            "startup cannot play before any poster/palette commit"
        );
        outputs_tx.send(()).unwrap();
        let mut token = None;
        for _ in 0..200 {
            token = wallpaper.commit_token_for_test("DP-1");
            if token.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let token = token.expect("published pair reached the consumer");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !std::fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("\"kind\":\"video\""),
            "publishing a motion topic must not bypass the poster/palette commit"
        );
        bead::wayland::WallpaperProvider::committed(&*wallpaper, "DP-1", 1, &token);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            wallpaper.motion().is_none(),
            "the shared source waits for every output using it"
        );
        let second = wallpaper.commit_token_for_test("DP-2").unwrap();
        bead::wayland::WallpaperProvider::committed(&*wallpaper, "DP-2", 1, &second);
        assert!(
            seen("\"kind\":\"video\"").await,
            "source reached the renderer"
        );
        assert!(
            seen("\"decoder\":\"play\",\"render\":[\"*\"]").await,
            "plays on every output"
        );
        clear_tx.send(()).unwrap();
        assert!(
            seen("\"cmd\":\"source\",\"source\":null").await,
            "clearing motion hides video without terminating the warm renderer"
        );
        drop(controller);
        server.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A new video starts when the hold (a fade, a slide) is over; an old one hides at once so the fade shows.
    #[test]
    fn a_new_video_waits_for_the_hold_and_an_old_one_hides_at_once() {
        let (still, a, b) = (None, Some("a.mp4"), Some("b.mp4"));
        assert_eq!(source_now(a, &still, true), None, "still to video, held");
        assert_eq!(source_now(a, &still, false), a, "still to video, free");
        assert_eq!(source_now(b, &a, true), None, "video to video, held");
        assert_eq!(source_now(still, &a, true), None, "video to still, at once");
        assert_eq!(source_now(a, &a, true), a, "the playing video stays");
    }

    #[test]
    fn motion_member_is_validated_against_the_file_it_names() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bead-motion-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, b"not really a video").unwrap();
        std::fs::set_permissions(&clip, std::fs::Permissions::from_mode(0o600)).unwrap();
        let identity = nacre_protocol::wallpaper::WallpaperFileIdentity::from_metadata(
            &std::fs::metadata(&clip).unwrap(),
        );
        let state = |path: &str, kind: &str, available: bool| {
            json!({"available": available, "stale": !available, "current": {"motion":
                {"kind": kind, "path": path, "file_identity": identity}}})
        };
        let path = clip.to_str().unwrap();
        assert!(crate::wallpaper::parse_motion(&state(path, "video", true)).is_some());
        assert!(crate::wallpaper::parse_motion(&state(path, "animation", true)).is_some());
        assert!(crate::wallpaper::parse_motion(&state(path, "shader", true)).is_none());
        assert!(crate::wallpaper::parse_motion(&state(path, "video", false)).is_none());
        assert!(crate::wallpaper::parse_motion(&state("clip.mp4", "video", true)).is_none());
        assert!(crate::wallpaper::parse_motion(&state("/a/../b.mp4", "video", true)).is_none());
        assert!(crate::wallpaper::parse_motion(&state("http://x/a.mp4", "video", true)).is_none());
        assert!(
            crate::wallpaper::parse_motion(
                &json!({"available": true, "stale": false, "current": {}})
            )
            .is_none()
        );
        // A symlink alias and a replaced file are refused.
        let alias = dir.join("alias.mp4");
        std::os::unix::fs::symlink(&clip, &alias).unwrap();
        assert!(
            crate::wallpaper::parse_motion(&state(alias.to_str().unwrap(), "video", true))
                .is_none()
        );
        std::fs::write(&clip, b"replaced with longer content").unwrap();
        assert!(crate::wallpaper::parse_motion(&state(path, "video", true)).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hold_pauses_every_output_and_play_resumes_when_it_ends() {
        let (windows, services, prefs) = (desktop(), Services::default(), Prefs::default());
        let mut group = Group::default();
        let held = group.step(
            &prefs.policy(),
            &with_hold(inputs(&windows, &services, prefs, false), true),
            0,
        );
        assert_eq!(
            held.decoder,
            Decoder::Pause,
            "a slide keeps the frame, not the decoder running"
        );
        let after = group.step(
            &prefs.policy(),
            &with_hold(inputs(&windows, &services, prefs, false), false),
            400,
        );
        assert_eq!(after.decoder, Decoder::Play);
    }

    #[test]
    fn the_longest_pending_hold_wins() {
        let now = Instant::now();
        let mut hold = None;
        extend(&mut hold, now + Duration::from_millis(300));
        extend(&mut hold, now + Duration::from_millis(100));
        assert_eq!(hold, Some(now + Duration::from_millis(300)));
        extend(&mut hold, now + Duration::from_millis(700));
        assert_eq!(hold, Some(now + Duration::from_millis(700)));
    }
}
