//! N0039: always-on behaviours that only QML timers and scripts performed
//! (wallpaper rotation, automatic power profile, low-battery notices).
//!
//! Startup authority, like managed notifications: only `nacre-helper daemon
//! --behaviours=daemon` runs this module. The `behaviours` entry of the `daemon`
//! topic's `services` map is the signal for UIs to stand down.
use super::system_power::PowerSupply;
use super::{
    hub::{Notice, Shared},
    menu,
};
use crate::{paths::Paths, state, wallpaper_media::Media, Result};
use futures_util::{
    future::LocalBoxFuture,
    stream::{LocalBoxStream, SelectAll},
    StreamExt,
};
use nacre_protocol::settings::{SettingsGet, SettingsPublish};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    rc::Rc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, time::Instant};
use zbus::zvariant::{OwnedValue, Value as Variant};

mod battery_saver;

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
// Current and legacy power-profiles-daemon names, as powerprofilesctl tries them.
pub(super) const PROFILE_SERVICES: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];
const CATALOG_LIMIT: usize = 16 * 1024 * 1024;
const RETRY_AFTER_FAILURE_MS: i64 = 60_000;

// ---------------------------------------------------------------- shared

pub(super) type Streams = SelectAll<LocalBoxStream<'static, ()>>;

/// Wake-ups for property changes of the named services plus bus name changes.
pub(super) async fn signals(
    connection: &zbus::Connection,
    senders: &[&str],
    path: Option<&str>,
    namespace: Option<&str>,
) -> Result<Streams> {
    let mut streams = Streams::new();
    for sender in senders {
        let mut rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(*sender)?
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?;
        if let Some(path) = path {
            rule = rule.path(path)?;
        }
        if let Some(namespace) = namespace {
            rule = rule.path_namespace(namespace)?;
        }
        streams.push(
            zbus::MessageStream::for_match_rule(rule.build(), connection, Some(64))
                .await?
                .map(|_| ())
                .boxed_local(),
        );
    }
    let bus = zbus::fdo::DBusProxy::new(connection).await?;
    for sender in senders {
        streams.push(
            bus.receive_name_owner_changed_with_args(&[(0, *sender)])
                .await?
                .map(|_| ())
                .boxed_local(),
        );
    }
    Ok(streams)
}

pub(super) async fn proxy<'a>(
    connection: &zbus::Connection,
    destination: &'a str,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(destination)?
        .path(path)?
        .interface(interface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

pub(super) async fn settings_data(hub: &Shared, store: &str) -> Option<Value> {
    let settings = hub.borrow().settings.clone()?;
    let state = settings
        .get(SettingsGet {
            store: store.into(),
        })
        .await
        .ok()?;
    (state["exists"] == true && state["error"].is_null()).then(|| state["data"].clone())
}

/// Wait for a notice naming one of `topics`; a lagged receiver means "re-read".
pub(super) async fn changed(
    notices: &mut tokio::sync::broadcast::Receiver<Notice>,
    topics: &[&str],
) -> Result<()> {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match notices.recv().await {
            Ok(Notice::Changed { topic, .. }) if topics.contains(&topic.as_str()) => return Ok(()),
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => return Ok(()),
            Err(RecvError::Closed) => return Err("Daemon notices ended".into()),
        }
    }
}

/// The topic that changed; empty after a lagged receiver ("re-read everything").
pub(super) async fn changed_topic(
    notices: &mut tokio::sync::broadcast::Receiver<Notice>,
    topics: &[&str],
) -> Result<String> {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        match notices.recv().await {
            Ok(Notice::Changed { topic, .. }) if topics.contains(&topic.as_str()) => {
                return Ok(topic)
            }
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => return Ok(String::new()),
            Err(RecvError::Closed) => return Err("Daemon notices ended".into()),
        }
    }
}

fn active_wallpaper_identity(hub: &Shared) -> Option<(bool, bool, u64)> {
    hub.borrow()
        .snapshot(super::active_wallpaper::TOPIC)
        .and_then(|data| {
            serde_json::from_value::<nacre_protocol::wallpaper::WallpaperActive>(data).ok()
        })
        .map(|state| (state.available, state.stale, state.revision))
}

/// True for a wallpaper input change; false for a `session.state` change while `session`.
async fn changed_wallpaper_state(
    notices: &mut tokio::sync::broadcast::Receiver<Notice>,
    hub: &Shared,
    identity: &mut Option<(bool, bool, u64)>,
    session: bool,
) -> Result<bool> {
    use nacre_protocol::session::STATE_TOPIC;
    loop {
        let topic = changed_topic(
            notices,
            &[
                "wallpaper.watch",
                "settings.store.wallpaper-picker",
                super::active_wallpaper::TOPIC,
                STATE_TOPIC,
            ],
        )
        .await?;
        if topic == STATE_TOPIC {
            if session {
                return Ok(false);
            }
            continue;
        }
        if topic == super::active_wallpaper::TOPIC {
            let updated = active_wallpaper_identity(hub);
            if updated == *identity {
                continue;
            }
            *identity = updated;
        }
        return Ok(true);
    }
}

