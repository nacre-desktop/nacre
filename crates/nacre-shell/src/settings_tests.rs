// SPDX-License-Identifier: GPL-3.0-only
//! B0045: Settings window rows, store read/write over a fake daemon, goldens, lifecycle.
use super::settings::*;
use crate::nacre_source::{CallWake, Client, Config};
use bead::core::{Stores, Value, source::Source};
use bead_test::{Config as HarnessConfig, Harness, source::FakeSource};
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, path::Path, sync::Arc, time::Duration};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
fn stores(page: &str, search: &str) -> Stores {
    Stores::default()
        .reconcile(&BTreeMap::from([
            ("settings.page".into(), Value::Text(page.into())),
            ("settings.search".into(), Value::Text(search.into())),
        ]))
        .unwrap()
}
fn doc(store: &str, rev: u64, data: Json) -> Json {
    json!({"store": store, "rev": rev, "exists": true, "data": data, "dirty": false})
}
fn fixture(desktop: Json) -> (Settings, Arc<FakeSource>) {
    fixture_with(desktop, &[])
}
/// The desktop store plus other fixed topics (by topic name).
fn fixture_with(desktop: Json, topics: &[(&str, Json)]) -> (Settings, Arc<FakeSource>) {
    let source = Arc::new(FakeSource::new(doc("desktop", 1, desktop)).unwrap());
    let mut sources: BTreeMap<String, Arc<dyn Source>> = BTreeMap::from([(
        "settings.store.desktop".to_string(),
        source.clone() as Arc<dyn Source>,
    )]);
    for (name, data) in topics {
        sources.insert(
            (*name).into(),
            Arc::new(FakeSource::new(data.clone()).unwrap()),
        );
    }
    (
        Settings::new(None, &root()).unwrap().with_sources(sources),
        source,
    )
}
/// The projected rows as a flat list: each section is followed by the rows it carries (B0067 nests them).
fn items(model: &BTreeMap<String, Value>) -> Vec<Json> {
    let mut out = Vec::new();
    for row in nested_items(model) {
        let inner = row["rows"].as_array().cloned().unwrap_or_default();
        out.push(row);
        out.extend(inner);
    }
    out
}
fn nested_items(model: &BTreeMap<String, Value>) -> Vec<Json> {
    match &model["settings.items"] {
        Value::List(rows) => rows.to_vec(),
        other => panic!("{other:?}"),
    }
}
fn row<'a>(rows: &'a [Json], id: &str) -> &'a Json {
    rows.iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("{id} missing"))
}
fn wake() -> CallWake {
    Arc::new(|| {})
}

#[test]
fn registry_loads_and_every_navigation_page_has_a_label_and_a_group() {
    let (settings, _) = fixture(json!({}));
    let model = settings.project(&stores("", ""));
    let Value::List(nav) = &model["settings.nav"] else {
        panic!()
    };
    let pages = nav.iter().filter(|n| n["kind"] == "page").count();
    let groups = nav.iter().filter(|n| n["kind"] == "group").count();
    assert_eq!((groups, pages), (4, 20), "four groups, 20 top-level pages");
    assert!(nav.iter().all(|n| {
        !n["label"]
            .as_str()
            .unwrap()
            .starts_with("settings.registry.")
    }));
    // The default page is the first Bead can edit.
    assert_eq!(model["settings.page"], Value::Text("appearance".into()));
    assert_eq!(model["settings.title"], Value::Text("Appearance".into()));
}

#[test]
fn every_settings_page_renders_without_visible_translation_keys() {
    let untranslated = |text: &str| {
        ["ui.", "bead.", "helper.", "settings."]
            .iter()
            .any(|prefix| {
                text.strip_prefix(prefix).is_some_and(|tail| {
                    !tail.is_empty()
                        && tail.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b".-".contains(&byte)
                        })
                })
            })
    };
    let (navigator, _) = fixture(json!({}));
    let nav = navigator.project(&stores("", ""));
    let Value::List(pages) = &nav["settings.nav"] else {
        panic!()
    };
    for page in pages.iter().filter(|page| page["kind"] == "page") {
        let id = page["id"].as_str().unwrap();
        let (settings, _) = fixture(json!({}));
        let mut model = settings.project(&stores(id, ""));
        model.insert("settings.writable".into(), Value::Bool(true));
        let mut view = harness(model, 1280, 1000, 1.);
        view.render().unwrap();
        let visible: Vec<String> = view
            .scene()
            .primitives
            .iter()
            .filter_map(|primitive| {
                if let bead::render::Primitive::Text { text, .. } = primitive {
                    Some(text.to_string())
                } else {
                    None
                }
            })
            .collect();
        assert!(
            visible.iter().all(|text| !untranslated(text)),
            "{id}: {visible:?}"
        );
    }
}

#[test]
fn capability_gates_collection_wallpapers_and_niri_workspace_preferences() {
    for (flag, present) in [(false, false), (true, true)] {
        let (settings, _) = fixture_with(
            json!({}),
            &[(
                "capabilities",
                json!({"flags": {
                    "workspaceCollections": flag,
                    "niriWorkspaces": flag
                }}),
            )],
        );
        let wallpaper = items(&settings.project(&stores("wallpaper", "")));
        for id in [
            "section:wallpaper.collection",
            "wallpaper.collection.collectionWallpapers",
        ] {
            assert_eq!(wallpaper.iter().any(|row| row["id"] == id), present, "{id}");
        }
        // The wallpaper folder is not a desk collection: every compositor keeps it.
        assert!(
            wallpaper
                .iter()
                .any(|row| row["id"] == "wallpaper.collection.folder")
        );
        let workspaces = items(&settings.project(&stores("windows-workspaces", "")));
        assert_eq!(
            workspaces
                .iter()
                .any(|row| row["id"] == "windows-workspaces.workspaces.workspaceCount"),
            present
        );
    }
}

#[test]
fn power_controls_follow_their_backend_capabilities() {
    for (capable, expected) in [(false, false), (true, true)] {
        let (settings, _) = fixture_with(
            json!({}),
            &[(
                "capabilities",
                json!({"flags": {
                    "battery": true,
                    "batterySaver": capable,
                    "powerIdle": capable,
                    "powerHardware": capable
                }}),
            )],
        );
        let rows = items(&settings.project(&stores("power", "")));
        for id in [
            "power.saver.batterySaver",
            "power.idle.dim",
            "power.idle.sleepBattery",
            "power.idle.sleepAc",
            "power.hardware.lid",
            "power.hardware.button",
        ] {
            assert_eq!(rows.iter().any(|row| row["id"] == id), expected, "{id}");
        }
    }
    // Desktop sessions still need idle and hardware controls without a battery.
    let (settings, _) = fixture_with(
        json!({}),
        &[(
            "capabilities",
            json!({"flags": {
                "battery": false, "powerIdle": true, "powerHardware": true
            }}),
        )],
    );
    let rows = items(&settings.project(&stores("power", "")));
    assert!(rows.iter().any(|row| row["id"] == "power.idle.dim"));
    assert!(rows.iter().any(|row| row["id"] == "power.hardware.button"));
    assert!(
        !rows
            .iter()
            .any(|row| row["id"] == "power.saver.batterySaver")
    );
}

