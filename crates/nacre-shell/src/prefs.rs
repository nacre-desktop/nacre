// SPDX-License-Identifier: GPL-3.0-only
//! B0035: the owner's Nacre settings, read-only. Follows the published
//! `settings.store.desktop` and `settings.store.dashboard` topics, applies Nacre's
//! defaults and republishes one small effective-preferences Source, so every
//! consumer reads the same decoded values and wakes on a change without a restart.
//! Nacre keys live only here (ADR 0004); the framework gets the generic motion switch,
//! text style and shell control (`ShellControl`).
use bead::core::source::{Callback, Publisher, Result, Snapshot, Source, Subscription};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::sync::{Arc, Mutex};

pub const DESKTOP: &str = "settings.store.desktop";
pub const DASHBOARD: &str = "settings.store.dashboard";
pub const PROFILE: &str = "settings.store.profile";
pub const LAUNCHER_LAYOUT: &str = "settings.store.launcher-layout";
pub const POWER: &str = "settings.store.power";
/// Read by the motion wallpaper controller (`wallpaper_motion`), not by `Prefs`.
pub const WALLPAPER_PICKER: &str = "settings.store.wallpaper-picker";
/// Nacre's `NacreDashboardRegistry.core` order, the default of `dashboard.tabs`.
const CORE: [&str; 4] = ["today", "media", "weather", "system"];
/// Tab lists written before the core set was fixed; QML treats them as unset.
/// `NacreTokens.qml` defaults: families and the body size `textSize` is relative to.
pub const INTERFACE_FONT: &str = "Commissioner";
/// Family names older Luau markup and Rust scenes still write; they resolve to the interface font.
pub const DISPLAY_FONT: &str = "Commissioner Display";
const LEGACY_FONTS: [&str; 2] = ["IBM Plex Sans", "JetBrainsMono Nerd Font"];
const BODY_SIZE: i32 = 12;
const LEGACY: [&str; 5] = ["today", "weather", "media", "system", "focus"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// `desktop.reduceMotion` or `desktop.animations == false` (QML `motionEnabled`).
    pub reduce_motion: bool,
    /// `desktop.weatherFahrenheit`.
    pub fahrenheit: bool,
    /// `desktop.weatherLocation` is known to be empty: there is no city to show weather for.
    pub no_weather_city: bool,
    /// `desktop.clockFormat == "12-hour"`: the bar and dashboard clocks show AM/PM.
    pub clock_12h: bool,
    /// `desktop.stackStyle` (D2, spec 0237): the bar's workspace-stack cap, `"pearls"` (default) or `"name"`.
    pub stack_style: String,
    /// `desktop.workspaceStyle` (owner 2026-11-14): the active workspace's windows as category glyphs
    /// (`"pearls"`, default) or real app icons (`"icons"`).
    pub workspace_style: String,
    /// `desktop.workspaceOverflow` (default true): cap the hints at three with a "+N" tail.
    pub workspace_overflow: bool,
    /// `dashboard.tabs` filtered to the core pages, in the owner's order.
    pub core_tabs: Vec<String>,
    /// `dashboardEnabled`, `controlCenterEnabled`, `topBarEnabled`:
    /// QML treats anything but `false` as on.
    pub dashboard_enabled: bool,
    pub control_center_enabled: bool,
    pub top_bar_enabled: bool,
    /// Optional updates bar item (`desktop.barUpdatesEnabled`, default on).
    pub bar_updates_enabled: bool,
    /// The QML header renders no SNI tray. An explicit desktop.tray opt-in
    /// enables Bead's existing tray without an application-ID blacklist.
    pub tray_visible: bool,
    /// `interfaceGradients` (`!== false`): kit fills blend the accent into the secondary role.
    pub interface_gradients: bool,
    /// B0047 frame: `frameWidth` (`?? 10`), `frameRounding` (`?? 25`), the four side
    /// toggles (`!== false`), `aiSidebarEnabled`, `lipHoverDelay` (integer 0..800, else
    /// 350) and `clickEdgeMenus` (`!== false`: edge tabs open on click).
    pub frame_width: i32,
    pub frame_rounding: i32,
    pub frame_left: bool,
    pub frame_right: bool,
    pub frame_bottom: bool,
    pub frame_top: bool,
    /// `screenBorder`: `"none"` floats the islands; anything else (the default for now, stale, missing) keeps the frame.
    pub frame_border: bool,
    pub ai_sidebar_enabled: bool,
    pub lip_hover_delay: u32,
    pub click_edge_menus: bool,
    /// D6 (spec 0237): `edgeHandleStyle` `"arrows"` keeps the chevrons; anything else is the pearl grabber.
    pub edge_arrows: bool,
    /// `edgeHandleTopVisible` (`=== true`, opt-in): the top lip draws its handle under the bar title.
    pub top_tab: bool,
    /// `edgeHandleLeft` / `edgeHandleRight` / `edgeHandleTop` (`!== false`): an edge whose handle is
    /// off shows no lip (the bar offers a button instead, N0247).
    pub edge_handles: EdgeHandles,
    /// `statusBadges` (`!== false`): counts on the bar's status icons.
    pub status_badges: bool,
    /// `statusPercentages` (`=== true`, off by default; the older `batteryPercent` answers when it is unset):
    /// the numbers beside the bar's status icons (battery, Bluetooth device, volume).
    pub status_percent: bool,
    /// N0213 `modules`: the default top-bar instances to show; empty shows them all.
    pub bar_modules: Vec<String>,
    /// `moduleOrder`: the modules' order once Settings moved one; empty keeps every saved place.
    /// `modules` never orders: an older shell appended a module shown again to its end.
    pub bar_module_order: Vec<String>,
    /// `interfaceFont`: empty means Nacre's default family (the shell has no monospace; `monoFont` is the terminal's).
    pub interface_font: String,
    /// `textSize` minus Nacre's body size (12): added to every text token.
    pub text_offset: i32,
    /// `profile.workspaceCount` (`|| 6`), `profile.workspaceIcons` (one Material symbol
    /// per workspace number, "" for none) and `workspaceWindowHints` (`!== false`).
    pub workspace_count: u32,
    pub workspace_icons: Vec<String>,
    pub window_hints: bool,
    /// `desktop.collectionWallpapers`: restore saved wallpaper profiles by desk name.
    pub collection_wallpapers_enabled: bool,
    /// `launcher-layout` `order` / `hidden` category ids (strings only, bounded).
    pub rail_order: Vec<String>,
    pub rail_hidden: Vec<String>,
    /// B0048: `detachablePanels` / `dragPanels` (`!== false`) and `pearlPanels`, the
    /// view names that may detach (a trailing `*` matches a prefix).
    pub detachable_panels: bool,
    pub drag_panels: bool,
    pub pearl_views: Vec<String>,
}
const MAX_LIST: usize = 32;
fn strings(value: Option<&Json>, keep_empty: bool) -> Vec<String> {
    value
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .take(MAX_LIST)
                .map(|v| {
                    v.as_str()
                        .filter(|s| s.len() <= 120 && !s.chars().any(char::is_control))
                })
                .filter(|s| keep_empty || s.is_some_and(|s| !s.is_empty()))
                .map(|s| s.unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}
/// Which desktop edges carry a panel handle (the bottom edge has none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeHandles {
    pub left: bool,
    pub right: bool,
    pub top: bool,
}
impl Default for EdgeHandles {
    fn default() -> Self {
        Self {
            left: true,
            right: true,
            top: true,
        }
    }
}
impl EdgeHandles {
    pub fn allows(&self, edge: bead::core::Edge) -> bool {
        match edge {
            bead::core::Edge::Left => self.left,
            bead::core::Edge::Right => self.right,
            bead::core::Edge::Top => self.top,
            bead::core::Edge::Bottom => true,
        }
    }
}
impl Default for Prefs {
    fn default() -> Self {
        Self::decode(&Json::Null, &Json::Null)
    }
}
/// The `data` member of a published `SettingsStore`, or null for anything else.
fn store<'a>(snapshot: &'a Snapshot, id: &str) -> &'a Json {
    let document = &*snapshot.data;
    if document.get("store").and_then(Json::as_str) == Some(id) {
        &document["data"]
    } else {
        &Json::Null
    }
}
impl Prefs {
    pub fn decode(desktop: &Json, dashboard: &Json) -> Self {
        Self::decode_all(desktop, dashboard, &Json::Null, &Json::Null)
    }
    pub fn decode_all(desktop: &Json, dashboard: &Json, profile: &Json, layout: &Json) -> Self {
        let flag = |key: &str| desktop.get(key).and_then(Json::as_bool);
        let saved: Vec<&str> = dashboard
            .get("tabs")
            .and_then(Json::as_array)
            .map(|a| a.iter().filter_map(Json::as_str).collect())
            .unwrap_or_default();
        let mut core: Vec<String> = Vec::new();
        if saved.is_empty() || saved == LEGACY {
            core.extend(CORE.map(String::from));
        } else {
            for name in saved.iter().filter(|n| CORE.contains(n)) {
                if !core.iter().any(|c| c == name) {
                    core.push((*name).into());
                }
            }
        }
        if core.is_empty() {
            core.push("today".into());
        }
        let on = |key: &str| flag(key) != Some(false);
        let number = |key: &str, fallback: i32, low: i32, high: i32| {
            desktop
                .get(key)
                .and_then(Json::as_f64)
                .filter(|v| v.is_finite())
                .map_or(fallback, |v| {
                    v.round().clamp(low as f64, high as f64) as i32
                })
        };
        let family = |key: &str| {
            desktop
                .get(key)
                .and_then(Json::as_str)
                .map(str::trim)
                .filter(|f| !f.is_empty() && f.len() <= 100 && !f.chars().any(char::is_control))
                .unwrap_or_default()
                .to_owned()
        };
        // JS `value || body`: zero and non-numbers fall back to the body size.
        let size = desktop
            .get("textSize")
            .and_then(Json::as_f64)
            .filter(|v| v.is_finite() && *v != 0.)
            .map_or(BODY_SIZE, |v| v.round().clamp(1., 100.) as i32);
        Self {
            dashboard_enabled: on("dashboardEnabled"),
            control_center_enabled: on("controlCenterEnabled"),
            top_bar_enabled: on("topBarEnabled"),
            bar_updates_enabled: on("barUpdatesEnabled"),
            tray_visible: flag("tray") == Some(true),
            interface_gradients: on("interfaceGradients"),
            // JS `value ?? fallback`, bounded to the ranges Nacre's settings helper accepts
            // (frameWidth 0..30, frameRounding 0..40, lipHoverDelay 0..800).
            frame_width: number("frameWidth", 10, 0, 30),
            frame_rounding: number("frameRounding", 25, 0, 40),
            frame_left: on("frameLeftEnabled"),
            frame_right: on("frameRightEnabled"),
            frame_bottom: on("frameBottomEnabled"),
            frame_top: on("frameTopEnabled"),
            frame_border: desktop.get("screenBorder").and_then(Json::as_str) != Some("none"),
            ai_sidebar_enabled: on("aiSidebarEnabled"),
            lip_hover_delay: desktop
                .get("lipHoverDelay")
                .and_then(Json::as_f64)
                .filter(|v| v.fract() == 0.)
                .map_or(350, |v| v.clamp(0., 800.) as u32),
            click_edge_menus: flag("clickEdgeMenus") != Some(false),
            edge_arrows: desktop.get("edgeHandleStyle").and_then(Json::as_str) == Some("arrows"),
            top_tab: flag("edgeHandleTopVisible") == Some(true),
            edge_handles: EdgeHandles {
                left: on("edgeHandleLeft"),
                right: on("edgeHandleRight"),
                top: on("edgeHandleTop"),
            },
            status_badges: on("statusBadges"),
            status_percent: flag("statusPercentages").or(flag("batteryPercent")) == Some(true),
            bar_modules: strings(desktop.get("modules"), false),
            bar_module_order: strings(desktop.get("moduleOrder"), false),
            interface_font: family("interfaceFont"),
            text_offset: size - BODY_SIZE,
            reduce_motion: flag("reduceMotion") == Some(true) || flag("animations") == Some(false),
            fahrenheit: flag("weatherFahrenheit") == Some(true),
            no_weather_city: desktop
                .get("weatherLocation")
                .and_then(Json::as_str)
                .is_some_and(|city| city.trim().is_empty()),
            clock_12h: desktop.get("clockFormat").and_then(Json::as_str) == Some("12-hour"),
            stack_style: if desktop.get("stackStyle").and_then(Json::as_str) == Some("name") {
                "name"
            } else {
                "pearls"
            }
            .into(),
            workspace_style: if desktop.get("workspaceStyle").and_then(Json::as_str)
                == Some("icons")
            {
                "icons"
            } else {
                "pearls"
            }
            .into(),
            workspace_overflow: on("workspaceOverflow"),
            core_tabs: core,
            // JS `value || 6`: zero and non-numbers fall back to six.
            workspace_count: profile
                .get("workspaceCount")
                .and_then(Json::as_f64)
                .filter(|v| v.is_finite() && *v != 0.)
                .map_or(6, |v| v.round().clamp(1., MAX_LIST as f64) as u32),
            workspace_icons: strings(profile.get("workspaceIcons"), true),
            window_hints: on("workspaceWindowHints"),
            collection_wallpapers_enabled: flag("collectionWallpapers") == Some(true),
            rail_order: strings(layout.get("order"), false),
            rail_hidden: strings(layout.get("hidden"), false),
            detachable_panels: on("detachablePanels"),
            drag_panels: on("dragPanels"),
            pearl_views: Some(strings(desktop.get("pearlPanels"), false))
                .filter(|v| !v.is_empty())
                .map(|views| {
                    if views == ["launcher", "chat", "dashboard-*"] {
                        crate::pearls::Policy::default().views
                    } else {
                        views
                    }
                })
                .unwrap_or_else(|| crate::pearls::Policy::default().views),
        }
    }
    /// The frame the settings describe (`NacreFrame.qml`).
    pub fn frame_settings(&self) -> crate::placement::FrameSettings {
        crate::placement::FrameSettings {
            width: self.frame_width as f32,
            rounding: self.frame_rounding as f32,
            left: self.frame_left,
            right: self.frame_right,
            bottom: self.frame_bottom,
            top: self.frame_top,
            bar: self.top_bar_enabled,
            border: self.frame_border,
        }
    }
    /// Generic text style: the interface font and the legacy literal names map to the owner's choice.
    pub fn text_style(&self) -> bead::ui::text_style::TextStyle {
        let alias =
            |from: &str, to: &str| (!to.is_empty() && to != from).then(|| (from.into(), to.into()));
        bead::ui::text_style::TextStyle {
            aliases: [INTERFACE_FONT, DISPLAY_FONT]
                .into_iter()
                .chain(LEGACY_FONTS)
                .filter_map(|from| {
                    let to = if self.interface_font.is_empty() {
                        INTERFACE_FONT
                    } else {
                        &self.interface_font
                    };
                    alias(from, to)
                })
                .collect(),
            fixed_size_families: Default::default(),
            fixed_size_prefixes: Default::default(),
            size_offset: self.text_offset as f32,
            solid: !self.interface_gradients,
        }
    }
    /// Host stores the bar markup reads to drop the button of a disabled panel (the
    /// control center has no single bar button; its opens are refused by the gate).
    pub fn bar_stores(&self) -> std::collections::BTreeMap<String, bead::core::Value> {
        use bead::core::Value::{Bool, Number};
        let icons = self.workspace_icons.iter().map(|i| json!({ "icon": i }));
        [
            ("bar.dashboard.enabled".into(), Bool(self.dashboard_enabled)),
            ("bar.updates.enabled".into(), Bool(self.bar_updates_enabled)),
            ("bar.tray.visible".into(), Bool(self.tray_visible)),
            ("bar.status.badges".into(), Bool(self.status_badges)),
            ("bar.status.percent".into(), Bool(self.status_percent)),
            // The header: the bar's own height plus the top frame edge (`NacreFrame`).
            (
                "bar.height".into(),
                Number(
                    crate::placement::Frame::from_settings(&self.frame_settings())
                        .top
                        .into(),
                ),
            ),
            ("bar.frame".into(), Bool(self.frame_border)),
            (
                "bar.workspace.count".into(),
                Number(self.workspace_count.into()),
            ),
            (
                "bar.workspace.icons".into(),
                bead::core::Value::list(icons.collect()),
            ),
            ("bar.workspace.hints".into(), Bool(self.window_hints)),
            (
                "bar.collection.wallpapers.enabled".into(),
                Bool(self.collection_wallpapers_enabled),
            ),
            ("bar.clock.twelve".into(), Bool(self.clock_12h)),
            (
                "bar.stack.style".into(),
                bead::core::Value::Text(self.stack_style.clone()),
            ),
            (
                "bar.workspace.style".into(),
                bead::core::Value::Text(self.workspace_style.clone()),
            ),
            (
                "bar.workspace.overflow".into(),
                Bool(self.workspace_overflow),
            ),
            // The top lip's handle sits under the title: the title then drops its own standing trace.
            (
                "bar.title.handle".into(),
                Bool(self.top_tab && self.edge_handles.top),
            ),
            (
                "bar.modules".into(),
                bead::core::Value::list(
                    // `at` is a shown module's place in the order; with no shown list, all of it shows.
                    (if self.bar_modules.is_empty() {
                        &self.bar_module_order
                    } else {
                        &self.bar_modules
                    })
                    .iter()
                    .map(
                        |m| match self.bar_module_order.iter().position(|o| o == m) {
                            Some(at) => json!({ "id": m, "at": at + 1 }),
                            None => json!({ "id": m }),
                        },
                    )
                    .collect(),
                ),
            ),
        ]
        .into()
    }
    /// Host stores the launcher rail reads (category order and hidden ids).
    pub fn launcher_stores(&self) -> std::collections::BTreeMap<String, bead::core::Value> {
        // Store lists hold objects only.
        let list = |ids: &[String]| {
            bead::core::Value::list(ids.iter().map(|i| json!({ "id": i })).collect())
        };
        [
            ("launcher.rail.order".into(), list(&self.rail_order)),
            ("launcher.rail.hidden".into(), list(&self.rail_hidden)),
        ]
        .into()
    }
    pub fn from_source(source: &dyn Source) -> Self {
        serde::Deserialize::deserialize(&*source.snapshot().data).unwrap_or_default()
    }
}

