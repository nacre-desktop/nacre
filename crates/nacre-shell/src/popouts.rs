// SPDX-License-Identifier: GPL-3.0-only
//! Lazy popout factories share the bar's existing hosted service.
use bead::{
    render::{Palette, Primitive, Rect, RendererKind},
    wayland::PanelSpec,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};
/// Every edge panel and bar popout, by the motion id of its view. One standard curve (Bead's cubic-bezier(0.2,0,0,1); the
/// owner's pick, 2026-12-11: the first pixel of motion ~5.5 ms after the key vs ~29 with in-out-cubic, no jump, same
/// arrival), equal open and close times (the QML 360 ms): Bead's default out-cubic open on a clock that starts at the
/// invisible first commit made 39-96 px first steps and the in-quart .18 s close was ~1.8x faster than the open.
/// Cold fallbacks carry the same ids.
/// U1 (owner: "all panels should follow the same rules"): each of them also grows out of the frame the same way,
/// morphing out of its trigger with its content riding the body (`placement::grow`). Not here, each class with its own
/// one timing: the OSD, notification toasts and Strand (the full-screen wallpaper storyboard, id `strand`).
pub const PANEL_MOTION_IDS: [&str; 15] = [
    "dashboard",
    "control-center",
    "chat",
    "launcher",
    "prompt",
    "extras",
    "popout",
    "collection-switcher",
    "sound",
    "session-popout",
    "status-popout",
    "updates-popout",
    "status-peek",
    "notification-peek",
    "tray-panel",
];
pub const PANEL_MOTION_SECONDS: f64 = 0.36;
pub fn panel_motion(motion: &mut bead::render::Motion) {
    use bead::core::animation::Curve::Standard;
    if PANEL_MOTION_IDS.contains(&motion.id.as_str()) {
        motion.auto_open = false;
        motion.spring = false;
        motion.curve = Some(Standard);
        motion.return_curve = Some(Standard);
        motion.duration = PANEL_MOTION_SECONDS;
        motion.return_duration = Some(PANEL_MOTION_SECONDS);
    }
}
/// The app a panel view belongs to (Bead's `PanelSpec::app`, set from here in main.rs). The views of one app share
/// one docked group, and the apps' groups stay open beside each other; the launcher and the bottom-edge extras share
/// the bottom edge. `None` keeps the view in the one resident panel: popouts, peeks, the tray and Strand.
pub(crate) fn panel_app(view: &str) -> Option<&'static str> {
    match view {
        "control" => Some("control"),
        "chat" => Some("chat"),
        "launcher" | "overview" | "palette" | "keybindings" => Some("bottom"),
        _ if view.starts_with("dashboard-") => Some("dashboard"),
        _ => None,
    }
}
/// The xdg app_id of an app's window: what the niri window rules match (`config/niri/window-rules.kdl`). Not
/// `nacre-control`: that is the helper terminals' class.
pub(crate) fn window_app_id(app: &str) -> &'static str {
    match app {
        "dashboard" => "nacre-dashboard",
        "control" => "nacre-control-centre",
        "chat" => "nacre-chat",
        _ => "nacre-launcher",
    }
}
/// The window form of an app's views (D1 section 5): its app_id, its title (fixed when the window is made) and the
/// compositor's size hints. The bottom edge's extras share the launcher's.
pub(crate) fn window_form(view: &str) -> Option<bead::wayland::WindowForm> {
    window_form_for(view, WINDOW_FORM)
}
/// shortcut: the window form ships off until its two defects are fixed: the window content doesn't follow the window's
/// size (the CC lays out at 458 in a 400 window, the chat composer and Dock icons are clipped) and the detach handoff
/// shows the panel twice (a 32 px drop, a double during the lift and the glide). Flip it once both are fixed.
pub(crate) const WINDOW_FORM: bool = false;
/// Whether the docked Detach button and Super+Ctrl+D's window detach are on: Settings' panel windows, and a window form.
pub(crate) fn detachable(pearls_enabled: bool) -> bool {
    WINDOW_FORM && pearls_enabled
}
fn window_form_for(view: &str, enabled: bool) -> Option<bead::wayland::WindowForm> {
    let app = panel_app(view).filter(|_| enabled)?;
    let (title, min, max) = match app {
        "dashboard" => ("bead.dashboard.window-title", (984, 650), None),
        "control" => (
            "bead.panel.control-window-title",
            (400, 480),
            Some((520, 0)),
        ),
        "chat" => (
            "bead.panel.chat-window-title",
            (
                crate::chat::WIDTH as u32,
                crate::chat::WINDOW_MIN_HEIGHT as u32,
            ),
            Some((470, 0)),
        ),
        _ => ("bead.launcher.window-title", (720, 480), None),
    };
    Some(bead::wayland::WindowForm {
        app_id: window_app_id(app).into(),
        title: crate::i18n::tr(title, &[]),
        min,
        max,
    })
}
/// How long a niri lift keeps the docked layer over its window once the window has drawn (D1 Addendum E.1).
pub(crate) const LIFT_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
/// D1 Addendum E: niri's window rules float a panel app's window at its docked rect, so a detach lifts in place and
/// the window then glides into the tiling. Hyprland has no such rule (fallback A: Slide).
pub(crate) fn niri() -> bool {
    std::env::var("NACRE_COMPOSITOR").as_deref() == Ok("niri")
        || std::env::var_os("NIRI_SOCKET").is_some()
}
/// A niri lift: with the frame, the docked panel sits where niri's rule floats its window.
pub(crate) fn lifts() -> bool {
    niri() && crate::placement::Frame::current().bordered
}
/// The args of a `bead.panel window|dock|form-toggle` call for `view`: without the frame niri's card is inset (13/8
/// px) from where the rule floats the window, so it slides; a Super-drag still lifts.
/// shortcut: no runtime niri include with those offsets (nothing rewrites it when the border changes); add one, rewritten
/// on a border change, if the owner wants the lift without the frame.
pub(crate) fn form_args(view: &str) -> Vec<String> {
    let slide = (niri() && !lifts()).then(|| "slide".to_owned());
    std::iter::once(view.to_owned()).chain(slide).collect()
}
/// One app's group: the view it shows (or showed last), whether it is open, its form (or the one a `PanelForm` gave
/// it for its next open), and when it last opened docked.
#[derive(Clone)]
struct Group {
    view: String,
    open: bool,
    window: bool,
    opened: u64,
}
impl Group {
    fn docked(&self) -> bool {
        self.open && !self.window
    }
}
#[derive(Default)]
struct Record {
    apps: std::collections::BTreeMap<&'static str, Group>,
    /// When the resident popout opened, while it is open.
    popout: Option<u64>,
    /// Opens are numbered: the newest has the highest.
    seq: u64,
}
/// What each app's group shows (or showed last), whether it is open and in which form, from Bead's `PanelOpened`,
/// `PanelClosed` and `PanelForm`, and when the popout opened. A window is the compositor's (D1 section 5): the
/// docked-panel rules (`nacre close`, the lips' `blocked_by`, holding back toasts, the keys' toggles) leave it out.
/// One per shell: a bar hears only its own output's groups, while a key or a lip may arrive on another.
#[derive(Clone, Default)]
pub(crate) struct Groups(Arc<std::sync::Mutex<Record>>);
impl Groups {
    fn lock(&self) -> std::sync::MutexGuard<'_, Record> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// `view` opened in its group, or closed (a stale close of a view the group has left is ignored). The form is the
    /// group's: an open takes a pending `PanelForm`, which Bead sends before it, also for a view switch inside a
    /// window (B0549).
    pub fn set(&self, view: &str, open: bool) {
        let Some(app) = panel_app(view) else { return };
        let mut record = self.lock();
        record.seq += 1;
        let opened = record.seq;
        if open {
            let window = record.apps.get(app).is_some_and(|group| group.window);
            let group = Group {
                view: view.to_owned(),
                open,
                window,
                opened,
            };
            record.apps.insert(app, group);
        } else if let Some(group) = (record.apps.get_mut(app)).filter(|group| group.view == view) {
            (group.open, group.window) = (false, false);
        }
    }
    /// B0521: `view`'s group became its window, or docked again (its newest docked open then). True when it has just
    /// become a window (a fresh open, a restore, a detach): Bead B0554's `switched` marks a window that only showed
    /// another view (a tab, an in-place restart, `window <sibling>`), which is no new window.
    pub fn set_window(&self, view: &str, window: bool, switched: bool) -> bool {
        let Some(app) = panel_app(view) else {
            return false;
        };
        let mut record = self.lock();
        record.seq += 1;
        let opened = record.seq;
        let group = record.apps.entry(app).or_insert_with(|| Group {
            view: view.to_owned(),
            open: false,
            window: false,
            opened,
        });
        (group.view, group.window) = (view.to_owned(), window);
        if !window {
            group.opened = opened;
        }
        window && !switched
    }
    /// The resident popout opened (Bead's `PanelSelected`) or closed (`PanelDismissed`).
    pub fn set_popout(&self, open: bool) {
        let mut record = self.lock();
        record.seq += 1;
        record.popout = open.then_some(record.seq);
    }
    /// Every open docked group's view.
    pub fn open(&self) -> Vec<String> {
        let record = self.lock();
        let open = record.apps.values().filter(|group| group.docked());
        open.map(|group| group.view.clone()).collect()
    }
    /// The view `app`'s docked group shows now.
    pub fn open_in(&self, app: &str) -> Option<String> {
        let record = self.lock();
        let group = record.apps.get(app).filter(|group| group.docked());
        group.map(|group| group.view.clone())
    }
    /// The view `app`'s group shows or showed last: its live source, open or closed, docked or a window.
    pub fn last(&self, app: &str) -> Option<String> {
        self.lock().apps.get(app).map(|group| group.view.clone())
    }
    /// `app` is a window now.
    pub fn window(&self, app: &str) -> bool {
        self.lock().apps.get(app).is_some_and(|group| group.window)
    }
    /// The view of the docked group that opened last, unless the popout opened after it.
    pub fn newest_docked(&self) -> Option<String> {
        let record = self.lock();
        let docked = record.apps.values().filter(|group| group.docked());
        let newest = docked.max_by_key(|group| group.opened)?;
        (record.popout < Some(newest.opened)).then(|| newest.view.clone())
    }
}
pub fn calendar(
    palette: PathBuf,
    colors: Palette,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = 310.;
    fallback.bounds = Rect::new(-32., -32., 374., 376.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., 310., 312.),
        radius: 12.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "popout".into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let session = bead::ui::Session::new(
                "shell".into(),
                "popouts/main.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            let desktop = owner.get().cloned().ok_or("bar services not ready")?;
            let source = Arc::new(bead::source::Clock::attach(desktop).map_err(|e| e.to_string())?);
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_frame(crate::placement::Attachment::Popout, &colors)
                .and_then(|runtime| runtime.with_calendar(source))
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

/// Native Bead collection switcher panel. Its list comes from the opt-in
/// Nacre-Niri extension fields on the daemon compositor topic.
pub fn collection_switcher(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = 300.;
    fallback.bounds = Rect::new(-32., -32., 364., 500.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., 300., 390.),
        radius: 12.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "collection-switcher".into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let session = bead::ui::Session::new(
                "shell".into(),
                "popouts/collections.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_frame(crate::placement::Attachment::Popout, &colors)
                .and_then(|runtime| runtime.with_collection_switcher(&client))
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|error| error.to_string())
        }),
    })
}

