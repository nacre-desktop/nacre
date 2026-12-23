// SPDX-License-Identifier: GPL-3.0-only
//! Real launcher widgets against accepted-source goldens, not a DSL imitation.
use bead::core::Value;
use bead_test::{Config, Harness, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
fn harness(query: &str, scroll: f64) -> Result<Harness> {
    harness_at_scale(query, scroll, 1.5)
}
fn harness_at_scale(query: &str, scroll: f64, scale: f32) -> Result<Harness> {
    harness_in(query, scroll, scale, &root().join("palette.json"))
}
fn harness_in(query: &str, scroll: f64, scale: f32, palette: &Path) -> Result<Harness> {
    crate::i18n::init();
    let update = std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1");
    let selected = std::env::var_os("BEAD_ROW_REFERENCE_BUNDLE");
    if selected.is_some() && !update {
        return Err("reference bundle requires explicit golden capture".into());
    }
    let root = selected.map(PathBuf::from).unwrap_or_else(root);
    Harness::load_with_icons(
        &root,
        Path::new("ui/main.luau"),
        palette,
        model(query, scroll),
        Config {
            width: 1920,
            height: 1200,
            scale,
        },
        BTreeMap::from([("fixture".into(), root.join("tests/icon.svg"))]),
    )
}
fn model(query: &str, scroll: f64) -> BTreeMap<String, Value> {
    let rows=(0..320).map(|i|serde_json::json!({"id":format!("app-{i}"),"name":format!("Example application {i}"),"description":format!("Description {i}"),"icon":"fixture","selected":i==0,"disabled":i%3==2,"favorite":i%7==0,"favoriteId":format!("app-{i}"),"emoji":if i%4==0 {"A"}else{""}})).collect();
    BTreeMap::from([
        ("launcher.apps".into(), Value::list(rows)),
        ("launcher.groups".into(), crate::launcher::fixture_groups()),
        ("launcher.result_count".into(), Value::Number(320.)),
        ("launcher.search.text".into(), Value::Text(query.into())),
        ("launcher.scroll.y".into(), Value::Number(scroll)),
        (
            "launcher.quick".into(),
            Value::list(vec![
                serde_json::json!({"id":"actions.controls.dnd","label":"Do not disturb","reason":"Silence notification popups","status":"Off","icon":"notifications","on":false,"enabled":true}),
                serde_json::json!({"id":"actions.controls.night-light","label":"Night light","reason":"Make the screen warmer","status":"On","icon":"nightlight","on":true,"enabled":true}),
                serde_json::json!({"id":"actions.controls.stay-awake","label":"Stay awake","reason":"Prevent automatic sleep","status":"Off","icon":"coffee","on":false,"enabled":true}),
            ]),
        ),
        ("launcher.updates.count".into(), Value::Number(7.)),
    ])
}

/// D1 Addendum B: the launcher as a window at its 720 x 480 minimum and at 0.9 and 0.6 of it.
#[test]
fn launcher_window_keeps_its_layout_in_a_scroll_stage_below_its_minimum() -> Result<()> {
    super::panel_stage_tests::check(
        "launcher",
        "ui/main.luau",
        "launcher",
        (720., 480.),
        |_| {
            let mut out = model("", 0.);
            // A window draws no floating-card chrome, even when the host also says detached.
            out.insert("view.detached".into(), Value::Bool(true));
            out
        },
        &BTreeMap::from([("fixture".into(), root().join("tests/icon.svg"))]),
    )
}

/// D1 section 5: the launcher as a window at its minimum and at a size that shows the quick card, which starts
/// under the header.
#[test]
fn launcher_window_header_has_its_title_and_a_dock_button() -> Result<()> {
    super::panel_stage_tests::header(
        "launcher",
        "ui/main.luau",
        "launcher",
        "bead.launcher.window-title",
        &[(720., 480.), (1100., 700.)],
        |_| model("", 0.),
        &BTreeMap::from([("fixture".into(), root().join("tests/icon.svg"))]),
        |h| {
            let rect = |id: &str| {
                h.session
                    .view_nodes()
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| bead::ui::rect(&n.draw))
            };
            let header = rect("launcher.window-header.dock").expect("dock");
            // At 720 px the card is a hidden empty box.
            if let Some(quick) = rect("launcher.quick").filter(|r| r.h > 0.) {
                assert!(quick.y >= header.y + header.h, "{quick:?} under {header:?}");
            }
        },
    )
}

#[test]
fn files_hint_keeps_first_result_at_the_same_pixel_row() -> Result<()> {
    for scale in [1., 1.5] {
        let mut h = harness_at_scale("", 0., scale)?;
        let mut first_y = None;
        // Results states only: the app grid drops its repeated section title (D11).
        for (query, message) in [
            ("a", ""),
            (
                ":",
                "Search these folders; type two or more characters to find files",
            ),
            (":ab", ""),
        ] {
            h.update(BTreeMap::from([
                ("launcher.search.text".into(), Value::Text(query.into())),
                ("launcher.message".into(), Value::Text(message.into())),
            ]))?;
            h.render()?;
            let row = h
                .session
                .view_nodes()
                .iter()
                .find(|node| node.action.as_deref() == Some("select_app"))
                .expect("first rendered result");
            let y = (bead::ui::rect(&row.draw).y * scale).round() as i32;
            assert_eq!(*first_y.get_or_insert(y), y, "{query:?} at scale {scale}");
            if !message.is_empty() {
                assert!(h.scene().primitives.iter().any(|draw| matches!(draw,
                    bead::render::Primitive::Text { text, .. } if text == message)));
            }
        }
    }
    Ok(())
}

struct KeyboardFixture(
    crate::launcher::Fixture,
    Option<std::sync::Arc<tokio::sync::Notify>>,
    std::sync::Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    Option<std::sync::Arc<tokio::sync::Notify>>,
);
impl bead::core::source::Source for KeyboardFixture {
    fn reconnect(&self) -> bead::core::source::Reply<'_> {
        self.0.reconnect()
    }
    fn stop(&self) -> bead::core::source::Reply<'_> {
        self.0.stop()
    }
    fn snapshot(&self) -> std::sync::Arc<bead::core::source::Snapshot> {
        self.0.snapshot()
    }
    fn subscribe(
        &self,
        callback: bead::core::source::Callback,
    ) -> bead::core::source::Result<bead::core::source::Subscription> {
        self.0.subscribe(callback)
    }
    fn invoke(&self, method: String, params: serde_json::Value) -> bead::core::source::Reply<'_> {
        let calls = self.2.clone();
        let toggle_gate = self.3.clone();
        Box::pin(async move {
            if method == "menu.query" && params["route"] == "style.appearance" {
                calls.lock().unwrap().push((method.clone(), params.clone()));
            }
            if method == "menu.activate"
                && params["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("style."))
            {
                let is_toggle = params["id"] == "style.animations";
                calls.lock().unwrap().push((method, params));
                if is_toggle && let Some(gate) = toggle_gate {
                    gate.notified().await;
                    return Ok(serde_json::json!({"keep_open":true}));
                }
                return Ok(serde_json::json!({"keep_open":true}));
            }
            let mut reply = if method == "menu.query" && params["route"] == "style.appearance" {
                crate::launcher::fixture_reply(
                    params["query"].as_str().unwrap_or_default(),
                    ["light", "dark", "auto"]
                        .into_iter()
                        .map(|choice| {
                            serde_json::json!({
                                "id":format!("style.appearance.{choice}"),
                                "name":choice,
                                "kind":"action"
                            })
                        })
                        .collect(),
                )
            } else {
                self.0.invoke(method.clone(), params.clone()).await?
            };
            if method == "menu.query" {
                if params["route"] == "home" {
                    if let Some(gate) = &self.1 {
                        gate.notified().await;
                    }
                    reply = crate::launcher::fixture_reply(
                        params["query"].as_str().unwrap(),
                        vec![
                            serde_json::json!({"id":"home-first","name":"Favorite fixture","icon":"fixture"}),
                        ],
                    );
                }
                reply["mode"] = params["mode"].clone();
                reply["route"] = params["route"]
                    .as_str()
                    .unwrap_or(if params["mode"] == "search" {
                        "home"
                    } else {
                        "apps"
                    })
                    .into();
            }
            Ok(reply)
        })
    }
}

