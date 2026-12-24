// SPDX-License-Identifier: GPL-3.0-only
//! B0063: capability conditions, the custom sections' rows over fixed topics, and their calls
//! over a fake daemon (exact method names and parameter shapes of the published contracts).
use super::settings::*;
use crate::nacre_source::{CallWake, Client, Config};
use bead::core::{Stores, Value, source::Source};
use nacre_protocol::{Capability, ErrorCode, Failure, Message, Reply, framing};
use serde_json::{Value as Json, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::BufReader, net::UnixListener, sync::mpsc};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
fn stores(page: &str) -> Stores {
    Stores::default()
        .reconcile(&BTreeMap::from([
            ("settings.page".into(), Value::Text(page.into())),
            ("settings.search".into(), Value::Text(String::new())),
        ]))
        .unwrap()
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
fn nav_ids(model: &BTreeMap<String, Value>) -> Vec<String> {
    match &model["settings.nav"] {
        Value::List(rows) => rows
            .iter()
            .filter_map(|r| r["id"].as_str().map(String::from))
            .collect(),
        other => panic!("{other:?}"),
    }
}
fn row<'a>(rows: &'a [Json], id: &str) -> &'a Json {
    rows.iter().find(|r| r["id"] == id).unwrap_or_else(|| {
        panic!(
            "{id} missing in {:?}",
            rows.iter().map(|r| &r["id"]).collect::<Vec<_>>()
        )
    })
}
fn wake() -> CallWake {
    Arc::new(|| {})
}
fn health() -> Json {
    json!({"available": true, "stale": false})
}
fn store(id: &str, rev: u64, data: Json) -> Json {
    json!({"store": id, "rev": rev, "exists": true, "data": data, "dirty": false})
}

// ---- fake daemon ---------------------------------------------------------------------------