// ------------------------------------------------------- wallpaper rotation

/// QML `wallpaper-rotation.js` `pool`: the wallpapers a rotation kind may use.
fn rotation_pool(entries: &[Value], kind: &str) -> Vec<String> {
    let mut pool: Vec<String> = Vec::new();
    for entry in entries {
        let Some(path) = entry["path"].as_str() else {
            continue;
        };
        if entry["refused"].is_null()
            && (kind == "all" || entry["dynamic"].as_bool() == Some(kind == "dynamic"))
            && !pool.iter().any(|known| known == path)
        {
            pool.push(path.to_owned());
        }
    }
    pool
}

/// QML `wallpaper-rotation.js` `next`: sequential, or a shuffled bag that never
/// repeats the current image until the bag is empty. Returns the choice and the bag.
pub(super) fn rotation_next(
    entries: &[String],
    current: &str,
    shuffle: bool,
    remaining: &[String],
    random: f64,
) -> (Option<String>, Vec<String>) {
    if entries.len() < 2 {
        return (None, Vec::new());
    }
    if !shuffle {
        let next = entries
            .iter()
            .position(|path| path == current)
            .map_or(0, |index| (index + 1) % entries.len());
        return (Some(entries[next].clone()), Vec::new());
    }
    let mut bag: Vec<String> = remaining
        .iter()
        .filter(|path| entries.contains(path) && path.as_str() != current)
        .cloned()
        .collect();
    if bag.is_empty() {
        bag = entries
            .iter()
            .filter(|path| path.as_str() != current)
            .cloned()
            .collect();
    }
    if bag.is_empty() {
        return (None, Vec::new());
    }
    let index = ((random * bag.len() as f64).floor() as usize).min(bag.len() - 1);
    (Some(bag.remove(index)), bag)
}

fn local_path(value: &str) -> bool {
    value.starts_with('/') && !value.contains('\0') && value.len() <= 16384
}

fn valid_entry(entry: &Value) -> bool {
    let path = |key: &str| entry[key].as_str().is_some_and(local_path);
    let optional = |key: &str| entry[key].is_null() || entry[key].as_str().is_some_and(local_path);
    path("path")
        && path("poster")
        && entry["name"].is_string()
        && entry["dynamic"].is_boolean()
        && entry["animated"].is_boolean()
        && optional("preview")
        && optional("thumbnail")
}

/// The inputs of one rotation decision, re-read from the files the UI used.
pub(super) struct Plan {
    enabled: bool,
    pub(super) kind: String,
    pub(super) shuffle: bool,
    interval_ms: i64,
    anchor_ms: i64,
    pub(super) current: String,
}

/// QML's in-memory wallpaperHistory, shared by every daemon selection path.
/// Paths remain private to the daemon and the stack never exceeds its QML limit.
#[derive(Default)]
pub(super) struct WallpaperHistory {
    current: Option<String>,
    entries: VecDeque<String>,
    pending_previous: Option<PreviousTraversal>,
    pool_ready: bool,
    sleeping: bool,
    selection_stable: bool,
    /// Published as `next_rotation_ms`; set by the rotation task each time it re-plans.
    pub(super) next_rotation_ms: Option<u64>,
}
struct PreviousTraversal {
    target: String,
    filtered: VecDeque<String>,
    from_history: bool,
}
impl WallpaperHistory {
    pub(super) fn set_readiness(&mut self, pool_ready: bool, sleeping: bool) {
        self.pool_ready = pool_ready;
        self.sleeping = sleeping;
    }
    pub(super) fn pool_ready(&self) -> bool {
        self.pool_ready
    }
    pub(super) fn sleeping(&self) -> bool {
        self.sleeping
    }
    pub(super) fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }
    pub(super) fn selection_stable(&self) -> bool {
        self.selection_stable
    }
    pub(super) fn set_selection_stable(&mut self, stable: bool) {
        self.selection_stable = stable;
    }
    #[cfg(test)]
    pub(super) fn entries(&self) -> &VecDeque<String> {
        &self.entries
    }

    /// Plan the QML previous operation without changing history until a selection commits.
    pub(super) fn previous(&mut self, pool: &[String], current: &str) -> Option<String> {
        if pool.len() < 2 {
            return None;
        }
        let mut filtered: VecDeque<String> = self
            .entries
            .iter()
            .filter(|path| pool.contains(path))
            .cloned()
            .collect();
        while filtered.back().is_some_and(|path| path == current) {
            filtered.pop_back();
        }
        let from_history = filtered.back().cloned();
        let target = from_history.clone().unwrap_or_else(|| {
            let index = pool
                .iter()
                .position(|path| path == current)
                .map_or(-1, |i| i as isize);
            let previous = (index - 1 + pool.len() as isize).rem_euclid(pool.len() as isize);
            pool[previous as usize].clone()
        });
        self.pending_previous = Some(PreviousTraversal {
            target: target.clone(),
            filtered,
            from_history: from_history.is_some(),
        });
        Some(target)
    }

    pub(super) fn selection_failed(&mut self, target: &str) {
        if self
            .pending_previous
            .as_ref()
            .is_some_and(|pending| pending.target == target)
        {
            self.pending_previous = None;
        }
    }

    /// Record a presentation only after the wallpaper producer observes it.
    pub(super) fn committed(&mut self, selected: Option<&str>) {
        let Some(selected) = selected.filter(|path| path.len() <= 4096 && local_path(path)) else {
            return;
        };
        let Some(previous) = self.current.replace(selected.to_owned()) else {
            return;
        };
        if previous == selected {
            return;
        }
        if let Some(traversal) = self.pending_previous.take() {
            if traversal.target == selected {
                self.entries = traversal.filtered;
                if traversal.from_history {
                    if let Some(index) = self.entries.iter().rposition(|path| path == selected) {
                        // Match QML slice(0, lastIndexOf(target)): the target is removed too.
                        self.entries.truncate(index);
                    }
                } else {
                    self.push(previous);
                }
                return;
            }
        }
        self.pending_previous = None;
        self.push(previous);
    }

    fn push(&mut self, path: String) {
        self.entries.push_back(path);
        while self.entries.len() > 100 {
            self.entries.pop_front();
        }
    }
}