fn keyboard_runtime(query: &str) -> Result<crate::reload::Runtime> {
    keyboard_runtime_gated(query, None)
}

fn keyboard_runtime_gated(
    query: &str,
    gate: Option<std::sync::Arc<tokio::sync::Notify>>,
) -> Result<crate::reload::Runtime> {
    let rows = (0..32).map(|index| serde_json::json!({"id":format!("key-{index}"),"name":format!("Key {index}"),"icon":"fixture"})).collect::<Vec<_>>();
    let queries = ["", "a", "aa", "aaa", "ab", "empty", "> ", ">plugin "]
        .into_iter()
        .map(|query| {
            (
                query.to_owned(),
                crate::launcher::fixture_reply(
                    query,
                    if query == "empty" {
                        Vec::new()
                    } else {
                        rows.clone()
                    },
                ),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let Value::List(groups) = crate::launcher::fixture_groups() else {
        unreachable!()
    };
    let mut groups = groups
        .iter()
        .map(|row| serde_json::json!({"id":row["id"],"label":row["name"],"icon":row["icon"]}))
        .collect::<Vec<_>>();
    groups.extend((0..4).map(|index| serde_json::json!({"id":format!("test-{index}"),"label":format!("Extra category {index}"),"icon":"apps"})));
    let source = std::sync::Arc::new(KeyboardFixture(
        crate::launcher::Fixture::new(serde_json::json!({"queries":queries,"groups":groups}))?,
        gate,
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        None,
    ));
    let mut runtime =
        crate::reload::Runtime::new(harness(query, 0.)?.session).with_launcher(Some(source))?;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    runtime.isolate_state(
        &std::env::temp_dir().join(format!("n0219-keyboard-{}-{id}", std::process::id())),
    );
    keyboard_settle(&mut runtime)?;
    Ok(runtime)
}

fn keyboard_settle(runtime: &mut crate::reload::Runtime) -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
        if runtime.session.stores.get("launcher.pending") == Some(&Value::Bool(false))
            && runtime.session.stores.get("launcher.focus_zone")
                != Some(&Value::Text("content-pending".into()))
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "keyboard fixture did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        runtime.session.stores.get("launcher.error"),
        Some(&Value::Text(String::new()))
    );
    Ok(())
}

fn keyboard_command(runtime: &mut crate::reload::Runtime, command: &str) -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let scene = runtime.stage(UiEvent::Command {
        command: command.into(),
        shift: false,
    })?;
    runtime.commit();
    if let Some(scene) = scene
        && command != "escape"
        && let Some(Value::Text(id)) = runtime.session.stores.get("bead.focused")
    {
        let node = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| &node.id == id)
            .expect("visible focus target");
        assert!(node.focus_ring, "focus ring enabled for {id}");
        let bounds = bead::ui::rect(&node.draw);
        assert!(scene.primitives.iter().any(|draw| matches!(draw,
                bead::render::Primitive::Rounded { rect, fill: [0, 0, 0, 0], border: Some(_), .. } if *rect == bounds)),
                "visible focus ring in {command} scene for {id}");
    }
    Ok(())
}

fn keyboard_focus(runtime: &mut crate::reload::Runtime, id: &str) -> Result<()> {
    if let Some(scene) = runtime.session.focus_id(id)? {
        runtime.session.commit(scene);
    }
    Ok(())
}

#[test]
fn launcher_value_group_chooser_supports_keyboard_and_fresh_activation() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let toggle_gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let rows = vec![
        serde_json::json!({"id":"style.animations","name":"Animations","kind":"action","icon":"animation","checked":false,"status":"Off","presentation":{"toggle":true}}),
        serde_json::json!({"id":"style.appearance","name":"Light and dark","kind":"action","icon":"contrast","status":"Dark","presentation":{"choices":[
            {"id":"style.appearance.light","name":"Light","checked":false},
            {"id":"style.appearance.dark","name":"Dark","checked":true},
            {"id":"style.appearance.auto","name":"Automatic","checked":false}
        ]}}),
    ];
    let reply = crate::launcher::fixture_reply("", rows);
    let groups = match crate::launcher::fixture_groups() {
        Value::List(groups) => groups
            .iter()
            .map(|row| serde_json::json!({"id":row["id"],"label":row["name"],"icon":row["icon"]}))
            .collect::<Vec<_>>(),
        _ => unreachable!(),
    };
    let source = std::sync::Arc::new(KeyboardFixture(
        crate::launcher::Fixture::new(serde_json::json!({"queries":{"":reply},"groups":groups}))?,
        None,
        calls.clone(),
        Some(toggle_gate.clone()),
    ));
    let mut runtime =
        crate::reload::Runtime::new(harness("", 0.)?.session).with_launcher(Some(source))?;
    runtime.isolate_state(
        &std::env::temp_dir().join(format!("n0221e-chooser-{}", std::process::id())),
    );
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("launcher.engine_route".into(), Value::Text("style".into())),
        ("launcher.mode".into(), Value::Text("apps".into())),
    ])))?;
    runtime.commit();
    keyboard_settle(&mut runtime)?;

    assert_eq!(
        runtime.session.stores.get("launcher.mode"),
        Some(&Value::Text("search".into()))
    );
    let focus_item = |runtime: &mut crate::reload::Runtime, item: &str| -> Result<()> {
        let id = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.action.as_deref() == Some("select_app")
                    && node.action_arg == Some(Value::Text(item.into()))
            })
            .expect("launcher item is rendered")
            .id
            .clone();
        keyboard_focus(runtime, &id)
    };

    // Space enters the same optimistic toggle path as a pointer activation.
    focus_item(&mut runtime, "style.animations")?;
    runtime.stage(UiEvent::Key {
        text: " ".into(),
        backspace: false,
    })?;
    runtime.commit();
    assert!(
        matches!(runtime.session.stores.get("launcher.apps"),Some(Value::List(rows))
        if rows.iter().any(|row| row["id"]=="style.animations" && row["checked"]==true))
    );
    toggle_gate.notify_one();

    focus_item(&mut runtime, "style.appearance")?;
    keyboard_command(&mut runtime, "enter")?;
    assert_eq!(
        runtime.session.stores.get("launcher.chooser"),
        Some(&Value::Text("style.appearance".into()))
    );
    assert_eq!(
        runtime.session.focused_action().unwrap().2,
        Value::Text("style.appearance.dark".into()),
        "chooser starts at the checked choice"
    );
    keyboard_command(&mut runtime, "down")?;
    assert_eq!(
        runtime.session.focused_action().unwrap().2,
        Value::Text("style.appearance.auto".into())
    );
    keyboard_command(&mut runtime, "up")?;
    assert_eq!(
        runtime.session.focused_action().unwrap().2,
        Value::Text("style.appearance.dark".into())
    );
    keyboard_command(&mut runtime, "escape")?;
    assert_eq!(
        runtime.session.stores.get("launcher.chooser"),
        Some(&Value::Text(String::new()))
    );
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );

    focus_item(&mut runtime, "style.appearance")?;
    keyboard_command(&mut runtime, "enter")?;
    keyboard_command(&mut runtime, "down")?;
    keyboard_command(&mut runtime, "enter")?;
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        runtime.session.stores.get("launcher.chooser"),
        Some(&Value::Text(String::new()))
    );
    let calls = calls.lock().unwrap();
    assert!(
        calls.iter().any(|(method, params)| {
            method == "menu.query"
                && params["route"] == "style.appearance"
                && params["presentation"] == true
        }),
        "choice activation refreshes its group to obtain a current ticket"
    );
    assert!(
        calls.iter().any(|(method, params)| {
            method == "menu.activate"
                && params["id"] == "style.appearance.auto"
                && params["activation"] == "fixture:style.appearance.auto"
                && params["catalog_rev"] == 1
        }),
        "Enter activates the selected choice's fresh ticket"
    );
    Ok(())
}

