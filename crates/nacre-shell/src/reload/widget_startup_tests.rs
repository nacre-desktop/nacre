// SPDX-License-Identifier: GPL-3.0-only
use super::*;
#[test]
fn a_widget_file_callback_before_view_load_keeps_the_initial_layout() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let palette = root.join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let fallback = crate::sound::fallback(colors.get("surface").unwrap());
    let session = bead::ui::Session::new(root, "bar/main.luau".into(), palette, colors, fallback);
    let mut runtime = Runtime::new(session).with_widget_file();
    runtime.state_file = None;
    let document: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/widgets-default.json")).unwrap();
    let layout = bead::core::Value::list(vec![document]);
    assert!(
        runtime
            .stage(UiEvent::Model(BTreeMap::from([(
                "widgets.layout".into(),
                layout.clone()
            ),])))
            .unwrap()
            .is_none()
    );
    assert_eq!(runtime.session.stores.get("widgets.layout"), Some(&layout));
}
/// The bar with its daemon topics, none connected yet (the socket does not exist), before any view load.
fn bar_before_the_daemon_connects() -> Box<Runtime> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let palette = root.join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let fallback = crate::sound::fallback(colors.get("surface").unwrap());
    let session = bead::ui::Session::new(root, "bar/main.luau".into(), palette, colors, fallback);
    let socket = std::env::temp_dir().join(format!("no-daemon-{}.sock", std::process::id()));
    let client =
        crate::nacre_source::Client::start(crate::nacre_source::Config::new(socket, Vec::new()))
            .unwrap();
    let mut runtime = Box::new(Runtime::new(session).with_widgets(&client).unwrap());
    runtime.state_file = None;
    runtime
}
/// A login race seen on hardware: the widgets topic's first snapshot arrived before the bar's first Luau
/// generation, was an undeclared store (`unknown state widgets.layout`) and was dropped whole.
#[test]
fn a_widgets_topic_snapshot_before_view_load_keeps_the_layout() {
    let mut runtime = bar_before_the_daemon_connects();
    let document: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/widgets-default.json")).unwrap();
    let layout = bead::core::Value::list(vec![document]);
    let staged = runtime.stage(UiEvent::Model(BTreeMap::from([
        ("widgets.layout".into(), layout.clone()),
        ("widgets.rev".into(), bead::core::Value::Number(3.)),
    ])));
    assert!(staged.unwrap().is_none());
    assert_eq!(runtime.session.stores.get("widgets.layout"), Some(&layout));
    assert_eq!(
        runtime.session.stores.get("widgets.rev"),
        Some(&bead::core::Value::Number(3.))
    );
}
/// The same for the displays topic's stores, which the bar also declared only from a connected snapshot.
#[test]
fn a_displays_topic_snapshot_before_view_load_keeps_the_screen() {
    let mut runtime = bar_before_the_daemon_connects();
    let staged = runtime.stage(UiEvent::Model(BTreeMap::from([
        (
            "widgets.screen_width".into(),
            bead::core::Value::Number(2560.),
        ),
        (
            "widgets.screen_id".into(),
            bead::core::Value::Text("DP-1".into()),
        ),
    ])));
    assert!(staged.unwrap().is_none());
    assert_eq!(
        runtime.session.stores.get("widgets.screen_width"),
        Some(&bead::core::Value::Number(2560.))
    );
}