#[test]
fn appearance_rows_follow_the_registry_types_and_the_store_with_nacre_defaults() {
    let (settings, _) =
        fixture(json!({"textSize": 14, "frameSheen": false, "monoFont": "Fira Code"}));
    let model = settings.project(&stores("appearance", ""));
    let rows = items(&model);
    assert_eq!(row(&rows, "appearance.fonts.textSize")["kind"], "number");
    assert_eq!(row(&rows, "appearance.fonts.textSize")["number"], 14);
    assert_eq!(row(&rows, "appearance.fonts.textSize")["unit"], "pt");
    // Unset keys read the registry default, like QML.
    assert_eq!(row(&rows, "appearance.frame.frameWidth")["number"], 10);
    // Animations and Reduced motion are one three-way choice; the frame edges one chip row.
    let motion = row(&rows, "appearance.motion.animations");
    assert_eq!(motion["kind"], "choice");
    assert_eq!(motion["options"][0]["label"], "Full");
    assert_eq!(motion["options"][0]["selected"], true);
    assert!(
        rows.iter()
            .all(|r| r["id"] != "appearance.motion.reduceMotion")
    );
    let edges = row(&rows, "appearance.frame.frameTopEnabled");
    assert_eq!(
        (&edges["kind"], &edges["chips"]),
        (&json!("actions"), &json!(true))
    );
    assert_eq!(edges["label"], "Edges with a frame");
    assert_eq!(edges["options"][3]["label"], "Bottom");
    assert_eq!(
        edges["options"][3]["id"],
        "set:appearance.frame.frameBottomEnabled"
    );
    assert_eq!(row(&rows, "appearance.fonts.monoFont")["text"], "Fira Code");
    assert_eq!(
        row(&rows, "appearance.fonts.interfaceFont")["text"],
        "Default"
    );
    assert_eq!(rows.iter().filter(|r| r["kind"] == "section").count(), 3);
    // No daemon: visible but not writable.
    assert_eq!(model["settings.writable"], Value::Bool(false));
}

#[test]
fn shared_scroll_setting_defaults_and_preserves_a_saved_value() {
    for (data, expected) in [(json!({}), 0.35), (json!({"scrollSpeed": 1.25}), 1.25)] {
        let (settings, _) = fixture(data);
        let rows = items(&settings.project(&stores("keyboard-mouse", "")));
        let speed = row(&rows, "keyboard-mouse.scrolling.scrollSpeed");
        assert_eq!(speed["kind"], "number");
        assert_eq!(speed["number"], expected);
        assert_eq!(speed["label"], "Touchpad scroll speed");
    }
    for (data, expected) in [(json!({}), 1.5), (json!({"mouseScrollSpeed": 2.25}), 2.25)] {
        let (settings, _) = fixture(data);
        let rows = items(&settings.project(&stores("keyboard-mouse", "")));
        let speed = row(&rows, "keyboard-mouse.scrolling.mouseScrollSpeed");
        assert_eq!(speed["kind"], "number");
        assert_eq!(speed["number"], expected);
        assert_eq!(speed["label"], "Mouse wheel scroll speed");
    }
}

#[test]
fn number_rows_show_no_float_noise() {
    let (settings, _) = fixture(json!({"scrollSpeed": 0.35 + 0.05 * 17.0}));
    let rows = items(&settings.project(&stores("keyboard-mouse", "")));
    let speed = row(&rows, "keyboard-mouse.scrolling.scrollSpeed");
    assert_eq!(speed["text"], "1.2");
}

#[test]
fn mouse_scroll_control_is_visible_without_a_touchpad() {
    let (settings, _) = fixture_with(
        json!({}),
        &[(
            "capabilities",
            json!({"flags":{"input.controls":true,"input.touchpadSpeed":true}}),
        )],
    );
    let rows = items(&settings.project(&stores("keyboard-mouse", "")));
    assert!(
        rows.iter()
            .any(|row| row["id"] == "section:keyboard-mouse.scrolling")
    );
    assert!(
        rows.iter()
            .any(|row| row["id"] == "keyboard-mouse.scrolling.mouseScrollSpeed")
    );
    assert!(
        !rows
            .iter()
            .any(|row| row["id"] == "keyboard-mouse.scrolling.scrollSpeed")
    );
}

#[test]
fn notifications_page_and_search_use_the_same_registry_data() {
    let (settings, _) = fixture(json!({"dnd": true}));
    let rows = items(&settings.project(&stores("notifications", "")));
    assert_eq!(row(&rows, "notifications.delivery.dnd")["checked"], true);
    let found = items(&settings.project(&stores("appearance", "kitty")));
    assert!(
        found
            .iter()
            .any(|r| r["id"] == "setting:appearance.fonts.monoFont")
    );
    assert!(found.iter().all(|r| r["kind"] == "link"));
    let none = settings.project(&stores("appearance", "zzzzqqq"));
    assert_eq!(none["settings.empty"], Value::Bool(true));
    // Every registry page is editable now (Displays since B0089); without a daemon none is writable.
    let displays = settings.project(&stores("displays", ""));
    assert_eq!(displays["settings.readonly"], Value::Bool(false));
    assert_eq!(displays["settings.writable"], Value::Bool(false));
}

/// N1: Back shows only on a sub-page and goes to its parent, or to the top-level page whose link
/// opened it. Search and the sidebar leave no history.
#[test]
fn back_goes_to_the_parent_or_to_the_page_that_opened_the_sub_page() {
    let (settings, _) = fixture(json!({}));
    let text = |t: &str| Value::Text(t.into());
    let back = |page: &str| settings.project(&stores(page, ""))["settings.back"].clone();
    let workflows = "windows-workspaces/workflows";
    assert_eq!(back("appearance"), text(""));
    assert!(settings.act("back", "", wake()).is_empty());
    assert_eq!(back("panels/dashboard"), text("Panels & edges"));
    assert_eq!(
        settings.act("back", "", wake())["settings.page"],
        text("panels")
    );
    settings.project(&stores("launcher", ""));
    settings.act(&format!("page:{workflows}"), "", wake());
    assert_eq!(back(workflows), text("Launcher"));
    assert_eq!(
        settings.act("back", "", wake())["settings.page"],
        text("launcher")
    );
    settings.project(&stores("launcher", "workflow"));
    settings.act(&format!("page:{workflows}"), "", wake());
    assert_eq!(back(workflows), text("Windows & workspaces"));
    // While a search is shown there is no Back row.
    assert_eq!(
        settings.project(&stores(workflows, "font"))["settings.back"],
        text("")
    );
}

/// A page switch opens the new page at its top. The sidebar, a search result, Back and a `nacre settings
/// <page>` deep link reset the content scroll. A re-projection (a topic refresh) leaves it.
#[test]
fn a_page_switch_opens_the_new_page_at_its_top() {
    let (settings, _) = fixture(json!({}));
    let zero = Value::Number(0.);
    let top = Some(&zero);
    assert!(
        !settings
            .project(&stores("panels", ""))
            .contains_key("settings.scroll")
    );
    for arg in [
        "page:panels/dashboard",
        "page:appearance#appearance.frame.frameTopEnabled",
    ] {
        assert_eq!(
            settings.act(arg, "", wake()).get("settings.scroll"),
            top,
            "{arg}"
        );
    }
    settings.project(&stores("panels/dashboard", ""));
    assert_eq!(settings.act("back", "", wake()).get("settings.scroll"), top);
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let spec = window_spec(root(), palette, colors, None, false).unwrap();
    assert_eq!((spec.model)(&[json!("power")]).get("settings.scroll"), top);
    assert!((spec.model)(&[]).is_empty());
}

/// B0568: an opened search result or `page#row` link scrolls its row into view once. The projection that lays
/// out the page writes the row's node to `bead.reveal` and the next one does not; a plain page switch never does.
#[test]
fn an_opened_search_result_reveals_its_row_once() {
    let (settings, _) = fixture(json!({}));
    let reveal = |page: &str| {
        settings
            .project(&stores(page, ""))
            .get("bead.reveal")
            .cloned()
    };
    settings.act("page:notifications", "", wake());
    assert_eq!(reveal("notifications"), None);
    settings.act("page:notifications#notifications.delivery.dnd", "", wake());
    let Some(Value::Text(id)) = reveal("notifications") else {
        panic!("the opened result is not revealed")
    };
    assert!(
        id.starts_with("settings.body.content.items-scroll.items.rows.k")
            && id.contains(".section.r"),
        "{id}"
    );
    assert_eq!(reveal("notifications"), None);
    // A deep link names the row in the page; the bare page projected next reveals nothing again.
    assert!(reveal("power#power.profiles.enabled").is_some());
    assert_eq!(reveal("power"), None);
}