#[test]
fn launcher_keyboard_moves_between_rail_grid_list_and_quick_controls() -> Result<()> {
    for query in ["", "a"] {
        let mut runtime = keyboard_runtime(query)?;
        if !query.is_empty() {
            keyboard_command(&mut runtime, "down")?;
            assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
            keyboard_command(&mut runtime, "right")?;
            assert_eq!(
                runtime.session.focused_action().unwrap().1,
                "launcher.quick"
            );
            keyboard_command(&mut runtime, "left")?;
            assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
        }
        keyboard_focus(&mut runtime, "launcher.search")?;
        if !query.is_empty() {
            runtime
                .session
                .edit_key(bead::ui::input::EditKey::Home, false)?;
        }
        keyboard_command(&mut runtime, "left")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "navigate");
        let route = |runtime: &crate::reload::Runtime| {
            runtime.session.stores.get("launcher.engine_route").cloned()
        };
        // Up/Down only move the ring; the category changes on Enter.
        let before = route(&runtime);
        keyboard_command(&mut runtime, "up")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "navigate");
        assert_eq!(route(&runtime), before);
        keyboard_command(&mut runtime, "enter")?;
        assert_eq!(route(&runtime), Some(Value::Text("home".into())));
        keyboard_settle(&mut runtime)?;
        assert!(
            runtime
                .session
                .view_nodes()
                .iter()
                .any(|node| node.action_arg == Some(Value::Text("home-first".into())))
        );
        keyboard_command(&mut runtime, "down")?;
        assert_eq!(route(&runtime), Some(Value::Text("home".into())));
        keyboard_command(&mut runtime, "enter")?;
        assert_eq!(route(&runtime), Some(Value::Text(String::new())));
        keyboard_settle(&mut runtime)?;
        keyboard_command(&mut runtime, "right")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
        assert_eq!(
            runtime.session.stores.get("launcher.selection"),
            Some(&Value::Text("key-0".into()))
        );
        keyboard_command(&mut runtime, "left")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "navigate");
        keyboard_command(&mut runtime, "right")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
        // Horizontal moves stay in content until its rightmost rendered column.
        for _ in 0..12 {
            keyboard_command(&mut runtime, "right")?;
            if runtime.session.focused_action().unwrap().1 == "launcher.quick" {
                break;
            }
            assert_eq!(
                Some(&runtime.session.focused_action().unwrap().2),
                runtime.session.stores.get("launcher.selection")
            );
        }
        assert_eq!(
            runtime.session.focused_action().unwrap().2,
            Value::Text("actions.controls.dnd".into())
        );
        for (key, id) in [
            ("down", "night-light"),
            ("down", "stay-awake"),
            ("up", "night-light"),
        ] {
            keyboard_command(&mut runtime, key)?;
            assert_eq!(
                runtime.session.focused_action().unwrap().2,
                Value::Text(format!("actions.controls.{id}"))
            );
        }
        let selected = runtime.session.stores.get("launcher.selection").cloned();
        keyboard_command(&mut runtime, "left")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
        assert_eq!(
            runtime.session.stores.get("launcher.selection"),
            selected.as_ref()
        );
        keyboard_command(&mut runtime, "down")?;
        assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
        keyboard_command(&mut runtime, "up")?;
        keyboard_command(&mut runtime, "escape")?;
        assert_eq!(
            runtime.session.stores.get("panel.open"),
            Some(&Value::Bool(false))
        );
    }
    Ok(())
}

#[test]
fn launcher_panel_origin_stays_put_while_keyboard_focus_crosses_zones() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let attachment = crate::placement::Attachment::Attached(bead::core::Edge::Bottom);
    let mut runtime = keyboard_runtime("")?.with_frame(attachment, &colors)?;
    let positioner = crate::placement::Frame::default().positioner(attachment);
    let mut origins = Vec::new();
    for command in ["right", "right", "left", "left", "right"] {
        let scene = runtime
            .stage(UiEvent::Command {
                command: command.into(),
                shift: false,
            })?
            .expect("focus moves produce a scene");
        runtime.commit();
        let body = crate::placement::body(&scene);
        assert_eq!(
            (body.w, body.h),
            (1100., 590.),
            "panel body after {command}"
        );
        origins.push(positioner(&scene, None, (1920, 1200)));
    }
    assert_eq!(
        runtime.session.stores.get("launcher.focus_zone"),
        Some(&Value::Text("content".into()))
    );
    assert!(
        origins.iter().all(|origin| origin == &origins[0]),
        "panel origin moved with keyboard focus: {origins:?}"
    );
    Ok(())
}

#[test]
fn launcher_entering_loading_content_focuses_the_first_result_when_it_arrives() -> Result<()> {
    for query in ["empty", "a"] {
        let gate = std::sync::Arc::new(tokio::sync::Notify::new());
        let mut runtime = keyboard_runtime_gated(query, Some(gate.clone()))?;
        runtime
            .session
            .edit_key(bead::ui::input::EditKey::Home, false)?;
        keyboard_command(&mut runtime, "left")?;
        keyboard_command(&mut runtime, "up")?;
        keyboard_command(&mut runtime, "enter")?;
        assert_eq!(
            runtime.session.stores.get("launcher.pending"),
            Some(&Value::Bool(true))
        );
        keyboard_command(&mut runtime, "right")?;
        assert_eq!(
            runtime.session.stores.get("launcher.focus_zone"),
            Some(&Value::Text("content-pending".into()))
        );
        gate.notify_one();
        keyboard_settle(&mut runtime)?;
        assert_eq!(
            runtime.session.focused_action().unwrap().2,
            Value::Text("home-first".into())
        );
    }
    Ok(())
}

#[test]
fn launcher_content_focus_scrolls_with_results_and_rail_return_starts_at_the_first_item()
-> Result<()> {
    let mut runtime = keyboard_runtime("a")?;
    for _ in 0..12 {
        keyboard_command(&mut runtime, "down")?;
        assert_eq!(
            Some(&runtime.session.focused_action().unwrap().2),
            runtime.session.stores.get("launcher.selection")
        );
    }
    assert!(
        matches!(runtime.session.stores.get("launcher.scroll.y"), Some(Value::Number(scroll)) if *scroll > 0.)
    );
    keyboard_command(&mut runtime, "left")?;
    keyboard_command(&mut runtime, "right")?;
    assert_eq!(
        runtime.session.focused_action().unwrap().2,
        Value::Text("key-0".into())
    );
    assert_eq!(
        runtime.session.stores.get("launcher.scroll.y"),
        Some(&Value::Number(0.))
    );
    Ok(())
}