/// Preferences come from the daemon's own `wallpaper-picker` store (the helper's
/// `Media::settings` would call back into this daemon).
pub(super) async fn read_plan(hub: &Shared, paths: &Paths, startup_ms: i64) -> Result<Plan> {
    let media = Media::new(paths.clone(), paths.assets())?;
    let mut prefs = settings_data(hub, "wallpaper-picker")
        .await
        .unwrap_or(json!({}));
    let applied = media.media_state()?;
    let presentation = state::read(&paths.state.join("presentation.json"), json!({}))?;
    let number = |value: &Value| value.as_f64().unwrap_or(0.0) as i64;
    if prefs["rotationEnabled"] == true && number(&prefs["rotationAnchorMs"]) == 0 {
        // The helper's default for a store enabled before anchors existed: its mtime.
        if let Ok(modified) = state::settings_path_in(paths, "wallpaper-picker")
            .and_then(|path| Ok(std::fs::metadata(path)?.modified()?))
        {
            let since = modified
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            prefs["rotationAnchorMs"] = json!(since.as_millis() as i64);
        }
    }
    let anchor = number(&applied["appliedAtMs"])
        .max(number(&presentation["changedAtMs"]))
        .max(number(&prefs["rotationAnchorMs"]));
    let last = std::fs::read_to_string(paths.state.join("wallpaper/last.txt"))
        .map(|text| text.trim().to_owned())
        .ok()
        .filter(|text| local_path(text))
        .unwrap_or_default();
    let selected = applied["path"].as_str().unwrap_or_default();
    let minutes = prefs["rotationMinutes"]
        .as_f64()
        .filter(|value| value.is_finite() && *value != 0.0)
        .unwrap_or(30.0);
    Ok(Plan {
        enabled: prefs["rotationEnabled"] == true,
        kind: prefs["rotationKind"].as_str().unwrap_or("all").to_owned(),
        shuffle: prefs["rotationShuffle"] != false,
        interval_ms: (minutes.clamp(5.0, 1440.0) * 60_000.0) as i64,
        anchor_ms: if anchor == 0 { startup_ms } else { anchor },
        current: if !selected.is_empty() && applied["poster"].as_str() == Some(last.as_str()) {
            selected.to_owned()
        } else {
            last
        },
    })
}

pub struct Env {
    pub engine: PathBuf,
    pub now_ms: Rc<dyn Fn() -> i64>,
    /// Resolves once `now_ms()` reaches the given wall-clock millisecond.
    pub sleep: Rc<dyn Fn(i64) -> LocalBoxFuture<'static, ()>>,
    pub random: Rc<dyn Fn() -> f64>,
}

impl Env {
    pub fn system() -> Result<Self> {
        fn now() -> i64 {
            chrono::Utc::now().timestamp_millis()
        }
        Ok(Self {
            engine: crate::process::current_exe()?,
            now_ms: Rc::new(now),
            sleep: Rc::new(|target| {
                // One sleep to the deadline; wake-from-suspend re-plans through
                // `session.state`. Nothing polls while idle.
                let wait = (target - now()).clamp(1, 86_400_000);
                Box::pin(tokio::time::sleep(Duration::from_millis(wait as u64)))
            }),
            random: Rc::new(|| {
                let bits = uuid::Uuid::new_v4().as_u128() >> 75;
                bits as f64 / (1u64 << 53) as f64
            }),
        })
    }
}

/// Run a helper subcommand without a shell; bounded output and time.
pub(crate) async fn helper(
    engine: &Path,
    args: &[&str],
    limit: usize,
    timeout: Duration,
) -> Option<(bool, Vec<u8>)> {
    let mut child = Command::new(engine)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let mut output = Vec::new();
    let status = tokio::time::timeout(timeout, async {
        (&mut stdout)
            .take(limit as u64 + 1)
            .read_to_end(&mut output)
            .await?;
        child.wait().await
    })
    .await
    .ok()?
    .ok()?;
    (output.len() <= limit).then(|| (status.success(), output))
}