pub type Apply = Arc<dyn Fn(&Prefs) + Send + Sync>;

/// Battery saver temporarily reduces motion without changing the saved desktop preference.
pub(crate) fn effective_reduced_motion(user: bool, saver_on_battery: bool) -> bool {
    user || saver_on_battery
}

pub(crate) fn battery_saver_active(power: &Json, on_battery: bool) -> bool {
    on_battery && power.pointer("/data/saver/enabled").and_then(Json::as_bool) == Some(true)
}

/// Combines the saved animation preference with battery saver for one process. Binding keeps
/// the two live inputs subscribed for the policy's lifetime; saved preferences are never edited.
type MotionSources = (Arc<dyn Source>, Arc<dyn Source>);
#[derive(Clone)]
pub(crate) struct MotionPolicy {
    user: Arc<std::sync::atomic::AtomicBool>,
    saver: Arc<std::sync::atomic::AtomicBool>,
    subscriptions: Arc<Mutex<Vec<Subscription>>>,
    _sources: Arc<Mutex<Vec<MotionSources>>>,
}
fn apply_motion(user: &std::sync::atomic::AtomicBool, saver: &std::sync::atomic::AtomicBool) {
    bead::core::animation::set_reduced_motion(effective_reduced_motion(
        user.load(std::sync::atomic::Ordering::Acquire),
        saver.load(std::sync::atomic::Ordering::Acquire),
    ));
}
impl MotionPolicy {
    pub(crate) fn new() -> Self {
        Self {
            user: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            saver: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            subscriptions: Arc::new(Mutex::new(Vec::new())),
            _sources: Arc::new(Mutex::new(Vec::new())),
        }
    }
    fn apply(&self) {
        apply_motion(&self.user, &self.saver);
    }
    pub(crate) fn apply_user(&self, reduced: bool) {
        self.user
            .store(reduced, std::sync::atomic::Ordering::Release);
        self.apply();
    }
    pub(crate) fn bind(&self, power: Arc<dyn Source>, battery: Arc<dyn Source>) {
        let callback = {
            let user = self.user.clone();
            let saver = self.saver.clone();
            let power = Arc::downgrade(&power);
            let battery = Arc::downgrade(&battery);
            Arc::new(move |_| {
                let (Some(power), Some(battery)) = (power.upgrade(), battery.upgrade()) else {
                    return;
                };
                let active = battery_saver_active(
                    &power.snapshot().data,
                    battery.snapshot().data["on_battery"].as_bool() == Some(true),
                );
                saver.store(active, std::sync::atomic::Ordering::Release);
                apply_motion(&user, &saver);
            }) as Callback
        };
        if let Ok(subscription) = power.subscribe(callback.clone()) {
            self.subscriptions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(subscription);
        }
        if let Ok(subscription) = battery.subscribe(callback.clone()) {
            self.subscriptions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(subscription);
        }
        self._sources
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((power.clone(), battery));
        callback(power.snapshot());
    }
}

