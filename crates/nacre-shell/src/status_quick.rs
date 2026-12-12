// SPDX-License-Identifier: GPL-3.0-only
//! Quick dropdowns of the status bar modules (panel-apps D.1, owner pick 2026-12-11: "own dropdowns").
//! A status button's click opens its popout under it (Wi-Fi, Bluetooth, power and sound end in an
//! "Open control centre" row, `shell/status/open-control.luau`); the dropdown opens with focus on that
//! row, and the row opens the control centre on the matching tab through the status-route model.
use bead::{
    core::Value,
    wayland::{PanelSpec, UiEvent},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// The row each quick dropdown focuses when it opens (its panel id, then the row's).
pub const FOCUS_STATUS: &str = "status-popout.open-control.row";
pub const FOCUS_SOUND: &str = "sound.open-control.row";

/// "Open control centre" in a status kind's dropdown (`control.open`, argument the kind): the control
/// centre on that kind's tab, with the same select and model the status routes and `nacre controls`
/// send (the CC takes a tab id as its detail page; `bluetooth` is the Connect tab on its Bluetooth
/// segment). The bar's power button opens its Session page the same way. A dropdown sends the select
/// and hands the model to [`route`].
pub fn open_control(kind: &str, output: Option<String>) -> Option<[UiEvent; 2]> {
    let tab = match kind {
        "network" => "connect",
        "bluetooth" => "bluetooth",
        "audio" | "sound" => "sound",
        "battery" | "updates" => "system",
        "notifications" => "alerts",
        "session" => "session",
        _ => return None,
    };
    Some([
        UiEvent::CompanionSelect {
            view: "control".into(),
            output,
            toggle: false,
            center: None,
            origin: None,
        },
        UiEvent::CompanionModel(BTreeMap::from([
            ("cc.page".into(), Value::Text("detail".into())),
            ("cc.detail".into(), Value::Text(tab.into())),
            ("cc.scroll".into(), Value::Number(0.)),
            ("bead.focused".into(), Value::Text(String::new())),
        ])),
    ])
}

type Tab = BTreeMap<String, Value>;
type Routed = Option<(Instant, Tab)>;
/// The model of [`open_control`] from a dropdown, the panel the select replaces. Bead drops every later
/// event of a replaced panel (a stale epoch), so sent after the select it would never arrive and the centre
/// would open on its overview. It waits here instead, and the centre takes it as it opens (`take_routed`).
pub fn route(model: UiEvent) {
    if let UiEvent::CompanionModel(tab) = model {
        routed(|slot| *slot = Some((Instant::now(), tab)));
    }
}
/// The tab a dropdown routed the control centre to, until the centre opens. The dropdown and the centre
/// run on different threads in the shell; a test runs both on its own thread, so tests never share one.
fn routed<R>(f: impl FnOnce(&mut Routed) -> R) -> R {
    #[cfg(not(test))]
    {
        static ROUTED: std::sync::Mutex<Routed> = std::sync::Mutex::new(None);
        f(&mut ROUTED.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static ROUTED: std::cell::RefCell<Routed> = const { std::cell::RefCell::new(None) });
        ROUTED.with(|slot| f(&mut slot.borrow_mut()))
    }
}
/// The tab of a dropdown's "Open control centre", once, for the control centre that is opening. A select
/// that opened nothing (the centre is disabled) leaves a tab no later open may take, so it expires.
pub fn take_routed() -> Option<Tab> {
    routed(Option::take).and_then(fresh)
}
fn fresh((at, tab): (Instant, Tab)) -> Option<Tab> {
    (at.elapsed() < Duration::from_secs(5)).then_some(tab)
}
/// A control centre built for an open (a cold one: not prewarmed, or evicted) starts on the routed tab.
/// It reads the tab without taking it: the open's `PanelVisibility(true)` takes it in `reload.rs`, and
/// would reset the centre to its overview if it found none.
pub fn start_routed(source: &mut dyn bead::wayland::SceneSource, open: bool) -> Result<(), String> {
    if open && let Some(tab) = routed(|slot| slot.clone()).and_then(fresh) {
        source
            .initial_model(tab)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
/// The control centre's spec, whose views start with [`start_routed`].
pub fn opens_routed(mut spec: PanelSpec) -> PanelSpec {
    let build = spec.factory.clone();
    spec.factory = Arc::new(move |open| {
        let mut source = build(open)?;
        start_routed(&mut *source, open)?;
        Ok(source)
    });
    spec
}

/// A dropdown whose every fresh view starts with keyboard focus on `row`; its ring shows once a key
/// is used (a click opened it).
pub fn focused(mut spec: PanelSpec, row: &'static str) -> PanelSpec {
    let build = spec.factory.clone();
    spec.factory = Arc::new(move |open| {
        let mut source = build(open)?;
        source
            .initial_model(BTreeMap::from([
                ("bead.focused".into(), Value::Text(row.into())),
                ("bead.focus_visible".into(), Value::Bool(false)),
            ]))
            .map_err(|error| error.to_string())?;
        Ok(source)
    });
    spec
}

/// The power dropdown: the battery popout with the `controls` topic too, for its Stay awake switch.
pub fn power(
    palette: Arc<PathBuf>,
    colors: Arc<bead::render::Palette>,
    owner: Arc<OnceLock<Arc<bead::services::Desktop>>>,
    client: Option<crate::nacre_source::Client>,
    radius: f32,
    trace: bool,
) -> Result<PanelSpec, Box<dyn std::error::Error>> {
    let kind = crate::status_views::Kind::Battery;
    let mut spec = crate::popouts::status(
        kind,
        palette.clone(),
        colors.clone(),
        owner,
        client.clone(),
        radius,
        trace,
    )?;
    // Without the daemon the read-only popout stays as it is: it has no "Open control centre" row
    // (there is no control centre), so nothing to focus.
    let Some(client) = client else {
        return Ok(spec);
    };
    let cold = spec.fallback.clone();
    spec.factory = Arc::new(move |open| {
        let lease = |topic: &str| -> Result<Arc<dyn bead::core::source::Source>, String> {
            Ok(Arc::new(
                client.lease_topic(topic).map_err(|e| e.to_string())?,
            ))
        };
        let topics = vec![
            ("power.profiles", lease("power.profiles")?),
            (
                "controls",
                client.view_topic("controls").map_err(|e| e.to_string())?,
            ),
        ];
        let session = bead::ui::Session::new(
            PathBuf::from("shell"),
            "status/battery.luau".into(),
            (*palette).clone(),
            (*colors).clone(),
            cold.clone(),
        );
        crate::reload::Runtime::panel_session(session, open)
            .with_trace(trace)
            .with_view_edge("top")?
            .with_panel_geometry(230., 224.)?
            .with_frame(crate::placement::Attachment::Popout, &colors)
            .and_then(|runtime| runtime.with_core_battery_status(lease("battery")?))
            .and_then(|runtime| runtime.with_status_controls(Some(client.clone()), topics))
            .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
            .map_err(|e| e.to_string())
    });
    Ok(focused(spec, FOCUS_STATUS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_control_centre_routes_each_status_kind_to_its_tab() {
        for (kind, tab) in [
            ("network", "connect"),
            ("bluetooth", "bluetooth"),
            ("audio", "sound"),
            ("battery", "system"),
            ("updates", "system"),
            ("notifications", "alerts"),
            ("session", "session"),
        ] {
            let [select, routed] = open_control(kind, Some("eDP-1".into())).expect(kind);
            assert!(
                matches!(&select, UiEvent::CompanionSelect { view, output: Some(output), toggle: false, .. }
                    if view == "control" && output == "eDP-1"),
                "{kind}"
            );
            let UiEvent::CompanionModel(model) = routed.clone() else {
                panic!("{kind}: no model");
            };
            assert_eq!(model["cc.page"], Value::Text("detail".into()));
            assert_eq!(model["cc.detail"], Value::Text(tab.into()));
            // Routed from a dropdown, the model waits for the centre, once.
            route(routed);
            assert_eq!(take_routed(), Some(model), "{kind}");
            assert_eq!(take_routed(), None, "{kind}");
        }
        assert!(open_control("calendar", None).is_none());
    }

    /// The sound dropdown (the real spec and view) opens with focus on its Open control centre
    /// row, the ring hidden until a key is used.
    #[test]
    fn a_quick_dropdown_opens_focused_on_open_control_centre() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let palette = root.join("palette.json");
        let colors = bead::render::Palette::read(&palette).unwrap();
        let spec = crate::popouts::core_sound_with_root(root, None, palette, colors, true).unwrap();
        let mut view = (focused(spec, FOCUS_SOUND).factory)(true).unwrap();
        view.stage(UiEvent::Reload)
            .unwrap()
            .expect("the view renders");
        let stores: serde_json::Value = serde_json::from_str(&view.state_summary()).unwrap();
        assert_eq!(stores["bead.focused"], FOCUS_SOUND);
        assert_eq!(stores["bead.focus_visible"], false);
    }
}