pub(super) async fn catalog_pool(engine: &Path, kind: &str) -> Option<Vec<String>> {
    let (success, output) = helper(
        engine,
        &["wallpaper-media", "catalog"],
        CATALOG_LIMIT,
        Duration::from_secs(120),
    )
    .await?;
    let data: Value = serde_json::from_slice(&output).ok()?;
    let entries = data["entries"].as_array()?;
    (success
        && data["error"].is_null()
        && entries.len() <= 10_000
        && entries.iter().all(valid_entry))
    .then(|| rotation_pool(entries, kind))
}

/// The existing selection path: the picker's `wallpaper-media select`, which writes
/// the media state and presentation record the daemon's `wallpaper.active` topic
/// publishes, so the palette follows.
pub(super) async fn select(engine: &Path, path: &str) -> bool {
    let Some((true, output)) = helper(
        engine,
        &["wallpaper-media", "select", path],
        1024 * 1024,
        Duration::from_secs(300),
    )
    .await
    else {
        return false;
    };
    String::from_utf8_lossy(&output)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|entry| entry["error"].is_null() && valid_entry(&entry) && entry["path"] == path)
}

/// QML `NacreWallpapers` rotation: every `rotationMinutes` after the last change,
/// pick the next wallpaper of the configured kind (sequential or shuffled bag).
/// Paused while asleep or locked and with fewer than two wallpapers; a failed
/// change is retried after 60 s. Open picker/Settings pauses stay UI-side.
pub async fn rotation(hub: Shared, paths: Paths, env: Env) -> Result<()> {
    let mut notices = hub.borrow().observe();
    let startup = (env.now_ms)();
    let (mut retry, mut attempted) = (0i64, 0i64);
    let (mut bag, mut key) = (Vec::<String>::new(), String::new());
    // `blocked`: fewer than two wallpapers; only a library or settings change retries.
    let (mut blocked, mut paused) = (false, false);
    loop {
        let plan = read_plan(&hub, &paths, startup).await.ok();
        let active_wallpaper = hub
            .borrow()
            .snapshot(super::active_wallpaper::TOPIC)
            .and_then(|data| {
                serde_json::from_value::<nacre_protocol::wallpaper::WallpaperActive>(data).ok()
            })
            .is_some_and(|state| state.available && !state.stale);
        let mut active_identity = active_wallpaper_identity(&hub);
        let settings_ready = hub.borrow().settings.is_some();
        super::active_wallpaper::set_rotation_readiness(&hub, false, paused)?;
        let should_load_pool =
            plan.as_ref().is_some_and(|plan| plan.enabled) || (active_wallpaper && settings_ready);
        let pool = if should_load_pool {
            if let Some(plan) = &plan {
                catalog_pool(&env.engine, &plan.kind).await
            } else {
                None
            }
        } else {
            None
        };
        let pool_ready = pool.as_ref().is_some_and(|pool| pool.len() > 1);
        drop(pool);
        let watch_session = plan.as_ref().is_some_and(|plan| plan.enabled)
            || (active_wallpaper && settings_ready && pool_ready);
        // N0320: the daemon's `session.state`, paused until logind has been read.
        paused = watch_session && super::session_policy::locked_or_asleep(&hub);
        let due = plan.as_ref().map_or(i64::MAX, |plan| {
            (plan.anchor_ms.max(attempted) + plan.interval_ms).max(retry)
        });
        let armed = plan.as_ref().is_some_and(|plan| plan.enabled) && !paused && !blocked;
        hub.borrow_mut().wallpaper_history.next_rotation_ms =
            u64::try_from(due).ok().filter(|_| armed && pool_ready);
        super::active_wallpaper::set_rotation_readiness(&hub, pool_ready, paused)?;
        tokio::select! {
            () = (env.sleep)(due), if armed => {}
            result = changed_wallpaper_state(&mut notices, &hub, &mut active_identity, watch_session) => {
                // A lock or sleep change only re-reads the pause; it does not retry a small library.
                if result? {
                    blocked = false;
                }
                continue;
            }
        }
        let (now, Some(plan)) = ((env.now_ms)(), plan) else {
            continue;
        };
        if now < due {
            continue;
        }
        let Some(pool) = catalog_pool(&env.engine, &plan.kind).await else {
            retry = now + RETRY_AFTER_FAILURE_MS;
            continue;
        };
        if pool.len() < 2 {
            blocked = true;
            continue;
        }
        let identity = format!("{}:{}:{}", plan.kind, plan.shuffle, pool.join("|"));
        if identity != key {
            bag.clear();
            key = identity;
        }
        if active_wallpaper
            && super::active_wallpaper::committed_source(&hub).as_deref()
                != Some(plan.current.as_str())
        {
            super::active_wallpaper::mark_source_unstable(&hub)?;
            retry = (env.now_ms)() + RETRY_AFTER_FAILURE_MS;
            continue;
        }
        let (choice, remaining) =
            rotation_next(&pool, &plan.current, plan.shuffle, &bag, (env.random)());
        bag = remaining;
        if let Some(path) = choice {
            let Ok(selection) = super::active_wallpaper::SelectionGuard::acquire_tracked(&hub)
            else {
                retry = (env.now_ms)() + RETRY_AFTER_FAILURE_MS;
                continue;
            };
            let selected = select(&env.engine, &path).await;
            let has_wallpaper_topic = hub
                .borrow()
                .snapshot(super::active_wallpaper::TOPIC)
                .is_some();
            if selected && has_wallpaper_topic {
                if let Err(error) =
                    super::active_wallpaper::Producer::default().refresh(&hub, &paths)
                {
                    tracing::warn!(%error, "Could not immediately publish rotated wallpaper");
                }
            }
            drop(selection);
            if selected {
                retry = 0;
                attempted = (env.now_ms)();
            } else {
                retry = (env.now_ms)() + RETRY_AFTER_FAILURE_MS;
            }
        }
    }
}