pub struct Service {
    _subscriptions: Vec<Subscription>,
}
struct Shared(Publisher);
impl Source for Shared {
    fn snapshot(&self) -> Arc<Snapshot> {
        self.0.snapshot()
    }
    fn subscribe(&self, callback: Callback) -> Result<Subscription> {
        self.0.subscribe(callback)
    }
    fn invoke(&self, _: String, _: Json) -> bead::core::source::Reply<'_> {
        Box::pin(async {
            Err(bead::core::source::Error::new(
                "unsupported",
                "preferences are read-only",
                false,
            ))
        })
    }
    fn reconnect(&self) -> bead::core::source::Reply<'_> {
        Box::pin(async { Ok(Json::Null) })
    }
    fn stop(&self) -> bead::core::source::Reply<'_> {
        Box::pin(async { Ok(Json::Null) })
    }
}
impl Service {
    /// `apply` runs once at start and then only when the decoded values change. The
    /// returned Source carries the effective [`Prefs`] for views to follow.
    #[cfg(test)]
    pub fn start(
        desktop: Arc<dyn Source>,
        dashboard: Arc<dyn Source>,
        apply: Apply,
    ) -> Result<(Self, Arc<dyn Source>)> {
        Self::start_with(desktop, dashboard, None, None, apply)
    }
    /// As [`Service::start`], also following `profile` and `launcher-layout` when the
    /// daemon publishes them (absent topics keep Nacre's defaults).
    pub fn start_with(
        desktop: Arc<dyn Source>,
        dashboard: Arc<dyn Source>,
        profile: Option<Arc<dyn Source>>,
        layout: Option<Arc<dyn Source>>,
        apply: Apply,
    ) -> Result<(Self, Arc<dyn Source>)> {
        let first = Prefs::default();
        let publisher = Publisher::new("prefs".into(), serde_json::to_value(&first).unwrap())?;
        let effective: Arc<dyn Source> = Arc::new(Shared(publisher.clone()));
        let current = Arc::new(Mutex::new(None::<Prefs>));
        let update: Callback = {
            let (desktop, dashboard) = (desktop.clone(), dashboard.clone());
            let (profile, layout) = (profile.clone(), layout.clone());
            Arc::new(move |_| {
                let extra = |source: &Option<Arc<dyn Source>>, id: &str| {
                    source
                        .as_ref()
                        .map_or(Json::Null, |s| store(&s.snapshot(), id).clone())
                };
                let next = Prefs::decode_all(
                    store(&desktop.snapshot(), "desktop"),
                    store(&dashboard.snapshot(), "dashboard"),
                    &extra(&profile, "profile"),
                    &extra(&layout, "launcher-layout"),
                );
                let mut held = current.lock().unwrap_or_else(|p| p.into_inner());
                if held.as_ref() == Some(&next) {
                    return;
                }
                apply(&next);
                let _ = publisher.publish(serde_json::to_value(&next).unwrap());
                *held = Some(next);
            })
        };
        let mut subscriptions = vec![
            desktop.subscribe(update.clone())?,
            dashboard.subscribe(update.clone())?,
        ];
        for source in [&profile, &layout].into_iter().flatten() {
            subscriptions.push(source.subscribe(update.clone())?);
        }
        Ok((
            Self {
                _subscriptions: subscriptions,
            },
            effective,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn battery_saver_reduces_motion_temporarily_and_restores_user_choice() {
        assert!(effective_reduced_motion(false, true));
        assert!(!effective_reduced_motion(false, false));
        assert!(effective_reduced_motion(true, false));
        let power = json!({"data":{"saver":{"enabled":true}}});
        assert!(battery_saver_active(&power, true));
        assert!(!battery_saver_active(&power, false));
        assert!(!battery_saver_active(&Json::Null, true));
    }

    fn store_doc(id: &str, data: Json) -> Json {
        json!({"store": id, "rev": 1, "exists": true, "data": data, "dirty": false})
    }
    #[test]
    fn defaults_match_nacre_when_stores_are_empty_or_wrong_typed() {
        let d = Prefs::default();
        assert!(!d.reduce_motion && !d.fahrenheit);
        assert!(!d.tray_visible);
        assert!(Prefs::decode(&json!({"tray":true}), &Json::Null).tray_visible);
        assert_eq!(d.core_tabs, ["today", "media", "weather", "system"]);
        let bad = json!({"reduceMotion": "yes", "animations": 0, "weatherFahrenheit": 1});
        assert_eq!(Prefs::decode(&bad, &json!({"tabs": 5})), d);
    }
    #[test]
    fn motion_is_off_for_reduce_motion_or_animations_false() {
        let motion = |v: Json| Prefs::decode(&v, &Json::Null).reduce_motion;
        assert!(motion(json!({"reduceMotion": true})));
        assert!(motion(json!({"animations": false})));
        assert!(!motion(json!({"animations": true, "reduceMotion": false})));
    }
    #[test]
    fn core_tabs_keep_owner_order_drop_unknown_and_never_end_empty() {
        let tabs = |v: Json| Prefs::decode(&Json::Null, &v).core_tabs;
        assert_eq!(
            tabs(json!({"tabs": ["system", "bogus", "today", "system", "focus"]})),
            ["system", "today"]
        );
        assert_eq!(tabs(json!({"tabs": ["focus"]})), ["today"]);
        assert_eq!(
            tabs(json!({"tabs": ["today", "weather", "media", "system", "focus"]})),
            CORE
        );
    }
    #[test]
    fn panel_flags_fonts_and_text_size_follow_qml_defaults() {
        let d = Prefs::default();
        assert!(d.dashboard_enabled && d.control_center_enabled && d.top_bar_enabled);
        assert!(d.interface_font.is_empty() && d.text_offset == 0);
        assert_eq!(d.text_style().aliases[LEGACY_FONTS[0]], INTERFACE_FONT);
        // `!== false` semantics: only a real false disables.
        let odd = Prefs::decode(
            &json!({"dashboardEnabled": 0, "topBarEnabled": null,
                    "interfaceFont": 7, "monoFont": "  ", "textSize": "14"}),
            &Json::Null,
        );
        assert_eq!(odd, d);
        let set = Prefs::decode(
            &json!({"dashboardEnabled": false, "controlCenterEnabled": false,
                    "topBarEnabled": false,
                    "interfaceFont": " DejaVu Sans ", "monoFont": "DejaVu Sans Mono", "textSize": 14}),
            &Json::Null,
        );
        assert!(!set.dashboard_enabled && !set.control_center_enabled && !set.top_bar_enabled);
        // `interfaceGradients` follows the same `!== false` rule and reaches the kit as the style's `solid`.
        assert!(d.interface_gradients && !d.text_style().solid);
        let flat = Prefs::decode(&json!({"interfaceGradients": false}), &Json::Null);
        assert!(!flat.interface_gradients && flat.text_style().solid);
        let style = set.text_style();
        assert_eq!(style.size_offset, 2.);
        assert_eq!(style.aliases[INTERFACE_FONT], "DejaVu Sans");
        assert_eq!(style.aliases[LEGACY_FONTS[1]], "DejaVu Sans");
        assert_eq!(style.aliases[DISPLAY_FONT], "DejaVu Sans");
        // `textSize: 0` is falsy in QML and means the body size; a family equal to the
        // default needs no alias.
        let zero = Prefs::decode(
            &json!({"textSize": 0, "interfaceFont": INTERFACE_FONT}),
            &Json::Null,
        );
        assert!(
            !zero.text_style().aliases.contains_key(INTERFACE_FONT)
                && zero.text_style().size_offset == 0.
        );
        assert_eq!(
            set.bar_stores()["bar.dashboard.enabled"],
            bead::core::Value::Bool(false)
        );
    }
    #[test]
    fn frame_and_lip_prefs_follow_qml_defaults_and_wrong_types() {
        let d = Prefs::default();
        assert_eq!((d.frame_width, d.frame_rounding), (10, 25));
        assert!(d.frame_left && d.frame_right && d.frame_bottom && d.frame_top);
        assert!(d.ai_sidebar_enabled && d.click_edge_menus);
        assert_eq!(d.lip_hover_delay, 350);
        assert!(!d.edge_arrows && d.status_badges && !d.status_percent);
        assert_eq!(d.edge_handles, EdgeHandles::default());
        assert_eq!(d.frame_settings().width, 10.);
        // Wrong types and non-integer delays mean unset; toggles are `!== false`.
        let odd = Prefs::decode(
            &json!({"frameWidth": "wide", "frameRounding": null, "frameLeftEnabled": 0,
                    "lipHoverDelay": 120.5, "clickEdgeMenus": 1, "aiSidebarEnabled": "no"}),
            &Json::Null,
        );
        assert_eq!(odd, d);
        let set = Prefs::decode(
            &json!({"frameWidth": 14.4, "frameRounding": 0, "frameLeftEnabled": false,
                    "frameRightEnabled": false, "frameBottomEnabled": false,
                    "frameTopEnabled": false, "lipHoverDelay": 0, "clickEdgeMenus": false,
                    "aiSidebarEnabled": false}),
            &Json::Null,
        );
        assert_eq!((set.frame_width, set.frame_rounding), (14, 0));
        assert!(!set.frame_left && !set.frame_right && !set.frame_bottom && !set.frame_top);
        assert_eq!(set.lip_hover_delay, 0);
        assert!(!set.click_edge_menus && !set.ai_sidebar_enabled);
        let handles = Prefs::decode(
            &json!({"edgeHandleStyle": "arrows", "edgeHandleRight": false, "edgeHandleTop": 0, "statusBadges": false, "statusPercentages": true}),
            &Json::Null,
        );
        assert!(handles.edge_arrows && !handles.status_badges && handles.status_percent);
        assert_eq!(
            handles.bar_stores()["bar.status.percent"],
            bead::core::Value::Bool(true)
        );
        let pct = |v: serde_json::Value| Prefs::decode(&v, &Json::Null).status_percent;
        assert!(!pct(json!({"statusPercentages": 1})) && !pct(json!({"statusPercentages": "yes"})));
        // The old battery-only key answers only while the new one is unset.
        assert!(pct(json!({"batteryPercent": true})) && !pct(json!({"batteryPercent": 1})));
        assert!(!pct(
            json!({"statusPercentages": false, "batteryPercent": true})
        ));
        assert!(
            handles.edge_handles.left && !handles.edge_handles.right && handles.edge_handles.top
        );
        assert!(!Prefs::decode(&json!({"edgeHandleStyle": "pearls"}), &Json::Null).edge_arrows);
        assert_eq!(
            handles.bar_stores()["bar.status.badges"],
            bead::core::Value::Bool(false)
        );
        // The delay is clamped to 0..800 and the sizes to sane bounds.
        let extreme = Prefs::decode(
            &json!({"lipHoverDelay": 5000, "frameWidth": 9999, "frameRounding": -4}),
            &Json::Null,
        );
        assert_eq!(
            (
                extreme.lip_hover_delay,
                extreme.frame_width,
                extreme.frame_rounding
            ),
            (800, 30, 0)
        );
        assert_eq!(
            Prefs::decode(&json!({"lipHoverDelay": -3}), &Json::Null).lip_hover_delay,
            0
        );
        // The frame stays the default until the owner switches; "none" is the 44 px bar zone.
        let frame = |desktop: Json| {
            Prefs::decode(
                &json!({"screenBorder": "frame", "frameTopEnabled": desktop}),
                &Json::Null,
            )
        };
        let none = Prefs::decode(&json!({"screenBorder": "none"}), &Json::Null);
        assert_eq!(d.bar_stores()["bar.frame"], bead::core::Value::Bool(true));
        assert_eq!(
            none.bar_stores()["bar.height"],
            bead::core::Value::Number(44.)
        );
        assert_eq!(
            none.bar_stores()["bar.frame"],
            bead::core::Value::Bool(false)
        );
        assert_eq!(
            frame(json!(false)).bar_stores()["bar.height"],
            bead::core::Value::Number(40.),
            "bar only: no top frame edge"
        );
        assert_eq!(
            frame(json!(true)).bar_stores()["bar.height"],
            bead::core::Value::Number(50.)
        );
        assert_eq!(
            frame(json!(true)).bar_stores()["bar.frame"],
            bead::core::Value::Bool(true)
        );
    }
    #[test]
    fn workspace_and_rail_prefs_follow_qml_defaults_and_wrong_types() {
        let d = Prefs::default();
        assert_eq!((d.workspace_count, d.window_hints), (6, true));
        assert!(
            d.workspace_icons.is_empty() && d.rail_order.is_empty() && d.rail_hidden.is_empty()
        );
        // `count || 6`, `!== false`, and anything but a list of strings means unset.
        let odd = Prefs::decode_all(
            &json!({"workspaceWindowHints": 0}),
            &Json::Null,
            &json!({"workspaceCount": 0, "workspaceIcons": "home"}),
            &json!({"order": "home", "hidden": [1, null, ""]}),
        );
        assert_eq!(odd, d);
        let set = Prefs::decode_all(
            &json!({"workspaceWindowHints": false}),
            &Json::Null,
            &json!({"workspaceCount": 4.4, "workspaceIcons": ["home", 5, "code"]}),
            &json!({"order": ["apps", "", "home"], "hidden": ["style"]}),
        );
        assert_eq!((set.workspace_count, set.window_hints), (4, false));
        assert_eq!(set.workspace_icons, ["home", "", "code"]);
        assert_eq!(
            (&set.rail_order[..], &set.rail_hidden[..]),
            (
                &["apps".to_string(), "home".into()][..],
                &["style".to_string()][..]
            )
        );
        let bar = set.bar_stores();
        assert_eq!(bar["bar.workspace.count"], bead::core::Value::Number(4.));
        assert_eq!(bar["bar.workspace.hints"], bead::core::Value::Bool(false));
        assert_eq!(
            bar["bar.stack.style"],
            bead::core::Value::Text("pearls".into())
        );
        assert_eq!(
            Prefs::decode(&json!({"stackStyle": "name"}), &Json::Null).bar_stores()["bar.stack.style"],
            bead::core::Value::Text("name".into())
        );
        assert_eq!(
            bar["bar.workspace.icons"],
            bead::core::Value::list(vec![
                json!({"icon": "home"}),
                json!({"icon": ""}),
                json!({"icon": "code"})
            ])
        );
        assert_eq!(
            set.launcher_stores()["launcher.rail.hidden"],
            bead::core::Value::list(vec![json!({"id": "style"})])
        );
        // A hundred icons are bounded.
        let many = Prefs::decode_all(
            &Json::Null,
            &Json::Null,
            &json!({"workspaceIcons": vec!["a"; 100]}),
            &Json::Null,
        );
        assert_eq!(many.workspace_icons.len(), MAX_LIST);
    }

    #[test]
    fn top_bar_module_selection_is_published_as_instance_ids() {
        let defaults = Prefs::default();
        assert!(
            defaults.bar_modules.is_empty(),
            "empty selection keeps defaults"
        );
        assert_eq!(
            defaults.bar_stores()["bar.modules"],
            bead::core::Value::list(Vec::new())
        );

        let selected = Prefs::decode(
            &json!({"modules": ["launcher", "clock", "wifi"]}),
            &Json::Null,
        );
        assert_eq!(selected.bar_modules, ["launcher", "clock", "wifi"]);
        assert_eq!(
            selected.bar_stores()["bar.modules"],
            bead::core::Value::list(vec![
                json!({"id": "launcher"}),
                json!({"id": "clock"}),
                json!({"id": "wifi"}),
            ])
        );
        // Only `moduleOrder` places a module: each shown one carries its place in it.
        let ordered = Prefs::decode(
            &json!({"modules": ["clock", "wifi"], "moduleOrder": ["wifi", "launcher", "clock"]}),
            &Json::Null,
        );
        assert_eq!(
            ordered.bar_stores()["bar.modules"],
            bead::core::Value::list(vec![
                json!({"id": "clock", "at": 3}),
                json!({"id": "wifi", "at": 1}),
            ])
        );
        let all = Prefs::decode(&json!({"moduleOrder": ["wifi", "clock"]}), &Json::Null);
        assert_eq!(
            all.bar_stores()["bar.modules"],
            bead::core::Value::list(vec![
                json!({"id": "wifi", "at": 1}),
                json!({"id": "clock", "at": 2}),
            ])
        );
    }
    struct Fake(Publisher);
    impl Fake {
        fn new(id: &str) -> Arc<Self> {
            Arc::new(Self(
                Publisher::new("fake".into(), store_doc(id, json!({}))).unwrap(),
            ))
        }
        fn set(&self, id: &str, data: Json) {
            self.0.publish(store_doc(id, data)).unwrap();
        }
    }
    impl Source for Fake {
        fn snapshot(&self) -> Arc<Snapshot> {
            self.0.snapshot()
        }
        fn subscribe(&self, callback: Callback) -> Result<Subscription> {
            self.0.subscribe(callback)
        }
        fn invoke(&self, _: String, _: Json) -> bead::core::source::Reply<'_> {
            Box::pin(async { Ok(Json::Null) })
        }
        fn reconnect(&self) -> bead::core::source::Reply<'_> {
            Box::pin(async { Ok(Json::Null) })
        }
        fn stop(&self) -> bead::core::source::Reply<'_> {
            Box::pin(async { Ok(Json::Null) })
        }
    }
    #[test]
    fn live_store_changes_reach_apply_and_subscribers_without_restart() {
        let (desktop, dashboard) = (Fake::new("desktop"), Fake::new("dashboard"));
        let applied = Arc::new(Mutex::new(Vec::<bool>::new()));
        let log = applied.clone();
        let (service, effective) = Service::start(
            desktop.clone(),
            dashboard.clone(),
            Arc::new(move |p: &Prefs| log.lock().unwrap().push(p.reduce_motion)),
        )
        .unwrap();
        let wakes = Arc::new(Mutex::new(0_u32));
        let counter = wakes.clone();
        let _watch = effective
            .subscribe(Arc::new(move |_| *counter.lock().unwrap() += 1))
            .unwrap();
        let before = *wakes.lock().unwrap();
        assert_eq!(*applied.lock().unwrap(), [false]);
        assert!(!Prefs::from_source(&*effective).fahrenheit);

        desktop.set(
            "desktop",
            json!({"weatherFahrenheit": true, "animations": false}),
        );
        let now = Prefs::from_source(&*effective);
        assert!(now.fahrenheit && now.reduce_motion);
        assert_eq!(*applied.lock().unwrap(), [false, true]);

        // An unrelated key republishes the store but changes no decoded value.
        desktop.set(
            "desktop",
            json!({"weatherFahrenheit": true, "animations": false, "blur": false}),
        );
        assert_eq!(*applied.lock().unwrap(), [false, true]);
        let woke = *wakes.lock().unwrap();

        dashboard.set("dashboard", json!({"tabs": ["system", "today"]}));
        assert_eq!(
            Prefs::from_source(&*effective).core_tabs,
            ["system", "today"]
        );
        assert_eq!(*wakes.lock().unwrap(), woke + 1);
        assert!(woke > before);

        // The wrong store id never leaks values into the decoded preferences.
        desktop.set("dashboard", json!({"weatherFahrenheit": false}));
        assert!(!Prefs::from_source(&*effective).fahrenheit);
        drop(service);
    }