/// A12: Tab goes search, page, sidebar, whatever the view order; Shift+Tab goes back.
#[test]
fn tab_goes_from_search_to_the_page_and_then_to_the_sidebar() {
    let ids = [
        "settings.body.sidebar.search",
        "settings.body.sidebar.nav.a",
        "settings.body.sidebar.nav.b",
        "settings.body.content.crumb.back",
        "settings.body.content.items.search",
    ];
    let walk = |from: Option<&str>, backward| tab_next(&ids, from, backward).unwrap();
    assert_eq!(walk(None, false), ids[0]);
    assert_eq!(walk(Some(ids[0]), false), ids[3]);
    assert_eq!(walk(Some(ids[3]), false), ids[4]);
    assert_eq!(walk(Some(ids[4]), false), ids[1]);
    assert_eq!(walk(Some(ids[2]), false), ids[0]);
    assert_eq!(walk(Some(ids[0]), true), ids[2]);
    assert_eq!(walk(Some(ids[1]), true), ids[4]);
    assert_eq!(tab_next(&[], None, false), None);
}

/// N8: page keywords count, case and punctuation do not, a result names its row, and a row
/// without a page is not offered.
#[test]
fn search_reads_keywords_ignores_punctuation_and_marks_the_opened_row() {
    let (settings, _) = fixture(json!({}));
    let find = |query: &str| items(&settings.project(&stores("appearance", query)));
    for query in ["wifi", "wi-fi", "Wi-Fi", "WIFI"] {
        assert!(
            find(query).iter().any(|r| r["id"] == "page:network"),
            "{query}"
        );
    }
    assert!(find("-").is_empty());
    assert!(
        find("tiles")
            .iter()
            .all(|r| r["id"] != "setting:panels/control-center.editor.tiles")
    );
    let hit = find("do not disturb")
        .into_iter()
        .find(|r| r["id"] == "setting:notifications.delivery.dnd")
        .expect("the row is found");
    let open = hit["action"].as_str().unwrap();
    assert_eq!(open, "page:notifications#notifications.delivery.dnd");
    let changes = settings.act(open, "", wake());
    assert_eq!(
        changes["settings.page"],
        Value::Text("notifications".into())
    );
    let found = |model: &BTreeMap<String, Value>| {
        row(&items(model), "notifications.delivery.dnd")["found"] == true
    };
    assert!(found(&settings.project(&stores("notifications", ""))));
    // The next action ends the highlight.
    settings.act("cancel", "", wake());
    assert!(!found(&settings.project(&stores("notifications", ""))));
}

/// NCV2: the control centre's Settings tab opens a found setting as `page#row` (`nacre settings page#row`): the
/// page shows with that row highlighted, as a search result opened inside the window. Dock goes back to the
/// control centre's section for the page.
#[test]
fn a_deep_link_to_a_row_highlights_it_and_dock_names_the_section() {
    let (settings, _) = fixture(json!({}));
    let model = settings.project(&stores("power#power.profiles.enabled", ""));
    assert_eq!(model["settings.page"], Value::Text("power".into()));
    let found = |model: &BTreeMap<String, Value>| {
        row(&items(model), "power.profiles.enabled")["found"] == true
    };
    assert!(found(&model));
    settings.act("cancel", "", wake());
    assert!(!found(&settings.project(&stores("power", ""))));
    for (page, section) in [
        ("network", "network"),
        ("network/saved", "network"),
        ("bluetooth", "bluetooth"),
        ("power", "battery"),
        ("sound", "sound"),
        ("date-time-language", "calendar"),
        ("wallpaper", "home"),
        ("", "home"),
    ] {
        assert_eq!(crate::settings::dock_section(page), section, "{page}");
    }
}

/// NCV2: Dock asks the shell off the UI thread. A call the shell does not answer (no host here) never runs the
/// action's wake, which is what closes the window; the next projection carries the error line instead.
#[test]
fn a_failed_dock_keeps_the_window_and_says_so() {
    use std::sync::atomic::{AtomicBool, Ordering};
    crate::i18n::init();
    let (settings, _) = fixture(json!({}));
    let (sent, woken) = std::sync::mpsc::channel();
    settings.subscribe(Arc::new(move || {
        let _ = sent.send(());
    }));
    let closed = Arc::new(AtomicBool::new(false));
    let close = closed.clone();
    settings.act(
        "dock",
        "",
        Arc::new(move || close.store(true, Ordering::Relaxed)),
    );
    woken
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the failure wakes the window");
    assert!(!closed.load(Ordering::Relaxed));
    let model = settings.project(&stores("bluetooth", ""));
    assert_eq!(
        model["settings.message"],
        Value::Text("Settings cannot be changed right now.".into())
    );
}

/// NCV2: the header ends with the Dock button, inside the window, and it sends `dock`.
#[test]
fn the_header_ends_with_a_dock_button() {
    for width in [960, 544] {
        let h = harness(
            BTreeMap::from([
                ("settings.items".into(), Value::list(Vec::new())),
                ("settings.title".into(), Value::Text("Bluetooth".into())),
                ("settings.description".into(), Value::Text("".into())),
                ("settings.searching".into(), Value::Bool(false)),
            ]),
            width,
            640,
            1.,
        );
        let nodes = h.session.view_nodes();
        let dock = nodes
            .iter()
            .find(|node| node.id.ends_with("header.dock"))
            .expect("the Dock button");
        assert_eq!(dock.action.as_deref(), Some("settings.do"));
        assert_eq!(dock.action_arg, Some(Value::Text("dock".into())));
        let rect = bead::ui::rect(&dock.draw);
        let width = width as f32;
        assert!(
            rect.x > width / 2. && rect.x + rect.w <= width,
            "{width}: {rect:?}"
        );
    }
}

/// F8: a store whose file has an error says which file and line, instead of only dimming the page.
#[test]
fn a_store_file_error_is_the_page_message() {
    let mut broken = doc("desktop", 2, json!({"textSize": 14}));
    broken["error"] =
        json!({"file": "nacre/desktop.json", "line": 3, "message": "expected `,` or `}`"});
    let source = Arc::new(FakeSource::new(broken).unwrap());
    let settings = Settings::new(None, &root())
        .unwrap()
        .with_sources(BTreeMap::from([(
            DESKTOP.to_string(),
            source as Arc<dyn Source>,
        )]));
    let model = settings.project(&stores("appearance", ""));
    assert_eq!(
        model["settings.message"],
        Value::Text("nacre/desktop.json, line 3: expected `,` or `}`".into())
    );
    assert_eq!(model["settings.writable"], Value::Bool(false));
}

const DESKTOP: &str = "settings.store.desktop";
const APPS: &str = "settings.store.apps";
const PROFILE: &str = "settings.store.profile";
const WALLPAPER_PICKER: &str = "settings.store.wallpaper-picker";