// ------------------------------------------------------------ power profile

fn desired_profile(preferences: Option<&Value>, on_battery: bool) -> String {
    preferences
        .filter(|data| data["enabled"] == true)
        .and_then(|data| data[if on_battery { "battery" } else { "ac" }].as_str())
        .unwrap_or_default()
        .to_owned()
}

async fn on_battery(system: &zbus::Connection) -> Option<bool> {
    proxy(system, UPOWER, UPOWER_PATH, UPOWER)
        .await
        .ok()?
        .get_property("OnBattery")
        .await
        .ok()
}

/// The reachable power-profiles-daemon: its proxy and whether it offers "performance".
pub(super) async fn profile_service(
    system: &zbus::Connection,
) -> Option<(zbus::Proxy<'static>, bool)> {
    for (destination, path) in PROFILE_SERVICES {
        let Ok(service) = proxy(system, destination, path, destination).await else {
            continue;
        };
        if service
            .get_property::<String>("ActiveProfile")
            .await
            .is_err()
        {
            continue;
        }
        let profiles = service
            .get_property::<Vec<HashMap<String, OwnedValue>>>("Profiles")
            .await
            .unwrap_or_default();
        let performance = profiles.iter().any(|profile| {
            profile
                .get("Profile")
                .and_then(|value| String::try_from(value.clone()).ok())
                .is_some_and(|name| name == "performance")
        });
        return Some((service, performance));
    }
    None
}

/// QML `NacrePowerPolicy`: apply the configured profile for the power source once per
/// change; no retry after a failure until the source or the setting changes.
pub async fn power_profile(
    hub: Shared,
    system: zbus::Connection,
    paths: Option<Paths>,
    power: PowerSupply,
) -> Result<()> {
    let mut notices = hub.borrow().observe();
    let mut events = signals(
        &system,
        &[UPOWER, PROFILE_SERVICES[0].0, PROFILE_SERVICES[1].0],
        None,
        None,
    )
    .await?;
    let (mut applied, mut previous) = (String::new(), None::<bool>);
    let mut saver_applied = None;
    loop {
        let battery = power
            .truth(on_battery(&system).await, None)
            .await
            .0
            .unwrap_or(false);
        if previous.is_some_and(|before| before != battery) {
            applied.clear();
        }
        previous = Some(battery);
        let preferences = settings_data(&hub, "power").await;
        if let Some(paths) = &paths {
            let saver = battery
                && preferences
                    .as_ref()
                    .is_some_and(|p| p["saver"]["enabled"] == true);
            let key = (saver, battery_saver::output_key(&hub));
            // Retry only when the inputs change: this loop also wakes on every compositor notice.
            if saver_applied.as_ref() != Some(&key) {
                if let Err(error) = battery_saver::update(&hub, paths, saver).await {
                    tracing::warn!(%error, "Battery saver output preference could not be applied");
                }
                saver_applied = Some(key);
            }
        }
        let desired = desired_profile(preferences.as_ref(), battery);
        if desired.is_empty() {
            applied.clear();
        } else if desired != applied
            && ["power-saver", "balanced", "performance"].contains(&desired.as_str())
        {
            if let Some((service, performance)) = profile_service(&system).await {
                if desired != "performance" || performance {
                    // A failed write waits for a source/setting change too.
                    applied = desired.clone();
                    if service
                        .set_property("ActiveProfile", desired.clone())
                        .await
                        .is_err()
                    {
                        tracing::warn!("The power profile could not be applied");
                    }
                }
            }
        }
        tokio::select! {
            event = events.next() => { event.ok_or("System bus event stream ended")?; }
            result = changed(&mut notices, &["settings.store.power", "compositor"]) => result?,
        }
    }
}

// ----------------------------------------------------------- battery alerts

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    ready: bool,
    present: bool,
    discharging: bool,
    fraction: f64,
}

/// Severity (1 low, 2 critical), percentage and the epoch it was made in;
/// a reset in between voids it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    level: u8,
    percent: u32,
    epoch: u64,
}