#[test]
fn launcher_rail_arrows_scroll_categories_into_view_before_entering_content() -> Result<()> {
    let mut runtime = keyboard_runtime("")?;
    use bead::wayland::{SceneSource, UiEvent};
    runtime.stage(UiEvent::Model(BTreeMap::from([(
        "launcher.rail.order".into(),
        Value::list(
            (0..4)
                .map(|index| serde_json::json!({"id":format!("test-{index}")}))
                .collect(),
        ),
    )])))?;
    runtime.commit();
    keyboard_command(&mut runtime, "left")?;
    for _ in 0..16 {
        keyboard_command(&mut runtime, "down")?;
        keyboard_settle(&mut runtime)?;
        let (id, _, arg) = runtime.session.focused_action().unwrap();
        let node = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| node.id == id)
            .unwrap();
        let rect = bead::ui::rect(&node.draw);
        let clip = node.clip.expect("scrollable category rail");
        assert!(rect.y >= clip.y - 0.5 && rect.y + rect.h <= clip.y + clip.h + 0.5);
        if arg == Value::Text("power".into()) {
            break;
        }
    }
    assert_eq!(
        runtime.session.focused_action().unwrap().2,
        Value::Text("power".into())
    );
    assert!(
        matches!(runtime.session.stores.get("launcher.rail.scroll"), Some(Value::Number(scroll)) if *scroll > 0.)
    );
    keyboard_command(&mut runtime, "right")?;
    assert_eq!(runtime.session.focused_action().unwrap().1, "select_app");
    Ok(())
}

#[test]
fn space_on_a_regular_result_still_edits_the_search_field() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut runtime = keyboard_runtime("a")?;
    let app = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| {
            node.action.as_deref() == Some("select_app")
                && node.action_arg == Some(Value::Text("key-0".into()))
        })
        .expect("regular app result")
        .id
        .clone();
    keyboard_focus(&mut runtime, &app)?;
    runtime.stage(UiEvent::Key {
        text: " ".into(),
        backspace: false,
    })?;
    runtime.commit();

    assert_eq!(
        runtime.session.stores.get("bead.focused"),
        Some(&Value::Text("launcher.search".into()))
    );
    assert!(runtime.session.surrounding_text().unwrap().0.ends_with(' '));
    Ok(())
}

#[test]
fn launcher_typing_reaches_search_from_each_zone_and_arrows_respect_the_caret() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut runtime = keyboard_runtime("")?;
    for action in ["navigate", "select_app", "launcher.quick"] {
        let id = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| node.action.as_deref() == Some(action))
            .unwrap()
            .id
            .clone();
        keyboard_focus(&mut runtime, &id)?;
        runtime.stage(UiEvent::Key {
            text: "a".into(),
            backspace: false,
        })?;
        runtime.commit();
        assert_eq!(
            runtime.session.stores.get("bead.focused"),
            Some(&Value::Text("launcher.search".into()))
        );
        assert!(runtime.session.surrounding_text().unwrap().0.ends_with('a'));
    }
    runtime.stage(UiEvent::Model(BTreeMap::from([(
        "launcher.search.text".into(),
        Value::Text("ab".into()),
    )])))?;
    runtime.commit();
    let input = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| node.input.as_deref() == Some("launcher.search.text"))
        .unwrap();
    let rect = bead::ui::rect(&input.draw);
    runtime.stage(UiEvent::Click {
        x: rect.x + 20.,
        y: rect.y + rect.h / 2.,
    })?;
    runtime.commit();
    runtime
        .session
        .edit_key(bead::ui::input::EditKey::End, false)?;
    keyboard_command(&mut runtime, "left")?;
    assert_eq!(runtime.session.surrounding_text().unwrap().1, 1);
    keyboard_command(&mut runtime, "left")?;
    assert_eq!(runtime.session.surrounding_text().unwrap().1, 0);
    keyboard_command(&mut runtime, "right")?;
    assert_eq!(runtime.session.surrounding_text().unwrap().1, 1);
    runtime
        .session
        .edit_key(bead::ui::input::EditKey::End, false)?;
    keyboard_command(&mut runtime, "right")?;
    assert_eq!(runtime.session.surrounding_text().unwrap().1, 2);
    runtime
        .session
        .edit_key(bead::ui::input::EditKey::Home, false)?;
    keyboard_command(&mut runtime, "left")?;
    assert_eq!(runtime.session.focused_action().unwrap().1, "navigate");
    keyboard_command(&mut runtime, "escape")?;
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(false))
    );
    Ok(())
}

#[test]
fn launcher_content_focus_does_not_replace_an_inline_form() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut runtime = keyboard_runtime("")?;
    keyboard_command(&mut runtime, "right")?;
    runtime.stage(UiEvent::Model(BTreeMap::from([(
        "launcher.form.kind".into(),
        Value::Text("reminder".into()),
    )])))?;
    runtime.commit();
    let input = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| node.input.as_deref() == Some("launcher.form.v1"))
        .expect("inline reminder form")
        .id
        .clone();
    keyboard_focus(&mut runtime, &input)?;
    runtime.stage(UiEvent::Key {
        text: "5".into(),
        backspace: false,
    })?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("launcher.form.v1"),
        Some(&Value::Text("5".into()))
    );
    Ok(())
}

#[test]
fn quick_buttons_keep_their_control_ids_and_unknown_updates_stay_hidden() -> Result<()> {
    let mut h = harness("", 0.)?;
    let ids = h
        .session
        .view_nodes()
        .iter()
        .filter(|node| node.action.as_deref() == Some("launcher.quick"))
        .map(|node| node.action_arg.clone().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "actions.controls.dnd",
            "actions.controls.night-light",
            "actions.controls.stay-awake"
        ]
        .map(|id| Value::Text(id.into()))
    );
    assert!(
        h.session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("launcher.quick"))
            .all(|node| bead::ui::rect(&node.draw).h == 50.),
        "the QML default descriptions fit single-line, 50-pixel rows"
    );
    h.update(BTreeMap::from([(
        "launcher.updates.count".into(),
        Value::Number(-1.),
    )]))?;
    assert!(!h.session.view_nodes().iter().any(|node| {
        matches!(&node.draw, bead::render::Primitive::Text { text, .. } if text == "7 updates" || text == "Up to date")
    }));
    Ok(())
}

#[test]
fn launcher_prefix_caret_stays_inside_the_search_input() -> Result<()> {
    for text in [">", "> app search"] {
        let mut h = harness("", 0.)?;
        let input = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.input.as_deref() == Some("launcher.search.text"))
            .expect("launcher search input");
        let rect = bead::ui::rect(&input.draw);
        let clicked = h
            .session
            .click(rect.x + 30., rect.y + rect.h / 2.)?
            .expect("click updates the launcher");
        h.session.commit(clicked);
        let mut scene = h
            .session
            .key(text, false)?
            .expect("typing updates the launcher");
        h.session.decorate_inputs(&mut scene)?;
        let caret = scene
            .primitives
            .iter()
            .rev()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Rounded { rect, .. }
                    if rect.w <= 1.5 && (10.0..50.0).contains(&rect.h) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("focused text input caret");
        assert!(
            caret.x >= rect.x && caret.x <= rect.x + rect.w,
            "{text:?}: {caret:?} outside {rect:?}"
        );
        assert!(
            caret.y >= rect.y && caret.y + caret.h <= rect.y + rect.h,
            "{text:?}: caret must remain inside input bounds: {caret:?} vs {rect:?}"
        );
    }
    Ok(())
}

