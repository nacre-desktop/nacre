// SPDX-License-Identifier: GPL-3.0-only
//! The bar's status icons open the control centre on their section (owner 2026-12-14), on a click or Enter.
//! Panel-apps D.1's quick dropdowns and their "Open control centre" row are gone (lead 2026-12-23).
use bead::{core::Value, wayland::UiEvent};
use std::collections::BTreeMap;

/// The control centre on a status kind's detail page, with the same select and model `nacre controls` sends.
/// The bar's power button opens its Session page and its clock the Calendar page the same way.
pub fn open_control(kind: &str, output: Option<String>) -> Option<[UiEvent; 2]> {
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
    let model = BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text(page.into())),
        ("cc.scroll".into(), Value::Number(0.)),
        ("bead.focused".into(), Value::Text(String::new())),
    ]);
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

/// Marks the model of a route that always shows its page (`nacre controls <page>`, the Settings hand-overs); the
/// control centre strips it before its stores see the model.
pub const ROW_OPEN: &str = "cc.row_open";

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
            let [select, model] = open_control(kind, Some("eDP-1".into())).expect(kind);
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
        }
        assert!(open_control("sundial", None).is_none());
    }
}