/// QML `NacreBatteryAlertPolicy`, unchanged: one notice per threshold crossing
/// (20 % low, 15 % critical) per discharge, re-armed by charging or recovery.
#[derive(Default)]
struct AlertPolicy {
    initialized: bool,
    severity: u8,
    epoch: u64,
    rearmed: bool,
}
impl AlertPolicy {
    fn initialize(&mut self, level: u8) {
        self.severity = level.min(2);
        self.initialized = true;
    }
    fn reset(&mut self) {
        self.severity = 0;
        self.epoch += 1;
        self.rearmed = true;
    }
    fn request(&mut self, sample: &Sample) -> Option<Request> {
        if !self.initialized || !sample.ready {
            return None;
        }
        if !sample.present {
            self.reset();
            return None;
        }
        if !sample.fraction.is_finite() || !(0.0..=1.0).contains(&sample.fraction) {
            return None;
        }
        if !sample.discharging || sample.fraction > 0.20 {
            self.reset();
            return None;
        }
        let level = if sample.fraction <= 0.15 { 2 } else { 1 };
        (level > self.severity).then(|| Request {
            level,
            percent: (sample.fraction * 100.0).round() as u32,
            epoch: self.epoch,
        })
    }
    fn delivered(&mut self, request: &Request) {
        if request.epoch == self.epoch {
            self.severity = self.severity.max(request.level);
        }
    }
}

const UNREADY: Sample = Sample {
    ready: false,
    present: false,
    discharging: false,
    fraction: f64::NAN,
};

async fn read_sample(system: &zbus::Connection, power: &PowerSupply) -> Sample {
    let (Some(battery), Ok(device)) = (
        on_battery(system).await,
        proxy(
            system,
            UPOWER,
            DISPLAY_DEVICE,
            "org.freedesktop.UPower.Device",
        )
        .await,
    ) else {
        return UNREADY;
    };
    let (Ok(kind), Ok(state), Ok(percentage), Ok(is_present)) = (
        device.get_property::<u32>("Type").await,
        device.get_property::<u32>("State").await,
        device.get_property::<f64>("Percentage").await,
        device.get_property::<bool>("IsPresent").await,
    ) else {
        return UNREADY;
    };
    let (battery, state) = power.truth(Some(battery), Some(state)).await;
    let (battery, state) = (battery == Some(true), state.unwrap_or(0));
    // A laptop battery is a power-supply battery device.
    let supply = device
        .get_property::<bool>("PowerSupply")
        .await
        .unwrap_or(true);
    let laptop = kind == 2 && supply;
    Sample {
        ready: !laptop || !is_present || state != 0,
        present: laptop && is_present,
        // Discharging, PendingDischarge, Empty.
        discharging: battery && matches!(state, 2 | 3 | 6),
        fraction: percentage / 100.0,
    }
}

pub struct Timing {
    pub settle: Duration,
    pub retry: Duration,
    pub watchdog: Duration,
    /// One second of the critical-battery countdown.
    pub second: Duration,
}
impl Default for Timing {
    fn default() -> Self {
        Self {
            settle: Duration::from_millis(150),
            retry: Duration::from_secs(10),
            watchdog: Duration::from_secs(5),
            second: Duration::from_secs(1),
        }
    }
}

async fn alerts_enabled(hub: &Shared) -> bool {
    settings_data(hub, "power")
        .await
        .is_none_or(|data| data["alerts"] != false)
}

async fn ledger_load(hub: &Shared) -> u8 {
    settings_data(hub, "battery-alerts")
        .await
        .and_then(|data| data["severity"].as_u64())
        .filter(|level| *level <= 2)
        .unwrap_or(0) as u8
}

async fn ledger_save(hub: &Shared, severity: u8) {
    let Some(settings) = hub.borrow().settings.clone() else {
        return;
    };
    for _ in 0..2 {
        let Ok(state) = settings
            .get(SettingsGet {
                store: "battery-alerts".into(),
            })
            .await
        else {
            return;
        };
        let request = SettingsPublish {
            store: "battery-alerts".into(),
            value: json!({"version":1,"severity":severity}),
            rev: state["rev"].as_u64().unwrap_or(0),
        };
        match settings.publish_owned(request).await {
            Ok(_) => return,
            Err(error) if error.code == nacre_protocol::ErrorCode::StaleRevision => {}
            Err(_) => {
                tracing::warn!("Battery warning state could not be saved");
                return;
            }
        }
    }
}

/// Post through the notification service on the session bus: the daemon's own
/// managed server when it owns the name, the shell's otherwise. Never claims the name.
async fn post_notice(
    hub: &Shared,
    paths: &Paths,
    session: &zbus::Connection,
    request: Request,
) -> bool {
    let desktop = settings_data(hub, "desktop").await.unwrap_or(json!({}));
    let language = menu::message_language(&desktop);
    let messages = menu::translations(paths, &language).unwrap_or(json!({}));
    let title = nacre_i18n::translate(
        &messages,
        &language,
        "battery.low.title",
        "Battery Low",
        &Value::Null,
    );
    let body = nacre_i18n::translate(
        &messages,
        &language,
        "battery.low.body",
        "Remaining: {percent}%",
        &json!({"percent": request.percent}),
    );
    let urgency = if request.level == 2 { 2 } else { 1 };
    notify(session, 0, &title, &body, urgency, -1)
        .await
        .is_some()
}

