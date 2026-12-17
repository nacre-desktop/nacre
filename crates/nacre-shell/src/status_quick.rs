// SPDX-License-Identifier: GPL-3.0-only
//! Quick dropdowns of the status bar modules (panel-apps D.1, owner pick 2026-12-11: "own dropdowns").
//! A status button's click opens its popout under it (Wi-Fi, Bluetooth, power and sound end in an
//! "Open control centre" row, `shell/status/open-control.luau`); the dropdown opens with focus on that
//! row, and the row opens the control centre on the matching page through the status-route model.
use bead::{
    core::Value,
    wayland::{PanelSpec, UiEvent},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

/// The row each quick dropdown focuses when it opens (its panel id, then the row's).
pub const FOCUS_STATUS: &str = "status-popout.open-control.row";
pub const FOCUS_SOUND: &str = "sound.open-control.row";

/// "Open control centre" in a status kind's dropdown (`control.open`, argument the kind): the control
/// centre on that kind's detail page, with the same select and model the status routes and `nacre controls`
/// send. The bar's power button opens its Session page and its clock the Calendar page the same way. A dropdown hands its kind to its
/// bar, which sends both (`CONTROL_OPEN` in reload.rs): a panel cannot address another panel's group.
/// `row`: a dropdown's row, whose model carries [`ROW_OPEN`] so the centre always shows the page; a status
/// icon's second click on the section on screen closes it instead (0280).
pub fn open_control(kind: &str, output: Option<String>, row: bool) -> Option<[UiEvent; 2]> {
    let page = match kind {
        "network" => "network",
        "bluetooth" => "bluetooth",
        "audio" | "sound" => "audio",
        "battery" => "battery",
        "updates" => "updates",
        "notifications" => "notifications",
        "session" => "session",
        "calendar" => "calendar",
        _ => return None,
    };
    let mut model = BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text(page.into())),
        ("cc.scroll".into(), Value::Number(0.)),
        ("bead.focused".into(), Value::Text(String::new())),
    ]);
    if row {
        model.insert(ROW_OPEN.into(), Value::Bool(true));
    }
    Some([
        UiEvent::CompanionSelect {
            view: "control".into(),
            output,
            toggle: false,
            center: None,
            origin: None,
        },
        // A patch to the control centre's own group: other open panels and the popout never see it.
        UiEvent::CompanionView {
            view: "control".into(),
            event: Box::new(UiEvent::CompanionModel(model)),
        },
    ])
}
/// Marks a dropdown row's model; the control centre strips it before its stores see the model.
pub const ROW_OPEN: &str = "cc.row_open";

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
    fn open_control_centre_routes_each_status_kind_to_its_page() {
        for (kind, page) in [
            ("network", "network"),
            ("bluetooth", "bluetooth"),
            ("audio", "audio"),
            ("sound", "audio"),
            ("battery", "battery"),
            ("updates", "updates"),
            ("notifications", "notifications"),
            ("session", "session"),
            ("calendar", "calendar"),
        ] {
            for row in [false, true] {
                let [select, model] = open_control(kind, Some("eDP-1".into()), row).expect(kind);
                assert!(
                    matches!(&select, UiEvent::CompanionSelect { view, output: Some(output), toggle: false, .. }
                        if view == "control" && output == "eDP-1"),
                    "{kind}"
                );
                let UiEvent::CompanionView { view, event } = model else {
                    panic!("{kind}: no model");
                };
                let UiEvent::CompanionModel(model) = *event else {
                    panic!("{kind}: no model for {view}");
                };
                assert_eq!(view, "control");
                assert_eq!(model["cc.page"], Value::Text("detail".into()));
                assert_eq!(model["cc.detail"], Value::Text(page.into()));
                // Only a dropdown row's model is marked to always show its page.
                assert_eq!(model.contains_key(ROW_OPEN), row, "{kind}");
            }
        }
        assert!(open_control("sundial", None, true).is_none());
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