    #[test]
    fn profile_and_launcher_layout_follow_live_and_absent_topics_keep_defaults() {
        let (desktop, dashboard) = (Fake::new("desktop"), Fake::new("dashboard"));
        let (profile, layout) = (Fake::new("profile"), Fake::new("launcher-layout"));
        let (_service, effective) = Service::start_with(
            desktop,
            dashboard,
            Some(profile.clone()),
            Some(layout.clone()),
            Arc::new(|_: &Prefs| {}),
        )
        .unwrap();
        assert_eq!(Prefs::from_source(&*effective), Prefs::default());
        profile.set(
            "profile",
            json!({"workspaceCount": 3, "workspaceIcons": ["home"]}),
        );
        layout.set(
            "launcher-layout",
            json!({"order": ["actions"], "hidden": ["search"]}),
        );
        let now = Prefs::from_source(&*effective);
        assert_eq!((now.workspace_count, now.workspace_icons.len()), (3, 1));
        assert_eq!(
            (now.rail_order, now.rail_hidden),
            (vec!["actions".to_string()], vec!["search".to_string()])
        );
        // The wrong store id never leaks values into the decoded preferences.
        profile.set("desktop", json!({"workspaceCount": 9}));
        assert_eq!(Prefs::from_source(&*effective).workspace_count, 6);
    }