/// One "Nacre Battery" notice, replacing `replaces` when that is still shown; its id.
async fn notify(
    session: &zbus::Connection,
    replaces: u32,
    title: &str,
    body: &str,
    urgency: u8,
    timeout: i32,
) -> Option<u32> {
    let service = proxy(
        session,
        NOTIFICATIONS,
        "/org/freedesktop/Notifications",
        NOTIFICATIONS,
    )
    .await
    .ok()?;
    let hints = HashMap::from([("urgency", Variant::U8(urgency))]);
    service
        .call(
            "Notify",
            &(
                "Nacre Battery",
                replaces,
                "nacre-notifications",
                title,
                body,
                Vec::<&str>::new(),
                hints,
                timeout,
            ),
        )
        .await
        .ok()
}

/// The critical-battery countdown: when it ends, the next notice update (None once PowerOff was
/// called and not refused twice), the notice it keeps replacing and the threshold it names. Once logind
/// accepted the power-off nothing cancels it.
struct Countdown {
    deadline: Instant,
    tick: Option<Instant>,
    powering_off: bool,
    /// A refused PowerOff is retried once; a charger cancels the retry like the countdown.
    retried: bool,
    notice: u32,
    percent: u32,
    language: String,
    messages: Value,
}
impl Countdown {
    fn text(&self, id: &str, fallback: &str, seconds: u64) -> String {
        let args = json!({"percent": self.percent, "seconds": seconds});
        nacre_i18n::translate(&self.messages, &self.language, id, fallback, &args)
    }
    /// Urgent and kept on screen while it counts; a normal notice once cancelled.
    async fn show(
        &mut self,
        session: &zbus::Connection,
        watchdog: Duration,
        body: &str,
        urgent: bool,
    ) {
        let title = self.text("battery.critical.title", "Battery Critical", 0);
        let (urgency, timeout) = if urgent { (2, 0) } else { (1, -1) };
        let shown = notify(session, self.notice, &title, body, urgency, timeout);
        if let Ok(Some(id)) = tokio::time::timeout(watchdog, shown).await {
            self.notice = id;
        }
    }
}