/// A real client against a fake daemon: reads the store, writes with the revision
/// fence, and follows an outside edit.
#[tokio::test(flavor = "current_thread")]
async fn store_read_write_round_trip_over_the_wire_and_live_updates() {
    use nacre_protocol::{Capability, Message, Reply, framing};
    use std::os::unix::fs::PermissionsExt;
    use tokio::{io::BufReader, net::UnixListener, sync::mpsc};
    let dir = std::env::temp_dir().join(format!("settings-wire-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (calls_tx, mut calls) = mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(
            reader.next().await.unwrap().unwrap(),
            Message::Hello { .. }
        ));
        let mut methods = nacre_protocol::core_methods();
        methods.insert(
            METHOD.into(),
            nacre_protocol::Method {
                v: 1,
                class: Capability::System,
                timeout: 10_000,
                params: json!({"type":"object"}),
                result: json!({}),
            },
        );
        let status_methods = methods.clone();
        let welcome = Message::Welcome {
            proto: 1,
            min: 1,
            boot: "settings-boot".into(),
            topics: [
                (DESKTOP.to_string(), 1),
                (APPS.to_string(), 1),
                (PROFILE.to_string(), 1),
                (WALLPAPER_PICKER.to_string(), 1),
            ]
            .into(),
            methods,
            frame_ms: None,
        };
        framing::write(&mut writer, &welcome).await.unwrap();
        let mut seq = 0;
        let mut docs = BTreeMap::from([
            (
                "desktop".to_owned(),
                doc("desktop", 3, json!({"dnd":false})),
            ),
            (
                "apps".to_owned(),
                doc("apps", 3, json!({"browser":["a","b","c"]})),
            ),
            (
                "profile".to_owned(),
                doc("profile", 3, json!({"startup":[]})),
            ),
            (
                "wallpaper-picker".to_owned(),
                doc("wallpaper-picker", 3, json!({"lockWallpaper":""})),
            ),
        ]);
        while let Ok(Some(message)) = reader.next().await {
            match message {
                Message::Sub { topics } => {
                    for topic in topics {
                        let store = topic.strip_prefix("settings.store.").unwrap();
                        let data = docs.get(store).unwrap().clone();
                        let snap = Message::Snap { topic, seq, data };
                        framing::write(&mut writer, &snap).await.unwrap();
                    }
                }
                Message::Call { id, m, p, .. } => {
                    if m == "daemon.status" {
                        let reply = Reply::Ok {
                            ok: json!({
                                "boot":"settings-boot",
                                "topics":[DESKTOP, APPS, PROFILE, WALLPAPER_PICKER],
                                "methods":status_methods,
                            }),
                        };
                        framing::write(&mut writer, &Message::Ret { id, reply })
                            .await
                            .unwrap();
                        continue;
                    }
                    assert_eq!(m, METHOD);
                    calls_tx.send(p.clone()).unwrap();
                    let store = p["store"].as_str().unwrap();
                    let key = p["key"][0].as_str().unwrap();
                    let document = docs.get_mut(store).unwrap();
                    document["data"][key] = p["value"].clone();
                    let rev = document["rev"].as_u64().unwrap() + 1;
                    document["rev"] = json!(rev);
                    let reply = Reply::Ok {
                        ok: json!({"rev": rev}),
                    };
                    framing::write(&mut writer, &Message::Ret { id, reply })
                        .await
                        .unwrap();
                    seq += 1;
                    let snap = Message::Snap {
                        topic: format!("settings.store.{store}"),
                        seq,
                        data: document.clone(),
                    };
                    framing::write(&mut writer, &snap).await.unwrap();
                }
                _ => {}
            }
        }
    });
    let client = Client::start(Config::new(
        socket,
        vec![
            DESKTOP.into(),
            APPS.into(),
            PROFILE.into(),
            WALLPAPER_PICKER.into(),
        ],
    ))
    .unwrap();
    for _ in 0..500 {
        if client.snapshot().connected && client.status().boot.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let settings = Settings::new(Some(client.clone()), &root())
        .unwrap()
        .with_startup_choices(&[
            (
                "Browser",
                json!({"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]}),
            ),
            (
                "Files",
                json!({"label":"Files","workspace":1,"argv":["files"],"classes":["Files"]}),
            ),
        ])
        .with_lock_wallpapers(&[("/wallpapers/lock.png", "Lock scene")]);
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = woken.clone();
    settings.subscribe(Arc::new(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let at = stores("notifications", "");
    let mut model = settings.project(&at);
    for _ in 0..500 {
        model = settings.project(&at);
        if model["settings.writable"] == Value::Bool(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(model["settings.writable"], Value::Bool(true));
    assert_eq!(
        row(&items(&model), "notifications.delivery.dnd")["checked"],
        false
    );
    // Write: exactly the published call shape, fenced by the revision read from the topic.
    let before = woken.load(std::sync::atomic::Ordering::SeqCst);
    settings.act("set:notifications.delivery.dnd", "", wake());
    let params = calls.recv().await.unwrap();
    assert_eq!(
        params,
        json!({"store":"desktop","key":["dnd"],"value":true,"rev":3})
    );
    // The daemon accepts it and republishes; the row follows live.
    for _ in 0..500 {
        model = settings.project(&at);
        if row(&items(&model), "notifications.delivery.dnd")["checked"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        row(&items(&model), "notifications.delivery.dnd")["checked"],
        true
    );
    assert!(
        woken.load(std::sync::atomic::Ordering::SeqCst) > before,
        "store change woke the window"
    );
    assert_eq!(model["settings.message"], Value::Text(String::new()));
    // Rows the daemon has no contract for (a helper adapter) never send a call.
    settings.act("set:keyboard-mouse.keyboard.keyboardLayouts", "x", wake());
    assert!(calls.try_recv().is_err());
    // B0058: a reorderable list sends the whole swapped array; the first entry cannot move up.
    let apps = stores("apps", "");
    for _ in 0..500 {
        let model = settings.project(&apps);
        if row(&items(&model), "apps.defaults.browser")["items"]
            .as_array()
            .is_some_and(|i| i.len() == 3)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let browser = row(&items(&settings.project(&apps)), "apps.defaults.browser").clone();
    assert_eq!(browser["reorder"], true);
    settings.act("set:apps.defaults.browser|up:0", "", wake());
    assert!(
        calls.try_recv().is_err(),
        "the first entry has nowhere to go"
    );
    settings.act("set:apps.defaults.browser|down:0", "", wake());
    assert_eq!(
        calls.recv().await.unwrap(),
        json!({"store":"apps","key":["browser"],"value":["b","a","c"],"rev":3})
    );
    // The lock picker writes only a catalogue ID to wallpaper-picker and can restore the
    // empty value that means “follow the current desktop wallpaper”.
    let wallpaper_page = stores("lock-login", "");
    for _ in 0..500 {
        let model = settings.project(&wallpaper_page);
        if model["settings.writable"] == Value::Bool(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    settings.act("do:lock-wallpaper|/wallpapers/lock.png", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"wallpaper-picker","key":["lockWallpaper"],"value":"/wallpapers/lock.png","rev":3})
    );
    for _ in 0..10 {
        settings.project(&wallpaper_page);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settings.act("do:lock-wallpaper|", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"wallpaper-picker","key":["lockWallpaper"],"value":"","rev":4})
    );
    for _ in 0..10 {
        settings.project(&wallpaper_page);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // D4: the bar shows every module while none is stored, so switching one off writes the other ten
    // to the shown list (the row is the order's; the stop button has no switch).
    settings.act("set:panels/top-bar.panel.order|flip:0", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"desktop","key":["modules"],"value":["workspaces","title","updates",
            "sound","wifi","bluetooth","battery","notifications","clock","power"],"rev":4})
    );
    for _ in 0..10 {
        settings.project(&stores("panels/top-bar", ""));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let startup_page = stores("apps", "");
    settings.project(&startup_page);
    settings.act("do:list-add|apps.startup.startup|g0i0", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"profile","key":["startup"],"value":[{"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]}],"rev":3})
    );
    for _ in 0..10 {
        settings.project(&startup_page);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settings.act("do:list-add|apps.startup.startup|g0i1", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"profile","key":["startup"],"value":[
            {"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]},
            {"label":"Files","workspace":1,"argv":["files"],"classes":["Files"]}
        ],"rev":4})
    );
    for _ in 0..10 {
        settings.project(&startup_page);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settings.act("set:apps.startup.startup|down:0", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"profile","key":["startup"],"value":[
            {"label":"Files","workspace":1,"argv":["files"],"classes":["Files"]},
            {"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]}
        ],"rev":5})
    );
    for _ in 0..10 {
        settings.project(&startup_page);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // An app's switch takes it off the list; for the rest of the visit its row stays, off.
    settings.act("set:apps.startup.startup|flip:0", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"profile","key":["startup"],"value":[{"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]}],"rev":6})
    );
    let mut startup = Json::Null;
    for _ in 0..500 {
        startup = row(
            &items(&settings.project(&startup_page)),
            "apps.startup.startup",
        )
        .clone();
        if startup["items"][0]["label"] == "Browser" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        (
            &startup["items"][0]["on"],
            &startup["items"][1]["label"],
            &startup["items"][1]["on"]
        ),
        (&json!(true), &json!("Files"), &json!(false))
    );
    // Animations is one choice over two keys. Off is one write; Reduced from Off writes both,
    // the second once the first shows in the store.
    let appearance = stores("appearance", "");
    for _ in 0..10 {
        settings.project(&appearance);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settings.act("set:appearance.motion.animations|level:2", "", wake());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), calls.recv())
            .await
            .unwrap()
            .unwrap(),
        json!({"store":"desktop","key":["animations"],"value":false,"rev":5})
    );
    for _ in 0..10 {
        settings.project(&appearance);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    settings.act("set:appearance.motion.animations|level:1", "", wake());
    let mut written = Vec::new();
    for _ in 0..500 {
        settings.project(&appearance);
        written.extend(calls.try_recv().ok());
        if written.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        written,
        [
            json!({"store":"desktop","key":["animations"],"value":true,"rev":6}),
            json!({"store":"desktop","key":["reduceMotion"],"value":true,"rev":7})
        ]
    );
    // The window is closed: leases and subscriptions go with it.
    drop(settings);
    client.stop().await.unwrap();
    server.abort();
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn values_are_typed_clamped_and_staged_before_they_reach_the_wire() {
    let (settings, _) = fixture(json!({"textSize": 14}));
    // Without a daemon nothing is ever submitted, and the message says why.
    let at = stores("appearance", "");
    settings.project(&at);
    settings.act("set:appearance.fonts.textSize|99", "", wake());
    let model = settings.project(&at);
    assert_eq!(
        model["settings.message"],
        Value::Text("Settings cannot be changed right now.".into())
    );
}

/// B0058 slice 1: pages whose controls only write the settings store are editable and typed
/// from the registry; controls the daemon cannot honour yet stay read-only text.
#[test]
fn panels_windows_date_and_lock_pages_follow_the_registry() {
    let (settings, _) =
        fixture(json!({"topBarEnabled": false, "frameWidth": 12, "language": "nb"}));
    let panels = items(&settings.project(&stores("panels", "")));
    let style = row(&panels, "panels.lips.handleStyle");
    assert_eq!(style["kind"], "choice");
    assert_eq!(
        style["options"][0]["selected"], true,
        "pearl grabber by default"
    );
    // The three handle switches are one chip row; the dependent row says what it waits for.
    let handles = row(&panels, "panels.lips.leftHandle");
    assert_eq!(handles["label"], "Edges with a handle");
    assert_eq!(
        (
            &handles["options"][2]["label"],
            &handles["options"][2]["selected"]
        ),
        (&json!("Top"), &json!(true))
    );
    assert!(panels.iter().all(|r| r["id"] != "panels.lips.topHandle"));
    let delay = row(&panels, "panels.lips.hoverDelay");
    assert_eq!(
        (&delay["enabled"], &delay["indent"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(
        delay["description"],
        "Available when Panel opening is Hover."
    );
    let hold = row(&panels, "panels.lips.innerEdgeHoldTime");
    assert_eq!(
        (hold["kind"].as_str(), hold["number"].as_i64()),
        (Some("number"), Some(180))
    );
    assert_eq!(
        row(&panels, "panels.lips.detachablePanels")["kind"],
        "toggle"
    );
    assert_eq!(row(&panels, "panels.lips.hoverDelay")["kind"], "number");
    // The overview links its one sub-page and carries the panel switches.
    assert!(
        panels
            .iter()
            .any(|r| r["id"] == "link:panels/dashboard" && r["kind"] == "link")
    );
    assert_eq!(
        row(&panels, "panels/dashboard.panel.enabled")["kind"],
        "toggle"
    );
    let top = items(&settings.project(&stores("top-bar", "")));
    // The bar shows every module while none is stored: eleven rows, all on, in the bar's order,
    // and (D.1) each one moves. The recording stop button has no row: it cannot be hidden.
    let modules = row(&top, "panels/top-bar.panel.order");
    assert_eq!(
        (&modules["kind"], &modules["reorder"]),
        (&json!("switches"), &json!(true))
    );
    assert!(
        top.iter()
            .all(|r| r["id"] != "panels/top-bar.panel.modules")
    );
    let listed = modules["items"].as_array().unwrap();
    assert_eq!(listed.len(), 11);
    assert!(listed.iter().all(|m| m["on"] == true && m["flip"] != ""));
    assert_eq!(listed[2]["label"], "Window title");
    assert!(listed.iter().all(|m| m["label"] != "Recorder"));
    assert!(listed[1..].iter().all(|m| m["up"] != ""));
    // Review 1: a list an older shell saved (Wi-Fi hidden, then shown again: appended) only shows
    // and hides; the rows keep the bar's order.
    let (old, _) = fixture(
        json!({"modules": ["launcher", "workspaces", "title", "updates",
        "sound", "bluetooth", "battery", "notifications", "clock", "power", "wifi"]}),
    );
    let old = items(&old.project(&stores("top-bar", "")));
    let labels: Vec<_> = row(&old, "panels/top-bar.panel.order")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["label"].as_str().unwrap(), m["on"] == true))
        .collect();
    assert_eq!(
        labels[4..7],
        [("Sound", true), ("Wi-Fi", true), ("Bluetooth", true)]
    );
    // D2 (spec 0237): the stack style is a two-option segment, the name by default.
    let stack = row(&top, "panels/top-bar.panel.stackStyle");
    assert_eq!(stack["kind"], "choice");
    assert_eq!(stack["options"][0]["label"], "Pearls");
    assert_eq!(stack["options"][1]["label"], "Name");
    assert_eq!(stack["options"][1]["selected"], true);
    assert_eq!(row(&top, "panels/top-bar.panel.enabled")["checked"], false);
    assert_eq!(row(&top, "panels/top-bar.panel.enabled")["enabled"], true);
    // The clock format is the two choices Date & time offers, never free text.
    let clock = row(&top, "panels/top-bar.panel.clockFormat");
    assert_eq!(clock["kind"], "choice");
    assert_eq!(clock["options"][0]["label"], "24-hour");
    assert_eq!(clock["options"][0]["selected"], true);
    assert!(top.iter().any(|r| r["id"] == "panels/top-bar.panel.tray"));
    assert_eq!(row(&top, "panels/top-bar.status.badges")["checked"], true);
    assert_eq!(
        row(&top, "panels/top-bar.status.percentages")["checked"],
        false
    );
    let win = items(&settings.project(&stores("windows-workspaces", "")));
    assert!(
        win.iter()
            .any(|r| r["id"] == "windows-workspaces.workspaces.workspaceCount")
    );
    assert!(
        win.iter()
            .any(|r| r["id"] == "link:windows-workspaces/workflows")
    );
    let dt = items(&settings.project(&stores("date-time-language", "")));
    assert_eq!(
        row(&dt, "date-time-language.locale.language")["kind"],
        "choice"
    );
    // Lock and login (B0063): the four lock options are plain desktop store rows.
    let lock = items(&settings.project(&stores("lock-login", "")));
    assert_eq!(row(&lock, "lock-login.widgets.lockMedia")["kind"], "toggle");
    assert_eq!(row(&lock, "lock-login.widgets.lockMedia")["enabled"], true);
}

/// B0094: QML (`SettingsRow`) draws an enum of up to four options as a segmented row and more as a drop-down; the
/// options of both carry the `set:` argument `settings.do` takes (a segmented click used to send a bare `id|n`).
#[test]
fn enum_rows_are_segments_to_four_options_and_a_drop_down_beyond() {
    let (settings, _) = fixture(json!({"language": "nb"}));
    let dt = items(&settings.project(&stores("date-time-language", "")));
    let language = row(&dt, "date-time-language.locale.language");
    assert_eq!(language["kind"], "choice");
    assert_eq!(
        language["options"][1]["id"],
        "set:date-time-language.locale.language|1"
    );
    let colors = items(&settings.project(&stores("colors", "")));
    assert_eq!(row(&colors, "colors.palette.automatic")["kind"], "toggle");
    assert_eq!(row(&colors, "colors.palette.automatic")["checked"], false);
    let source = row(&colors, "colors.palette.source");
    assert_eq!(source["kind"], "select");
    assert_eq!(source["options"].as_array().unwrap().len(), 31);
    assert!(
        source["options"][3]["id"]
            .as_str()
            .unwrap()
            .starts_with("set:colors.palette.source|")
    );
    let saved = json!({"palettePreset":"favorite:0123456789abcdef"});
    let picker = doc("wallpaper-picker", 1, saved);
    let (settings, _) = fixture_with(json!({}), &[("settings.store.wallpaper-picker", picker)]);
    let colors = items(&settings.project(&stores("colors", "")));
    let source = row(&colors, "colors.palette.source");
    assert_eq!(source["text"], "Saved palette or theme");
    let options = source["options"].as_array().unwrap();
    assert!(options.len() == 31 && options.iter().all(|option| option["selected"] == false));
}

/// N4: known values are menus. Durations are named choices over the same integer keys, fonts and
/// monitors come from live lists, and a value outside the menu still reads as itself.
#[test]
fn durations_fonts_and_monitors_are_menus() {
    let (settings, _) = fixture_with(
        json!({"clipboardRetention": 45, "interfaceFont": "Inter"}),
        &[
            ("capabilities", json!({"flags": {"niriWorkspaces": true}})),
            (
                "displays",
                json!({"outputs": [{"name": "eDP-1", "model": "Built-in"}, {"name": "DP-1"}]}),
            ),
        ],
    );
    let settings = settings.with_fonts(&["IBM Plex Sans", "Inter"]);
    let privacy = items(&settings.project(&stores("privacy", "")));
    let keep = row(&privacy, "privacy.history.clipboardRetention");
    assert_eq!(
        (&keep["kind"], &keep["text"]),
        (&json!("select"), &json!("45 days"))
    );
    assert_eq!(
        keep["options"][2],
        json!({"id": "set:privacy.history.clipboardRetention|2", "label": "7 days",
            "selected": false, "enabled": true})
    );
    assert_eq!(
        row(&privacy, "privacy.history.screenshotRetention")["text"],
        "Forever"
    );
    let appearance = items(&settings.project(&stores("appearance", "")));
    let font = row(&appearance, "appearance.fonts.interfaceFont");
    assert_eq!(
        (&font["kind"], &font["text"]),
        (&json!("select"), &json!("Inter"))
    );
    assert_eq!(font["options"][0]["label"], "Default");
    assert_eq!(
        font["options"][2],
        json!({"id": "set:appearance.fonts.interfaceFont|pick:1", "label": "Inter",
            "selected": true, "enabled": true})
    );
    let windows = items(&settings.project(&stores("windows-workspaces", "")));
    let monitor = row(
        &windows,
        "windows-workspaces.workspaces.workspacePrimaryOutput",
    );
    assert_eq!(monitor["text"], "Default");
    assert_eq!(monitor["options"][1]["label"], "eDP-1 · Built-in");
}

/// B0058 slice 2: launcher, apps and the dashboard sub-pages.
#[test]
fn launcher_apps_and_dashboard_pages_follow_the_registry() {
    let (settings, _) = fixture(json!({}));
    let launcher = items(&settings.project(&stores("launcher", "")));
    // Order and hidden are one list: Home is locked on and first, the rest move and switch.
    let sidebar = row(&launcher, "launcher.sidebar.order");
    assert_eq!(
        (&sidebar["kind"], &sidebar["reorder"]),
        (&json!("switches"), &json!(true))
    );
    assert_eq!(
        sidebar["items"][0],
        json!({"label":"Home","on":true,"flip":"","up":"","down":""})
    );
    assert_eq!(
        sidebar["items"][1],
        json!({"label":"All apps","on":true,"flip":"set:launcher.sidebar.order|flip:1","up":"",
            "down":"set:launcher.sidebar.order|down:1"})
    );
    assert!(
        launcher
            .iter()
            .all(|r| r["id"] != "launcher.sidebar.hidden")
    );
    assert_eq!(
        row(&launcher, "launcher/favorites.list.favorites")["kind"],
        "list"
    );
    // Custom entries need an editor that does not exist yet: no row and no page.
    assert!(
        launcher
            .iter()
            .all(|r| r["id"] != "launcher/entries.list.entries"
                && r["id"] != "link:launcher/entries")
    );
    let apps = items(&settings.project(&stores("apps", "")));
    let browser = row(&apps, "apps.defaults.browser");
    assert_eq!(browser["kind"], "list");
    assert_eq!(browser["items"][0]["label"], "google-chrome-stable");
    assert_eq!(browser["items"][0]["down"], "apps.defaults.browser|down:0");
    // Startup apps use the same ordered list editor; choices are fetched from the installed app catalog.
    assert_eq!(row(&apps, "apps.startup.startup")["kind"], "switches");
    assert_eq!(row(&apps, "apps.startup.startup")["add"], "Add app");
    let wallpaper = items(&settings.project(&stores("lock-login", "")));
    assert_eq!(
        row(&wallpaper, "wallpaper.motion.lockWallpaper")["kind"],
        "picker"
    );
    // The dashboard is one sub-page; dead rows (home clock) are hidden, not dimmed.
    let dashboard = items(&settings.project(&stores("panels/dashboard", "")));
    // Core pages and extras are one list with translated names: four on, the eight extras off.
    let pages = row(&dashboard, "panels/dashboard/pages.editor.pages");
    let listed = pages["items"].as_array().unwrap();
    assert_eq!(listed.len(), 12);
    assert_eq!(
        listed[4],
        json!({"label":"Focus","on":false,"flip":"set:panels/dashboard/extras.editor.order|flip:0",
            "up":"","down":"set:panels/dashboard/extras.editor.order|down:0"})
    );
    assert_eq!(listed.iter().filter(|p| p["on"] == true).count(), 4);
    assert!(
        dashboard
            .iter()
            .all(|r| r["id"] != "section:panels/dashboard/extras.editor")
    );
    assert!(dashboard.iter().all(|r| {
        r["id"] != "panels/dashboard/home-time.editor.homeZone"
            && r["id"] != "section:panels/dashboard/home-time.editor"
    }));
    // The two online lookups are switches on Privacy.
    let privacy = items(&settings.project(&stores("privacy", "")));
    assert_eq!(
        row(&privacy, "panels/dashboard/weather.editor.weatherPhotos")["kind"],
        "toggle"
    );
    assert_eq!(
        row(&privacy, "panels/dashboard/media.editor.lyrics")["kind"],
        "toggle"
    );
    // The control-center tile list stays with its own editor (B0049): no row on the overview.
    let panels = items(&settings.project(&stores("panels/control-center", "")));
    assert!(
        panels
            .iter()
            .all(|r| r["id"] != "panels/control-center.editor.tiles")
    );
}

/// Every page id that existed before the 2026-12 layout still opens a page: `nacre settings
/// <old-id>`, Welcome tiles and launcher actions keep working. Rows without a page (hidden until
/// their editor exists) resolve the same way.
#[test]
fn old_page_ids_and_every_registry_row_resolve_to_a_page() {
    let (settings, _) = fixture(json!({}));
    for (old, new) in [
        ("panels/top-bar", "top-bar"),
        ("panels/dashboard/pages", "panels/dashboard"),
        ("panels/dashboard/extras", "panels/dashboard"),
        ("panels/dashboard/weather", "panels/dashboard"),
        ("panels/dashboard/media", "panels/dashboard"),
        ("panels/dashboard/home-time", "panels/dashboard"),
        ("panels/dashboard/calendar-focus", "panels/dashboard"),
        ("panels/dashboard#pages", "panels/dashboard"),
        ("panels/dashboard#weatherPhotos", "privacy"),
        ("panels/dashboard#lyrics", "privacy"),
        ("panels/control-center", "panels"),
        ("panels/ai-sidebar", "panels"),
        ("panels/bottom", "panels"),
        ("launcher/favorites", "launcher"),
        ("launcher/entries", "launcher"),
        ("nacre-ai", "addons"),
        ("brain", "addons"),
        ("ai", "addons"),
        ("colors/app-theming", "colors"),
        ("system", "system"),
    ] {
        assert_eq!(settings.page_for(old), new, "{old}");
    }
    let read = |name: &str| -> Json {
        serde_json::from_slice(&std::fs::read(root().join("settings/registry").join(name)).unwrap())
            .unwrap()
    };
    let registry = read("settings.json");
    let aliases = read("navigation.json")["aliases"].clone();
    for kind in ["sections", "settings", "actions"] {
        for entry in registry[kind].as_array().unwrap() {
            let page = entry["page"].as_str().unwrap();
            assert!(
                settings.page_for(page) == page || aliases[page].is_string(),
                "{}: page {page}",
                entry["id"]
            );
        }
    }
}

#[test]
fn closing_releases_every_store_source() {
    let (settings, source) = fixture(json!({}));
    let weak = Arc::downgrade(&source);
    settings.project(&stores("appearance", ""));
    drop(settings);
    // Only the test's own handle is left.
    assert_eq!(Arc::strong_count(&source), 1);
    drop(source);
    assert!(weak.upgrade().is_none());
}

pub(crate) fn harness(
    model: BTreeMap<String, Value>,
    width: u32,
    height: u32,
    scale: f32,
) -> Harness {
    // The built-in English table is installed once per process; do not race another test to it.
    crate::i18n::init();
    Harness::load(
        &root(),
        Path::new("settings/main.luau"),
        &root().join("palette.json"),
        model,
        HarnessConfig {
            width,
            height,
            scale,
        },
    )
    .unwrap()
}

#[test]
fn settings_items_scroll_preserves_touchpad_pixels_and_shared_wheel_distance() {
    let items = (0..40)
        .map(|index| {
            json!({
                "id": format!("fixture-{index}"),
                "kind": "link",
                "label": format!("Fixture setting {index}"),
                "description": "A tall fixture row for scroll distance checks",
                "page": "appearance",
            })
        })
        .collect();
    let mut h = harness(
        BTreeMap::from([
            ("settings.items".into(), Value::list(items)),
            (
                "settings.title".into(),
                Value::Text("Fixture settings".into()),
            ),
            ("settings.description".into(), Value::Text("".into())),
            ("settings.searching".into(), Value::Bool(false)),
        ]),
        960,
        640,
        1.,
    );
    let region = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.scroll_store.as_deref() == Some("settings.scroll"))
        .map(|node| bead::ui::rect(&node.draw))
        .expect("settings item viewport");
    for (delta, expected) in [(23.5, 23.5), (100., 123.5)] {
        h.script([bead_test::Input::Scroll {
            x: region.x + region.w / 2.,
            y: region.y + region.h / 2.,
            delta,
        }])
        .unwrap();
        assert_eq!(
            h.session.stores.get("settings.scroll"),
            Some(&Value::Number(expected))
        );
    }
}

pub(crate) fn golden(name: &str, h: &mut Harness) {
    // The window fills its surface: no panel shadow inset.
    let frame = h.pose((0., 0.), 1.).unwrap();
    let path = root().join(format!("tests/goldens/{name}.png"));
    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
        frame.save(&path).unwrap();
    }
    frame
        .compare(
            &path,
            Default::default(),
            &std::env::temp_dir().join(format!("bead-{name}-diff")),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// Keep the real section and row together when capturing an editor below the page fold.
fn focus_setting(model: &mut BTreeMap<String, Value>, id: &str) {
    let selected = row(&items(model), id).clone();
    let mut section = nested_items(model)
        .into_iter()
        .find(|section| {
            section["rows"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["id"] == id))
        })
        .expect("setting section");
    section["rows"] = json!([selected]);
    model.insert("settings.items".into(), Value::list(vec![section]));
}

#[test]
fn settings_window_goldens() {
    let desktop =
        json!({"textSize": 14, "frameSheen": false, "monoFont": "Fira Code", "dnd": true});
    for (name, page, search, scale) in [
        ("settings-appearance-1", "appearance", "", 1.),
        ("settings-colors-1", "colors", "", 1.),
        ("settings-appearance-1.5", "appearance", "", 1.5),
        ("settings-notifications-1", "notifications", "", 1.),
        ("settings-search-1", "appearance", "font", 1.),
        ("settings-panels-1", "panels", "", 1.),
        ("settings-panels-top-bar-1", "top-bar", "", 1.),
        (
            "settings-windows-workspaces-1",
            "windows-workspaces",
            "",
            1.,
        ),
        (
            "settings-date-time-language-1",
            "date-time-language",
            "",
            1.,
        ),
        ("settings-lock-login-1", "lock-login", "", 1.),
        ("settings-launcher-1", "launcher", "", 1.),
        ("settings-apps-1", "apps", "", 1.),
        ("settings-dashboard-1", "panels/dashboard", "", 1.),
    ] {
        let (settings, _) = fixture(desktop.clone());
        let mut model = settings.project(&stores(page, search));
        if page == "colors" {
            focus_setting(&mut model, "colors.palette.automatic");
        }
        // Goldens show the enabled look a connected daemon gives.
        model.insert("settings.writable".into(), Value::Bool(true));
        model.insert("settings.search".into(), Value::Text(search.into()));
        let mut h = harness(model, 960, 640, scale);
        golden(name, &mut h);
    }
    let (settings, _) = fixture_with(
        json!({}),
        &[(
            "settings.store.profile",
            doc(
                "profile",
                1,
                json!({"startup":[
                    {"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]},
                    {"label":"Files","workspace":1,"argv":["files"],"classes":["Files"]}
                ]}),
            ),
        )],
    );
    let settings = settings.with_startup_choices(&[
        (
            "Browser",
            json!({"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]}),
        ),
        (
            "Files",
            json!({"label":"Files","workspace":1,"argv":["files"],"classes":["Files"]}),
        ),
    ]);
    let mut model = settings.project(&stores("apps", ""));
    focus_setting(&mut model, "apps.startup.startup");
    model.insert("settings.writable".into(), Value::Bool(true));
    let mut h = harness(model, 960, 640, 1.);
    golden("settings-apps-startup-chooser-1", &mut h);

    let (settings, _) = fixture(json!({}));
    let settings = settings.with_lock_wallpapers(&[
        ("/wallpapers/night.jpg", "Night sky"),
        ("/wallpapers/forest.mp4", "Forest motion"),
    ]);
    let mut model = settings.project(&stores("lock-login", ""));
    focus_setting(&mut model, "wallpaper.motion.lockWallpaper");
    model.insert("settings.writable".into(), Value::Bool(true));
    let mut h = harness(model, 960, 640, 1.);
    golden("settings-wallpaper-lock-chooser-1", &mut h);
}

/// Every row kind of the form kit, including the states a real page rarely shows
/// together: staged apply, editing text, a swatch, a list and disabled controls.
#[test]
fn form_kit_gallery_golden() {
    let body = vec![
        json!({"id":"t1","kind":"toggle","label":"Toggle on","description":"A switch","enabled":true,"checked":true}),
        json!({"id":"t2","kind":"toggle","label":"Needs apply","description":"Pending value","enabled":true,"checked":true,"staged":true,"apply":true}),
        json!({"id":"c1","kind":"choice","label":"Segmented choice","description":"","enabled":true,
            "options":[{"id":"c1|0","label":"One","selected":false},{"id":"c1|1","label":"Two","selected":true},{"id":"c1|2","label":"Three","selected":false}]}),
        json!({"id":"d2","kind":"select","label":"Drop-down","description":"A select, closed","enabled":true,"text":"Two",
            "options":[{"id":"d2|0","label":"One","selected":false},{"id":"d2|1","label":"Two","selected":true}]}),
        json!({"id":"n1","kind":"number","label":"Number","description":"Stepper with a unit","enabled":true,"number":12,"text":"12","unit":"px","step":1,"min":0,"max":30,"at_min":false,"at_max":false}),
        json!({"id":"x1","kind":"text","label":"Text","description":"","enabled":true,"text":"Fira Code","editing":false}),
        json!({"id":"x2","kind":"text","label":"Colour","description":"Swatch","enabled":true,"text":"#7aa2f7","swatch":[122,162,247,255],"editing":false}),
        json!({"id":"x3","kind":"text","label":"Editing","description":"","enabled":true,"text":"x","editing":true}),
        json!({"id":"l1","kind":"list","label":"List","enabled":true,"editing":false,"items":[{"id":"l1|rm:0","label":"first"},{"id":"l1|rm:1","label":"second"}]}),
        json!({"id":"d1","kind":"toggle","label":"Disabled toggle","description":"","enabled":false,"checked":false}),
        json!({"id":"h1","kind":"help","label":"Help text under the controls."}),
        json!({"id":"h2","kind":"help","label":"Quiet: unavailable","title":"Quiet setting","description":"What it does","note":"Not available here"}),
    ];
    let rows = vec![
        json!({"id":"s1","kind":"section","label":"Controls","description":"One of every row kind","rows":body}),
    ];
    let model = BTreeMap::from([
        (
            "settings.nav".into(),
            Value::list(vec![
                json!({"id":"group:x","kind":"group","label":"Group","icon":"","selected":false}),
                json!({"id":"a","kind":"page","label":"Page","icon":"palette","selected":true}),
            ]),
        ),
        ("settings.items".into(), Value::list(rows)),
        ("settings.title".into(), Value::Text("Kit gallery".into())),
        (
            "settings.description".into(),
            Value::Text("Every form kit row".into()),
        ),
        ("settings.writable".into(), Value::Bool(true)),
    ]);
    let mut h = harness(model, 960, 900, 1.);
    golden("settings-kit-1", &mut h);
}

/// B0094: the drop-down open (the list under its field, the chosen option filled) and the searchable one with its
/// filter line, no match and a cut-off tail.
#[test]
fn select_rows_open_their_list_under_the_field() {
    let option = |id: &str, label: &str, selected: bool| json!({"id": id, "label": label, "selected": selected, "enabled": true});
    let long: Vec<Json> = (0..12)
        .map(|i| {
            option(
                &format!("m|{i}"),
                &format!("{}x{}@60.000Hz", 640 + i * 160, 360 + i * 90),
                i == 2,
            )
        })
        .collect();
    let body = vec![
        json!({"id":"a1","kind":"select","label":"Scale","description":"","enabled":true,"text":"125%",
            "options":[option("a1|0","100%",false),option("a1|1","125%",true),option("a1|2","150%",false)]}),
        json!({"id":"a2","kind":"select","label":"Resolution and refresh rate","description":"","enabled":true,"wide":true,
            "text":"960x540@60.000Hz","options":long,"filter":"Filter modes","more":"4 more, type to filter"}),
    ];
    let rows =
        vec![json!({"id":"s1","kind":"section","label":"Display","description":"","rows":body})];
    let model = |open: &str| {
        BTreeMap::from([
            (
                "settings.nav".into(),
                Value::list(vec![
                    json!({"id":"a","kind":"page","label":"Page","icon":"palette","selected":true}),
                ]),
            ),
            ("settings.items".into(), Value::list(rows.clone())),
            ("settings.title".into(), Value::Text("Displays".into())),
            ("settings.writable".into(), Value::Bool(true)),
            ("settings.select".into(), Value::Text(open.into())),
        ])
    };
    let mut h = harness(model("a1"), 960, 640, 1.);
    golden("settings-select-open-1", &mut h);
    let mut h = harness(model("a2"), 960, 760, 1.);
    golden("settings-select-search-1", &mut h);
}

/// Typing in the search field rebuilds the filtered list each key. Budget 8 ms per key
/// (release); a debug build is several times slower, so it only guards against a blow-up.
#[test]
fn typing_in_the_search_field_is_fast() {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let cold = crate::sound::fallback(colors.get("surface").unwrap());
    let session =
        bead::ui::Session::new(root(), "settings/main.luau".into(), palette, colors, cold);
    let mut runtime = crate::reload::Runtime::new(session)
        .with_settings(None, &root())
        .unwrap();
    runtime.services(Box::new(|_| {}));
    runtime.viewport(960, 640);
    runtime
        .stage(UiEvent::Reload)
        .unwrap()
        .expect("settings view loads");
    runtime.commit();
    let node = runtime
        .session
        .view_nodes()
        .iter()
        .find(|n| n.id.ends_with("search"))
        .expect("search field")
        .draw
        .clone();
    let rect = bead::ui::rect(&node);
    runtime
        .stage(UiEvent::Click {
            x: rect.x + 4.,
            y: rect.y + rect.h / 2.,
        })
        .unwrap();
    runtime.commit();
    let mut times = Vec::new();
    for ch in "keyboard layout".chars() {
        let started = std::time::Instant::now();
        runtime
            .stage(UiEvent::Key {
                text: ch.to_string(),
                backspace: false,
            })
            .unwrap();
        runtime.commit();
        times.push(started.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    let (p50, max) = (times[times.len() / 2], times[times.len() - 1]);
    println!(
        "SETTINGS_TYPING p50_ms={p50:.2} max_ms={max:.2} debug={}",
        cfg!(debug_assertions)
    );
    let budget = if cfg!(debug_assertions) { 80. } else { 8. };
    assert!(
        p50 <= budget && max <= budget * 2.,
        "p50 {p50:.2} max {max:.2} ms"
    );
    assert!(matches!(
        runtime.session.stores.get("settings.search"),
        Some(Value::Text(t)) if t == "keyboard layout"
    ));
}

/// Esc in the Settings window closes an open drop-down; with nothing left to cancel it does nothing
/// (it fell through to the edit keys and logged `unsupported input command`).
#[test]
fn escape_in_settings_closes_a_drop_down_then_does_nothing() {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let cold = crate::sound::fallback(colors.get("surface").unwrap());
    let session =
        bead::ui::Session::new(root(), "settings/main.luau".into(), palette, colors, cold);
    let mut runtime = crate::reload::Runtime::new(session)
        .with_settings(None, &root())
        .unwrap();
    runtime.services(Box::new(|_| {}));
    runtime.viewport(960, 640);
    runtime
        .stage(UiEvent::Reload)
        .unwrap()
        .expect("settings view loads");
    runtime.commit();
    let escape = || UiEvent::Command {
        command: "escape".into(),
        shift: false,
    };
    if let Some(scene) = runtime
        .session
        .update(BTreeMap::from([(
            "settings.select".into(),
            Value::Text("a1".into()),
        )]))
        .unwrap()
    {
        runtime.session.commit(scene);
    }
    runtime.stage(escape()).expect("Esc closes the drop-down");
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("settings.select"),
        Some(&Value::Text(String::new()))
    );
    runtime
        .stage(escape())
        .expect("Esc with nothing to cancel is not an error");
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("settings.select"),
        Some(&Value::Text(String::new()))
    );
    // Ctrl+K arrives as "find": the search field takes the focus.
    let find = UiEvent::Command {
        command: "find".into(),
        shift: false,
    };
    runtime.stage(find).expect("Ctrl+K is handled");
    runtime.commit();
    assert!(matches!(
        runtime.session.stores.get("bead.focused"),
        Some(Value::Text(id)) if id.ends_with(".sidebar.search")
    ));
}