/// Logical content width used by status dropdown placement and its pointer zone.
pub(crate) fn status_panel_width(view: &str) -> f32 {
    match view {
        "battery" | "battery-status" => 230.,
        "calendar" | "session" | "power" => 310.,
        "control" => 424.,
        "notifications" => 410.,
        _ => 382.,
    }
}

/// Closed views retain only a small factory and fallback geometry. Fonts, Luau,
/// service subscriptions and data snapshots are created by the panel worker.
pub fn status(
    kind: crate::status_views::Kind,
    palette: Arc<PathBuf>,
    colors: Arc<Palette>,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    client: Option<crate::nacre_source::Client>,
    radius: f32,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    status_at_root_mode(
        kind,
        palette,
        colors,
        owner,
        client,
        (radius, trace, StatusPanelMode::Popout),
        (PathBuf::from("shell"), None),
    )
}

/// Dedicated Sound popout in core mode. Its audio topic lease is acquired only
/// while the top-edge popout is open and is owned by that Runtime.
pub fn core_sound(
    client: Option<crate::nacre_source::Client>,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    core_sound_with_root(PathBuf::from("shell"), client, palette, colors, trace)
}

pub(crate) fn core_sound_with_root(
    root: PathBuf,
    client: Option<crate::nacre_source::Client>,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = 382.;
    fallback.bounds = Rect::new(-32., -32., 446., 350.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., 382., 286.),
        radius: 16.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "sound".into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let source: Arc<dyn bead::core::source::Source> = match client.as_ref() {
                Some(client) => Arc::new(client.lease_topic("audio").map_err(|e| e.to_string())?),
                None => crate::dashboard::unavailable_source().map_err(|e| e.to_string())?,
            };
            let session = bead::ui::Session::new(
                root.clone(),
                "sound/core.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("top")?
                .with_panel_geometry(382., 286.)
                .map_err(|error| error.to_string())?
                .with_frame(crate::placement::Attachment::Popout, &colors)
                .and_then(|runtime| runtime.with_core_audio_status(source.clone(), client.clone()))
                .and_then(|runtime| {
                    runtime.with_status_controls(client.clone(), vec![("audio", source)])
                })
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

/// Lazy power dropdown. Widget clicks and the session route share the existing guarded session controller.
pub fn session(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let (width, height) = (310., 332.);
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = width;
    fallback.bounds = Rect::new(-32., -32., width + 64., height + 64.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., width, height),
        radius: 16.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "session-popout".into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let session = bead::ui::Session::new(
                PathBuf::from("shell"),
                "session/main.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("top")?
                .with_panel_geometry(width as f64, height as f64)
                .map_err(|error| error.to_string())?
                .with_frame(crate::placement::Attachment::Popout, &colors)
                .and_then(|runtime| runtime.with_session_menu(client.clone()))
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

pub(crate) type StatusInit = Arc<dyn Fn(&mut crate::reload::Runtime) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusPanelMode {
    #[cfg(test)]
    Legacy,
    Peek,
    Popout,
}

pub(crate) fn status_peek(
    kind: crate::status_views::Kind,
    palette: Arc<PathBuf>,
    colors: Arc<Palette>,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    client: Option<crate::nacre_source::Client>,
    radius: f32,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    status_at_root_mode(
        kind,
        palette,
        colors,
        owner,
        client,
        (radius, trace, StatusPanelMode::Peek),
        (PathBuf::from("shell"), None),
    )
}

/// Private fixtures supply a root and scoped initialization without changing
/// the process environment or the factory used in production.
#[cfg(test)]
pub(crate) fn status_at_root(
    kind: crate::status_views::Kind,
    palette: Arc<PathBuf>,
    colors: Arc<Palette>,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    client: Option<crate::nacre_source::Client>,
    style: (f32, bool),
    fixture: (PathBuf, Option<StatusInit>),
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    status_at_root_mode(
        kind,
        palette,
        colors,
        owner,
        client,
        (style.0, style.1, StatusPanelMode::Legacy),
        fixture,
    )
}

fn status_at_root_mode(
    kind: crate::status_views::Kind,
    palette: Arc<PathBuf>,
    colors: Arc<Palette>,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    client: Option<crate::nacre_source::Client>,
    style: (f32, bool, StatusPanelMode),
    fixture: (PathBuf, Option<StatusInit>),
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let (radius, trace, mode) = style;
    let peek = mode == StatusPanelMode::Peek;
    let (root, initialize) = fixture;
    let fill = colors.get("surface")?;
    let (panel_width, panel_height) = if peek {
        // QML's 280 px content sits in a 15 px inset on every side.
        (310., 110.)
    } else if matches!(kind, crate::status_views::Kind::Network) && client.is_some() {
        // QML's 352 px body sits in a 15 px inset inside the framed popup.
        (382., crate::status_views::NETWORK_BASE_HEIGHT as f32)
    } else if matches!(kind, crate::status_views::Kind::Bluetooth) && client.is_some() {
        // QML's 352 px body sits in a 15 px inset inside the framed popup.
        (382., 100.)
    } else if matches!(kind, crate::status_views::Kind::Audio) {
        (382., 286.)
    } else if matches!(kind, crate::status_views::Kind::Battery) {
        (230., 224.)
    } else {
        (382., 222.)
    };
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = panel_width;
    fallback.bounds = Rect::new(-32., -32., panel_width + 64., panel_height + 64.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., panel_width, panel_height),
        radius,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = if peek {
            "status-peek"
        } else if matches!(kind, crate::status_views::Kind::Updates) {
            "updates-popout"
        } else {
            "status-popout"
        }
        .into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: !peek,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: !peek,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let controlled_network =
                matches!(kind, crate::status_views::Kind::Network) && client.is_some();
            let controlled_bluetooth =
                matches!(kind, crate::status_views::Kind::Bluetooth) && client.is_some();
            let session = bead::ui::Session::new(
                root.clone(),
                if peek {
                    "status/peek.luau"
                } else if controlled_network {
                    "status/network.luau"
                } else if controlled_bluetooth {
                    "status/bluetooth.luau"
                } else if matches!(kind, crate::status_views::Kind::Updates) && !peek {
                    "status/updates.luau"
                } else if matches!(kind, crate::status_views::Kind::Battery) {
                    "status/battery.luau"
                } else {
                    "status/main.luau"
                }
                .into(),
                (*palette).clone(),
                (*colors).clone(),
                cold.clone(),
            );
            let typed_topic = match kind {
                crate::status_views::Kind::Network => Some("network"),
                crate::status_views::Kind::Bluetooth => Some("bluetooth"),
                crate::status_views::Kind::Battery => Some("battery"),
                crate::status_views::Kind::Audio => Some("audio"),
                crate::status_views::Kind::Updates => Some("dashboard.updates"),
            }
            .filter(|_| client.is_some());
            let source: Arc<dyn bead::core::source::Source> = if let Some(topic) = typed_topic {
                let client = client.as_ref().ok_or("daemon client unavailable")?;
                Arc::new(client.lease_topic(topic).map_err(|e| e.to_string())?)
            } else {
                let desktop = owner.get().cloned().ok_or("bar services not ready")?;
                Arc::new(
                    bead::source::DesktopView::attach(desktop, kind.projection())
                        .map_err(|e| e.to_string())?,
                )
            };
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("top")?
                .with_panel_geometry(panel_width as f64, panel_height as f64)
                .map_err(|error| error.to_string())?
                .with_frame(crate::placement::Attachment::Popout, &colors)
                .and_then(|runtime| match typed_topic {
                    Some("network") if controlled_network => runtime.with_core_network_control(
                        source,
                        client
                            .as_ref()
                            .expect("controlled network has shared daemon client")
                            .clone(),
                    ),
                    Some("network") => runtime.with_core_network_status(source),
                    Some("bluetooth") if controlled_bluetooth => runtime
                        .with_core_bluetooth_control(
                            source,
                            client
                                .as_ref()
                                .expect("controlled Bluetooth has shared daemon client")
                                .clone(),
                        ),
                    Some("bluetooth") => runtime.with_core_bluetooth_status(source),
                    Some("battery") => {
                        let profiles: Arc<dyn bead::core::source::Source> = Arc::new(
                            client
                                .as_ref()
                                .ok_or("daemon client unavailable")?
                                .lease_topic("power.profiles")?,
                        );
                        runtime
                            .with_core_battery_status(source)?
                            .with_status_controls(
                                client.clone(),
                                vec![("power.profiles", profiles)],
                            )
                    }
                    Some("audio") => runtime.with_core_audio_status(source, client.clone()),
                    Some("dashboard.updates") => runtime.with_core_updates_status(
                        source,
                        client.as_ref().ok_or("daemon client unavailable")?.clone(),
                    ),
                    _ => runtime.with_status(kind, source),
                })
                .map(|mut runtime| {
                    if let Some(initialize) = &initialize {
                        initialize(&mut runtime);
                    }
                    Box::new(runtime) as Box<dyn bead::wayland::SceneSource>
                })
                .map_err(|e| e.to_string())
        }),
    })
}