/// Light results and the "no results" state, at both scales, beside the dark goldens above.
#[test]
fn launcher_light_and_no_results_goldens() -> Result<()> {
    let light = root().join("tests/fixtures/palette-light.json");
    for scale in [1., 1.5] {
        for (name, palette, empty) in [
            ("light", &light, false),
            ("none", &root().join("palette.json"), true),
        ] {
            let mut h = harness_in("a", 0., scale, palette)?;
            if empty {
                h.update(BTreeMap::from([
                    ("launcher.apps".into(), Value::list(Vec::new())),
                    ("launcher.result_count".into(), Value::Number(0.)),
                    ("launcher.total_count".into(), Value::Number(0.)),
                ]))?;
            }
            let source = h.render()?;
            let width = (h.scene().bounds.w * scale).ceil() as u32;
            let height = (h.scene().bounds.h * scale).ceil() as u32;
            let pixels = source
                .pixels
                .chunks_exact(source.width as usize * 4)
                .take(height as usize)
                .flat_map(|row| row[..width as usize * 4].iter().copied())
                .collect();
            let frame = bead_test::Frame {
                width,
                height,
                pixels,
            };
            let golden = root()
                .join("tests/goldens")
                .join(format!("launcher-{name}-{scale}.png"));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            frame.compare(
                &golden,
                bead_test::Tolerance {
                    channel: 0,
                    changed_fraction: 0.,
                },
                &std::env::temp_dir().join("bead-launcher-states"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn real_launcher_grid_results_and_scrolled_pixels_match_accepted_markup() -> Result<()> {
    for (name, query, scroll) in [
        ("grid", "", 0.),
        ("results", "a", 0.),
        ("scrolled", "a", 500.),
    ] {
        let mut h = harness(query, scroll)?;
        assert_eq!(
            h.scene().motion.as_ref().map(|motion| motion.id.as_str()),
            Some("launcher")
        );
        assert_eq!(
            h.session
                .view_nodes()
                .iter()
                .filter(|n| n.action.as_deref() == Some("launcher.quick"))
                .count(),
            3,
            "Quick remains beside ordinary search results: {query:?}; viewport={:?}",
            h.session.stores.get("bead.viewport.width")
        );
        let source = h.render()?;
        let width = (h.scene().bounds.w * 1.5).ceil() as u32;
        let height = (h.scene().bounds.h * 1.5).ceil() as u32;
        assert!(width <= source.width && height <= source.height);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in source
            .pixels
            .chunks_exact(source.width as usize * 4)
            .take(height as usize)
        {
            pixels.extend_from_slice(&row[..width as usize * 4]);
        }
        let frame = bead_test::Frame {
            width,
            height,
            pixels,
        };
        let golden = root()
            .join("tests/goldens")
            .join(format!("launcher-rows-{name}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            bead_test::Tolerance {
                channel: 0,
                changed_fraction: 0.,
            },
            &std::env::temp_dir().join("bead-launcher-rows"),
        )?;
        let actions = h
            .session
            .view_nodes()
            .iter()
            .filter(|n| n.action.as_deref() == Some("select_app"))
            .collect::<Vec<_>>();
        assert!(
            actions.len() >= 7,
            "populated fixture must exercise actual rows"
        );
        let ids = actions
            .iter()
            .map(|n| match &n.action_arg {
                Some(Value::Text(id)) => id.clone(),
                _ => panic!("row action lost its item ID"),
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            actions.len(),
            ids.len(),
            "each visible row must retain its own action ID"
        );
        let favorites = h
            .session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("toggle_favorite"))
            .collect::<Vec<_>>();
        let row_ids = actions
            .iter()
            .filter_map(|node| match &node.action_arg {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let favorite_ids = favorites
            .iter()
            .filter_map(|node| match &node.action_arg {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        assert!(
            favorite_ids.is_subset(&row_ids),
            "favorite actions must point at displayed rows"
        );
        let fully_visible_rows = actions
            .iter()
            .filter(|node| {
                let rect = bead::ui::rect(&node.draw);
                node.clip.is_none_or(|clip| {
                    rect.x >= clip.x
                        && rect.y >= clip.y
                        && rect.x + rect.w <= clip.x + clip.w
                        && rect.y + rect.h <= clip.y + clip.h
                })
            })
            .filter_map(|node| match &node.action_arg {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        for id in fully_visible_rows {
            let node = h
                .session
                .view_nodes()
                .iter()
                .find(|n| {
                    n.action.as_deref() == Some("select_app")
                        && n.action_arg == Some(Value::Text(id.clone()))
                })
                .unwrap();
            let rect = bead::ui::rect(&node.draw);
            h.script([bead_test::Input::Pointer {
                x: rect.x + rect.w / 2.,
                y: rect.y + rect.h / 2.,
            }])?;
            assert!(
                h.session.view_nodes().iter().any(|n| {
                    n.action.as_deref() == Some("toggle_favorite")
                        && n.action_arg == Some(Value::Text(id.clone()))
                }),
                "hover reveals the favorite action for {id}"
            );
        }
    }
    Ok(())
}

#[test]
fn restored_launcher_route_reopens_with_matching_mode_and_results_layout() -> Result<()> {
    for route in ["search", "actions"] {
        let mut h = harness("", 0.)?;
        // Only page/route strings are durable; mode and query are transient.
        h.update(BTreeMap::from([(
            "launcher.route".into(),
            Value::Text(route.into()),
        )]))?;
        assert_eq!(
            h.session.stores.get("launcher.mode"),
            Some(&Value::Text("apps".into()))
        );
        let mut reply = crate::launcher::fixture_reply(
            "",
            vec![serde_json::json!({"id":"restored","name":"Restored result","icon":"fixture"})],
        );
        reply["mode"] = serde_json::json!(route);
        reply["route"] = serde_json::json!(route);
        let source = std::sync::Arc::new(crate::launcher::Fixture::new(
            serde_json::json!({"queries":{"":reply}}),
        )?);
        let menu = crate::launcher::Menu::new(Some(source))?;
        h.session
            .set_projector(Box::new(move |stores| menu.project(stores)));
        h.update(BTreeMap::new())?;
        assert_eq!(
            h.session.stores.get("launcher.mode"),
            Some(&Value::Text(route.into()))
        );
        assert_eq!(
            h.session.stores.get("launcher.search.text"),
            Some(&Value::Text(String::new()))
        );
        assert!(
            h.scene()
                .layers
                .iter()
                .any(|layer| layer.id.contains("results"))
        );
        assert!(
            !h.scene()
                .layers
                .iter()
                .any(|layer| layer.id.contains("app-grid"))
        );
    }
    Ok(())
}

#[test]
fn ranked_prefix_keeps_actual_visible_pixels_and_actions_exact() -> Result<()> {
    for scroll in [0., 500.] {
        let mut h = harness("a", scroll)?;
        let full = h.render()?;
        let action_ids = |h: &Harness| {
            h.session
                .view_nodes()
                .iter()
                .filter(|node| node.action.as_deref() == Some("select_app"))
                .map(|node| format!("{:?}", node.action_arg))
                .collect::<Vec<_>>()
        };
        let expected = action_ids(&h);
        let Some(Value::List(rows)) = h.session.stores.get("launcher.apps") else {
            panic!("fixture rows")
        };
        let prefix = rows[..64].to_vec();
        h.update(BTreeMap::from([
            ("launcher.apps".into(), Value::list(prefix)),
            ("launcher.result_count".into(), Value::Number(64.)),
            ("launcher.total_count".into(), Value::Number(320.)),
        ]))?;
        assert_eq!(h.render()?.pixels, full.pixels);
        assert_eq!(action_ids(&h), expected);
    }
    Ok(())
}

#[test]
fn launcher_grid_and_results_scroll_from_their_actual_hit_regions() -> Result<()> {
    for query in ["", "a"] {
        let mut h = harness(query, 0.)?;
        let Some(Value::List(rows)) = h.session.stores.get("launcher.apps") else {
            panic!("launcher fixture rows")
        };
        h.update(BTreeMap::from([
            ("launcher.apps".into(), Value::list(rows[..81].to_vec())),
            ("launcher.result_count".into(), Value::Number(81.)),
            ("launcher.total_count".into(), Value::Number(81.)),
        ]))?;
        let viewport = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.scroll_store.as_deref() == Some("launcher.scroll.y"))
            .expect("launcher has a scroll viewport");
        let rect = bead::ui::rect(&viewport.draw);
        eprintln!(
            "launcher {query:?}: viewport={rect:?}, limit={:?}",
            viewport.scroll_limit
        );
        assert!(viewport.scroll_limit.is_some_and(|limit| limit > 400.));
        for (delta, expected) in [(23.5, 23.5), (100., 123.5), (-123.5, 0.)] {
            h.script([bead_test::Input::Scroll {
                x: rect.x + rect.w / 2.,
                y: rect.y + rect.h / 2.,
                delta,
            }])?;
            assert_eq!(
                h.session.stores.get("launcher.scroll.y"),
                Some(&Value::Number(expected)),
                "query {query:?}: viewport {rect:?} must follow input"
            );
        }
    }
    Ok(())
}

/// B0037: `launcher-layout` order and hidden ids drive the category rail live; Home is
/// never hidden and rows outside the order keep their place at the end.
#[test]
fn launcher_rail_follows_layout_order_and_hidden_ids() -> Result<()> {
    let rail = |order: &[&str], hidden: &[&str]| -> Result<Vec<String>> {
        let list = |ids: &[&str]| {
            Value::list(ids.iter().map(|i| serde_json::json!({ "id": i })).collect())
        };
        let root = root();
        let mut h = Harness::load(
            &root,
            Path::new("ui/main.luau"),
            &root.join("palette.json"),
            BTreeMap::from([
                ("launcher.groups".into(), crate::launcher::fixture_groups()),
                ("launcher.rail.order".into(), list(order)),
                ("launcher.rail.hidden".into(), list(hidden)),
            ]),
            Config {
                width: 1920,
                height: 1200,
                scale: 1.,
            },
        )?;
        h.render()?;
        Ok(h.session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("navigate"))
            .filter_map(|node| match &node.action_arg {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect())
    };
    let all = [
        "home", "apps", "actions", "plugins", "style", "setup", "software", "health", "learn",
        "power",
    ];
    assert_eq!(rail(&[], &[])?, all);
    assert_eq!(
        rail(&[], &["actions", "home", "power"])?,
        [
            "home", "apps", "plugins", "style", "setup", "software", "health", "learn"
        ]
    );
    assert_eq!(
        rail(&["power", "style"], &[])?,
        [
            "home", "power", "style", "apps", "actions", "plugins", "setup", "software", "health",
            "learn"
        ]
    );
    assert_eq!(
        rail(&["apps", "style"], &["actions"])?,
        [
            "home", "apps", "style", "plugins", "setup", "software", "health", "learn", "power"
        ]
    );
    // Without `menu.groups` (older daemon) the rail keeps the groups every engine has.
    let bare = {
        let root = root();
        let mut h = Harness::load(
            &root,
            Path::new("ui/main.luau"),
            &root.join("palette.json"),
            BTreeMap::new(),
            Config {
                width: 1920,
                height: 1200,
                scale: 1.,
            },
        )?;
        h.render()?;
        h.session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("navigate"))
            .filter_map(|node| match &node.action_arg {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(bare, ["home", "apps", "actions", "plugins"]);
    Ok(())
}

#[test]
fn pending_query_keeps_the_accepted_model_geometry_until_replacement() -> Result<()> {
    let mut h = harness("", 0.)?;
    let grid = |h: &Harness| {
        h.session
            .view_nodes()
            .iter()
            .any(|n| n.id.ends_with("app-grid"))
    };
    assert!(grid(&h));
    h.update(BTreeMap::from([
        ("launcher.search.text".into(), Value::Text("a".into())),
        ("launcher.pending".into(), Value::Bool(true)),
    ]))?;
    assert!(
        grid(&h),
        "old grid rows must not be reshaped as pending search rows"
    );
    assert_eq!(
        h.session.stores.get("launcher.search.text"),
        Some(&Value::Text("a".into()))
    );
    h.update(BTreeMap::from([
        ("launcher.result_query".into(), Value::Text("a".into())),
        ("launcher.pending".into(), Value::Bool(false)),
    ]))?;
    assert!(!grid(&h), "accepted search results must use row geometry");
    Ok(())
}

#[test]
fn launcher_two_line_copy_is_inside_its_row_and_clip() -> Result<()> {
    for scale in [1., 1.5] {
        let mut h = harness_at_scale("a", 0., scale)?;
        let descriptions = [
            "First readable line\nSecond readable line".to_owned(),
            "A long readable description with words and emoji 🌊 ".repeat(30),
            "first\nsecond\nthird".to_owned(),
        ];
        let rows = descriptions.iter().enumerate().map(|(index, description)| serde_json::json!({
            "id":format!("wrapped-{index}"), "name":(["Explicit newline", "Wrapped description", "Bounded overflow"][index]),
            "description":description, "icon":"fixture", "selected":false, "favorite":false,
            "favoriteId":format!("wrapped-{index}")
        })).collect();
        h.update(BTreeMap::from([
            ("launcher.apps".into(), Value::list(rows)),
            ("launcher.total_count".into(), Value::Number(3.)),
            ("launcher.result_count".into(), Value::Number(3.)),
        ]))?;
        let nodes = h.session.view_nodes();
        for (index, description) in descriptions.iter().enumerate() {
            let id = Value::Text(format!("wrapped-{index}"));
            let row = nodes
                .iter()
                .find(|n| {
                    n.action.as_deref() == Some("select_app") && n.action_arg.as_ref() == Some(&id)
                })
                .unwrap();
            let row_rect = bead::ui::rect(&row.draw);
            // Passive text is in scene primitives, not the interactive hit-node list.
            let scene = h.scene();
            let lines = scene
                .layers
                .iter()
                .filter(|layer| layer.id.contains("description.line-"))
                .flat_map(|layer| layer.own.clone())
                .filter(|&index| {
                    let rect = bead::ui::rect(&scene.primitives[index]);
                    rect.y >= row_rect.y && rect.y < row_rect.y + row_rect.h
                })
                .collect::<Vec<_>>();
            assert_eq!(
                lines.len(),
                2,
                "scale {scale}, row {index}; layers: {:?}",
                scene.layers.iter().map(|l| &l.id).collect::<Vec<_>>()
            );
            for &index in &lines {
                let primitive = &scene.primitives[index];
                let rect = bead::ui::rect(primitive);
                assert!(rect.y >= row_rect.y && rect.y + rect.h <= row_rect.y + row_rect.h);
                assert!(
                    scene
                        .clips
                        .get(&index)
                        .is_none_or(|c| rect.y >= c.y && rect.y + rect.h <= c.y + c.h)
                );
                if let bead::render::Primitive::Text {
                    text,
                    family,
                    size,
                    color,
                    ..
                } = primitive
                {
                    assert!(bead::render::text_width(scene, text, family, *size)? <= rect.w);
                    assert!(rect.h >= size * 1.4);
                    assert_eq!(color[3], 255, "no dark text mask");
                } else {
                    panic!("description must be text");
                }
            }
            if description.contains("third") || description.len() > 100 {
                assert!(
                    matches!(&scene.primitives[lines[1]], bead::render::Primitive::Text { text, .. } if text.ends_with('…'))
                );
            }
        }
        let frame = h.render()?;
        let golden = root()
            .join("tests/goldens")
            .join(format!("launcher-two-line-{scale}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            bead_test::Tolerance {
                channel: 0,
                changed_fraction: 0.,
            },
            &std::env::temp_dir().join("bead-launcher-two-line"),
        )?;
    }
    Ok(())
}

#[test]
fn plugins_are_discoverable_and_navigate_to_the_existing_prefix() -> Result<()> {
    let mut h = harness("", 0.)?;
    assert!(
        h.session
            .view_nodes()
            .iter()
            .any(|n| n.action.as_deref() == Some("navigate")
                && n.action_arg == Some(Value::Text("plugins".into())))
    );
    assert!(
        h.session
            .view_nodes()
            .iter()
            .any(|n| n.action.as_deref() == Some("launcher.app")
                && n.action_arg == Some(Value::Text("widgets".into())))
    );
    assert!(crate::app::APPS.contains(&"widgets"));
    let changes = h
        .session
        .action_values("navigate", Value::Text("plugins".into()))?;
    h.update(changes)?;
    assert_eq!(
        h.session.stores.get("launcher.search.text"),
        Some(&Value::Text(">plugin ".into()))
    );
    assert_eq!(
        h.session.stores.get("launcher.engine_route"),
        Some(&Value::Text(String::new()))
    );
    Ok(())
}

#[test]
fn launcher_entry_table_icons_resolve_to_real_symbols() -> Result<()> {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../tests/launcher-actions.json"))?;
    // This is the shell's actual rendering table: values are codepoints from the pinned
    // upstream Symbols font, rather than desktop-theme lookups or placeholder images.
    let registry = include_str!("../../../shell/ui/components/glyphs.luau");
    let glyphs = registry
        .lines()
        .filter_map(|line| {
            let (name, point) = line.trim().strip_prefix("[\"")?.split_once("\"]=0x")?;
            let codepoint = u32::from_str_radix(point.trim_end_matches(','), 16).ok()?;
            Some((name, codepoint))
        })
        .collect::<BTreeMap<_, _>>();
    for row in ["catalogue", "providers", "navigation", "blocked"]
        .iter()
        .flat_map(|key| table[*key].as_array().unwrap())
    {
        let icon = row["icon"].as_str().expect("every audited row has an icon");
        let codepoint = *glyphs
            .get(icon)
            .unwrap_or_else(|| panic!("{}: missing {icon}", row["id"]));
        assert!(char::from_u32(codepoint).is_some() && (0xe000..=0xf8ff).contains(&codepoint));
    }
    assert!(glyphs.contains_key("extension") && glyphs.contains_key("widgets"));
    Ok(())
}

#[test]
fn optional_hint_chips_follow_the_adapter_flags() -> Result<()> {
    // Hint labels are anonymous text draws; inspect the rendered scene, not named nodes.
    let mut h = harness_at_scale("", 0., 1.)?;
    let labels = |h: &Harness| {
        h.scene()
            .primitives
            .iter()
            .filter_map(|draw| {
                if let bead::render::Primitive::Text { text, .. } = draw {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    h.render()?;
    assert!(
        !labels(&h)
            .iter()
            .any(|text| text.starts_with("# ") || text.starts_with("? "))
    );
    h.update(BTreeMap::from([
        ("launcher.hint_brain".into(), Value::Bool(true)),
        ("launcher.hint_ai".into(), Value::Bool(true)),
    ]))?;
    h.render()?;
    assert!(
        labels(&h).iter().any(|text| text.starts_with("# ")),
        "visible labels: {:?}; brain={:?}",
        labels(&h),
        h.session.resolve("launcher.hint_brain")?
    );
    assert!(labels(&h).iter().any(|text| text.starts_with("? ")));
    h.update(BTreeMap::from([(
        "launcher.hint_brain".into(),
        Value::Bool(false),
    )]))?;
    h.render()?;
    assert!(!labels(&h).iter().any(|text| text.starts_with("# ")));
    assert!(labels(&h).iter().any(|text| text.starts_with("? ")));
    Ok(())
}

#[test]
fn launcher_rail_switches_on_click_and_hover_only_highlights() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut runtime = keyboard_runtime("")?;
    let entry = |runtime: &crate::reload::Runtime, arg: &str| {
        let node = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.action.as_deref() == Some("navigate")
                    && node.action_arg == Some(Value::Text(arg.into()))
            })
            .expect("rail entry");
        let rect = bead::ui::rect(&node.draw);
        (rect.x + rect.w / 2., rect.y + rect.h / 2.)
    };
    let route = |runtime: &crate::reload::Runtime| {
        runtime.session.stores.get("launcher.engine_route").cloned()
    };
    let before = route(&runtime);
    let (x, y) = entry(&runtime, "power");
    runtime.stage(UiEvent::Hover { x, y })?;
    runtime.commit();
    keyboard_settle(&mut runtime)?;
    assert_eq!(
        route(&runtime),
        before,
        "hover must not switch the category"
    );
    runtime.stage(UiEvent::Click { x, y })?;
    runtime.commit();
    keyboard_settle(&mut runtime)?;
    assert_eq!(route(&runtime), Some(Value::Text("power".into())));
    Ok(())
}

#[test]
fn launcher_empty_search_arrows_move_the_rail_ring_and_enter_switches() -> Result<()> {
    let mut runtime = keyboard_runtime("")?;
    keyboard_focus(&mut runtime, "launcher.search")?;
    let route = |runtime: &crate::reload::Runtime| {
        runtime.session.stores.get("launcher.engine_route").cloned()
    };
    let state = |runtime: &crate::reload::Runtime| {
        (
            route(runtime),
            runtime.session.stores.get("launcher.search.text").cloned(),
            runtime.session.stores.get("launcher.mode").cloned(),
        )
    };
    let before = state(&runtime);
    keyboard_command(&mut runtime, "down")?;
    assert_eq!(runtime.session.focused_action().unwrap().1, "navigate");
    assert_eq!(state(&runtime), before, "the ring moves without switching");
    keyboard_command(&mut runtime, "enter")?;
    keyboard_settle(&mut runtime)?;
    assert_ne!(state(&runtime), before);
    Ok(())
}

#[test]
fn launcher_rail_hover_and_selected_goldens() -> Result<()> {
    for hover in [false, true] {
        let mut h = harness("", 0.)?;
        let entries = |h: &Harness| {
            h.session
                .view_nodes()
                .iter()
                .filter(|n| n.action.as_deref() == Some("navigate"))
                .map(|n| bead::ui::rect(&n.draw))
                .take(4)
                .collect::<Vec<_>>()
        };
        if hover {
            let rect = entries(&h)[2];
            h.script([bead_test::Input::Pointer {
                x: rect.x + rect.w / 2.,
                y: rect.y + rect.h / 2.,
            }])?;
        }
        let rects = entries(&h);
        let (first, last) = (rects[0], rects[3]);
        let source = h.render()?;
        let (x0, y0) = ((first.x * 1.5) as usize, (first.y * 1.5) as usize);
        let (w, rows) = (
            (first.w * 1.5).ceil() as usize,
            ((last.y + last.h - first.y) * 1.5).ceil() as usize,
        );
        let mut pixels = Vec::with_capacity(w * rows * 4);
        for y in y0..y0 + rows {
            let at = (y * source.width as usize + x0) * 4;
            pixels.extend_from_slice(&source.pixels[at..at + w * 4]);
        }
        let frame = bead_test::Frame {
            width: w as u32,
            height: rows as u32,
            pixels,
        };
        let golden = root().join("tests/goldens").join(format!(
            "launcher-rail-{}.png",
            if hover { "hover" } else { "selected" }
        ));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            bead_test::Tolerance {
                channel: 0,
                changed_fraction: 0.,
            },
            &std::env::temp_dir().join("bead-launcher-rail"),
        )?;
    }
    Ok(())
}

/// No border (A): the launcher is a radius-24 card that slides up out of its bottom edge like every panel (C, the
/// owner retired its rise): the mid-slide pose is the card half open, its content riding the growing edge. The frame
/// (B) look is the unchanged launcher-rows goldens.
#[test]
fn launcher_island_open_and_mid_slide_goldens() -> Result<()> {
    use bead::render::{Damage, PixelFormat, ShmTarget};
    let h = harness("", 0.)?;
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let mut card = h.scene().clone();
    let frame = crate::placement::Frame {
        bordered: false,
        ..crate::placement::Frame::DEFAULT
    };
    crate::placement::Chrome::new(
        crate::placement::Attachment::Attached(bead::core::Edge::Bottom),
        &colors,
    )?
    .decorate_with(frame, &mut card)?;
    let motion = card.motion.as_ref().unwrap();
    assert!(motion.reveal && !motion.fade && motion.origin.is_none());
    assert_eq!(motion.slide_distance, Some(590.));
    for (name, progress) in [("open", 1.), ("mid-slide", 0.5)] {
        let mut scene = card.clone();
        scene.reveal(progress);
        let (w, hgt) = (
            (scene.bounds.w * 1.5).ceil() as u32,
            (scene.bounds.h * 1.5).ceil() as u32,
        );
        let mut bytes = vec![0u8; (w * hgt * 4) as usize];
        let mut renderer = bead::render::renderer(bead::render::RendererKind::Cpu)?;
        renderer.prepare(&scene, 1.5)?;
        renderer.render(
            &scene,
            ShmTarget {
                bytes: &mut bytes,
                width: w,
                height: hgt,
                scale: 1.5,
                format: PixelFormat::Rgba,
            },
            Damage::full(w, hgt),
        )?;
        // Premultiplied over a desktop-grey backdrop, so the shadow and the fade are visible.
        for px in bytes.as_chunks_mut::<4>().0 {
            let a = u16::from(px[3]);
            for (c, back) in [0x34u16, 0x37, 0x3f].into_iter().enumerate() {
                px[c] = (u16::from(px[c]) + back * (255 - a) / 255).min(255) as u8;
            }
            px[3] = 255;
        }
        let shot = bead_test::Frame {
            width: w,
            height: hgt,
            pixels: bytes,
        };
        let golden = root()
            .join("tests/goldens")
            .join(format!("launcher-island-{name}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            shot.save(&golden)?;
        }
        shot.compare(
            &golden,
            bead_test::Tolerance {
                channel: 0,
                changed_fraction: 0.,
            },
            &std::env::temp_dir().join("bead-launcher-island"),
        )?;
    }
    Ok(())
}

/// Passive text drawn inside `area`, with its box, family and size.
fn texts_in(
    scene: &bead::render::Scene,
    area: bead::render::Rect,
) -> Vec<(String, bead::render::Rect, String, f32)> {
    scene
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text {
                text, family, size, ..
            } => Some((
                text.clone(),
                bead::ui::rect(primitive),
                family.clone(),
                *size,
            )),
            _ => None,
        })
        .filter(|(_, rect, ..)| {
            rect.x >= area.x
                && rect.y >= area.y
                && rect.x + rect.w <= area.x + area.w + 0.5
                && rect.y + rect.h <= area.y + area.h + 0.5
        })
        .collect()
}

/// A row's bound key trails it in the prefix chips' style, clear of its name and favorite button.
#[test]
fn result_rows_show_their_shortcut_key_beside_the_favorite() -> Result<()> {
    for scale in [1., 1.5] {
        let mut h = harness_at_scale("a", 0., scale)?;
        let keys = [
            ("keyed", "Super+V"),
            ("long", "Super+Shift+Space"),
            ("plain", ""),
        ];
        let rows = keys
            .iter()
            .map(|(id, key)| {
                serde_json::json!({"id":id,"name":"Clipboard history",
                "description":"Reuse copied text","icon":"fixture","selected":*id == "keyed",
                "favorite":false,"favoriteId":id,"shortcut":key})
            })
            .collect();
        h.update(BTreeMap::from([
            ("launcher.apps".into(), Value::list(rows)),
            ("launcher.total_count".into(), Value::Number(3.)),
            ("launcher.result_count".into(), Value::Number(3.)),
        ]))?;
        let nodes = h.session.view_nodes();
        let node = |action: &str, id: &str| {
            nodes
                .iter()
                .find(|n| {
                    n.action.as_deref() == Some(action)
                        && n.action_arg == Some(Value::Text(id.into()))
                })
                .map(|n| bead::ui::rect(&n.draw))
        };
        for (id, key) in keys {
            let row = node("select_app", id).ok_or("missing row")?;
            let texts = texts_in(h.scene(), row);
            let name = texts
                .iter()
                .find(|(text, ..)| text == "Clipboard history")
                .ok_or("missing name")?;
            let chip = texts.iter().find(|(text, ..)| text == key);
            if key.is_empty() {
                assert_eq!(texts.len(), 2, "scale {scale}: {texts:?}");
                continue;
            }
            let (_, rect, family, size) = chip.ok_or("missing shortcut")?;
            assert!(bead::render::text_width(h.scene(), key, family, *size)? <= rect.w);
            assert!(
                name.1.x + name.1.w <= rect.x,
                "scale {scale}: {name:?} {rect:?}"
            );
            let star = node("toggle_favorite", id).map_or(row.x + row.w - 35., |star| star.x);
            assert!(
                rect.x + rect.w <= star,
                "scale {scale}: {id} {rect:?} {star}"
            );
        }
    }
    Ok(())
}

/// The clipboard page and Quick controls are grids of their own: each is headed by its name, not "Applications".
#[test]
fn grid_pages_are_headed_by_their_own_name() -> Result<()> {
    // (engine route, `menu.query` title, rail title, heading). A rail page's heading would repeat
    // its title, so D11 drops it; the app list, and a page the engine gave no name, read "Applications".
    for (route, page, title, heading) in [
        ("apps", "All apps", "All apps", Some("Applications")),
        ("", "All apps", "Applications", None),
        ("setup", "Setup", "Setup", None),
        ("health", "Health", "Health", None),
        ("power", "Power", "Power", None),
        (
            "health.updates",
            "System updates",
            "Health",
            Some("System updates"),
        ),
        (
            "actions.clipboard",
            "Clipboard history",
            "Actions",
            Some("Clipboard history"),
        ),
        (
            "actions.controls",
            "Quick controls",
            "Actions",
            Some("Quick controls"),
        ),
        ("actions.controls", "", "Actions", Some("Applications")),
    ] {
        let mut h = harness("", 0.)?;
        h.update(BTreeMap::from([
            ("launcher.engine_route".into(), Value::Text(route.into())),
            ("launcher.page_title".into(), Value::Text(page.into())),
        ]))?;
        let texts = texts_in(h.scene(), h.scene().bounds);
        // The page title is the rightmost one (the rail lists it too), and the upper one of a
        // repeated heading; the heading sits right under it.
        let (_, top, ..) = texts
            .iter()
            .filter(|(text, ..)| text == title)
            .max_by(|a, b| a.1.x.total_cmp(&b.1.x).then(b.1.y.total_cmp(&a.1.y)))
            .ok_or("missing page title")?;
        let under = texts
            .iter()
            .find(|(_, rect, ..)| {
                (rect.x - top.x).abs() < 0.5 && rect.y > top.y + 1. && rect.y < top.y + 60.
            })
            .map(|(text, ..)| text.as_str());
        match heading {
            Some(heading) => assert_eq!(under, Some(heading), "{route}"),
            None => assert!(
                under.is_none_or(|text| text != "Applications" && text != title),
                "{route}: {under:?}"
            ),
        }
    }
    Ok(())
}