    /// The real transport: a fake daemon publishes both stores, then edits one, and the
    /// motion switch and the effective Source follow without a restart.
    #[tokio::test(flavor = "current_thread")]
    async fn stores_published_over_the_wire_drive_motion_and_the_effective_source() {
        use crate::nacre_source::{Client, Config};
        use nacre_protocol::{Message, framing};
        use std::{os::unix::fs::PermissionsExt, time::Duration};
        use tokio::{io::BufReader, net::UnixListener, sync::Notify};

        let dir = std::env::temp_dir().join(format!("prefs-wire-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let socket = dir.join("daemon.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
        let edit = Arc::new(Notify::new());
        let go = edit.clone();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut writer) = stream.into_split();
            let mut reader = framing::Reader::new(BufReader::new(read));
            assert!(matches!(
                reader.next().await.unwrap().unwrap(),
                Message::Hello { .. }
            ));
            let welcome = Message::Welcome {
                proto: 1,
                min: 1,
                boot: "prefs-boot".into(),
                topics: [DESKTOP, DASHBOARD].map(|t| (t.to_string(), 1)).into(),
                methods: nacre_protocol::core_methods(),
                frame_ms: None,
            };
            framing::write(&mut writer, &welcome).await.unwrap();
            let mut seen = 0;
            while seen < 2 {
                if let Message::Sub { topics } = reader.next().await.unwrap().unwrap() {
                    for topic in topics {
                        let (id, data) = if topic == DESKTOP {
                            ("desktop", json!({"weatherFahrenheit": true}))
                        } else {
                            ("dashboard", json!({"tabs": ["system", "today"]}))
                        };
                        let snap = Message::Snap {
                            topic,
                            seq: 0,
                            data: store_doc(id, data),
                        };
                        framing::write(&mut writer, &snap).await.unwrap();
                        seen += 1;
                    }
                }
            }
            go.notified().await;
            let snap = Message::Snap {
                topic: DESKTOP.into(),
                seq: 1,
                data: store_doc(
                    "desktop",
                    json!({"weatherFahrenheit": true, "reduceMotion": true,
                           "interfaceFont": "DejaVu Sans", "textSize": 14,
                           "dashboardEnabled": false}),
                ),
            };
            framing::write(&mut writer, &snap).await.unwrap();
            while let Ok(Some(_)) = reader.next().await {}
        });
        let client =
            Client::start(Config::new(socket, vec![DESKTOP.into(), DASHBOARD.into()])).unwrap();
        let topic = |name| Arc::new(client.topic(name).unwrap()) as Arc<dyn Source>;
        let motion = Arc::new(Mutex::new(false));
        let record = motion.clone();
        let gate = crate::shell_control::Gate::new();
        let applied = gate.clone();
        let (_service, effective) = Service::start(
            topic(DESKTOP),
            topic(DASHBOARD),
            Arc::new(move |p: &Prefs| {
                *record.lock().unwrap() = p.reduce_motion;
                applied.apply(p);
            }),
        )
        .unwrap();
        for _ in 0..500 {
            let p = Prefs::from_source(&*effective);
            if p.fahrenheit && p.core_tabs == ["system", "today"] {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let p = Prefs::from_source(&*effective);
        assert!(p.fahrenheit && !p.reduce_motion);
        assert_eq!(p.core_tabs, ["system", "today"]);
        assert!(!*motion.lock().unwrap());
        edit.notify_one();
        for _ in 0..500 {
            if *motion.lock().unwrap() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(*motion.lock().unwrap(), "reduced motion applied live");
        let live = Prefs::from_source(&*effective);
        assert!(live.reduce_motion);
        assert_eq!(live.text_style().size_offset, 2.);
        assert_eq!(live.text_style().aliases[INTERFACE_FONT], "DejaVu Sans");
        use bead::wayland::ShellControl;
        assert!(!gate.panel_allowed("dashboard-today") && gate.panel_allowed("sound"));
        client.stop().await.unwrap();
        server.abort();
        std::fs::remove_dir_all(dir).ok();
    }
}

#[cfg(test)]
mod bar_item_tests {
    use super::*;
    #[test]
    fn updates_item_can_be_removed_by_preferences() {
        let prefs = Prefs::decode(&json!({"barUpdatesEnabled": false}), &Json::Null);
        assert_eq!(
            prefs.bar_stores()["bar.updates.enabled"],
            bead::core::Value::Bool(false)
        );
        assert!(Prefs::default().bar_updates_enabled);
    }
}