/// logind's clean power-off; the active local session's polkit default allows it without asking.
async fn power_off(system: &zbus::Connection) -> zbus::Result<()> {
    proxy(
        system,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?
    .call("PowerOff", &(false,))
    .await
}

/// QML `NacreBatteryAlerts`: evaluate 150 ms after the latest battery change; a
/// failed delivery is retried every 10 s up to three failures; a delivery that
/// was overtaken by a reset does not count. The severity ledger is the
/// `battery-alerts` store the QML already wrote through the daemon.
///
/// Critical battery (owner 2026-12-12): at the Power page's threshold on battery, one urgent
/// notice counts down the grace period, rereading the battery each second, then logind powers
/// off once. A charger cancels it; unplugging again below the threshold re-arms a full period.
pub async fn battery_alerts(
    hub: Shared,
    paths: Paths,
    system: zbus::Connection,
    session: zbus::Connection,
    timing: Timing,
    power: PowerSupply,
) -> Result<()> {
    let mut events = signals(&system, &[UPOWER], None, Some(UPOWER_PATH)).await?;
    let mut notices = hub.borrow().observe();
    let mut policy = AlertPolicy::default();
    policy.initialize(ledger_load(&hub).await);
    let (mut failures, mut saved) = (0u8, policy.severity);
    let mut settle = Some(Instant::now() + timing.settle);
    let mut retry: Option<Instant> = None;
    let mut sending: Option<(Request, LocalBoxFuture<'static, bool>)> = None;
    let mut countdown: Option<Countdown> = None;
    loop {
        let tick = countdown.as_ref().and_then(|c| c.tick);
        let timer = settle.into_iter().chain(retry).chain(tick).min();
        let evaluate = tokio::select! {
            event = events.next() => {
                event.ok_or("System bus event stream ended")?;
                settle = Some(Instant::now() + timing.settle);
                false
            }
            result = changed(&mut notices, &["settings.store.power"]) => {
                result?;
                settle = Some(Instant::now() + timing.settle);
                false
            }
            () = async { tokio::time::sleep_until(timer.expect("timer")).await }, if timer.is_some() => {
                let now = Instant::now();
                let due = |at: &mut Option<Instant>| at.take_if(|at| *at <= now).is_some();
                due(&mut settle) | due(&mut retry)
            }
            success = async { sending.as_mut().expect("send").1.as_mut().await }, if sending.is_some() => {
                let (request, _) = sending.take().expect("send");
                if request.epoch != policy.epoch {
                    settle = Some(Instant::now() + timing.settle);
                } else if success {
                    policy.delivered(&request);
                    failures = 0;
                    settle = Some(Instant::now() + timing.settle);
                } else {
                    failures = (failures + 1).min(3);
                    if failures < 3 {
                        retry = Some(Instant::now() + timing.retry);
                    }
                }
                false
            }
        };
        let ticked = tick.is_some_and(|at| at <= Instant::now());
        let sample = if evaluate || ticked {
            read_sample(&system, &power).await
        } else {
            UNREADY
        };
        if evaluate {
            let request = policy.request(&sample);
            if std::mem::take(&mut policy.rearmed) {
                failures = 0;
                retry = None;
            }
            match request {
                None => retry = None,
                // Completion reevaluates the latest snapshot instead of queueing.
                Some(_) if sending.is_some() => {}
                // The Power page's "Battery alerts" switch (default on) silences notices.
                Some(_) if !alerts_enabled(&hub).await => retry = None,
                Some(request) => {
                    let (hub, paths, session) = (hub.clone(), paths.clone(), session.clone());
                    let watchdog = timing.watchdog;
                    sending = Some((
                        request,
                        Box::pin(async move {
                            tokio::time::timeout(
                                watchdog,
                                post_notice(&hub, &paths, &session, request),
                            )
                            .await
                            .unwrap_or(false)
                        }),
                    ));
                }
            }
        }
        if policy.severity != saved {
            saved = policy.severity;
            ledger_save(&hub, saved).await;
        }
        let low = if sample.ready && sample.present && sample.discharging {
            let data = settings_data(&hub, "power").await.unwrap_or_default();
            super::settings_validation::power_critical(&data).filter(|(percent, _)| {
                (0.0..=f64::from(*percent)).contains(&(sample.fraction * 100.0))
            })
        } else {
            None
        };
        if let (true, Some((percent, grace))) = (countdown.is_none(), low) {
            let desktop = settings_data(&hub, "desktop").await.unwrap_or(json!({}));
            let language = menu::message_language(&desktop);
            countdown = Some(Countdown {
                deadline: Instant::now() + timing.second * grace,
                tick: Some(Instant::now()),
                powering_off: false,
                retried: false,
                notice: 0,
                percent,
                messages: menu::translations(&paths, &language).unwrap_or(json!({})),
                language,
            });
        } else if sample.ready && low.is_none() {
            if let Some(mut cancelled) = countdown.take_if(|c| !c.powering_off) {
                let body = if sample.present && !sample.discharging {
                    cancelled.text(
                        "battery.critical.charging",
                        "Charger connected — shutdown cancelled",
                        0,
                    )
                } else {
                    cancelled.text("battery.critical.cancelled", "Shutdown cancelled", 0)
                };
                cancelled
                    .show(&session, timing.watchdog, &body, false)
                    .await;
            }
        }
        let Some(counting) = countdown
            .as_mut()
            .filter(|c| c.tick.is_some_and(|at| at <= Instant::now()))
        else {
            continue;
        };
        let left = counting.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            counting.tick = None;
            tracing::warn!(percent = counting.percent, "Critical battery: powering off");
            let error = match tokio::time::timeout(timing.watchdog, power_off(&system)).await {
                Ok(Ok(())) => {
                    counting.powering_off = true;
                    continue;
                }
                Ok(Err(error)) => error.to_string(),
                Err(_) => "timed out".into(),
            };
            tracing::error!(%error, "Critical battery: logind PowerOff failed");
            if !std::mem::replace(&mut counting.retried, true) {
                // One retry in 10 s (an inhibitor or session may have let go), then give up.
                counting.deadline = Instant::now() + timing.second * 10;
                counting.tick = Some(counting.deadline);
            }
            let body = counting.text(
                "battery.critical.failed",
                "Battery at {percent}% — the shutdown failed. Plug in a charger or save your work now.",
                0,
            );
            counting.show(&session, timing.watchdog, &body, true).await;
        } else {
            let seconds = left.as_nanos().div_ceil(timing.second.as_nanos()) as u64;
            let body = counting.text(
                "battery.critical.body",
                "Battery at {percent}% — plug in a charger. Shutting down in {seconds} s",
                seconds,
            );
            counting.show(&session, timing.watchdog, &body, true).await;
            counting.tick = Some((Instant::now() + timing.second).min(counting.deadline));
        }
    }
}

// ------------------------------------------------------------------- start

/// Production composition; the caller supervises each behaviour separately.
pub async fn run_rotation(hub: Shared, paths: Paths) -> Result<()> {
    rotation(hub, paths, Env::system()?).await
}
pub async fn run_power_profile(hub: Shared, paths: Paths) -> Result<()> {
    let system = zbus::Connection::system().await?;
    power_profile(hub, system, Some(paths), PowerSupply::system()).await
}
pub async fn run_battery_alerts(hub: Shared, paths: Paths) -> Result<()> {
    battery_alerts(
        hub,
        paths,
        zbus::Connection::system().await?,
        zbus::Connection::session().await?,
        Timing::default(),
        PowerSupply::system(),
    )
    .await
}

#[cfg(test)]
mod tests;