struct Lab {
    dir: std::path::PathBuf,
    client: Client,
    calls: mpsc::UnboundedReceiver<(String, Json)>,
    fail: Arc<Mutex<BTreeMap<String, ErrorCode>>>,
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Lab {
    /// Drain preceding client commands through a reply on the same socket.
    async fn barrier(&self) {
        self.client
            .call("daemon.status".into(), json!({}), Duration::from_secs(30))
            .await
            .expect("fake daemon barrier");
    }
    /// The next call the daemon saw: `(method, params)`.
    async fn call(&mut self) -> (String, Json) {
        tokio::time::timeout(Duration::from_secs(5), self.calls.recv())
            .await
            .expect("a call")
            .unwrap()
    }
    fn quiet(&mut self) -> bool {
        self.calls.try_recv().is_err()
    }
}
async fn lab(topics: Vec<(&str, Json)>, methods: &[&str]) -> Lab {
    use std::os::unix::fs::PermissionsExt;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "pages-lab-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (calls_tx, calls) = mpsc::unbounded_channel();
    let fail: Arc<Mutex<BTreeMap<String, ErrorCode>>> = Default::default();
    let failing = fail.clone();
    let published: BTreeMap<String, Json> = topics
        .into_iter()
        .map(|(n, d)| (n.to_string(), d))
        .collect();
    let advertised: Vec<String> = methods.iter().map(|m| m.to_string()).collect();
    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        let Ok(Some(Message::Hello { .. })) = reader.next().await else {
            return;
        };
        let mut methods = nacre_protocol::core_methods();
        for m in &advertised {
            methods.insert(
                m.clone(),
                nacre_protocol::Method {
                    v: 1,
                    class: Capability::Desktop,
                    timeout: 3000,
                    params: json!({"type": "object"}),
                    result: json!({}),
                },
            );
        }
        let registry_methods = methods.clone();
        let registry_topics = published.keys().cloned().collect::<Vec<_>>();
        framing::write(
            &mut writer,
            &Message::Welcome {
                proto: 1,
                min: 1,
                boot: "pages-boot".into(),
                topics: published.keys().map(|n| (n.clone(), 1)).collect(),
                methods,
                frame_ms: None,
            },
        )
        .await
        .unwrap();
        while let Ok(Some(message)) = reader.next().await {
            match message {
                Message::Sub { topics } => {
                    for topic in topics {
                        let data = published.get(&topic).cloned().unwrap_or(json!({}));
                        framing::write(
                            &mut writer,
                            &Message::Snap {
                                topic,
                                seq: 0,
                                data,
                            },
                        )
                        .await
                        .unwrap();
                    }
                }
                Message::Call { id, m, p, .. } => {
                    // `dev_wait` never finishes pairing: its prompt stays open.
                    let waits = m == "bluetooth.pair" && p["device"] == "dev_wait";
                    if m != "daemon.status" {
                        let _ = calls_tx.send((m.clone(), p));
                    }
                    if waits {
                        continue;
                    }
                    let code = failing.lock().unwrap().get(&m).cloned();
                    let reply = match code {
                        Some(code) => Reply::Err {
                            err: Failure::new(code, "refused", false),
                        },
                        None if m == "time.zones" => Reply::Ok {
                            ok: json!({"zones": ["Africa/Cairo", "America/New_York", "Europe/Oslo", "Europe/Paris"]}),
                        },
                        None if m == "colors.targets" => Reply::Ok {
                            ok: json!({"targets": [
                                {"id": "gtk3", "label": "GTK 3", "status": "current"},
                                {"id": "gtk4", "label": "GTK 4", "status": "tool-missing"},
                                {"id": "kitty", "label": "Kitty", "status": "not-published"},
                                {"id": "qt", "label": "Qt", "status": "paused"},
                                {"id": "chromium", "label": "Chromium", "status": "tool-missing"}]}),
                        },
                        None if m == "system.status" => Reply::Ok { ok: status() },
                        None if m == "daemon.status" => Reply::Ok {
                            ok: json!({"boot":"pages-boot","topics":registry_topics,"methods":registry_methods}),
                        },
                        None if m == "wallpaper.catalogue" => Reply::Ok {
                            ok: {
                                let id = published
                                    .get("wallpaper.active")
                                    .and_then(|active| active["current"]["path"].as_str())
                                    .unwrap_or("/wallpapers/photo-4k.jpg");
                                json!({"entries": [{"id":id, "kind":"image",
                                "animated":false, "title":"Photo", "thumbnail":"/cache/nacre/wallpaper-media/photo.jpg",
                                "preview":"", "active":true}]})
                            },
                        },
                        None => Reply::Ok {
                            ok: json!({"changed": true}),
                        },
                    };
                    framing::write(&mut writer, &Message::Ret { id, reply })
                        .await
                        .unwrap();
                }
                _ => {}
            }
        }
    });
    let client = Client::start(Config::new(socket, vec![])).unwrap();
    for _ in 0..500 {
        if client.snapshot().connected && client.status().boot.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Lab {
        dir,
        client,
        calls,
        fail,
    }
}
/// Project until `done` holds (the topics arrive asynchronously).
async fn until(
    settings: &Settings,
    at: &Stores,
    done: impl Fn(&BTreeMap<String, Value>) -> bool,
) -> BTreeMap<String, Value> {
    let mut model = settings.project(at);
    for _ in 0..500 {
        if done(&model) {
            return model;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        model = settings.project(at);
    }
    panic!(
        "never reached: {:?}",
        items(&model).iter().map(|r| &r["id"]).collect::<Vec<_>>()
    );
}
fn has(id: &'static str) -> impl Fn(&BTreeMap<String, Value>) -> bool {
    move |m| items(m).iter().any(|r| r["id"] == id)
}
fn option_args(row: &Json) -> Vec<String> {
    option_args_of(&row["options"])
}
fn option_args_of(options: &Json) -> Vec<String> {
    options
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect()
}

/// A `system.status` reply (N0051 C6).
fn status() -> Json {
    json!({"checked": "2026-10-23T20:00:00Z", "release": "0123456789abcdef0123",
        "services": {"nacre-shell.service": "active", "nacre-brain.service": "failed"},
        "failed_services": ["nacre-brain.service"], "config_errors": "",
        "drift": ["~/.config/niri/config.kdl", "~/.config/kitty/kitty.conf"],
        "brain_sync": "synced 5 min ago", "performance": {"label": "idle", "cpu_core_percent": 1.4, "memory_mib": 41.0},
        "session_event": "login", "updates_age_seconds": 7200,
        "aur_review": {"mode": "required", "source": "registered-profile-setting", "profile": "default"}})
}
fn desktop() -> Json {
    store(
        "desktop",
        7,
        json!({"preset": "focused", "lockMedia": false}),
    )
}
fn caps(flags: Json) -> Json {
    json!({"health": health(), "flags": flags})
}

#[tokio::test(flavor = "current_thread")]
async fn current_scene_uses_bounded_catalogue_thumbnail_for_large_original() {
    let dir = std::env::temp_dir().join(format!("settings-wallpaper-large-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let original = dir.join("photo-4k.jpg");
    image::DynamicImage::new_rgb8(1601, 1001)
        .save(&original)
        .unwrap();
    let original = original.to_string_lossy().into_owned();
    let mut l = lab(
        vec![(
            "wallpaper.active",
            json!({"available":true,"stale":false,"revision":1,
                "current":{"path":original,"motion":null},"outputs":{}}),
        )],
        &["wallpaper.catalogue", "ui.dispatch"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    settings.subscribe(wake());
    let at = stores("wallpaper");
    let model = until(&settings, &at, |model| {
        items(model).iter().any(|item| {
            item["id"] == "wallpaper-scene"
                && item["preview"] == "wallpaper:current:/cache/nacre/wallpaper-media/photo.jpg"
        })
    })
    .await;
    let mut hydrated = false;
    for _ in 0..3 {
        let call = l.call().await;
        assert_eq!(call.0, "wallpaper.catalogue");
        if call.1["ids"] == json!([original]) {
            hydrated = true;
            break;
        }
        assert_eq!(
            call.1,
            json!({"ids": []}),
            "only the lock picker metadata query may precede thumbnail hydration"
        );
    }
    assert!(
        hydrated,
        "the current scene must request only its selected wallpaper thumbnail"
    );
    let model_items = items(&model);
    let scene = row(&model_items, "wallpaper-scene");
    assert_eq!(scene["name"], "photo-4k.jpg");
    assert_eq!(scene["scene_kind"], "Still");
    assert_eq!(
        scene["preview"],
        "wallpaper:current:/cache/nacre/wallpaper-media/photo.jpg"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn current_scene_attaches_bounded_catalogue_thumbnail_bytes() {
    use bead::render::{ImageFit, Primitive, Rect, Scene};
    let dir = std::env::temp_dir().join(format!("settings-wallpaper-thumb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let thumbnail = dir.join("photo.jpg");
    image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8, y as u8, 80]))
        .save(&thumbnail)
        .unwrap();
    let settings = Settings::new(None, &root()).unwrap();
    let scene_with_preview = || Scene {
        primitives: vec![Primitive::Image {
            bake_size: None,
            blur: 0.,
            fit: ImageFit::Cover,
            clip_polygon: None,
            radius: 0.,
            tint: None,
            opacity: 1.,
            rect: Rect::new(0., 0., 320., 180.),
            path: format!("@icon:wallpaper:current:{}", thumbnail.display()).into(),
        }],
        ..Scene::empty(320., 180.)
    };
    let mut scene = scene_with_preview();
    settings.attach_images(&mut scene);
    assert!(scene.asset_data.contains_key(&thumbnail));
    assert!(matches!(
        &scene.primitives[0],
        Primitive::Image { path, .. } if path == &thumbnail
    ));
    std::fs::remove_file(&thumbnail).unwrap();
    let mut closed = scene_with_preview();
    closed.primitives.clear();
    settings.attach_images(&mut closed);
    let mut reopened = scene_with_preview();
    settings.attach_images(&mut reopened);
    assert!(reopened.primitives.is_empty());
    drop(scene);
    drop(closed);
    drop(reopened);
    drop(settings);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- weather location (B0083) ---------------------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn weather_location_is_a_city_field_with_a_hint_and_no_automatic_lookup() {
    let l = lab(
        vec![("settings.store.desktop", store("desktop", 7, json!({})))],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("date-time-language");
    let city = "date-time-language.locale.weatherLocation";
    let model = until(&settings, &at, |m| {
        m["settings.writable"] == Value::Bool(true) && items(m).iter().any(|r| r["id"] == city)
    })
    .await;
    let rows = items(&model);
    assert_eq!(row(&rows, city)["kind"], "text");
    assert_eq!(
        row(&rows, city)["description"],
        "Set a city to show weather."
    );
    // No consent switch and no wording about locating by IP address.
    assert!(
        rows.iter()
            .all(|r| !r.to_string().contains("weatherIpLookup"))
    );
    assert!(
        rows.iter()
            .all(|r| !r.to_string().to_lowercase().contains("ipinfo"))
    );
    assert_eq!(
        row(&rows, "date-time-language.locale.weatherFahrenheit")["kind"],
        "toggle"
    );
}

// ---- capabilities ---------------------------------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn capability_flags_hide_and_disable_registry_entries() {
    let flags = json!({"input.controls": true, "touchpad": false, "ai": true, "brain": false,
        "niriWorkspaces": true, "niriFixedWorkspaces": false, "desktop.gapsIn": true,
        "desktop.blur": false, "battery": false, "bluetooth": true});
    let l = lab(
        vec![
            ("capabilities", caps(flags)),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("keyboard-mouse");
    // Until the flags arrive everything is shown; wait for the filtered page.
    let model = until(&settings, &at, |m| {
        has("keyboard-mouse.mouse.mouseSpeed")(m) && !has("section:keyboard-mouse.touchpad")(m)
    })
    .await;
    let rows = items(&model);
    // Sections and settings follow `visibleWhen`: the touchpad section needs a touchpad.
    assert!(
        rows.iter()
            .any(|r| r["id"] == "section:keyboard-mouse.mouse")
    );
    assert!(
        rows.iter()
            .all(|r| r["id"] != "section:keyboard-mouse.touchpad")
    );
    // Pages follow it too: no battery (power), AI present, Brain missing, Bluetooth present.
    let nav = nav_ids(&model);
    assert!(!nav.contains(&"power".to_string()));
    assert!(nav.contains(&"bluetooth".to_string()));
    // Add-ons is one page: the old `brain` and `nacre-ai` ids open it, with a section per
    // installed add-on and an install row for a missing one.
    assert!(nav.contains(&"addons".to_string()));
    let addons = until(&settings, &stores("brain"), has("addon.brain")).await;
    assert!(has("section:nacre-ai.assistant")(&addons));
    assert!(!has("section:brain.knowledge")(&addons));
    assert_eq!(settings.page_for("brain"), "addons");
    assert_eq!(settings.page_for("nacre-ai"), "addons");
    let windows = items(
        &until(&settings, &stores("windows-workspaces"), |m| {
            has("windows-workspaces.windows.gapsIn")(m)
                && !has("windows-workspaces.windows.blur")(m)
        })
        .await,
    );
    assert!(
        windows
            .iter()
            .all(|r| r["id"] != "windows-workspaces.windows.blur")
    );
    // `enabledWhen`: the per-monitor action row is visible (workspaces exist) but dimmed.
    let action = row(
        &windows,
        "windows-workspaces.workspaces.monitorWorkspaceActions",
    );
    assert_eq!(action["enabled"], false);
    // Search follows the same flags.
    let found = Stores::default()
        .reconcile(&BTreeMap::from([
            ("settings.page".into(), Value::Text("appearance".into())),
            ("settings.search".into(), Value::Text("touchpad".into())),
        ]))
        .unwrap();
    let hits = items(&settings.project(&found));
    assert!(hits.iter().all(|r| {
        !r["id"]
            .as_str()
            .unwrap()
            .starts_with("setting:keyboard-mouse.touchpad.")
    }));
}

#[tokio::test(flavor = "current_thread")]
async fn without_flags_everything_is_shown_and_missing_flags_are_false() {
    // No capabilities topic: the registry default (show all), like before the topic existed.
    let l = lab(
        vec![("settings.store.desktop", desktop())],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let model = until(
        &settings,
        &stores("windows-workspaces"),
        has("windows-workspaces.windows.blur"),
    )
    .await;
    assert!(nav_ids(&model).contains(&"bluetooth".to_string()));
    assert!(has("section:brain.knowledge")(
        &settings.project(&stores("addons"))
    ));
    drop(settings);
    // A published flag map that does not name a flag means false (QML); `bluetooth` and `battery`
    // are flags of the topic (N0051 C1), never derived from the other topics.
    let l = lab(
        vec![
            ("capabilities", caps(json!({"ai": true, "battery": true, "bluetooth": true}))),
            ("bluetooth", json!({"health": health(), "adapters": {"order": ["hci0"], "items": {"hci0": {"name": "hci0", "powered": true, "discovering": false}}}, "devices": {"order": [], "items": {}}})),
            ("battery", json!({"health": health(), "percentage": 50.0, "charging": false})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    // Until the flags arrive everything is shown; then Brain (not named) is gone from Add-ons.
    let model = until(&settings, &stores("addons"), |m| {
        !has("section:brain.knowledge")(m)
    })
    .await;
    let nav = nav_ids(&model);
    assert!(nav.contains(&"power".to_string()) && nav.contains(&"bluetooth".to_string()));
    assert!(has("section:nacre-ai.assistant")(&model));
}

// ---- store pages: lock and login, privacy, power -------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn lock_login_privacy_and_power_pages_write_the_stores_and_call_the_lock() {
    let mut l = lab(
        vec![
            (
                "capabilities",
                caps(json!({"powerProfiles": true, "powerIdle": true, "packages": true})),
            ),
            ("settings.store.desktop", desktop()),
            ("settings.store.power", store("power", 2, json!({}))),
            // The lock and login wallpaper row lives on this page.
            (
                "settings.store.wallpaper-picker",
                store("wallpaper-picker", 2, json!({})),
            ),
        ],
        &["settings.set", "session.request", "login.install_theme"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("lock-login");
    let model = until(&settings, &at, |m| {
        has("login-theme")(m) && m["settings.writable"] == Value::Bool(true)
    })
    .await;
    let rows = items(&model);
    assert_eq!(row(&rows, "lock-login.widgets.lockMedia")["kind"], "toggle");
    assert_eq!(model["settings.writable"], Value::Bool(true));
    settings.act("set:lock-login.widgets.lockMedia", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store":"desktop","key":["lockMedia"],"value":true,"rev":7})
        )
    );
    // "Lock now" is the session request; the login theme install is its own method.
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let lock = row(&rows, "lock-login.lock-now");
    assert_eq!(lock["options"][0]["id"], "do:lock");
    settings.act("do:lock", "", wake());
    assert_eq!(
        l.call().await,
        ("session.request".into(), json!({"action": "lock"}))
    );
    for _ in 0..200 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:install-login", "", wake());
    assert_eq!(l.call().await, ("login.install_theme".into(), json!({})));
    // The install is not advertised: the row is absent (checked on a daemon without it, below).
    let power = until(&settings, &stores("power"), has("power.profiles.enabled")).await;
    assert_eq!(
        row(&items(&power), "power.profiles.enabled")["kind"],
        "toggle"
    );
    let privacy = items(&settings.project(&stores("privacy")));
    assert!(privacy.iter().any(|r| r["id"] == "privacy.notifications"));
    // Clearing the notification history is an action row that asks again first.
    let clear = row(&privacy, "privacy.notifications");
    assert_eq!(clear["options"][0]["id"], "do:confirm|clear-history");
    drop(settings);
    let l2 = lab(
        vec![("settings.store.desktop", desktop())],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l2.client.clone()), &root()).unwrap();
    let model = until(
        &settings,
        &stores("lock-login"),
        has("lock-login.widgets.lockMedia"),
    )
    .await;
    let rows = items(&model);
    assert!(rows.iter().all(|r| r["id"] != "login-theme"));
    assert_eq!(
        row(&rows, "lock-login.lock-now")["options"][0]["enabled"],
        false
    );
}

// ---- date and time ----------------------------------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn date_time_page_picks_a_zone_sets_ntp_and_says_when_authentication_failed() {
    let mut l = lab(
        vec![
            ("time", json!({"health": health(), "timezone": "Europe/Oslo", "ntp": {"supported": true, "enabled": false}})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "time.zones", "time.set_timezone", "time.set_ntp"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("date-time-language");
    let model = until(&settings, &at, |m| {
        items(m).iter().any(|r| {
            r["id"] == "time.picker" && r["items"].as_array().is_some_and(|i| i.len() == 4)
        })
    })
    .await;
    assert_eq!(l.call().await, ("time.zones".into(), json!({})));
    let rows = items(&model);
    assert_eq!(row(&rows, "time.zone")["value"], "Europe/Oslo");
    assert_eq!(
        option_args(row(&rows, "time.clock")),
        ["do:clock|12-hour", "do:clock|24-hour"]
    );
    assert_eq!(row(&rows, "time.clock")["options"][1]["selected"], true);
    // Filtering narrows the list; the current zone is the selection until another is picked.
    let typed = stores("date-time-language")
        .reconcile(&BTreeMap::from([(
            "settings.pick.text".into(),
            Value::Text("par".into()),
        )]))
        .unwrap();
    let filtered = items(&settings.project(&typed));
    let picker = row(&filtered, "time.picker");
    assert_eq!(picker["items"].as_array().unwrap().len(), 1);
    assert_eq!(picker["items"][0]["id"], "do:zone-pick|Europe/Paris");
    assert_eq!(row(&filtered, "time.set")["enabled"], false);
    settings.act("do:zone-pick|Europe/Paris", "", wake());
    let rows = items(&settings.project(&typed));
    assert_eq!(row(&rows, "time.set")["enabled"], true);
    // A zone the daemon did not list is never picked.
    settings.act("do:zone-pick|Mars/Base", "", wake());
    settings.act("do:zone-set", "", wake());
    assert_eq!(
        l.call().await,
        ("time.set_timezone".into(), json!({"zone": "Europe/Paris"}))
    );
    // A refused prompt (or a missing agent) is `permission_denied`, said plainly.
    l.fail
        .lock()
        .unwrap()
        .insert("time.set_ntp".into(), ErrorCode::PermissionDenied);
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:ntp|on", "", wake());
    assert_eq!(
        l.call().await,
        ("time.set_ntp".into(), json!({"enabled": true}))
    );
    let mut message = String::new();
    for _ in 0..500 {
        let model = settings.project(&at);
        if let Value::Text(text) = &model["settings.message"]
            && !text.is_empty()
        {
            message = text.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(message.contains("Authentication was refused"), "{message}");
    // 12/24 h is the desktop store key, written with the revision fence.
    settings.act("do:clock|12-hour", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store":"desktop","key":["clockFormat"],"value":"12-hour","rev":7})
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn theme_targets_show_their_status_and_retheme_through_set_target() {
    let mut l = lab(
        vec![(
            "settings.store.colors",
            store(
                "colors",
                3,
                json!({"appThemes": {"gtk3": true, "gtk4": false}}),
            ),
        )],
        &["settings.set", "colors.targets", "colors.set_target"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("colors/app-theming");
    let model = until(&settings, &at, |m| {
        items(m).iter().any(|r| {
            r["id"] == "colors/app-theming.targets.gtk4" && r["tag"] == "Tool not installed"
        })
    })
    .await;
    assert_eq!(l.call().await, ("colors.targets".into(), json!({})));
    let rows = items(&model);
    // A switch per app: on offers off, with the published status as its tag.
    let gtk3 = row(&rows, "colors/app-theming.targets.gtk3");
    assert_eq!(
        (&gtk3["kind"], &gtk3["checked"], &gtk3["action"]),
        (
            &json!("toggle"),
            &json!(true),
            &json!("do:app-theme|gtk3|off")
        )
    );
    let gtk4 = row(&rows, "colors/app-theming.targets.gtk4");
    assert_eq!(
        (&gtk4["checked"], &gtk4["action"]),
        (&json!(false), &json!("do:app-theme|gtk4|on"))
    );
    // The four statuses the publisher writes, each with its own text.
    let say = |id: &str| row(&rows, id)["tag"].as_str().unwrap().to_string();
    let texts = [
        say("colors/app-theming.targets.gtk3"),
        say("colors/app-theming.targets.gtk4"),
    ];
    assert_ne!(texts[0], texts[1]);
    // Switching a target on is the re-theming call, not a store write; the list is read again.
    settings.act("do:app-theme|gtk4|on", "", wake());
    assert_eq!(
        l.call().await,
        (
            "colors.set_target".into(),
            json!({"id": "gtk4", "enabled": true})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(l.call().await.0, "colors.targets");
    // An id the daemon did not list never becomes a call.
    settings.act("do:app-theme|nope|on", "", wake());
    settings.act("do:app-theme|gtk3|maybe", "", wake());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(l.quiet());
    // A refused change is said.
    l.fail
        .lock()
        .unwrap()
        .insert("colors.set_target".into(), ErrorCode::Busy);
    settings.act("do:app-theme|gtk3|off", "", wake());
    assert_eq!(l.call().await.0, "colors.set_target");
}

/// A target's tag sits beside its switch while it leaves the title the 128 px under which the kit stacks a
/// description; in a narrower window it goes under the title, which takes the room up to the switch.
#[tokio::test(flavor = "current_thread")]
async fn a_theme_targets_tag_leaves_its_title_room() {
    use super::settings_tests::harness;
    let l = lab(
        vec![(
            "settings.store.colors",
            store("colors", 3, json!({"appThemes": {"chromium": true}})),
        )],
        &["settings.set", "colors.targets", "colors.set_target"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let model = until(&settings, &stores("colors/app-theming"), |m| {
        items(m).iter().any(|r| {
            r["id"] == "colors/app-theming.targets.chromium" && r["tag"] == "Tool not installed"
        })
    })
    .await;
    let title = "Chrome, Brave & Chromium";
    for width in [544, 640, 960] {
        let texts = drawn_texts(&mut harness(model.clone(), width, 3000, 1.));
        // The title whole or cut with "…" (the longest such text: other rows' titles may be cut to a letter).
        let (text, rect, ..) = texts
            .iter()
            .filter(|(text, ..)| {
                text.strip_suffix('…').map_or(text == title, |cut| {
                    !cut.is_empty() && title.starts_with(cut)
                })
            })
            .max_by_key(|(text, ..)| text.len())
            .unwrap_or_else(|| panic!("{width} px: the title is not drawn"));
        // Its row's tag (the nearest; the other one is GTK 4's, rows away), inside the window, beside the title
        // and its switch at 960 px and under the title in the narrow windows.
        let tag = texts
            .iter()
            .filter(|(text, ..)| text == "Tool not installed")
            .min_by(|(_, a, ..), (_, b, ..)| (a.y - rect.y).abs().total_cmp(&(b.y - rect.y).abs()))
            .unwrap_or_else(|| panic!("{width} px: no tag"))
            .1;
        let under = tag.y >= rect.y + rect.h && tag.x < rect.x + rect.w;
        assert!(
            rect.w >= 128. && tag.x + tag.w <= width as f32 && under == (width != 960),
            "{width} px: {text:?} in {} px at ({}, {}), the tag at ({}, {})",
            rect.w,
            rect.x,
            rect.y,
            tag.x,
            tag.y
        );
    }
}

/// F11: a refused save says the daemon's own reason under the row that changed.
#[tokio::test(flavor = "current_thread")]
async fn a_refused_save_shows_the_daemons_reason_on_its_row() {
    let mut l = lab(
        vec![(
            "settings.store.desktop",
            store("desktop", 3, json!({"dnd": false})),
        )],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("notifications");
    until(&settings, &at, |m| {
        m["settings.writable"] == Value::Bool(true)
    })
    .await;
    l.fail
        .lock()
        .unwrap()
        .insert("settings.set".into(), ErrorCode::Validation);
    settings.act("set:notifications.delivery.dnd", "", wake());
    assert_eq!(l.call().await.0, "settings.set");
    let model = until(&settings, &at, |m| {
        items(m).iter().any(|r| r["error"] == "refused")
    })
    .await;
    assert_eq!(
        row(&items(&model), "notifications.delivery.dnd")["error"],
        "refused"
    );
    assert_eq!(model["settings.message"], Value::Text(String::new()));
    // Another page has no such row: the reason is the page message, and leaving clears it.
    let elsewhere = settings.project(&stores("appearance"));
    assert_eq!(elsewhere["settings.message"], Value::Text("refused".into()));
}

// ---- notifications history and workflows --------------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn notification_history_lists_the_window_and_clears_after_a_second_press() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let notice = |summary: &str| {
        json!({"app_name": "Mail", "summary": summary, "body": "Hello there", "created_ms": now - 5 * 60_000,
            "urgency": "normal", "resident": false, "transient": false, "actions": {"order": [], "items": {}}})
    };
    let mut l = lab(
        vec![
            ("notifications", json!({"health": health(), "do_not_disturb": false,
                "active": {"order": [], "items": {}},
                "history": {"order": ["b", "a"], "items": {"a": notice("Older"), "b": notice("Newest")}},
                "history_count": 2, "history_more": false})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "notifications.clear"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("notifications");
    let model = until(&settings, &at, has("history:b")).await;
    let rows = items(&model);
    let ids: Vec<&str> = rows
        .iter()
        .filter_map(|r| r["id"].as_str())
        .filter(|i| i.starts_with("history:"))
        .collect();
    assert_eq!(ids, ["history:b", "history:a"], "newest first");
    assert_eq!(row(&rows, "history:b")["label"], "Newest");
    assert_eq!(row(&rows, "history:b")["value"], "5 min ago");
    assert_eq!(
        row(&rows, "history.clear")["label"],
        "2 saved notifications"
    );
    settings.act("do:clear-history", "", wake());
    assert!(l.quiet(), "clearing needs the confirming press first");
    settings.act("do:confirm|clear-history", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(
        row(&rows, "history.clear")["options"][0]["id"],
        "do:clear-history"
    );
    settings.act("do:clear-history", "", wake());
    assert_eq!(
        l.call().await,
        ("notifications.clear".into(), json!({"scope": "history"}))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn workflows_page_sends_the_controller_arguments() {
    let mut l = lab(
        vec![
            (
                "settings.desktop",
                json!({"data": {"preset": "music"}, "message": "Saved"}),
            ),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "settings.desktop"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("windows-workspaces/workflows");
    let model = until(&settings, &at, has("workflow.message")).await;
    let rows = items(&model);
    let presets = row(&rows, "workflow.presets");
    assert_eq!(presets["options"].as_array().unwrap().len(), 7);
    assert_eq!(
        presets["options"][5]["selected"], true,
        "music is the current preset"
    );
    settings.act("do:preset|focused", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.desktop".into(),
            json!({"arguments": ["preset", "focused"], "rev": 7})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:role|Mail", "", wake());
    settings.act("do:role|Browser", "", wake());
    settings.act("do:role|Nope", "", wake());
    settings.act("do:save-workflow", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.desktop".into(),
            json!({"arguments": ["save-workflow", "music", "[\"Mail\",\"Browser\"]"], "rev": 7})
        )
    );
}

// ---- sound, network, Bluetooth ------------------------------------------------------------------

#[tokio::test(flavor = "current_thread")]
async fn sound_page_sets_levels_mute_and_default_by_the_published_shape() {
    let node = |name: &str, kind: &str, volume: f64, muted: bool| json!({"name": name, "kind": kind, "volume": volume, "muted": muted, "ready": true});
    let mut l = lab(
        vec![
            (
                "audio",
                json!({"health": health(), "default_output": "out", "default_input": "in",
                "nodes": {"order": ["out", "hdmi", "in", "app"], "items": {
                    "out": node("Speakers", "output", 0.125, false),
                    "hdmi": node("Monitor", "output", 0.5, true),
                    "in": node("Mic", "input", 1.0, false),
                    "app": node("Player", "playback", 0.5, false)}}}),
            ),
            ("settings.store.desktop", desktop()),
        ],
        &[
            "settings.set",
            "audio.set_volume",
            "audio.set_mute",
            "audio.set_default",
        ],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("sound");
    let model = until(&settings, &at, has("node:out")).await;
    let rows = items(&model);
    assert_eq!(
        row(&rows, "node:out")["slider"]["value"],
        50.0,
        "perceptual: cube root of 0.125"
    );
    // Output, Input and Application audio are a card each; the default device has the radio mark.
    let cards: Vec<Json> = nested_items(&model)
        .iter()
        .map(|c| c["label"].clone())
        .collect();
    assert_eq!(cards, ["Output", "Input", "Application audio", ""]);
    assert_eq!(row(&rows, "node:out")["mark"]["on"], true, "default output");
    let other = &row(&rows, "node:hdmi")["mark"];
    assert_eq!(
        (&other["on"], &other["id"], &other["enabled"]),
        (&json!(false), &json!("do:default|hdmi"), &json!(true))
    );
    assert_eq!(row(&rows, "node:hdmi")["buttons"][0]["icon"], "volume_off");
    assert!(
        row(&rows, "node:app")["mark"].is_null(),
        "streams are never the default"
    );
    // No measured level, no meter: the lab publishes no `audio.peak`.
    assert!(row(&rows, "node:in")["meter"].is_null());
    // The default output is addressed as the sink; another node by its name; the slider is cubic.
    settings.act("do:vol|out|60", "", wake());
    assert_eq!(l.call().await.1, json!({"target": "sink", "value": 0.216}));
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:mute|hdmi", "", wake());
    assert_eq!(
        l.call().await,
        (
            "audio.set_mute".into(),
            json!({"target": "node", "node": "hdmi", "muted": false})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:default|hdmi", "", wake());
    assert_eq!(
        l.call().await,
        ("audio.set_default".into(), json!({"node": "hdmi"}))
    );
    // A name that cannot be a PipeWire node name never reaches the wire.
    settings.act("do:vol|a b;rm|10", "", wake());
    assert!(l.quiet());
}

/// VM rig 2026-12-07 (cases 3, 7 and 10): the page asks for a scan when it opens, lists a network
/// with two radios once, and a refused password asks again under that network.
#[tokio::test(flavor = "current_thread")]
async fn network_page_scans_lists_a_network_once_and_asks_again_after_a_refused_password() {
    let home = json!({"device": "wlan0", "name": "Home", "strength": 70, "secured": true, "active": false});
    let mut l = lab(
        vec![
            ("network", json!({"health": {"available": true, "stale": false, "error":
                    {"code": "unavailable", "message": "Network authentication required or cancelled", "retry": true}},
                "wireless_enabled": true,
                "devices": {"order": ["wlan0"], "items": {"wlan0": {"name": "wlan0", "kind": "wifi", "connected": false}}},
                "access_points": {"order": ["home", "home5"], "items": {"home": home.clone(), "home5": home}},
                "connections": {"order": [], "items": {}}})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "network.connect", "network.scan"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("network");
    let rows = items(&until(&settings, &at, has("ap:home")).await);
    assert!(
        rows.iter().all(|r| r["id"] != "ap:home5"),
        "one row per network"
    );
    assert!(
        row(&rows, "ap:home")["error"].is_null(),
        "nothing was tried yet"
    );
    assert_eq!(
        l.call().await,
        ("network.scan".into(), json!({"device": "wlan0"}))
    );
    settings.project(&at);
    assert!(l.quiet(), "one scan per visit");
    let join = |secret: &str| {
        settings.secret(secret);
        settings.act("do:net-join", "", wake());
        json!({"device": "wlan0", "target": {"kind": "access_point", "id": "home"}, "secret": secret})
    };
    settings.act("do:net-connect|home", "", wake());
    let sent = join("wrong-password");
    assert_eq!(l.call().await, ("network.connect".into(), sent));
    // The daemon reports the refusal in the topic: the password row is back, the reason on its row.
    let refused = |m: &BTreeMap<String, Value>| {
        items(m)
            .iter()
            .any(|r| r["id"] == "ap:home" && r["error"].is_string())
    };
    let rows = items(&until(&settings, &at, refused).await);
    assert_eq!(row(&rows, "network.password")["kind"], "secret");
    l.barrier().await;
    settings.project(&at);
    let sent = join("right-password");
    assert_eq!(l.call().await, ("network.connect".into(), sent));
}

/// VM rig 2026-12-07: a click on the Wi-Fi password field ran Join with nothing typed instead of
/// focusing the field, and the typed password then went to the search box.
#[tokio::test(flavor = "current_thread")]
async fn network_password_field_takes_the_click_and_the_typed_password() {
    use bead::wayland::{SceneSource, UiEvent};
    let mut l = lab(
        vec![
            ("network", json!({"health": health(), "wireless_enabled": true,
                "devices": {"order": [], "items": {}},
                "access_points": {"order": ["home"], "items": {
                    "home": {"device": "wlan0", "name": "Home", "strength": 70, "secured": true, "active": false}}},
                "connections": {"order": [], "items": {}}})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "network.connect"],
    )
    .await;
    let mut runtime = settings_window(&l, "network", 640);
    click(&mut runtime, "buttons.button-1").await;
    // The field has the focus as it appears; Escape there cancels the prompt and forgets the text.
    let key = |text: &str| UiEvent::Key {
        text: text.into(),
        backspace: false,
    };
    runtime.stage(key("x")).unwrap();
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("settings.secret"),
        Some(&Value::Text("x".into()))
    );
    let escape = UiEvent::Command {
        command: "escape".into(),
        shift: false,
    };
    runtime.stage(escape).unwrap();
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("settings.secret"),
        Some(&Value::Text(String::new()))
    );
    let nodes = runtime.session.view_nodes();
    assert!(!nodes.iter().any(|n| n.id.ends_with("password.field")));
    // The cancelled field left nothing focused (not the search field): the next prompt's field
    // takes the focus again.
    click(&mut runtime, "buttons.button-1").await;
    runtime.stage(key("y")).unwrap();
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("settings.secret"),
        Some(&Value::Text("y".into()))
    );
    let escape = UiEvent::Command {
        command: "escape".into(),
        shift: false,
    };
    runtime.stage(escape).unwrap();
    runtime.commit();
    click(&mut runtime, "buttons.button-1").await;
    click(&mut runtime, "password.field").await;
    assert!(l.quiet(), "the click in the field must not send a join");
    for ch in "hunter2-Passw0rd".chars() {
        let key = UiEvent::Key {
            text: ch.to_string(),
            backspace: false,
        };
        runtime.stage(key).unwrap();
        runtime.commit();
    }
    assert_eq!(
        runtime.session.stores.get("settings.secret"),
        Some(&Value::Text("hunter2-Passw0rd".into()))
    );
    assert_eq!(
        runtime.session.stores.get("settings.search"),
        Some(&Value::Text(String::new()))
    );
    let enter = UiEvent::Command {
        command: "enter".into(),
        shift: false,
    };
    runtime.stage(enter).unwrap();
    runtime.commit();
    assert_eq!(
        l.call().await,
        (
            "network.connect".into(),
            json!({"device": "wlan0", "target": {"kind": "access_point", "id": "home"}, "secret": "hunter2-Passw0rd"})
        )
    );
}

/// Click the first node whose id ends with `suffix`, once the page shows it.
async fn click(runtime: &mut crate::reload::Runtime, suffix: &str) {
    use bead::wayland::{SceneSource, UiEvent};
    for _ in 0..500 {
        let rect = runtime
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id.ends_with(suffix))
            .map(|n| bead::ui::rect(&n.draw));
        if let Some(rect) = rect {
            let (x, y) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
            runtime.stage(UiEvent::Click { x, y }).unwrap();
            runtime.commit();
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        runtime.stage(UiEvent::Model(BTreeMap::new())).unwrap();
        runtime.commit();
    }
    let ids: Vec<_> = runtime
        .session
        .view_nodes()
        .iter()
        .map(|n| n.id.clone())
        .collect();
    panic!("no node ends with {suffix}: {ids:?}");
}

/// The Settings window over the lab's daemon, on `page`.
fn settings_window(l: &Lab, page: &str, height: u32) -> crate::reload::Runtime {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let cold = crate::sound::fallback(colors.get("surface").unwrap());
    let session =
        bead::ui::Session::new(root(), "settings/main.luau".into(), palette, colors, cold);
    let mut runtime = crate::reload::Runtime::new(session)
        .with_settings(Some(l.client.clone()), &root())
        .unwrap();
    runtime.services(Box::new(|_| {}));
    runtime.viewport(960, height);
    runtime.stage(UiEvent::Reload).unwrap();
    runtime.commit();
    let page = BTreeMap::from([("settings.page".into(), Value::Text(page.into()))]);
    runtime.stage(UiEvent::Model(page)).unwrap();
    runtime.commit();
    runtime
}

/// In the window: a pressed cell is the focused field, Enter saves it, and the next cell takes
/// the focus again (not the search field).
#[tokio::test(flavor = "current_thread")]
async fn workspace_table_cells_take_the_focus_and_save_on_enter() {
    use bead::wayland::{SceneSource, UiEvent};
    let mut l = lab(
        vec![
            ("capabilities", caps(json!({"niriWorkspaces": true}))),
            ("settings.store.desktop", desktop()),
            (
                "settings.store.profile",
                store("profile", 4, json!({"workspaceCount": 2})),
            ),
        ],
        &["settings.set"],
    )
    .await;
    let mut runtime = settings_window(&l, "windows-workspaces", 2400);
    for (cell, text, key) in [
        ("row-1.long", "Web", "workspaceNames"),
        ("row-2.short", "mail", "workspaceIcons"),
    ] {
        // The cells are live once the store is readable and no write is in flight.
        for _ in 0..500 {
            if runtime.session.stores.get("settings.writable") == Some(&Value::Bool(true)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            runtime.stage(UiEvent::Model(BTreeMap::new())).unwrap();
            runtime.commit();
        }
        click(&mut runtime, cell).await;
        for ch in text.chars() {
            let key = UiEvent::Key {
                text: ch.to_string(),
                backspace: false,
            };
            runtime.stage(key).unwrap();
            runtime.commit();
        }
        let enter = UiEvent::Command {
            command: "enter".into(),
            shift: false,
        };
        runtime.stage(enter).unwrap();
        runtime.commit();
        let (method, sent) = l.call().await;
        assert_eq!(method, "settings.set");
        assert_eq!(sent["key"], json!([key]));
        assert_eq!(sent["value"].as_array().unwrap().last().unwrap(), text);
        assert_eq!(
            runtime.session.stores.get("settings.search"),
            Some(&Value::Text(String::new()))
        );
    }
}

/// A4: the workspace symbols and names are one table; a cell writes its own list, padded to its row.
#[tokio::test(flavor = "current_thread")]
async fn workspace_table_edits_a_cell_of_either_list() {
    let mut l = lab(
        vec![
            ("capabilities", caps(json!({"niriWorkspaces": true}))),
            ("settings.store.desktop", desktop()),
            (
                "settings.store.profile",
                store(
                    "profile",
                    4,
                    json!({"workspaceCount": 3, "workspaceNames": ["Web"]}),
                ),
            ),
        ],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("windows-workspaces");
    let names = "windows-workspaces.workspaces.workspaceNames";
    let model = until(&settings, &at, |m| {
        has(names)(m) && m["settings.writable"] == Value::Bool(true)
    })
    .await;
    let rows = items(&model);
    assert_eq!(
        row(&rows, names)["rows"],
        json!([{"index": "1", "short": "", "long": "Web"},
            {"index": "2", "short": "", "long": ""}, {"index": "3", "short": "", "long": ""}])
    );
    assert!(
        rows.iter()
            .all(|r| r["id"] != "windows-workspaces.workspaces.workspaceIcons")
    );
    // The kit names the cell; the name cell opens with its text, the symbol cell empty.
    let changes = settings.act("1:long", "", wake());
    assert_eq!(changes["settings.edit.text"], Value::Text("Web".into()));
    settings.act("2:short", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(
        row(&rows, names)["cell"],
        json!({"row": 2, "column": "short"})
    );
    settings.act(&format!("set:{names}"), "terminal", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store": "profile", "key": ["workspaceIcons"], "value": ["", "terminal"], "rev": 4})
        )
    );
    // Escape (the field's cancel) leaves the cell; a row past the count is not a cell.
    settle_calls(&settings, &at).await;
    settings.act("3:long", "", wake());
    settings.act("cancel", "", wake());
    settings.act(&format!("set:{names}"), "Mail", wake());
    settings.act("4:long", "", wake());
    settings.act(&format!("set:{names}"), "Mail", wake());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(l.quiet());
}

#[tokio::test(flavor = "current_thread")]
async fn network_page_joins_open_and_secured_networks_and_forgets_saved_ones() {
    let mut l = lab(
        vec![
            ("network", json!({"health": health(), "wireless_enabled": true,
                "devices": {"order": ["wlan0", "eth0"], "items": {
                    "wlan0": {"name": "wlan0", "kind": "wifi", "connected": false},
                    "eth0": {"name": "enp3s0", "kind": "ethernet", "connected": true}}},
                "access_points": {"order": ["home", "cafe"], "items": {
                    "home": {"device": "wlan0", "name": "Home", "strength": 70, "secured": true, "active": false},
                    "cafe": {"device": "wlan0", "name": "Cafe", "strength": 40, "secured": false, "active": false}}},
                "connections": {"order": ["c1", "v1"], "items": {
                    "c1": {"name": "Old", "kind": "wifi", "active": false, "ssid": "Old", "autoconnect": true},
                    "v1": {"name": "Work", "kind": "vpn", "active": false}}}})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "network.connect", "network.forget", "network.set_wifi"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("network");
    let rows = items(&until(&settings, &at, has("ap:home")).await);
    // The switch leads; signal and lock are in the row; wired devices and VPN profiles are listed (D7).
    assert_eq!(rows[1]["id"], "network.wifi");
    assert_eq!(rows[1]["action"], "do:wifi|off");
    let home = row(&rows, "ap:home");
    assert_eq!(
        (&home["icon"], &home["lock"], &home["detail"]),
        (&json!("wifi"), &json!(true), &json!("Secured"))
    );
    assert_eq!(row(&rows, "ap:cafe")["icon"], "wifi_2_bar");
    let wired = row(&rows, "wired:eth0");
    assert_eq!(
        (&wired["detail"], &wired["tags"]),
        (&json!("enp3s0"), &json!(["Connected"]))
    );
    assert_eq!(row(&rows, "vpn:v1")["title"], "Work");
    settings.act("do:net-connect|cafe", "", wake());
    assert_eq!(
        l.call().await,
        (
            "network.connect".into(),
            json!({"device": "wlan0", "target": {"kind": "access_point", "id": "cafe"}})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // A secured network without a saved profile asks for the password first and sends it once.
    settings.act("do:net-connect|home", "", wake());
    assert!(l.quiet());
    let rows = items(&settings.project(&at));
    assert_eq!(row(&rows, "network.password")["kind"], "secret");
    settings.secret("correct horse");
    settings.act("do:net-join", "", wake());
    assert_eq!(
        l.call().await,
        (
            "network.connect".into(),
            json!({"device": "wlan0", "secret": "correct horse",
            "target": {"kind": "access_point", "id": "home"}})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Saved networks are a sub-page behind a link; forgetting needs the confirming press.
    let rows = items(&settings.project(&at));
    assert_eq!(row(&rows, "network.saved")["page"], "network/saved");
    assert!(rows.iter().all(|r| r["id"] != "saved:c1"));
    settings.act("page:network/saved", "", wake());
    let saved = stores("network/saved");
    let model = until(&settings, &saved, has("saved:c1")).await;
    assert_eq!(model["settings.back"], Value::Text("Network".into()));
    let rows = items(&model);
    let old = row(&rows, "saved:c1");
    assert_eq!(old["tags"], json!(["Joins automatically"]));
    assert_eq!(old["buttons"][0]["id"], "do:confirm|forget:c1");
    settings.act("do:net-forget|c1", "", wake());
    assert!(l.quiet());
    settings.act("do:confirm|forget:c1", "", wake());
    let rows = items(&settings.project(&saved));
    assert_eq!(
        row(&rows, "saved:c1")["buttons"][0]["id"],
        "do:net-forget|c1"
    );
    settings.act("do:net-forget|c1", "", wake());
    assert_eq!(
        l.call().await,
        ("network.forget".into(), json!({"connection": "c1"}))
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // A network that hides its name: the typed name and password go out once (N0042).
    settings.act("do:net-hidden", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(row(&rows, "network.hidden.name")["kind"], "field");
    assert_eq!(row(&rows, "network.password")["join"], "do:net-join-hidden");
    settings.secret("cellar door");
    settings.act("do:net-join-hidden", " Cellar ", wake());
    assert_eq!(
        l.call().await,
        (
            "network.connect".into(),
            json!({"device": "wlan0", "secret": "cellar door",
            "target": {"kind": "hidden_ssid", "id": "Cellar"}})
        )
    );
    for _ in 0..100 {
        settings.project(&at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    settings.act("do:wifi|off", "", wake());
    assert_eq!(
        l.call().await,
        ("network.set_wifi".into(), json!({"enabled": false}))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_bluetooth_connect_names_its_row_and_the_next_press_clears_it() {
    let speaker = json!({"adapter": "hci0", "name": "Speaker", "connected": false, "paired": true,
        "trusted": true, "pairing": false});
    let mut l = lab(
        vec![
            ("bluetooth", json!({"health": health(),
                "adapters": {"order": ["hci0"], "items": {"hci0": {"name": "Laptop", "powered": true, "discovering": false}}},
                "devices": {"order": ["dev_2"], "items": {"dev_2": speaker}}})),
            ("bluetooth.pairing", json!({"health": health()})),
            ("settings.store.desktop", desktop()),
        ],
        &["bluetooth.connect"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("bluetooth");
    until(&settings, &at, has("btdev:dev_2")).await;
    l.fail
        .lock()
        .unwrap()
        .insert("bluetooth.connect".into(), ErrorCode::Validation);
    settings.act("do:bt-connect|dev_2", "", wake());
    assert_eq!(l.call().await.0, "bluetooth.connect");
    until(&settings, &at, |m| {
        items(m)
            .iter()
            .any(|r| r["id"] == "btdev:dev_2" && r["error"].is_string())
    })
    .await;
    l.fail.lock().unwrap().clear();
    settings.act("do:bt-connect|dev_2", "", wake());
    let model = settings.project(&at);
    assert!(row(&items(&model), "btdev:dev_2")["error"].is_null());
    assert_eq!(l.call().await.0, "bluetooth.connect");
}

#[tokio::test(flavor = "current_thread")]
async fn bluetooth_page_powers_scans_pairs_connects_and_forgets_known_devices_only() {
    let device = |name: &str, connected: bool, paired: bool| {
        json!({"adapter": "hci0", "name": name, "connected": connected, "paired": paired,
            "trusted": connected, "pairing": false})
    };
    let mut buds = device("Buds", true, true);
    buds["battery"] = json!(80);
    let mut l = lab(
        vec![
            ("bluetooth", json!({"health": health(),
                "adapters": {"order": ["hci0"], "items": {"hci0": {"name": "Laptop", "powered": true, "discovering": false}}},
                "devices": {"order": ["dev_1", "dev_2", "dev_3", "dev_wait"], "items": {
                    "dev_1": buds, "dev_2": device("Speaker", false, true),
                    "dev_3": device("Keyboard", false, false), "dev_wait": device("Mouse", false, false)}}})),
            ("bluetooth.pairing", json!({"health": health(), "prompt":
                {"device": "dev_wait", "kind": "confirm", "name": "Mouse", "code": "123456", "timeout_ms": 60000}})),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set", "bluetooth.set_power", "bluetooth.set_discovery", "bluetooth.connect", "bluetooth.disconnect",
            "bluetooth.set_trusted", "bluetooth.forget", "bluetooth.pair", "bluetooth.pair.respond", "bluetooth.pair.cancel"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    // The connect after a pairing is sent from a projection: it needs the window's wake.
    settings.subscribe(Arc::new(|| {}));
    let at = stores("bluetooth");
    let model = until(&settings, &at, has("btdev:dev_1")).await;
    let rows = items(&model);
    // The switch, then "My devices" (paired) and "Nearby devices" as cards.
    let cards: Vec<Json> = nested_items(&model)
        .iter()
        .map(|c| c["label"].clone())
        .collect();
    assert_eq!(cards, ["", "My devices", "Nearby devices"]);
    let power = row(&rows, "bt:hci0");
    assert_eq!(
        (&power["kind"], &power["label"], &power["action"]),
        (
            &json!("toggle"),
            &json!("Bluetooth"),
            &json!("do:bt-power|hci0|off")
        )
    );
    // State is a tag; Connect or Disconnect is the row's action; Trust and Forget sit behind the overflow.
    let buds = row(&rows, "btdev:dev_1");
    assert_eq!(
        (&buds["tags"], &buds["detail"]),
        (&json!(["Connected"]), &json!("Battery 80%"))
    );
    assert_eq!(buds["buttons"][0]["id"], "do:bt-disconnect|dev_1");
    assert_eq!(buds["more"][0]["id"], "do:bt-trust|dev_1|off");
    assert_eq!(buds["more"][1]["id"], "do:confirm|bt-forget:dev_1");
    assert_eq!(
        row(&rows, "btdev:dev_3")["buttons"][0]["id"],
        "do:bt-pair|dev_3"
    );
    settings.act("do:bt-connect|dev_2", "", wake());
    assert_eq!(
        l.call().await,
        ("bluetooth.connect".into(), json!({"device": "dev_2"}))
    );
    // A slow connect has its own ticket: the next press (here the scan switch) is not dropped.
    settings.act("do:bt-scan|hci0|on", "", wake());
    assert_eq!(l.call().await.0, "bluetooth.set_discovery");
    let pause = || async {
        for _ in 0..100 {
            settings.project(&at);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    pause().await;
    settings.act("do:bt-scan|hci0|on", "", wake());
    assert_eq!(
        l.call().await,
        (
            "bluetooth.set_discovery".into(),
            json!({"adapter": "hci0", "discovering": true})
        )
    );
    pause().await;
    settings.act("do:bt-trust|dev_2|on", "", wake());
    assert_eq!(
        l.call().await,
        (
            "bluetooth.set_trusted".into(),
            json!({"device": "dev_2", "trusted": true})
        )
    );
    pause().await;
    // Forget asks once more in the row, then removes the device.
    settings.act("do:bt-forget|dev_2", "", wake());
    settings.act("do:confirm|bt-forget:dev_2", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(
        option_args_of(&row(&rows, "btdev:dev_2")["buttons"]),
        ["do:bt-forget|dev_2", "do:cancel"]
    );
    settings.act("do:bt-forget|dev_2", "", wake());
    assert_eq!(
        l.call().await,
        ("bluetooth.forget".into(), json!({"device": "dev_2"}))
    );
    pause().await;
    // Pairing makes the control centre's calls (N0045); a paired device is connected next.
    settings.act("do:bt-pair|dev_3", "", wake());
    assert_eq!(
        l.call().await,
        ("bluetooth.pair".into(), json!({"device": "dev_3"}))
    );
    pause().await;
    assert_eq!(
        l.call().await,
        ("bluetooth.connect".into(), json!({"device": "dev_3"}))
    );
    pause().await;
    // While the agent waits, its prompt is under the device and is answered from there.
    settings.act("do:bt-pair|dev_wait", "", wake());
    assert_eq!(l.call().await.0, "bluetooth.pair");
    let asked = |m: &BTreeMap<String, Value>| {
        items(m)
            .iter()
            .any(|r| r["id"] == "bluetooth.prompt" && r["label"].to_string().contains("123456"))
    };
    let rows = items(&until(&settings, &at, asked).await);
    assert_eq!(row(&rows, "btdev:dev_wait")["busy"], true);
    assert_eq!(
        option_args(row(&rows, "bluetooth.prompt")),
        ["do:bt-pair-answer", "do:bt-pair-cancel"]
    );
    settings.act("do:bt-pair-answer", "", wake());
    assert_eq!(
        l.call().await,
        (
            "bluetooth.pair.respond".into(),
            json!({"device": "dev_wait", "accept": true})
        )
    );
    // Leaving the page gives the pairing up.
    settings.act("page:sound", "", wake());
    assert_eq!(
        l.call().await,
        (
            "bluetooth.pair.cancel".into(),
            json!({"device": "dev_wait"})
        )
    );
    // An id the daemon never published is not sent.
    settings.act("do:bt-connect|../../x", "", wake());
    settings.act("do:bt-trust|../../x|on", "", wake());
    settings.act("do:bt-pair|../../x", "", wake());
    settings.act("do:bt-forget|../../x", "", wake());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(l.quiet());
}

// ---- N0051 contracts: history clears, input store, shortcuts, status, launches ----------------------

async fn settle_calls(settings: &Settings, at: &Stores) {
    for _ in 0..100 {
        settings.project(at);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn privacy_page_clears_clipboard_and_launcher_history_after_a_second_press() {
    let mut l = lab(
        vec![("settings.store.desktop", desktop())],
        &[
            "settings.set",
            "clipboard.clear_history",
            "launcher.clear_history",
        ],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("privacy");
    let model = until(&settings, &at, has("privacy.clipboard")).await;
    let rows = items(&model);
    for (id, op) in [
        ("privacy.clipboard", "clear-clipboard"),
        ("privacy.launcher", "clear-launcher"),
    ] {
        assert_eq!(
            row(&rows, id)["options"][0]["id"],
            format!("do:confirm|{op}"),
            "armed by a first press"
        );
        assert_eq!(row(&rows, id)["options"][0]["enabled"], true);
    }
    // The first press only arms; a different row's confirmation does not carry over.
    settings.act("do:clear-clipboard", "", wake());
    assert!(l.quiet());
    settings.act("do:confirm|clear-launcher", "", wake());
    settings.act("do:clear-clipboard", "", wake());
    assert!(l.quiet(), "armed for the launcher, not the clipboard");
    settings.act("do:confirm|clear-clipboard", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(
        row(&rows, "privacy.clipboard")["options"][0]["id"],
        "do:clear-clipboard"
    );
    settings.act("do:clear-clipboard", "", wake());
    assert_eq!(
        l.call().await,
        ("clipboard.clear_history".into(), json!({}))
    );
    settle_calls(&settings, &at).await;
    settings.act("do:confirm|clear-launcher", "", wake());
    settings.act("do:clear-launcher", "", wake());
    assert_eq!(l.call().await, ("launcher.clear_history".into(), json!({})));
}

#[tokio::test(flavor = "current_thread")]
async fn keyboard_page_writes_layouts_and_touchpad_and_lists_the_shortcuts() {
    let mut l = lab(
        vec![
            ("capabilities", caps(json!({"input.controls": true, "touchpad": true}))),
            ("settings.store.desktop", desktop()),
            ("settings.store.software-input", store("software-input", 4,
                json!({"keyboardLayouts": "us", "touchpadEnabled": true}))),
            ("shortcuts", json!({"health": health(), "items": {"order": ["k0", "k1"], "items": {
                "k0": {"key": "SUPER+Q", "description": "Close window"},
                "k1": {"key": "SUPER+SHIFT+S", "description": "", "submap": null, "menu": "actions.emoji"}}}})),
        ],
        &["settings.set", "shortcuts.refresh"],
    )
    .await;
    let layouts = [
        ("us", "English (US)"),
        ("no", "Norwegian"),
        ("de", "German"),
    ];
    let settings = Settings::new(Some(l.client.clone()), &root())
        .unwrap()
        .with_layouts(&layouts);
    let at = stores("keyboard-mouse");
    let model = until(&settings, &at, |m| {
        has("key:k0")(m) && m["settings.writable"] == Value::Bool(true)
    })
    .await;
    // The list is asked for when the page opens (the compositor config is not watched).
    assert_eq!(l.call().await, ("shortcuts.refresh".into(), json!({})));
    let rows = items(&model);
    assert_eq!(row(&rows, "key:k0")["label"], "Close window");
    // Keys read as every view shows them (i18n::key_label), not as the topic writes them.
    assert_eq!(row(&rows, "key:k0")["value"], "Super+Q");
    assert_eq!(
        row(&rows, "key:k1")["label"],
        "Super+Shift+S",
        "no description: the key"
    );
    assert_eq!(
        row(&rows, "keyboard-mouse.keyboard.keyboardLayouts")["value"],
        "us"
    );
    let picker = row(&rows, "layout.picker");
    assert_eq!(picker["items"].as_array().unwrap().len(), 3);
    assert_eq!(picker["items"][0]["selected"], true);
    // Adding a layout writes the comma-separated list, fenced by the revision.
    settings.act("do:layout|no", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store": "software-input", "key": ["keyboardLayouts"], "value": "us,no", "rev": 4})
        )
    );
    settle_calls(&settings, &at).await;
    // An id the host list does not have never reaches the wire.
    settings.act("do:layout|xx;yy", "", wake());
    assert!(l.quiet());
    settings.act("do:layout-reset", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store": "software-input", "key": ["keyboardLayouts"], "value": "", "rev": 4})
        )
    );
    settle_calls(&settings, &at).await;
    settings.act("set:keyboard-mouse.touchpad.touchpadEnabled", "", wake());
    assert_eq!(
        l.call().await,
        (
            "settings.set".into(),
            json!({"store": "software-input", "key": ["touchpadEnabled"], "value": false, "rev": 4})
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn power_page_refreshes_and_starts_the_service_with_the_packages_menu_as_fallback() {
    let mut l = lab(
        vec![
            (
                "capabilities",
                caps(json!({"powerProfiles": false, "battery": true})),
            ),
            ("settings.store.desktop", desktop()),
            ("settings.store.power", store("power", 2, json!({}))),
        ],
        &[
            "settings.set",
            "capabilities.refresh",
            "tools.launch",
            "ui.dispatch",
        ],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    settings.subscribe(Arc::new(|| {}));
    let at = stores("power");
    // Without the service: one notice with its way out, and no dimmed profile rows under it.
    let model = until(&settings, &at, |m| {
        has("power.profiles.fix")(m) && !has("power.profiles.enabled")(m)
    })
    .await;
    let rows = items(&model);
    assert_eq!(
        option_args(row(&rows, "power.profiles.fix")),
        ["do:open|power-service"]
    );
    assert_eq!(
        row(&rows, "power.profiles.fix")["options"][0]["label"],
        "Set up"
    );
    assert!(rows.iter().all(|r| r["id"] != "power.profiles.ac"));
    // Opening the page asks the daemon to look again: the service may have been set up meanwhile.
    assert_eq!(l.call().await, ("capabilities.refresh".into(), json!({})));
    settle_calls(&settings, &at).await;
    settings.act("do:open|power-service", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "power-service"}))
    );
    settle_calls(&settings, &at).await;
    // Without `powerprofilesctl` the daemon answers `unavailable`: the packages menu opens.
    l.fail
        .lock()
        .unwrap()
        .insert("tools.launch".into(), ErrorCode::Unavailable);
    settings.act("do:open|power-service", "", wake());
    assert_eq!(l.call().await.0, "tools.launch");
    settle_calls(&settings, &at).await;
    assert_eq!(
        l.call().await,
        (
            "ui.dispatch".into(),
            json!({"target": "nacre", "method": "menu", "args": ["software.packages", "power-profiles-daemon"]})
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn system_page_shows_the_status_and_launches_the_aur_policy_and_setup() {
    let mut l = lab(
        vec![
            (
                "capabilities",
                caps(json!({"packages": true, "ai": false, "brain": false})),
            ),
            ("settings.store.desktop", desktop()),
            ("settings.store.profile", store("profile", 1, json!({}))),
        ],
        &[
            "settings.set",
            "system.status",
            "tools.launch",
            "ui.dispatch",
            "brain.open",
        ],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("system");
    let model = until(&settings, &at, |m| {
        items(m)
            .iter()
            .any(|r| r["id"] == "system.health" && r["kind"] == "link")
    })
    .await;
    assert_eq!(l.call().await, ("system.status".into(), json!({})));
    let rows = items(&model);
    // About first: the release, Update with when the list was last checked, then Welcome.
    let ids: Vec<&str> = rows.iter().filter_map(|r| r["id"].as_str()).collect();
    assert_eq!(
        ids[..4],
        [
            "section:system.about",
            "status.release",
            "system.update",
            "system.welcome"
        ]
    );
    assert_eq!(row(&rows, "status.release")["value"], "0123456789ab");
    let update = row(&rows, "system.update");
    assert_eq!(
        (&update["description"], &update["action"]),
        (
            &json!("Update list checked 2 h ago"),
            &json!("do:open|updates")
        )
    );
    // Health is one line that says what needs a look; it opens to the details.
    let health = row(&rows, "system.health");
    assert_eq!(
        (&health["label"], &health["description"]),
        (&json!("Needs a look: 1"), &json!("nacre-brain"))
    );
    assert!(rows.iter().all(|r| r["id"] != "status.drift"));
    settings.act("do:expand", "", wake());
    let rows = items(&settings.project(&at));
    assert_eq!(row(&rows, "status.service:nacre-brain")["value"], "failed");
    assert_eq!(row(&rows, "status.drift")["value"], "2");
    assert_eq!(row(&rows, "status.config")["value"], "Valid");
    // Read-only: the status rows have no button, and the AUR policy shows its provenance.
    let aur = row(&rows, "system.packages.aurProvenance");
    assert_eq!(aur["action"], "do:open|aur-review-policy");
    assert!(aur["description"].as_str().unwrap().contains("required"));
    settings.act("do:open|aur-review-policy", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "aur-review-policy"}))
    );
    settle_calls(&settings, &at).await;
    // Welcome is a route to the shell; the updates view does not exist in Bead.
    assert_eq!(row(&rows, "system.welcome")["action"], "do:open|welcome");
    assert!(rows.iter().all(|r| r["id"] != "system.updates"));
    settings.act("do:open|welcome", "", wake());
    assert_eq!(
        l.call().await,
        (
            "ui.dispatch".into(),
            json!({"target": "welcomeApp", "method": "open", "args": []})
        )
    );
    settle_calls(&settings, &at).await;
    // Add-ons: `nacre setup` for each missing one; Brain opens through its own method.
    let addons = items(&until(&settings, &stores("addons"), has("addon.ai")).await);
    // N0234: without Nacre AI its pages are not reachable by id either.
    assert_eq!(settings.page_for("nacre-ai"), "addons");
    assert_eq!(settings.page_for("panels/ai-sidebar"), "panels");
    // A card per missing add-on, named after it, with Install.
    assert_eq!(row(&addons, "section:addon.brain")["label"], "Brain");
    assert_eq!(option_args(row(&addons, "addon.brain")), ["do:open|setup"]);
    settings.act("do:open|setup", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "setup"}))
    );
    settle_calls(&settings, &at).await;
    settings.act("do:open|brain", "", wake());
    assert_eq!(l.call().await, ("brain.open".into(), json!({})));
    settle_calls(&settings, &at).await;
    // Anything outside the closed set is ignored.
    settings.act("do:open|rm -rf", "", wake());
    assert!(l.quiet());
}

#[tokio::test(flavor = "current_thread")]
async fn app_launch_buttons_use_the_closed_set_and_stay_dim_without_the_method() {
    let mut l = lab(
        vec![
            ("capabilities", caps(json!({"ai": true, "brain": true}))),
            ("settings.store.desktop", desktop()),
            ("settings.store.ai-settings", store("ai-settings", 1, json!({}))),
            ("audio", json!({"health": health(), "default_output": "", "default_input": "",
                "nodes": {"order": [], "items": {}}})),
            ("network", json!({"health": health(), "wireless_enabled": true,
                "devices": {"order": [], "items": {}},
                "access_points": {"order": [], "items": {}}, "connections": {"order": [], "items": {}}})),
        ],
        &["settings.set", "tools.launch", "ui.dispatch", "brain.open"],
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let ai = items(&until(&settings, &stores("nacre-ai"), has("ai.open")).await);
    assert_eq!(row(&ai, "ai.open")["action"], "do:open|sidebar");
    assert_eq!(row(&ai, "ai.accounts")["action"], "do:open|ai-workspace");
    settings.act("do:open|sidebar", "", wake());
    assert_eq!(
        l.call().await,
        (
            "ui.dispatch".into(),
            json!({"target": "nacre", "method": "left", "args": []})
        )
    );
    let at = stores("nacre-ai");
    settle_calls(&settings, &at).await;
    settings.act("do:open|ai-workspace", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "ai-workspace"}))
    );
    settle_calls(&settings, &at).await;
    let sound = items(&until(&settings, &stores("sound"), has("sound.routing")).await);
    assert_eq!(
        row(&sound, "sound.routing")["action"],
        "do:open|audio-manager"
    );
    settings.act("do:open|audio-manager", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "audio-manager"}))
    );
    settle_calls(&settings, &at).await;
    let net = items(&until(&settings, &stores("network"), has("network.editor")).await);
    assert_eq!(
        row(&net, "network.editor")["action"],
        "do:open|connection-editor"
    );
    settings.act("do:open|connection-editor", "", wake());
    assert_eq!(
        l.call().await,
        ("tools.launch".into(), json!({"tool": "connection-editor"}))
    );
    drop(settings);
    // A daemon that advertises none of the methods: the buttons are dim and nothing is sent.
    let mut l2 = lab(
        vec![
            ("capabilities", caps(json!({"ai": true}))),
            ("settings.store.desktop", desktop()),
        ],
        &["settings.set"],
    )
    .await;
    let settings = Settings::new(Some(l2.client.clone()), &root()).unwrap();
    let ai = items(&until(&settings, &stores("nacre-ai"), has("ai.open")).await);
    assert_eq!(row(&ai, "ai.accounts")["enabled"], false);
    settings.act("do:open|ai-workspace", "", wake());
    assert!(l2.quiet());
    let _ = &mut l;
}

// ---- displays (B0089, Nacre N0063) -------------------------------------------------------------------

fn display_output(name: &str, x: i64, scale: f64, modes: Vec<String>, current: &str) -> Json {
    json!({"name": name, "make": "Maker", "model": "Model", "enabled": true, "width": 1920, "height": 1080,
        "refresh_hz": 60.0, "mode": current, "modes": modes, "scale": scale, "x": x, "y": 0, "transform": 0})
}
fn few_modes() -> Vec<String> {
    [
        "1920x1080@60.000Hz",
        "1920x1080@144.000Hz",
        "1280x720@60.000Hz",
    ]
    .map(String::from)
    .to_vec()
}
fn many_modes() -> Vec<String> {
    (0..12)
        .map(|i| format!("{}x{}@60.000Hz", 640 + i * 160, 360 + i * 90))
        .collect()
}
fn displays_topic(mirror: bool, pending: Option<u64>) -> Json {
    let mut topic = json!({"health": health(), "can_configure": true, "can_mirror": mirror,
        "scales": [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0],
        "outputs": [display_output("DP-1", 0, 1.0, few_modes(), "1920x1080@60.000Hz"),
                    display_output("HDMI-A-1", 1920, 1.25, many_modes(), "640x360@60.000Hz")]});
    if let Some(deadline) = pending {
        topic["pending"] = json!({"seconds": 20, "deadline_ms": deadline});
    }
    topic
}
const DISPLAY_METHODS: [&str; 3] = ["display.apply", "display.confirm", "display.revert"];

#[tokio::test(flavor = "current_thread")]
async fn displays_page_draws_the_qml_cards_from_the_topic() {
    let l = lab(
        vec![
            ("displays", displays_topic(false, None)),
            ("settings.store.desktop", desktop()),
        ],
        &DISPLAY_METHODS,
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("displays");
    let model = until(&settings, &at, |m| {
        items(m)
            .iter()
            .any(|r| r["id"] == "section:displays.out.DP-1")
    })
    .await;
    // A card per part: the arrangement, then each monitor.
    assert_eq!(nested_items(&model).len(), 3);
    let rows = items(&model);
    let parts: Vec<&str> = rows
        .iter()
        .filter(|r| r["kind"] == "section")
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert_eq!(
        parts,
        [
            "section:displays",
            "section:displays.out.DP-1",
            "section:displays.out.HDMI-A-1"
        ],
        "no Keep part while nothing is pending"
    );
    let part = |id: &str| row(&rows, id).clone();
    // First part: title, the niri mirroring sentence, primary chips and the two arrangements (no Mirror).
    assert_eq!(part("section:displays")["label"], "Displays");
    assert!(
        part("section:displays")["description"]
            .as_str()
            .unwrap()
            .contains("mirroring is unavailable")
    );
    assert_eq!(
        option_args(row(&rows, "displays.primary")),
        ["do:disp-primary|DP-1", "do:disp-primary|HDMI-A-1"]
    );
    assert_eq!(
        row(&rows, "displays.primary")["options"][0]["selected"],
        true
    );
    assert_eq!(
        option_args(row(&rows, "displays.arrange")),
        [
            "do:disp-arrange|extend-right",
            "do:disp-arrange|extend-left"
        ]
    );
    // A part per output: QML's title, the 20 s note, the scale chips and the mode choices.
    assert_eq!(
        part("section:displays.out.DP-1")["label"],
        "DP-1 · 1920×1080 · 60 Hz"
    );
    assert_eq!(
        part("section:displays.out.DP-1")["description"],
        "Display changes revert after 20 seconds unless you keep them."
    );
    let scale = row(&rows, "displays.out.DP-1.scale");
    assert_eq!(
        scale["kind"], "select",
        "QML draws the scale as a drop-down"
    );
    assert_eq!(scale["label"], "Scale");
    assert_eq!(scale["text"], "100%");
    let labels: Vec<&str> = scale["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["100%", "125%", "150%", "175%", "200%", "250%", "300%"]
    );
    assert_eq!(scale["options"][0]["selected"], true);
    assert_eq!(
        row(&rows, "displays.out.HDMI-A-1.scale")["options"][1]["selected"],
        true,
        "125 %"
    );
    assert_eq!(row(&rows, "displays.out.HDMI-A-1.scale")["text"], "125%");
    // Resolution and refresh rate are two menus over the one mode list; each option is a mode.
    let labels = |row: &Json| -> Vec<String> {
        let options = row["options"].as_array().unwrap().iter();
        options
            .map(|o| o["label"].as_str().unwrap().to_owned())
            .collect()
    };
    let size = row(&rows, "displays.out.DP-1.size");
    assert_eq!(
        (&size["kind"], &size["text"]),
        (&json!("select"), &json!("1920 × 1080"))
    );
    assert_eq!(labels(size), ["1920 × 1080", "1280 × 720"]);
    assert_eq!(
        option_args(size),
        ["do:disp-mode|DP-1|0", "do:disp-mode|DP-1|2"]
    );
    let rate = row(&rows, "displays.out.DP-1.rate");
    assert_eq!(labels(rate), ["60 Hz", "144 Hz"]);
    assert_eq!(
        option_args(rate),
        ["do:disp-mode|DP-1|0", "do:disp-mode|DP-1|1"]
    );
    assert_eq!(rate["options"][0]["selected"], true);
    assert_eq!(
        labels(row(&rows, "displays.out.HDMI-A-1.size")).len(),
        12,
        "every size is listed; the menu scrolls"
    );
    // A compositor that can mirror offers it.
    drop(settings);
    let l = lab(
        vec![("displays", displays_topic(true, None))],
        &DISPLAY_METHODS,
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let rows = items(&until(&settings, &at, has("displays.arrange")).await);
    assert_eq!(
        option_args(row(&rows, "displays.arrange")).last().unwrap(),
        "do:disp-arrange|mirror"
    );
    // One monitor has nothing to arrange: no arrangement card and no word about mirroring.
    drop(settings);
    let mut one = displays_topic(false, None);
    one["outputs"] = json!([one["outputs"][0]]);
    let l = lab(vec![("displays", one)], &DISPLAY_METHODS).await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let rows = items(&until(&settings, &at, has("displays.out.DP-1.scale")).await);
    assert_eq!(rows[0]["id"], "section:displays.out.DP-1");
}

/// Owner 2026-12-07: Night light is a row of Displays. It shows the state the control centre's
/// tile shows and makes the same call; it is fixed while another tool owns it.
#[tokio::test(flavor = "current_thread")]
async fn displays_page_has_the_night_light_switch_of_the_control_centre() {
    let at = stores("displays");
    for external in [false, true] {
        let controls =
            json!({"health": health(), "night_light": {"enabled": false, "external": external}});
        let mut l = lab(
            vec![
                ("displays", displays_topic(false, None)),
                ("controls", controls),
            ],
            &["night_light.set"],
        )
        .await;
        let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
        let rows = items(&until(&settings, &at, has("displays.night-light")).await);
        let night = row(&rows, "displays.night-light");
        assert_eq!(
            (&night["kind"], &night["checked"], &night["action"]),
            (&json!("toggle"), &json!(false), &json!("do:night-light|on"))
        );
        assert_eq!(night["enabled"], !external);
        settings.act("do:night-light|on", "", wake());
        if external {
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(l.quiet());
        } else {
            let sent = l.call().await;
            assert_eq!(sent, ("night_light.set".into(), json!({"enabled": true})));
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_mode_change_on_an_unlisted_scale_omits_the_scale() {
    let mut topic = displays_topic(false, None);
    topic["outputs"][0]["scale"] = json!(1.2);
    let mut l = lab(
        vec![("displays", topic), ("settings.store.desktop", desktop())],
        &DISPLAY_METHODS,
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("displays");
    until(&settings, &at, has("displays.arrange")).await;
    settings.act("do:disp-mode|DP-1|1", "", wake());
    assert_eq!(
        l.call().await.1,
        json!({"output": "DP-1", "mode": "1920x1080@144.000Hz"})
    );
}

#[tokio::test(flavor = "current_thread")]
async fn displays_page_sends_the_exact_contract_calls_and_nothing_unpublished() {
    let mut l = lab(
        vec![
            ("displays", displays_topic(false, None)),
            ("settings.store.desktop", desktop()),
        ],
        &DISPLAY_METHODS,
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("displays");
    until(&settings, &at, has("displays.arrange")).await;
    // The primary is local state; the arrangement goes out with it (QML `layout`).
    settings.act("do:disp-arrange|extend-left", "", wake());
    assert_eq!(
        l.call().await,
        (
            "display.apply".into(),
            json!({"output": "DP-1", "arrangement": "extend-left"})
        )
    );
    settle_calls(&settings, &at).await;
    settings.act("do:disp-primary|HDMI-A-1", "", wake());
    settings.act("do:disp-arrange|extend-right", "", wake());
    assert_eq!(
        l.call().await.1,
        json!({"output": "HDMI-A-1", "arrangement": "extend-right"})
    );
    settle_calls(&settings, &at).await;
    // Scale keeps the mode; a mode keeps the output's scale (QML `edit`), sent while it is a listed one.
    settings.act("do:disp-scale|DP-1|1.5", "", wake());
    assert_eq!(l.call().await.1, json!({"output": "DP-1", "scale": 1.5}));
    settle_calls(&settings, &at).await;
    settings.act("do:disp-mode|DP-1|1", "", wake());
    assert_eq!(
        l.call().await.1,
        json!({"output": "DP-1", "scale": 1.0, "mode": "1920x1080@144.000Hz"})
    );
    settle_calls(&settings, &at).await;
    // Nothing the topic does not list reaches the wire: mirror (niri), unknown output, scale,
    // mode index, a name that breaks the argument split.
    for op in [
        "do:disp-arrange|mirror",
        "do:disp-arrange|stack",
        "do:disp-scale|nope|1.5",
        "do:disp-scale|DP-1|1.1",
        "do:disp-scale|DP-1|abc",
        "do:disp-mode|DP-1|7",
        "do:disp-mode|DP-1|-1",
        "do:disp-mode|nope|0",
        "do:disp-primary|nope",
        "do:disp-keep",
        "do:disp-revert",
    ] {
        settings.act(op, "", wake());
    }
    assert!(l.quiet(), "nothing is sent");
}

#[tokio::test(flavor = "current_thread")]
async fn displays_page_counts_down_and_keeps_or_reverts_a_pending_change() {
    let deadline = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 14_500;
    let mut l = lab(
        vec![
            ("displays", displays_topic(false, Some(deadline))),
            ("settings.store.desktop", desktop()),
        ],
        &DISPLAY_METHODS,
    )
    .await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("displays");
    let model = until(&settings, &at, has("displays.keep.buttons")).await;
    let rows = items(&model);
    let keep = row(&rows, "displays.keep.buttons");
    assert_eq!(option_args(keep), ["do:disp-keep", "do:disp-revert"]);
    assert_eq!(
        (
            keep["options"][0]["label"].clone(),
            keep["options"][1]["label"].clone()
        ),
        (json!("Keep"), json!("Revert"))
    );
    let text = row(&rows, "section:displays.keep")["description"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text == "Reverting in 15 s" || text == "Reverting in 14 s",
        "{text}"
    );
    assert_eq!(
        row(&rows, "section:displays.keep")["label"],
        "Keep this display change?"
    );
    // What is left of the 20 s, as a bar: 14.5 s of them.
    let left = row(&rows, "displays.keep.left")["value"].as_f64().unwrap();
    assert!((0.6..0.75).contains(&left), "{left}");
    let at_part = |id: &str| rows.iter().position(|r| r["id"] == id).unwrap();
    assert!(
        at_part("section:displays.keep") < at_part("section:displays"),
        "the question comes first, where a 20 s countdown is seen"
    );
    // While pending every change control is off (QML `blocked`) and nothing new is sent.
    assert!(
        rows.iter()
            .filter(|r| r["id"]
                .as_str()
                .is_some_and(|i| i.starts_with("displays.out.") || i == "displays.arrange"))
            .all(|r| r["enabled"] == false)
    );
    settings.act("do:disp-scale|DP-1|2", "", wake());
    settings.act("do:disp-arrange|extend-left", "", wake());
    assert!(l.quiet());
    settings.act("do:disp-keep", "", wake());
    assert_eq!(l.call().await, ("display.confirm".into(), json!({})));
    settle_calls(&settings, &at).await;
    settings.act("do:disp-revert", "", wake());
    assert_eq!(l.call().await, ("display.revert".into(), json!({})));
    // A refusal says why: the daemon's `busy` is the QML sentence.
    settle_calls(&settings, &at).await;
    l.fail
        .lock()
        .unwrap()
        .insert("display.confirm".into(), ErrorCode::Busy);
    settings.act("do:disp-keep", "", wake());
    l.call().await;
    let model = until(&settings, &at, |m| {
        m["settings.message"]
            == Value::Text("Keep or revert the current display change first.".into())
    })
    .await;
    assert_eq!(
        model["settings.message"],
        Value::Text("Keep or revert the current display change first.".into())
    );
}

#[tokio::test(flavor = "current_thread")]
async fn displays_page_is_read_only_without_the_methods_or_the_compositor_flag() {
    // Unadvertised methods: the controls are dim and nothing is sent.
    let mut l = lab(vec![("displays", displays_topic(true, None))], &[]).await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let at = stores("displays");
    let rows = items(&until(&settings, &at, has("displays.arrange")).await);
    assert!(
        row(&rows, "displays.out.DP-1.scale")["options"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["enabled"] == false)
    );
    settings.act("do:disp-scale|DP-1|2", "", wake());
    assert!(l.quiet());
    drop(settings);
    // A compositor that cannot configure outputs says so and offers nothing.
    let mut topic = displays_topic(false, None);
    topic["can_configure"] = json!(false);
    let l = lab(vec![("displays", topic)], &DISPLAY_METHODS).await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let model = until(&settings, &at, has("displays.arrange")).await;
    let rows = items(&model);
    assert!(
        row(&rows, "section:displays")["description"]
            .as_str()
            .unwrap()
            .starts_with("Display transactions are unavailable")
    );
    assert!(
        row(&rows, "displays.out.DP-1.scale")["options"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["enabled"] == false)
    );
    drop(settings);
    // No topic at all: one line, no controls.
    let l = lab(vec![], &DISPLAY_METHODS).await;
    let settings = Settings::new(Some(l.client.clone()), &root()).unwrap();
    let rows = items(&until(&settings, &at, has("displays.unavailable")).await);
    assert!(rows.iter().all(|r| r["kind"] != "actions"));
}

/// The window draws the page while every row is off (no daemon, or a change pending): the kit builds
/// each chip's action, so a dim row must still name one. A runtime error shows as a failed pose.
#[test]
fn displays_page_draws_while_every_row_is_off() {
    use super::settings_tests::harness;
    let mut fixed: BTreeMap<String, Arc<dyn Source>> = BTreeMap::new();
    for (topic, data) in topics_for_goldens() {
        fixed.insert(
            topic.into(),
            Arc::new(bead_test::source::FakeSource::new(data).unwrap()),
        );
    }
    let settings = Settings::new(None, &root()).unwrap().with_sources(fixed);
    let at = stores("displays");
    settings.project(&at);
    let rows = items(&settings.project(&at));
    assert!(
        row(&rows, "displays.out.DP-1.scale")["options"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["enabled"] == false),
        "no daemon: every chip is off"
    );
    let mut h = harness(settings.project(&at), 960, 640, 1.);
    h.pose((0., 0.), 1.).unwrap();
}

// ---- goldens ----------------------------------------------------------------------------------------

/// The enabled look a connected daemon gives: every row and button of the projected page enabled.
fn enable_all(rows: &mut Json) {
    match rows {
        Json::Object(map) => {
            if map.get("enabled") == Some(&json!(false)) {
                map.insert("enabled".into(), json!(true));
            }
            for value in map.values_mut() {
                enable_all(value);
            }
        }
        Json::Array(list) => list.iter_mut().for_each(enable_all),
        _ => {}
    }
}
/// The countdown text changes every second; the golden shows a fixed one.
fn normalize_countdown(rows: &mut Json) {
    match rows {
        Json::Object(map) => {
            if map.get("id") == Some(&json!("section:displays.keep")) {
                map.insert("description".into(), json!("Reverting in 14 s"));
            }
            map.values_mut().for_each(normalize_countdown);
        }
        Json::Array(list) => list.iter_mut().for_each(normalize_countdown),
        _ => {}
    }
}
fn topics_for_goldens() -> Vec<(&'static str, Json)> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let notice = |summary: &str, body: &str, minutes: u64| {
        json!({"app_name": "Mail", "summary": summary, "body": body, "created_ms": now - minutes * 60_000,
            "urgency": "normal", "resident": false, "transient": false, "actions": {"order": [], "items": {}}})
    };
    let node = |name: &str, kind: &str, volume: f64, muted: bool| json!({"name": name, "kind": kind, "volume": volume, "muted": muted, "ready": true});
    vec![
        (
            "capabilities",
            caps(
                json!({"input.controls": true, "touchpad": true, "input.touchpadSpeed": true,
            "powerProfiles": true, "batterySaver": true, "powerIdle": true, "powerHardware": true,
            "packages": true, "ai": true, "brain": true, "battery": true, "bluetooth": true}),
            ),
        ),
        (
            "time",
            json!({"health": health(), "timezone": "Europe/Oslo", "ntp": {"supported": true, "enabled": true}}),
        ),
        (
            "notifications",
            json!({"health": health(), "do_not_disturb": false, "active": {"order": [], "items": {}},
            "history": {"order": ["a", "b", "c"], "items": {
                "a": notice("Build finished", "All 421 tests passed on the desktop job", 4),
                "b": notice("Reminder", "Stand-up in ten minutes", 95),
                "c": notice("Update available", "Three packages can be upgraded", 3000)}},
            "history_count": 3, "history_more": false}),
        ),
        (
            "settings.desktop",
            json!({"data": {"preset": "focused"}, "message": ""}),
        ),
        (
            "audio",
            json!({"health": health(), "default_output": "out", "default_input": "in",
            "nodes": {"order": ["out", "hdmi", "in", "app"], "items": {
                "out": node("Built-in speakers", "output", 0.216, false),
                "hdmi": node("Monitor audio", "output", 0.5, true),
                "in": node("Headset microphone", "input", 0.512, false),
                "app": node("Music player", "playback", 0.125, false)}}}),
        ),
        (
            "network",
            json!({"health": health(), "wireless_enabled": true,
            "devices": {"order": ["eth0"], "items": {"eth0": {"name": "enp3s0", "kind": "ethernet", "connected": false}}},
            "access_points": {"order": ["home", "cafe", "guest"], "items": {
                "home": {"device": "wlan0", "name": "Home network", "strength": 82, "secured": true, "active": true, "connection": "c1", "frequency_mhz": 5180},
                "cafe": {"device": "wlan0", "name": "Cafe", "strength": 55, "secured": false, "active": false},
                "guest": {"device": "wlan0", "name": "Neighbour", "strength": 31, "secured": true, "active": false}}},
            "connections": {"order": ["c1", "c2", "v1"], "items": {
                "c1": {"name": "Home network", "kind": "wifi", "active": true, "ssid": "Home network", "autoconnect": true},
                "c2": {"name": "Office", "kind": "wifi", "active": false, "ssid": "Office"},
                "v1": {"name": "Work VPN", "kind": "wireguard", "active": true}}}}),
        ),
        (
            "bluetooth",
            json!({"health": health(),
            "adapters": {"order": ["hci0"], "items": {"hci0": {"name": "Laptop adapter", "powered": true, "discovering": false}}},
            "devices": {"order": ["d1", "d2", "d3"], "items": {
                "d1": {"adapter": "hci0", "name": "Wireless earbuds", "connected": true, "paired": true, "trusted": true, "pairing": false, "battery": 80},
                "d2": {"adapter": "hci0", "name": "Speaker", "connected": false, "paired": true, "trusted": false, "pairing": false},
                "d3": {"adapter": "hci0", "name": "Keyboard", "connected": false, "paired": false, "trusted": false, "pairing": false}}}}),
        ),
        (
            "displays",
            json!({"health": health(), "can_configure": true, "can_mirror": false,
            "scales": [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0],
            "outputs": [display_output("DP-1", 0, 1.0, few_modes(), "1920x1080@60.000Hz"),
                        display_output("HDMI-A-1", 1920, 1.25, many_modes(), "640x360@60.000Hz")]}),
        ),
        (
            "controls",
            json!({"health": health(), "night_light": {"enabled": true, "external": false}}),
        ),
        (
            "battery",
            json!({"health": health(), "percentage": 78.0, "charging": false}),
        ),
        (
            "settings.store.power",
            store(
                "power",
                1,
                json!({"profiles": {"enabled": true, "ac": "performance"}, "saver": {"enabled": true},
                    "idle": {"dim": 5, "sleep": 15}, "hardware": {"lid": "suspend", "button": "menu"}}),
            ),
        ),
        ("settings.store.profile", store("profile", 1, json!({}))),
        (
            "settings.store.software-input",
            store(
                "software-input",
                1,
                json!({"keyboardLayouts": "us,no", "touchpadEnabled": true}),
            ),
        ),
        (
            "shortcuts",
            json!({"health": health(), "items": {"order": ["k0", "k1", "k2"], "items": {
                "k0": {"key": "SUPER+Q", "description": "Close window"},
                "k1": {"key": "SUPER+SPACE", "description": "Open the launcher"},
                "k2": {"key": "SUPER+SHIFT+S", "description": "Take a screenshot"}}}}),
        ),
        (
            "settings.store.ai-settings",
            store("ai-settings", 1, json!({})),
        ),
    ]
}

/// A page as its golden draws it: the fixed topics, every row enabled, the countdown fixed.
fn golden_model(name: &str, page: &str, filter: &str, joining: bool) -> BTreeMap<String, Value> {
    let topics = topics_for_goldens();
    let zones = [
        "Africa/Cairo",
        "America/Chicago",
        "America/New_York",
        "Asia/Tokyo",
        "Europe/Oslo",
        "Europe/Paris",
        "Europe/Stockholm",
        "Pacific/Auckland",
    ];
    let desktop = json!({"lockMedia": true, "lockWeather": false, "lockNotifications": true, "clockFormat": "24-hour", "preset": "focused"});
    let mut fixed: BTreeMap<String, Arc<dyn Source>> = BTreeMap::from([(
        "settings.store.desktop".to_string(),
        Arc::new(bead_test::source::FakeSource::new(store("desktop", 1, desktop.clone())).unwrap())
            as Arc<dyn Source>,
    )]);
    for (topic, data) in &topics {
        let mut data = data.clone();
        if *topic == "capabilities" && page == "addons" {
            data["flags"]["ai"] = json!(false);
        }
        if *topic == "displays" && name == "settings-displays-keep-1" {
            data["pending"] = json!({"seconds": 20, "deadline_ms": 4_000_000_000_000_u64});
        }
        fixed.insert(
            (*topic).into(),
            Arc::new(bead_test::source::FakeSource::new(data).unwrap()),
        );
    }
    let settings = Settings::new(None, &root())
        .unwrap()
        .with_sources(fixed)
        .with_zones(&zones)
        .with_layouts(&[
            ("us", "English (US)"),
            ("no", "Norwegian"),
            ("de", "German"),
            ("nl", "Dutch"),
            ("fr", "French"),
        ])
        .with_status(status());
    let at = stores(page)
        .reconcile(&BTreeMap::from([(
            "settings.pick.text".into(),
            Value::Text(filter.into()),
        )]))
        .unwrap();
    settings.project(&at);
    if joining {
        settings.act("do:net-connect|guest", "", wake());
    }
    let mut model = settings.project(&at);
    let mut rows = Json::Array(nested_items(&model));
    enable_all(&mut rows);
    normalize_countdown(&mut rows);
    // (The fake topics are connected, but there is no daemon: methods are not advertised.)
    model.insert(
        "settings.items".into(),
        Value::list(rows.as_array().unwrap().clone()),
    );
    model.insert("settings.writable".into(), Value::Bool(true));
    model.insert("settings.search".into(), Value::Text(String::new()));
    model.insert("settings.pick.text".into(), Value::Text(filter.into()));
    model
}

#[test]
fn custom_page_goldens() {
    use super::settings_tests::{golden, harness};
    for (name, page, filter, joining) in [
        (
            "settings-date-time-language-2",
            "date-time-language",
            "",
            false,
        ),
        (
            "settings-date-time-filtered-1",
            "date-time-language",
            "eur",
            false,
        ),
        ("settings-notifications-2", "notifications", "", false),
        (
            "settings-workflows-1",
            "windows-workspaces/workflows",
            "",
            false,
        ),
        ("settings-lock-login-2", "lock-login", "", false),
        ("settings-sound-1", "sound", "", false),
        ("settings-network-1", "network", "", false),
        ("settings-network-password-1", "network", "", true),
        ("settings-bluetooth-1", "bluetooth", "", false),
        ("settings-displays-1", "displays", "", false),
        ("settings-displays-keep-1", "displays", "", false),
        ("settings-power-1", "power", "", false),
        ("settings-keyboard-mouse-1", "keyboard-mouse", "", false),
        (
            "settings-keyboard-layouts-1",
            "keyboard-mouse",
            "nor",
            false,
        ),
        ("settings-privacy-1", "privacy", "", false),
        ("settings-system-1", "system", "", false),
        // Both add-ons installed (the old page id), then with Nacre AI missing.
        ("settings-nacre-ai-1", "nacre-ai", "", false),
        ("settings-addons-1", "addons", "", false),
    ] {
        let mut h = harness(golden_model(name, page, filter, joining), 960, 640, 1.);
        golden(name, &mut h);
    }
}

/// The grey help lines of a page: section details, row descriptions and help rows.
fn help_lines(rows: &Json, out: &mut Vec<String>) {
    match rows {
        Json::Object(map) => {
            let help = map.get("kind") == Some(&json!("help")) && !map.contains_key("note");
            for key in ["description", "detail", "note"]
                .into_iter()
                .chain(help.then_some("label"))
            {
                if let Some(text) = map.get(key).and_then(Json::as_str) {
                    out.extend((!text.is_empty()).then(|| text.to_string()));
                }
            }
            map.values().for_each(|value| help_lines(value, out));
        }
        Json::Array(list) => list.iter().for_each(|value| help_lines(value, out)),
        _ => {}
    }
}
fn drawn_texts(h: &mut bead_test::Harness) -> Vec<(String, bead::render::Rect, String, f32)> {
    h.render().unwrap();
    h.scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text {
                rect,
                text,
                family,
                size,
                ..
            } => Some((text.clone(), *rect, family.clone(), *size)),
            _ => None,
        })
        .collect()
}

/// Why a drawn help piece loses lines: the painter wraps it at its box and drops what falls below, so the box must
/// be tall enough for every line it takes (a single line fits any box). Layout rounds a box to whole pixels, which
/// takes up to a pixel off `n` lines' `n * 1.4 * size`; the leading under the last line still holds its glyphs.
fn short_box(
    h: &bead_test::Harness,
    (text, rect, family, size): &(String, bead::render::Rect, String, f32),
) -> Option<String> {
    let lines = bead::render::text_lines(h.scene(), text, family, *size, rect.w.ceil()).unwrap();
    (lines > 1 && lines as f32 * size * 1.4 > rect.h + 1.).then(|| {
        format!(
            "{text:?} takes {lines} lines in a {} x {} px box",
            rect.w, rect.h
        )
    })
}

/// Help lines wrap to their full length at every window width (the minimum, the preferred minimum, the owner's
/// 941 px and the goldens' 960): each is drawn whole, in boxes tall enough for the lines the painter wraps it into,
/// so none is dropped below its box. Their rows grow to hold them: no line lies over other text. Kit rows count
/// their lines with the renderer's wrap (B0591d), so they also hold a text whose word ends exactly at the room, and
/// a word wider than the room.
#[test]
fn help_lines_wrap_to_their_full_length_at_every_width() {
    use super::settings_tests::harness;
    let Value::List(nav) = &golden_model("", "power", "", false)["settings.nav"] else {
        panic!()
    };
    let (mut cut, mut all) = (Vec::new(), Vec::new());
    for page in nav.iter().filter(|page| page["kind"] == "page") {
        let page = page["id"].as_str().unwrap();
        let model = golden_model("", page, "", false);
        let mut lines = Vec::new();
        help_lines(&Json::Array(nested_items(&model)), &mut lines);
        if let Value::Text(text) = &model["settings.description"] {
            lines.extend((!text.is_empty()).then(|| text.clone()));
        }
        for width in [544, 720, 941, 960] {
            let mut h = harness(model.clone(), width, 3000, 1.);
            let texts = drawn_texts(&mut h);
            for line in &lines {
                // One Text the painter wraps (a kit row), or measured lines broken at a space (dropped) or between letters.
                let Some(drawn) = (0..texts.len()).find_map(|start| {
                    let mut rest = line.as_str();
                    for (end, (text, ..)) in texts.iter().enumerate().skip(start) {
                        rest = rest.strip_prefix(text.as_str())?;
                        if rest.is_empty() {
                            return Some(start..=end);
                        }
                        rest = rest.strip_prefix(' ').unwrap_or(rest);
                    }
                    None
                }) else {
                    cut.push(format!("{page} at {width} px: {line:?} is not drawn whole"));
                    continue;
                };
                for piece in &texts[drawn.clone()] {
                    cut.extend(
                        short_box(&h, piece).map(|why| format!("{page} at {width} px: {why}")),
                    );
                    // A row that kept its height would let its lines run into the row under it.
                    let rect = piece.1;
                    let over = |other: &bead::render::Rect| {
                        rect.x < other.x + other.w - 0.5
                            && other.x < rect.x + rect.w - 0.5
                            && rect.y < other.y + other.h - 0.5
                            && other.y < rect.y + rect.h - 0.5
                    };
                    for (index, (other, other_rect, ..)) in texts.iter().enumerate() {
                        if !drawn.contains(&index) && !other.is_empty() && over(other_rect) {
                            cut.push(format!(
                                "{page} at {width} px: {:?} lies over {other:?}",
                                piece.0
                            ));
                        }
                    }
                }
            }
        }
        all.extend(lines);
    }
    // Kit rows at rooms that end exactly where a word does: the Chromium target's description (a 264 px word, wider
    // than rooms under it) and the longest other help line.
    let mut h = harness(golden_model("", "power", "", false), 960, 640, 1.);
    // A row description's family and caption size.
    let (_, _, family, size) = drawn_texts(&mut h)
        .into_iter()
        .find(|(text, _, _, size)| all.contains(text) && *size < 14.)
        .unwrap();
    let chromium = all
        .iter()
        .find(|line| line.contains("--load-extension="))
        .unwrap()
        .clone();
    let longest = all
        .iter()
        .filter(|line| **line != chromium)
        .max_by_key(|line| line.len())
        .unwrap()
        .clone();
    let dir = std::env::temp_dir().join(format!("nacre-kit-wrap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("behavior.luau"),
        "return {stores={},actions={pick=function(_) end},computed={}}\n",
    )
    .unwrap();
    let mut cases = 0;
    for line in [&chromium, &longest] {
        let words: Vec<&str> = line.split_whitespace().collect();
        for end in 1..words.len() {
            let room = bead::render::text_width(h.scene(), &words[..end].join(" "), &family, size)
                .unwrap()
                .ceil();
            if !(150. ..=480.).contains(&room) {
                continue;
            }
            cases += 1;
            std::fs::write(
                dir.join("main.luau"),
                r#"local ui=require("bead.ui")
local kit=require("bead.kit")
local text,room=[==[TEXT]==],ROOM
return ui.Column{id="root",width="100%",gap=4,
    kit.HelpText{id="help",text=text,width=room},
    kit.ChipsRow{id="chips",label="Chips",description=text,width=room+16,items={{id="a",label="A"}},on_change="pick"},
    -- The description beside a 46 px control, in a column exactly `room` wide.
    kit.FormRow{id="row",label="Row",description=text,width=room+16+46+12,ui.Box{id="box",width=46,height=24}},
    -- 116 px of room beside the box: the description goes under it, at the row's inner width.
    kit.FormRow{id="under",label="Under",description=text,width=room+16,ui.Box{id="box",width=room-140,height=24}}}
"#
                .replace("ROOM", &room.to_string())
                .replace("TEXT", line),
            )
            .unwrap();
            let mut kit = bead_test::Harness::load(
                &dir,
                Path::new("main.luau"),
                &root().join("palette.json"),
                BTreeMap::new(),
                bead_test::Config {
                    width: 600,
                    height: 3000,
                    scale: 1.,
                },
            )
            .unwrap();
            let drawn: Vec<_> = drawn_texts(&mut kit)
                .into_iter()
                .filter(|(text, ..)| text == line)
                .collect();
            if drawn.len() != 4 {
                cut.push(format!(
                    "kit rows at {room} px: {} of 4 descriptions drawn",
                    drawn.len()
                ));
            }
            cut.extend(drawn.iter().filter_map(|piece| {
                short_box(&kit, piece).map(|why| format!("kit row at {room} px: {why}"))
            }));
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(cases >= 8, "{cases} rooms");
    assert!(cut.is_empty(), "{}", cut.join("\n"));
}

/// A drop-down's field gives up width so its title keeps 128 px, and where the field would get less than that the
/// title goes above it: on every page, each select's title is drawn whole or cut in at least 128 px, and every
/// field ends inside the window.
#[test]
fn select_titles_keep_their_room_at_every_width() {
    use super::settings_tests::harness;
    let Value::List(nav) = &golden_model("", "power", "", false)["settings.nav"] else {
        panic!()
    };
    let (mut short, mut seen) = (Vec::new(), 0);
    for page in nav.iter().filter(|page| page["kind"] == "page") {
        let page = page["id"].as_str().unwrap();
        let model = golden_model("", page, "", false);
        let titles: Vec<String> = items(&model)
            .iter()
            .filter(|row| row["kind"] == "select")
            .filter_map(|row| row["label"].as_str().map(String::from))
            .collect();
        if titles.is_empty() {
            continue;
        }
        for width in [544, 640, 960] {
            let texts = drawn_texts(&mut harness(model.clone(), width, 3000, 1.));
            for title in &titles {
                seen += 1;
                // The longest such text: another row's title may be cut to its first letter.
                let drawn = texts
                    .iter()
                    .filter(|(text, ..)| {
                        text.strip_suffix('…').map_or(text == title, |cut| {
                            !cut.is_empty() && title.starts_with(cut)
                        })
                    })
                    .max_by_key(|(text, ..)| text.len());
                if !drawn.is_some_and(|(text, rect, ..)| text == title || rect.w >= 128.) {
                    let drawn = drawn.map(|(text, rect, ..)| (text, rect.w));
                    short.push(format!(
                        "{page} at {width} px: {title:?} drawn as {drawn:?}"
                    ));
                }
            }
            for (_, rect, ..) in texts.iter().filter(|(text, ..)| text == "expand_more") {
                if rect.x + rect.w > width as f32 {
                    short.push(format!(
                        "{page} at {width} px: a field ends at {}",
                        rect.x + rect.w
                    ));
                }
            }
        }
    }
    assert!(seen >= 6 && short.is_empty(), "{seen} titles: {short:#?}");
}

/// B0568 at 960 px: an opened search result far down its page is inside the content viewport once the reveal
/// has eased (the node Settings names is the row's own).
#[test]
fn an_opened_search_result_far_down_its_page_scrolls_into_view() {
    use super::settings_tests::harness;
    let mut near = Vec::new();
    for page in ["notifications", "power", "privacy", "appearance"] {
        let plain = golden_model("", page, "", false);
        let Some(row) = nested_items(&plain).iter().rev().find_map(|card| {
            card["rows"].as_array()?.last()?["id"]
                .as_str()
                .map(String::from)
        }) else {
            continue;
        };
        let mut model = golden_model("", &format!("{page}#{row}"), "", false);
        let Some(Value::Text(id)) = model.remove("bead.reveal") else {
            panic!("{page}#{row} is not revealed")
        };
        let mut h = harness(model, 960, 640, 1.);
        let place = |h: &bead_test::Harness| {
            let nodes = h.session.view_nodes();
            let port = nodes
                .iter()
                .find(|n| n.scroll_store.as_deref() == Some("settings.scroll"))
                .map(|n| bead::ui::rect(&n.draw))
                .expect("the content viewport");
            // Bead reveals any laid-out node (a layer), not only an interactive one.
            let row = h.scene().layers.iter().find(|l| l.id == id.as_str());
            let near: Vec<_> = h
                .scene()
                .layers
                .iter()
                .map(|l| format!("{:?}", l.id))
                .filter(|l| l.contains(".rows.k"))
                .take(12)
                .collect();
            (
                port,
                row.unwrap_or_else(|| panic!("no layer {id}: {near:#?}"))
                    .bounds,
            )
        };
        let (port, before) = place(&h);
        if before.y < port.y + port.h {
            near.push(page);
            continue;
        }
        h.update(BTreeMap::from([(
            "bead.reveal".into(),
            Value::Text(id.clone()),
        )]))
        .unwrap();
        std::thread::sleep(Duration::from_millis(250));
        h.update(BTreeMap::new()).unwrap();
        let (port, after) = place(&h);
        assert!(
            after.y >= port.y - 1. && after.y + after.h <= port.y + port.h + 1.,
            "{page}#{row}: {id} at y {} h {} in the viewport y {} h {}",
            after.y,
            after.h,
            port.y,
            port.h
        );
        assert_eq!(
            h.session.stores.get("bead.reveal"),
            Some(&Value::Text(String::new()))
        );
        return;
    }
    panic!("no page's last row is below the fold: {near:?}");
}

/// Measured lines without `max_lines` (Settings help) take at least one glyph a line, so a box no glyph fits
/// still ends: the text is drawn whole, a glyph a line, instead of looping until the markup budget stops it.
#[test]
fn text_lines_take_a_glyph_a_line_when_none_fits() {
    let dir = std::env::temp_dir().join(format!("nacre-text-lines-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        root().join("ui/components/text-lines.luau"),
        dir.join("text-lines.luau"),
    )
    .unwrap();
    std::fs::write(
        dir.join("behavior.luau"),
        "return {stores={},actions={},computed={}}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.luau"),
        r#"local ui=require("bead.ui")
local Lines=require("./text-lines")
return ui.Column{id="root",width="100%",height="100%",
    Lines{id="lines",text="Wrap me",width=1,line_height=16,font_size=13,color="onSurface"}}
"#,
    )
    .unwrap();
    crate::i18n::init();
    let mut h = bead_test::Harness::load(
        &dir,
        Path::new("main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        bead_test::Config {
            width: 200,
            height: 400,
            scale: 1.,
        },
    )
    .unwrap();
    let texts: Vec<String> = drawn_texts(&mut h)
        .into_iter()
        .map(|(text, ..)| text)
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(texts, ["W", "r", "a", "p", "m", "e"]);
}

/// The header names the open page at its right, inside the window, at the smallest and the owner's width.
#[test]
fn the_header_names_the_page_at_its_right() {
    use super::settings_tests::harness;
    let model = golden_model("", "lock-login", "", false);
    let Value::Text(title) = model["settings.title"].clone() else {
        panic!()
    };
    for width in [544_u32, 941] {
        let mut h = harness(model.clone(), width, 640, 1.);
        let texts = drawn_texts(&mut h);
        let named: Vec<_> = texts
            .iter()
            .filter(|(text, rect, ..)| *text == title && rect.y < 64.)
            .collect();
        let [(text, rect, family, size)] = named[..] else {
            panic!("{width} px: the header names {named:?}")
        };
        let need = bead::render::text_width(h.scene(), text, family, *size).unwrap();
        assert!(
            rect.x > width as f32 / 2. && rect.x + need <= width as f32 && need <= rect.w + 0.5,
            "{width} px: {text:?} at {rect:?} needs {need} px"
        );
    }
}

#[test]
fn search_finds_the_new_pages_and_their_actions() {
    let settings = Settings::new(None, &root()).unwrap();
    let find = |query: &str| {
        let at = Stores::default()
            .reconcile(&BTreeMap::from([
                ("settings.page".into(), Value::Text("appearance".into())),
                ("settings.search".into(), Value::Text(query.into())),
            ]))
            .unwrap();
        items(&settings.project(&at))
    };
    // Pages by label, registry actions by label, settings by their words.
    assert!(
        find("bluetooth")
            .iter()
            .any(|r| r["id"] == "page:bluetooth")
    );
    assert!(find("sound").iter().any(|r| r["id"] == "page:sound"));
    assert!(
        find("lock screen")
            .iter()
            .any(|r| r["id"] == "action:lock-login.lock-now")
    );
    assert!(
        find("repeat")
            .iter()
            .any(|r| r["id"] == "setting:keyboard-mouse.keyboard.keyRepeatRate")
    );
    assert!(find("profile").iter().any(|r| r["page"] == "power"));
    assert!(find("clipboard").iter().any(|r| r["page"] == "privacy"));
}

#[test]
fn current_scene_goldens() {
    crate::i18n::init();
    use super::settings_tests::golden;
    let settings = Settings::new(None, &root()).unwrap();
    let mut model = settings.project(&stores("wallpaper"));
    let mut sections = nested_items(&model);
    for section in &mut sections {
        if let Some(rows) = section["rows"].as_array_mut() {
            for row in rows {
                if row["kind"] == "wallpaper-scene" {
                    row["preview"] = json!("wallpaper:current:fixture");
                    row["name"] = json!("Generated landscape.jpg");
                    row["scene_kind"] = json!("Still");
                    row["enabled"] = json!(true);
                }
            }
        }
    }
    model.insert("settings.items".into(), Value::list(sections));
    model.insert("settings.writable".into(), Value::Bool(true));
    for scale in [1., 1.5] {
        let mut h = bead_test::Harness::load_with_icons(
            &root(),
            std::path::Path::new("settings/main.luau"),
            &root().join("palette.json"),
            model.clone(),
            bead_test::Config {
                width: 960,
                height: 760,
                scale,
            },
            BTreeMap::from([(
                "wallpaper:current:fixture".into(),
                root().join("sample.png"),
            )]),
        )
        .unwrap();
        golden(&format!("settings-wallpaper-scene-{scale}"), &mut h);
    }
}

// Scene compilation is synchronous: keep the fake socket server runnable while
// it runs, including replies to the client's one-second registry refresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn current_scene_picker_dispatches_once_on_pointer_release() {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let mut l = lab(vec![], &["ui.dispatch"]).await;
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let cold = crate::sound::fallback(colors.get("surface").unwrap());
    let session =
        bead::ui::Session::new(root(), "settings/main.luau".into(), palette, colors, cold);
    let mut runtime = crate::reload::Runtime::new(session)
        .with_settings(Some(l.client.clone()), &root())
        .unwrap();
    runtime.services(Box::new(|_| {}));
    runtime.viewport(960, 760);
    runtime.stage(UiEvent::Reload).unwrap();
    runtime.commit();
    runtime
        .stage(UiEvent::Model(BTreeMap::from([(
            "settings.page".into(),
            Value::Text("wallpaper".into()),
        )])))
        .unwrap();
    runtime.commit();
    let button = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| node.action_arg == Some(Value::Text("do:open|wallpaper".into())))
        .expect("Current scene offers its picker action");
    let rect = bead::ui::rect(&button.draw);
    runtime
        .stage(UiEvent::Click {
            x: rect.x + rect.w / 2.,
            y: rect.y + rect.h / 2.,
        })
        .unwrap();
    runtime.commit();
    l.barrier().await;
    assert!(
        l.calls.try_recv().is_err(),
        "pressing must not activate a release button"
    );
    runtime.stage(UiEvent::Release).unwrap();
    runtime.commit();
    assert_eq!(
        l.call().await,
        (
            "ui.dispatch".into(),
            json!({"target":"nacre","method":"mode","args":["wallpaper"]})
        )
    );
    assert_eq!(
        runtime.session.stores.get("bead.pressed"),
        Some(&Value::Bool(false))
    );
    l.barrier().await;
    assert!(l.calls.try_recv().is_err(), "release dispatches once");
}