/// Draft text and section survive a closed panel inside this process only; typed text
/// is never written to disk (`state.rs`). Cleared by the shell exiting.
pub type ChatMemory = Arc<std::sync::Mutex<std::collections::BTreeMap<String, bead::core::Value>>>;

/// AI sidebar (B0043), the QML left drawer: the shell's fourth panel app, docked on the left edge and
/// `Frame::side_width` wide like the control centre on the right (470 until the output's size arrives).
/// The `ai.chat` topic lease, the layout caches and the heartbeat exist only while its group does.
pub fn chat(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    memory: ChatMemory,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let (width, height) = (crate::chat::WIDTH as f32, 650.);
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = width;
    fallback.bounds = Rect::new(-32., -32., width + 64., height + 64.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., width, height),
        radius: 18.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "chat".into();
        motion.edge = bead::core::Edge::Left;
        // Bead opens with this fallback, so it must carry the profile open time like the view.
        panel_motion(motion);
        motion.reveal = true;
        motion.fade = false;
    }
    let cold = fallback.clone();
    let sized = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(crate::placement::Frame::default().positioner(
            crate::placement::Attachment::Attached(bead::core::Edge::Left),
        )),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        // The body the view will have on this output: a 470 px one would jump at the hand-over.
        fallback_factory: Some(Arc::new(move |(output_width, _)| {
            let width = crate::placement::Frame::current().side_width(output_width as f32);
            let mut scene = sized.clone();
            scene.width = width;
            scene.bounds = Rect::new(-32., -32., width + 64., height + 64.);
            scene.primitives = vec![Primitive::Rounded {
                radial: None,
                rect: Rect::new(0., 0., width, height),
                radius: 18.,
                fill,
                border: None,
            }];
            crate::placement::grow_fallback(&mut scene);
            Some(scene)
        })),
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let topic = client.view_topic("ai.chat").map_err(|e| e.to_string())?;
            let session = bead::ui::Session::new(
                PathBuf::from("shell"),
                "chat/main.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            let chat =
                crate::chat::Chat::new(Some(client.clone()), topic, crate::chat::system_meter)
                    .with_capabilities(client.view_topic("capabilities").ok())
                    .with_memory(memory.clone());
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("left")?
                .with_frame(
                    crate::placement::Attachment::Attached(bead::core::Edge::Left),
                    &colors,
                )
                .and_then(|runtime| runtime.with_chat(chat))
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

/// Control center (B0049): the design's control centre, docked at the right edge, `Frame::side_width` wide
/// (458 until the output's size arrives) and as tall as the room inside the frame (`Frame::side_height`). The topic leases
/// behind its data sources exist only while the panel is open.
const SHEET_WIDTH: f32 = 458.;
pub fn control_center(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    views: Vec<String>,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let (width, height) = (SHEET_WIDTH, 300.);
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = width;
    fallback.bounds = Rect::new(-32., -32., width + 64., height + 64.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., width, height),
        radius: 16.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = "control-center".into();
        motion.edge = bead::core::Edge::Right;
        panel_motion(motion);
        motion.slide_distance = Some(width);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    // The real body is the frame's room (`Frame::side_height`); a 300 px one would jump at the hand-over.
    let sized = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(crate::placement::Frame::default().positioner(
            crate::placement::Attachment::Attached(bead::core::Edge::Right),
        )),
        engages_decorations: true,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: true,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: Some(Arc::new(move |(output_width, viewport)| {
            let frame = crate::placement::Frame::current();
            let width = frame.side_width(output_width as f32);
            let height = frame
                .side_height((output_width as f32, viewport as f32))
                .max(240.);
            let mut scene = sized.clone();
            scene.width = width;
            if let Some(motion) = &mut scene.motion {
                motion.slide_distance = Some(width);
            }
            scene.bounds = Rect::new(-32., -32., width + 64., height + 64.);
            scene.primitives = vec![Primitive::Rounded {
                radial: None,
                rect: Rect::new(0., 0., width, height),
                radius: 16.,
                fill,
                border: None,
            }];
            crate::placement::grow_fallback(&mut scene);
            Some(scene)
        })),
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let topics = crate::control_center::TOPICS
                .iter()
                .filter_map(|name| client.view_topic(name).ok().map(|topic| (*name, topic)))
                .collect();
            let store = client
                .lease_topic(crate::control_center::STORE_TOPIC)
                .ok()
                .map(|topic| Arc::new(topic) as Arc<dyn bead::core::source::Source>);
            let control = crate::control_center::ControlCenter::new(
                Some(client.clone()),
                topics,
                store,
                views.clone(),
            );
            let session = bead::ui::Session::new(
                PathBuf::from("shell"),
                "control/main.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("right")?
                .with_sheet(
                    f64::from(SHEET_WIDTH),
                    !crate::placement::Frame::current().bordered,
                )?
                .with_frame(
                    crate::placement::Attachment::Attached(bead::core::Edge::Right),
                    &colors,
                )
                .and_then(|runtime| runtime.with_control_center(control))
                .and_then(|runtime| runtime.with_docked_details(client.clone()))
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

/// Compact notification hover peek. It uses the same ControlCenter source and
/// notification projection as the full drawer, with only its notification topic leased.
pub fn notification_peek(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    notification_panel(client, palette, colors, trace, true)
}

pub fn notification_history(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    notification_panel(client, palette, colors, trace, false)
}

fn notification_panel(
    client: crate::nacre_source::Client,
    palette: PathBuf,
    colors: Palette,
    trace: bool,
    peek: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let fill = colors.get("surface")?;
    let (width, height) = if peek { (310., 74.) } else { (410., 110.) };
    let mut fallback = crate::sound::fallback(fill);
    fallback.width = width;
    fallback.bounds = Rect::new(-32., -32., width + 64., height + 64.);
    fallback.primitives = vec![Primitive::Rounded {
        radial: None,
        rect: Rect::new(0., 0., width, height),
        radius: 12.,
        fill,
        border: None,
    }];
    if let Some(motion) = &mut fallback.motion {
        motion.id = if peek {
            "notification-peek"
        } else {
            "control-center"
        }
        .into();
        motion.edge = bead::core::Edge::Top;
        panel_motion(motion);
        motion.fade = false;
        motion.reveal = true;
    }
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: !peek,
        overlay: false,
        retain_when_closed: false,
        passive: false,
        keyboard_focus: !peek,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: Arc::new(move |open| {
            let topics = ["notifications", "controls"]
                .iter()
                .filter(|name| !peek || **name == "notifications")
                .filter_map(|name| client.view_topic(name).ok().map(|topic| (*name, topic)))
                .collect();
            let control = crate::control_center::ControlCenter::new(
                Some(client.clone()),
                topics,
                None,
                Vec::new(),
            );
            let session = bead::ui::Session::new(
                PathBuf::from("shell"),
                if peek {
                    "control/peek.luau"
                } else {
                    "control/main.luau"
                }
                .into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::panel_session(session, open)
                .with_trace(trace)
                .with_view_edge("top")?
                .with_control_center(control)
                .and_then(|runtime| {
                    runtime.with_frame(crate::placement::Attachment::Popout, &colors)
                })
                .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Each app has one group: its views replace each other, other apps' stay, and popouts are no group.
    #[test]
    fn groups_track_one_view_per_app_and_ignore_popouts_and_stale_closes() {
        for (view, app) in [
            ("dashboard-today", Some("dashboard")),
            ("dashboard-media", Some("dashboard")),
            ("control", Some("control")),
            ("chat", Some("chat")),
            ("launcher", Some("bottom")),
            ("overview", Some("bottom")),
            ("palette", Some("bottom")),
            ("keybindings", Some("bottom")),
            ("wallpaper", None),
            ("calendar", None),
            ("peek-network", None),
            ("notifications", None),
            ("tray", None),
            ("session", None),
        ] {
            assert_eq!(panel_app(view), app, "{view}");
        }
        let groups = Groups::default();
        for view in ["dashboard-today", "control", "calendar"] {
            groups.set(view, true);
        }
        assert_eq!(groups.open(), ["control", "dashboard-today"]);
        // A page switch is Bead's close of the old view, then the open of the new one.
        groups.set("dashboard-today", false);
        groups.set("dashboard-media", true);
        // The old page's close heard late changes nothing.
        groups.set("dashboard-today", false);
        assert_eq!(
            groups.open_in("dashboard").as_deref(),
            Some("dashboard-media")
        );
        groups.set("dashboard-media", false);
        assert_eq!(groups.open(), ["control"]);
        assert_eq!(groups.open_in("dashboard"), None);
        assert_eq!(groups.last("dashboard").as_deref(), Some("dashboard-media"));
        assert_eq!(groups.last("bottom"), None);
    }

    /// B0521: a window is the compositor's. The docked-panel rules read `open()`/`open_in()`, which leave it out;
    /// Bead sends a window's form before its open, a dock clears it, and so does its close.
    #[test]
    fn a_window_is_no_docked_group() {
        let groups = Groups::default();
        groups.set("control", true);
        groups.set("launcher", true);
        assert_eq!(groups.newest_docked().as_deref(), Some("launcher"));
        // The launcher detaches; the dashboard opens straight as a window. Both glide into the tiling on niri.
        assert!(groups.set_window("launcher", true, false));
        assert!(groups.set_window("dashboard-today", true, false));
        groups.set("dashboard-today", true);
        assert!(groups.window("bottom") && groups.window("dashboard") && !groups.window("control"));
        assert_eq!(groups.open(), ["control"]);
        assert_eq!(groups.open_in("bottom"), None);
        assert_eq!(groups.last("bottom").as_deref(), Some("launcher"));
        assert_eq!(groups.newest_docked().as_deref(), Some("control"));
        // Docked again, the launcher is the newest docked open; the window's close ends its form.
        groups.set_window("launcher", false, false);
        assert_eq!(groups.newest_docked().as_deref(), Some("launcher"));
        // A view switch inside the window (a tab, a view.open) is Bead's close of the old view, a PanelForm for the
        // new one marked `switched` (B0549, B0554), then its open; or that form before the close. It stays a window,
        // and such a switch is no new window: nothing glides (a window the user floated stays floating).
        groups.set("dashboard-today", false);
        assert!(!groups.set_window("dashboard-weather", true, true));
        groups.set("dashboard-weather", true);
        assert!(groups.window("dashboard"));
        assert!(!groups.set_window("dashboard-today", true, true));
        groups.set("dashboard-weather", false);
        groups.set("dashboard-today", true);
        assert!(groups.window("dashboard"));
        assert_eq!(groups.last("dashboard").as_deref(), Some("dashboard-today"));
        // The window's close ends its form: an open with no PanelForm, of the same view or another one, is docked.
        groups.set("dashboard-today", false);
        assert!(!groups.window("dashboard"));
        groups.set("dashboard-today", true);
        assert!(!groups.window("dashboard"));
        assert_eq!(groups.open(), ["launcher", "control", "dashboard-today"]);
        assert!(
            groups.set_window("dashboard-today", true, false),
            "a detach glides again"
        );
        groups.set("dashboard-today", false);
        assert!(
            groups.set_window("dashboard-today", true, false),
            "a closed window reopened as one on its last view (its launcher entry) glides"
        );
        groups.set("dashboard-today", true);
        // Switched to Customize, then closed there: the window reopens on Today as a new one (`switched` false).
        groups.set("dashboard-today", false);
        assert!(!groups.set_window("dashboard-customize", true, true));
        groups.set("dashboard-customize", true);
        groups.set("dashboard-customize", false);
        assert!(
            groups.set_window("dashboard-today", true, false),
            "a window closed on Customize reopens on Today and glides"
        );
        groups.set("dashboard-today", true);
        groups.set("dashboard-today", false);
        groups.set("dashboard-media", true);
        assert!(!groups.window("dashboard"));
        // Super+Ctrl+D's newest: a popout opened after the docked panels is newer.
        assert_eq!(groups.newest_docked().as_deref(), Some("dashboard-media"));
        groups.set_popout(true);
        assert_eq!(groups.newest_docked(), None);
        groups.set_popout(false);
        assert_eq!(groups.newest_docked().as_deref(), Some("dashboard-media"));
    }

    /// D1 section 5 and Addendum H: each app's window, by app_id (the niri rules match it), title and size hints.
    #[test]
    fn each_app_view_has_its_window_form() {
        let form = |view| {
            let form = window_form_for(view, true).unwrap();
            (form.app_id, form.title, form.min, form.max)
        };
        let chat = (crate::chat::WIDTH as u32, 480);
        for (view, app_id, title, min, max) in [
            (
                "dashboard-today",
                "nacre-dashboard",
                "Dashboard",
                (984, 650),
                None,
            ),
            (
                "dashboard-media",
                "nacre-dashboard",
                "Dashboard",
                (984, 650),
                None,
            ),
            (
                "control",
                "nacre-control-centre",
                "Control centre",
                (400, 480),
                Some((520, 0)),
            ),
            ("chat", "nacre-chat", "AI chat", chat, Some((470, 0))),
            ("launcher", "nacre-launcher", "Launcher", (720, 480), None),
            ("overview", "nacre-launcher", "Launcher", (720, 480), None),
            (
                "keybindings",
                "nacre-launcher",
                "Launcher",
                (720, 480),
                None,
            ),
        ] {
            assert_eq!(
                form(view),
                (app_id.into(), title.into(), min, max),
                "{view}"
            );
        }
        for view in ["wallpaper", "calendar", "session", "tray", "peek-network"] {
            assert!(window_form_for(view, true).is_none(), "{view}");
        }
        // The shipped value: no view has a window form.
        for view in [
            "dashboard-today",
            "dashboard-media",
            "control",
            "chat",
            "launcher",
            "overview",
            "keybindings",
        ] {
            assert!(window_form(view).is_none(), "{view}");
        }
        let rules = include_str!("../../../config/niri/window-rules.kdl");
        for app in ["dashboard", "control", "chat", "bottom"] {
            let rule = format!("match app-id=\"^{}$\"", window_app_id(app));
            assert!(rules.contains(&rule), "{app}: no niri rule");
        }
    }

    /// The shared panel profile owns every panel's motion: only the two toast exceptions author one.
    #[test]
    fn panel_views_author_no_motion_timing() {
        fn walk(dir: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    if !name.ends_with("/types")
                        && !name.ends_with("/notifications")
                        && !name.ends_with("/osd")
                    {
                        walk(&path, found);
                    }
                } else if name.ends_with(".luau")
                    && let Ok(text) = std::fs::read_to_string(&path)
                    && (text.contains("kit.Panel")
                        || text.contains("ui.Panel")
                        || text.contains("panel(embedded"))
                    // Strand runs its own storyboard: no open motion (`duration=0`) and the reversed exit (260 ms `return_duration`).
                    && !name.ends_with("/extras/wallpaper/main.luau")
                    && ["duration=", "transition=", "view.duration", "leave_delay"]
                        .iter()
                        .any(|key| text.contains(key))
                {
                    found.push(name);
                }
            }
        }
        let mut found = Vec::new();
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell"),
            &mut found,
        );
        assert!(
            found.is_empty(),
            "panel views author motion timing: {found:?}"
        );
    }

    #[test]
    fn bar_popouts_keep_escape_keyboard_interactivity() {
        let colors = Arc::new(
            Palette::parse(include_bytes!("../../../shell/palette.json"))
                .expect("bundled palette is valid"),
        );
        let owner = Arc::new(OnceLock::new());
        let path = PathBuf::from("shell/palette.json");
        let client = crate::nacre_source::Client::start(crate::nacre_source::Config::new(
            std::env::temp_dir().join("b0162-unused-daemon.sock"),
            Vec::new(),
        ))
        .expect("test client starts without connecting synchronously");
        let mut specs = vec![
            calendar(path.clone(), (*colors).clone(), owner.clone(), false).expect("calendar spec"),
            core_sound(None, path.clone(), (*colors).clone(), false).expect("sound spec"),
            session(client.clone(), path.clone(), (*colors).clone(), false).expect("power spec"),
            chat(
                client.clone(),
                path.clone(),
                (*colors).clone(),
                Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
                false,
            )
            .expect("AI spec"),
            notification_history(client.clone(), path.clone(), (*colors).clone(), false)
                .expect("notification spec"),
        ];
        for kind in [
            crate::status_views::Kind::Network,
            crate::status_views::Kind::Bluetooth,
            crate::status_views::Kind::Battery,
            crate::status_views::Kind::Audio,
            crate::status_views::Kind::Updates,
        ] {
            specs.push(
                status(
                    kind,
                    Arc::new(path.clone()),
                    colors.clone(),
                    owner.clone(),
                    None,
                    12.,
                    false,
                )
                .expect("status spec"),
            );
        }

        for spec in specs {
            assert!(
                spec.keyboard_focus,
                "a dismissible bar popout needs keyboard input"
            );
            assert!(
                !spec.text_focus_only,
                "text-only keyboard interactivity starves Escape dismissal"
            );
        }
    }
}
