// SPDX-License-Identifier: GPL-3.0-only
//! B0049: control-center sources against fixtures, tile-store persistence against a fake
//! daemon, the Luau view's drag reorder, and goldens for the four pages.
use super::*;
use crate::launcher_quick::Quick;
use crate::nacre_source::Config;
use bead_test::{Harness, Input, source::FakeSource};
use nacre_protocol::{Capability, ErrorCode, Failure, Message, Reply, framing};
use std::{collections::BTreeSet, path::Path, sync::Mutex};
use tokio::{io::BufReader, net::UnixListener, sync::mpsc};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
fn health() -> Json {
    json!({"available": true, "stale": false})
}
/// PipeWire `node.name`s as the daemon publishes them (N0059): dots, dashes and underscores.
const OUT: &str = "alsa_output.pci-0000_00_1f.3.analog-stereo";
const IN: &str = "alsa_input.usb-Fixture_Mic-00.mono-fallback";
fn audio() -> Json {
    json!({"health": health(), "default_output": OUT, "default_input": IN, "nodes": {"order": [OUT, IN], "items": {
        OUT: {"name": "Speakers", "kind": "output", "volume": 0.125, "muted": false, "ready": true,
            "readback": {"perceptual_volume": 0.5, "linear_volume": 0.125, "muted": false}},
        IN: {"name": "Mic", "kind": "input", "volume": 0.512, "muted": true, "ready": true}}}})
}
fn network() -> Json {
    json!({"health": health(), "wireless_enabled": true,
        "devices": {"items": {"d": {"name":"Wi-Fi","kind":"wireless","connected":true}}, "order": ["d"]}, "connections": {"items": {}, "order": []},
        "access_points": {"order": ["ap"], "items": {"ap": {"device": "d", "name": "Home", "strength": 70, "secured": true, "active": true}}}})
}
fn bluetooth() -> Json {
    json!({"health": health(),
        "adapters": {"order": ["hci0"], "items": {"hci0": {"name": "hci0", "powered": true, "discovering": false}}},
        "devices": {"order": ["d1"], "items": {"d1": {"name": "Buds", "connected": true, "adapter":"hci0", "paired":true, "trusted":true, "pairing":false}}}})
}
/// N0062 `vpn`: one connected WireGuard profile and one idle VPN-plugin profile.
fn vpn() -> Json {
    json!({"health": health(), "connections": {"order": ["home", "work"], "items": {
        "home": {"name": "Home WG", "kind": "wireguard", "uuid": "bbbbbbbb-1111-4222-8333-444444444444", "state": "connected", "active": true},
        "work": {"name": "Work VPN", "kind": "vpn", "uuid": "aaaaaaaa-1111-4222-8333-444444444444", "state": "disconnected", "active": false}}}})
}
fn power() -> Json {
    json!({"health": health(), "active": "balanced",
        "profiles": {"order": ["power-saver", "balanced", "performance"], "items": {
            "power-saver": {"name": "power-saver", "available": true},
            "balanced": {"name": "balanced", "available": true},
            "performance": {"name": "performance", "available": false}}}})
}
fn battery() -> Json {
    json!({"health": health(), "percentage": 78.0, "charging": false, "state": 2,
        "time_to_empty_seconds": 7380, "on_battery": true})
}
fn notifications() -> Json {
    json!({"health": health(), "do_not_disturb": false})
}
fn controls() -> Json {
    json!({"health": health(), "brightness": {"DP-1": 40, "eDP-1": 60}, "keyboard": {"level": 1, "max": 3},
        "airplane": {"enabled": false}, "night_light": {"enabled": false, "external": false},
        "stay_awake": {"enabled": false}, "recorder": {"recording": false}, "appearance": {"mode": "dark"}})
}
/// The daemon's `dashboard.calendar` payload with two events (the dashboard's Today page lists the same rows).
fn calendar() -> Json {
    json!({"health": health(), "configured": true, "events": {"order": ["e1", "e2"], "items": {
        "e1": {"title": "Dentist", "start": 1797000000, "time": "09:30", "date": "2026-12-18"},
        "e2": {"title": "Team lunch", "start": 1797080000, "time": "12:00", "date": "2026-12-19"}}}})
}
fn topic_data(name: &str) -> Json {
    match name {
        "controls" => controls(),
        "audio" => audio(),
        "network" => network(),
        "bluetooth" => bluetooth(),
        "vpn" => vpn(),
        "power.profiles" => power(),
        "battery" => battery(),
        "dashboard.calendar" => calendar(),
        _ => notifications(),
    }
}
fn store(tiles: Json, rev: u64) -> Json {
    json!({"store": STORE, "rev": rev, "exists": true, "data": {"version": 2, "tiles": tiles}, "dirty": false})
}
/// The catalog views main.rs hands the control centre (the status dropdowns left it, lead 2026-12-23).
fn views() -> Vec<String> {
    [
        "session",
        "dashboard-clipboard",
        "dashboard-system",
        "dashboard-notifications",
    ]
    .map(String::from)
    .to_vec()
}
fn stores(pairs: &[(&str, Value)]) -> Stores {
    Stores::default()
        .reconcile(
            &pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
        .unwrap()
}
fn ids(list: Vec<&str>) -> Value {
    Value::list(list.into_iter().map(|id| json!({"id": id})).collect())
}
fn offline() -> ControlCenter {
    let topics = TOPICS
        .iter()
        .map(|name| {
            (
                *name,
                Arc::new(FakeSource::new(topic_data(name)).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    let saved = Arc::new(FakeSource::new(store(json!(["volume", "network", "dnd"]), 3)).unwrap());
    ControlCenter::new(None, topics, Some(saved), views())
}
fn source<'a>(out: &'a BTreeMap<String, Value>, id: &str) -> &'a Json {
    let Value::List(items) = &out["cc.src"] else {
        panic!("cc.src");
    };
    items
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no source {id}"))
}

fn with_store(data: Json) -> BTreeMap<String, Value> {
    let topics = TOPICS
        .iter()
        .map(|name| {
            (
                *name,
                Arc::new(FakeSource::new(topic_data(name)).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    let saved = Arc::new(
        FakeSource::new(
            json!({"store": STORE, "rev": 1, "exists": true, "data": data, "dirty": false}),
        )
        .unwrap(),
    );
    ControlCenter::new(None, topics, Some(saved), views()).project(&Stores::default())
}

#[test]
fn an_earlier_default_set_is_the_unedited_default_until_revision_two() {
    // The Nacre registry default (and QML's earlier slider set) must not hide the current default tiles (B0091).
    let nine = json!([
        "volume",
        "brightness",
        "network",
        "bluetooth",
        "battery",
        "night",
        "dnd",
        "awake",
        "appearance"
    ]);
    assert_eq!(
        with_store(json!({"tiles": nine}))["cc.saved_known"],
        Value::Bool(false)
    );
    assert_eq!(
        with_store(json!({"version": 2, "tiles": nine}))["cc.saved_known"],
        Value::Bool(false)
    );
    let revised = with_store(json!({"version": 2, "defaultsRevision": 2, "tiles": nine}));
    assert_eq!(
        revised["cc.saved_known"],
        Value::Bool(true),
        "a revision-2 store is the user's own choice"
    );
    let edited = with_store(json!({"tiles": ["volume", "network"]}));
    assert_eq!(edited["cc.saved"], ids(vec!["volume", "network"]));
}

#[test]
fn sources_read_the_published_topics_and_hide_what_is_missing() {
    let out = offline().project(&Stores::default());
    let volume = source(&out, "audio.output");
    assert_eq!(volume["value"], 50.);
    assert_eq!(volume["status"], "50%");
    assert_eq!(volume["icon"], "volume_up");
    let mic = source(&out, "audio.input");
    assert_eq!(mic["on"], true, "muted input");
    assert_eq!(
        mic["value"], 80.,
        "cube root of the linear volume without readback"
    );
    assert_eq!(source(&out, "network.wifi")["status"], "Home");
    assert_eq!(source(&out, "bluetooth.power")["status"], "Buds");
    assert_eq!(source(&out, "power.profile")["status"], "Balanced");
    assert_eq!(source(&out, "notifications.dnd")["on"], false);
    // No daemon link: nothing is actionable, the tiles are read-only.
    assert_eq!(volume["toggle"], false);
    assert_eq!(volume["set"], false);
    // Contracts nobody publishes yield no source at all.
    let Value::List(all) = &out["cc.src"] else {
        panic!()
    };
    assert!(all.iter().all(|s| s["id"] != "screenshot.capture"));
    assert_eq!(source(&out, "brightness.level")["status"], "60%");
    assert_eq!(source(&out, "brightness.level")["set"], false);
    assert_eq!(out["cc.battery"], Value::Text("78%".into()));
    assert_eq!(out["cc.saved_known"], Value::Bool(true));
    assert_eq!(out["cc.saved"], ids(vec!["volume", "network", "dnd"]));
    assert_eq!(out["cc.writable"], Value::Bool(false));
}

#[test]
fn stale_or_unavailable_topics_publish_no_source() {
    let control = offline();
    let mut bad = network();
    bad["health"]["stale"] = json!(true);
    let topics: Vec<_> = TOPICS
        .iter()
        .map(|name| {
            let data = if *name == "network" {
                bad.clone()
            } else {
                topic_data(name)
            };
            (
                *name,
                Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    let out = ControlCenter::new(None, topics, None, views()).project(&Stores::default());
    let Value::List(all) = &out["cc.src"] else {
        panic!()
    };
    assert!(all.iter().all(|s| s["id"] != "network.wifi"));
    assert_eq!(out["cc.saved_known"], Value::Bool(false));
    // A hidden panel projects nothing once it has been shown (a prepared one lays out its sections).
    control.project(&stores(&[("panel.open", Value::Bool(true))]));
    assert!(
        control
            .project(&stores(&[("panel.open", Value::Bool(false))]))
            .is_empty()
    );
}

// ---- fake daemon -----------------------------------------------------------------------

pub(crate) struct Lab {
    dir: std::path::PathBuf,
    pub(crate) client: Client,
    calls: mpsc::UnboundedReceiver<(String, Json)>,
    fail: Arc<Mutex<BTreeMap<String, ErrorCode>>>,
    pub(crate) subs: mpsc::UnboundedReceiver<Vec<String>>,
    pub(crate) unsubs: mpsc::UnboundedReceiver<Vec<String>>,
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
pub(crate) async fn lab(methods: &[&str]) -> Lab {
    lab_with(methods, controls()).await
}
async fn lab_with(methods: &[&str], published: Json) -> Lab {
    lab_with_permanent(methods, published, Vec::new()).await
}
async fn lab_with_permanent(methods: &[&str], published: Json, permanent: Vec<String>) -> Lab {
    lab_with_payloads(methods, published, permanent, notifications()).await
}
async fn lab_with_payloads(
    methods: &[&str],
    published: Json,
    permanent: Vec<String>,
    notices: Json,
) -> Lab {
    lab_full(methods, published, permanent, notices, BTreeMap::new()).await
}
/// A daemon whose named topics publish the given payloads instead of the shared fixtures.
async fn lab_topics(methods: &[&str], topics: &[(&str, Json)]) -> Lab {
    let topics = topics
        .iter()
        .map(|(n, d)| (n.to_string(), d.clone()))
        .collect();
    lab_full(methods, controls(), Vec::new(), notifications(), topics).await
}
async fn lab_full(
    methods: &[&str],
    published: Json,
    permanent: Vec<String>,
    notices: Json,
    topics: BTreeMap<String, Json>,
) -> Lab {
    use std::os::unix::fs::PermissionsExt;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cc-lab-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (calls_tx, calls) = mpsc::unbounded_channel();
    let (subs_tx, subs) = mpsc::unbounded_channel();
    let (unsubs_tx, unsubs) = mpsc::unbounded_channel();
    let fail: Arc<Mutex<BTreeMap<String, ErrorCode>>> = Default::default();
    let failing = fail.clone();
    let notices = Arc::new(notices);
    let overrides = Arc::new(topics);
    let advertised: Vec<String> = methods.iter().map(|m| m.to_string()).collect();
    tokio::spawn(async move {
        let mut boot = 0;
        // The store lives in the daemon: one revision, bumped by every accepted write.
        let mut rev = 3u64;
        let mut tiles = json!(["volume", "network", "dnd"]);
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            boot += 1;
            let (read, mut writer) = stream.into_split();
            let (inbox, mut incoming) = mpsc::unbounded_channel();
            tokio::spawn(async move {
                let mut reader = framing::Reader::new(BufReader::new(read));
                while let Ok(Some(message)) = reader.next().await {
                    if inbox.send(message).is_err() {
                        break;
                    }
                }
            });
            let Some(Message::Hello { .. }) = incoming.recv().await else {
                continue;
            };
            let method = |_: &String| nacre_protocol::Method {
                v: 1,
                class: Capability::Desktop,
                timeout: 3000,
                params: json!({"type": "object"}),
                result: json!({}),
            };
            let mut methods = nacre_protocol::core_methods();
            methods.extend(advertised.iter().map(|m| (m.clone(), method(m))));
            framing::write(
                &mut writer,
                &Message::Welcome {
                    proto: 1,
                    min: 1,
                    boot: format!("cc-boot-{boot}"),
                    topics: TOPICS
                        .iter()
                        .chain([&STORE_TOPIC])
                        .chain([&"dashboard.updates", &"capabilities"])
                        .map(|name| (name.to_string(), 1))
                        .collect(),
                    methods,
                    frame_ms: None,
                },
            )
            .await
            .unwrap();
            while let Some(message) = incoming.recv().await {
                match message {
                    Message::Sub { topics } => {
                        let _ = subs_tx.send(topics.clone());
                        for topic in topics {
                            let data = if topic == STORE_TOPIC {
                                store(tiles.clone(), rev)
                            } else if topic == "dashboard.updates" {
                                json!({"health": health(), "count": 0, "text": "No updates"})
                            } else if topic == "capabilities" {
                                json!({"health": health(), "flags": {"ai": true, "brain": false}})
                            } else if topic == "controls" {
                                published.clone()
                            } else if let Some(data) = overrides.get(&topic) {
                                data.clone()
                            } else if topic == "notifications" {
                                (*notices).clone()
                            } else {
                                topic_data(&topic)
                            };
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
                    Message::Unsub { topics } => {
                        let _ = unsubs_tx.send(topics);
                    }
                    Message::Call { id, m, p, .. } => {
                        let _ = calls_tx.send((m.clone(), p.clone()));
                        let code = failing.lock().unwrap().get(&m).cloned();
                        let reply = if let Some(code) = code {
                            Reply::Err {
                                err: Failure::new(code, "refused", false),
                            }
                        } else if m == SET {
                            if p["rev"] == rev {
                                rev += 1;
                                tiles = p["value"].clone();
                                Reply::Ok {
                                    ok: store(tiles.clone(), rev),
                                }
                            } else {
                                Reply::Err {
                                    err: Failure::new(ErrorCode::StaleRevision, "stale", true),
                                }
                            }
                        } else {
                            Reply::Ok {
                                ok: json!({"changed": true}),
                            }
                        };
                        framing::write(&mut writer, &Message::Ret { id, reply })
                            .await
                            .unwrap();
                    }
                    _ => {}
                }
            }
        }
    });
    let client = Client::start(Config::new(socket, permanent)).unwrap();
    Lab {
        dir,
        client,
        calls,
        fail,
        subs,
        unsubs,
    }
}
async fn control_for(lab: &Lab) -> ControlCenter {
    control_with(lab, 13).await
}
/// A control centre that waits until `sources` data sources are projected.
async fn control_with(lab: &Lab, sources: usize) -> ControlCenter {
    for _ in 0..500 {
        if lab.client.snapshot().connected && lab.client.status().boot.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let topics = TOPICS
        .iter()
        .map(|name| {
            (
                *name,
                Arc::new(lab.client.lease_topic(name).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    let store = Arc::new(lab.client.lease_topic(STORE_TOPIC).unwrap()) as Arc<dyn Source>;
    let control = ControlCenter::new(Some(lab.client.clone()), topics, Some(store), views());
    // Wait for the leased topics to deliver their first snapshots.
    for _ in 0..500 {
        let out = control.project(&Stores::default());
        if out["cc.saved_known"] == Value::Bool(true) && source_count(&out) >= sources {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    control
}
fn source_count(out: &BTreeMap<String, Value>) -> usize {
    match &out["cc.src"] {
        Value::List(items) => items.len(),
        _ => 0,
    }
}
async fn call(lab: &mut Lab) -> (String, Json) {
    tokio::time::timeout(Duration::from_secs(5), lab.calls.recv())
        .await
        .expect("no call reached the daemon")
        .unwrap()
}
async fn settle(control: &ControlCenter, st: &Stores) -> BTreeMap<String, Value> {
    for _ in 0..30 {
        control.project(st);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    control.project(st)
}
fn draft(list: Vec<&str>) -> Stores {
    stores(&[("cc.edited", Value::Bool(true)), ("cc.order", ids(list))])
}
const ALL: [&str; 6] = [
    "audio.set_mute",
    "audio.set_volume",
    "network.set_wifi",
    "bluetooth.set_power",
    "notifications.set_dnd",
    SET,
];

#[test]
fn launcher_quick_runtime_calls_only_on_release_and_keeps_search_focus() {
    use bead::wayland::{SceneSource, UiEvent};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();
    crate::i18n::init();
    let mut lab = rt.block_on(lab(&[
        "notifications.set_dnd",
        "night_light.set",
        "stay_awake.set",
    ]));
    let h = Harness::load(
        &root(),
        Path::new("ui/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        bead_test::Config {
            width: 1920,
            height: 1200,
            scale: 1.,
        },
    )
    .unwrap();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_launcher(None)
        .unwrap()
        .with_launcher_quick(Quick::lease(lab.client.clone()).unwrap())
        .unwrap();
    for _ in 0..500 {
        runtime.stage(UiEvent::Model(BTreeMap::new())).unwrap();
        runtime.commit();
        if runtime
            .session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("launcher.quick"))
            .count()
            == 3
        {
            break;
        }
        rt.block_on(tokio::time::sleep(Duration::from_millis(10)));
    }
    for (id, method) in [
        ("actions.controls.dnd", "notifications.set_dnd"),
        ("actions.controls.night-light", "night_light.set"),
        ("actions.controls.stay-awake", "stay_awake.set"),
    ] {
        let node = runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.action.as_deref() == Some("launcher.quick")
                    && node.action_arg == Some(Value::Text(id.into()))
            })
            .expect("published Quick button");
        let rect = bead::ui::rect(&node.draw);
        let (x, y) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
        runtime.stage(UiEvent::Hover { x, y }).unwrap();
        runtime.commit();
        runtime.stage(UiEvent::Click { x, y }).unwrap();
        runtime.commit();
        assert!(
            lab.calls.try_recv().is_err(),
            "press must not change daemon state"
        );
        runtime.stage(UiEvent::Release).unwrap();
        runtime.commit();
        assert_eq!(
            rt.block_on(call(&mut lab)),
            (method.into(), json!({"enabled": true}))
        );
        assert_eq!(
            runtime.session.stores.get("bead.focused"),
            Some(&Value::Text("launcher.search".into()))
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn launcher_quick_calls_published_toggles_and_releases_all_topic_leases() {
    let methods = ["notifications.set_dnd", "night_light.set", "stay_awake.set"];
    let mut controls = controls();
    controls["night_light"]["enabled"] = json!(true);
    controls["stay_awake"]["enabled"] = json!(true);
    let mut notices = notifications();
    notices["do_not_disturb"] = json!(true);
    let mut lab = lab_with_payloads(&methods, controls, Vec::new(), notices).await;
    let quick = Quick::lease(lab.client.clone()).unwrap();
    let mut projected = BTreeMap::new();
    for _ in 0..500 {
        projected = quick.project(&Stores::default());
        let Value::List(rows) = &projected["launcher.quick"] else {
            panic!("quick rows")
        };
        if rows
            .iter()
            .all(|row| row["status"].as_str().is_some_and(|s| s != "—"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(projected["launcher.updates.count"], Value::Number(0.));
    let Value::List(rows) = &projected["launcher.quick"] else {
        panic!("quick rows")
    };
    assert!(
        rows.iter()
            .all(|row| row["on"] == true && row["enabled"] == true)
    );
    let ids = [
        (
            "actions.controls.dnd",
            "notifications.set_dnd",
            json!({"enabled": false}),
        ),
        (
            "actions.controls.night-light",
            "night_light.set",
            json!({"enabled": false}),
        ),
        (
            "actions.controls.stay-awake",
            "stay_awake.set",
            json!({"enabled": false}),
        ),
    ];
    for (index, (id, method, params)) in ids.iter().enumerate() {
        quick.act(id);
        if index == 0 {
            // The first request occupies the source's guarded in-flight slot immediately.
            quick.act(id);
        }
        assert_eq!(call(&mut lab).await, ((*method).into(), params.clone()));
        for _ in 0..30 {
            quick.project(&Stores::default());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    assert!(
        lab.calls.try_recv().is_err(),
        "duplicate pending action was sent"
    );
    drop(quick);
    let mut released = Vec::new();
    for _ in 0..500 {
        while let Ok(topics) = lab.unsubs.try_recv() {
            released.extend(topics);
        }
        if [
            "controls",
            "notifications",
            "dashboard.updates",
            "capabilities",
        ]
        .iter()
        .all(|topic| released.iter().any(|item| item == topic))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    for topic in [
        "controls",
        "notifications",
        "dashboard.updates",
        "capabilities",
    ] {
        assert!(
            released.iter().any(|item| item == topic),
            "missing lease release for {topic}: {released:?}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn launcher_quick_reuses_permanent_notifications_subscription() {
    let mut lab = lab_with_permanent(&[], controls(), vec!["notifications".into()]).await;
    let quick = Quick::lease(lab.client.clone()).unwrap();
    let mut projected = BTreeMap::new();
    for _ in 0..500 {
        projected = quick.project(&Stores::default());
        let Value::List(rows) = &projected["launcher.quick"] else {
            panic!("quick rows")
        };
        if rows[0]["status"]
            .as_str()
            .is_some_and(|status| status != "—")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let Value::List(rows) = &projected["launcher.quick"] else {
        panic!("quick rows")
    };
    assert_eq!(rows[0]["on"], false);
    drop(quick);
    let mut released = Vec::new();
    for _ in 0..500 {
        while let Ok(topics) = lab.unsubs.try_recv() {
            released.extend(topics);
        }
        if released.contains(&"controls".into()) && released.contains(&"dashboard.updates".into()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(released.contains(&"controls".into()));
    assert!(released.contains(&"dashboard.updates".into()));
    assert!(
        !released.contains(&"notifications".into()),
        "permanent notifications topic was unsubscribed"
    );
}

/// The UI provider owns a permanent notifications subscription in daemon mode.
/// Opening and closing either control view must share it and retain history.
#[tokio::test(flavor = "current_thread")]
async fn notification_views_share_permanent_history_and_release_only_their_leases() {
    let notices = json!({"health": health(), "do_not_disturb": false,
        "history_count": 1, "history_more": false, "history_storage": {"ready": true, "writable": true},
        "history": {"order": ["saved"], "items": {"saved": {"app_name": "Fixture", "summary": "Saved notification", "body": "From disk",
            "icon":"fixture-mail","desktop_entry":"fixture-mail.desktop","image_path":"/tmp/fixture-mail.png"}}}});
    let mut lab = lab_with_payloads(
        &["notifications.clear"],
        controls(),
        vec!["notifications".into()],
        notices,
    )
    .await;
    let control = ControlCenter::new(
        Some(lab.client.clone()),
        ["notifications", "controls"]
            .into_iter()
            .map(|name| (name, lab.client.view_topic(name).unwrap()))
            .collect(),
        None,
        Vec::new(),
    );
    let mut projected = BTreeMap::new();
    for _ in 0..500 {
        projected = control.project(&Stores::default());
        if projected.get("cc.notice_ready") == Some(&Value::Bool(true)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(projected["cc.notice_ready"], Value::Bool(true));
    assert_eq!(projected["cc.notice_count"], Value::Number(1.));
    let Value::List(rows) = &projected["cc.notices"] else {
        panic!("history rows")
    };
    assert_eq!(rows[0]["summary"], "Saved notification");
    assert_eq!(rows[0]["icon"], "fixture-mail");
    assert_eq!(rows[0]["desktop_entry"], "fixture-mail.desktop");
    assert_eq!(rows[0]["image_path"], "/tmp/fixture-mail.png");
    assert_eq!(projected["cc.notice_clear"], Value::Bool(true));
    drop(control);
    let mut released = Vec::new();
    for _ in 0..500 {
        while let Ok(topics) = lab.unsubs.try_recv() {
            released.extend(topics);
        }
        if released.contains(&"controls".into()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(released.contains(&"controls".into()));
    assert!(!released.contains(&"notifications".into()));
    let reopened = lab.client.view_topic("notifications").unwrap();
    assert_eq!(reopened.snapshot().data["history_count"], 1);
}

#[tokio::test(flavor = "current_thread")]
async fn tiles_call_only_published_methods_with_the_current_state() {
    let mut lab = lab(&ALL).await;
    let control = control_for(&lab).await;
    let out = control.project(&Stores::default());
    assert_eq!(source(&out, "network.wifi")["toggle"], true);
    assert_eq!(source(&out, "audio.output")["set"], true);
    assert_eq!(source(&out, "audio.input")["toggle"], true);
    assert_eq!(
        source(&out, "brightness.level")["set"],
        false,
        "not advertised"
    );
    assert_eq!(out["cc.writable"], Value::Bool(true));

    control.act("toggle:network.wifi");
    assert_eq!(
        call(&mut lab).await,
        ("network.set_wifi".into(), json!({"enabled": false}))
    );
    control.act("toggle:bluetooth.power");
    assert_eq!(
        call(&mut lab).await,
        (
            "bluetooth.set_power".into(),
            json!({"adapter": "hci0", "powered": false})
        )
    );
    control.act("toggle:notifications.dnd");
    assert_eq!(
        call(&mut lab).await,
        ("notifications.set_dnd".into(), json!({"enabled": true}))
    );
    control.act("toggle:audio.output");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_mute".into(),
            json!({"target": "sink", "muted": true})
        )
    );
    control.act("toggle:audio.input");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_mute".into(),
            json!({"target": "source", "muted": false})
        )
    );
    // The slider is perceptual, the daemon's level linear: the cube of the slider.
    settle(&control, &Stores::default()).await;
    control.act("set:audio.output:60");
    let (method, params) = call(&mut lab).await;
    assert_eq!(method, "audio.set_volume");
    assert_eq!(params["target"], "sink");
    assert!((params["value"].as_f64().unwrap() - 0.216).abs() < 1e-9);
    settle(&control, &Stores::default()).await;
    control.act("set:audio.input:100");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_volume".into(),
            json!({"target": "source", "value": 1.0})
        )
    );
    // Unadvertised verbs, unknown sources and garbage send nothing.
    control.act("set:brightness.level:50");
    control.act("press:screenshot.capture");
    control.act("set:audio.output:nan");
    control.act("");
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    // Absolute targets must be sent even if a possibly stale topic already matches.
    control.act("set:audio.output:50");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_volume".into(),
            json!({"target":"sink","value":0.125})
        )
    );
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    control.act("set:audio.output:100");
    let (_, params) = call(&mut lab).await;
    assert_eq!(params["value"], 1.0);
}

const CONTROLS: [&str; 12] = [
    "brightness.set",
    "keyboard_light.set",
    "power.set_profile",
    "airplane.set",
    "night_light.set",
    "stay_awake.set",
    "recorder.start",
    "recorder.stop",
    "screenshot.capture",
    "color_picker.pick",
    "wallpaper.next",
    "appearance.set_mode",
];

#[tokio::test(flavor = "current_thread")]
async fn every_n0046_tile_calls_its_method_with_absolute_values() {
    let mut lab = lab(&CONTROLS).await;
    let control = control_for(&lab).await;
    let out = control.project(&Stores::default());
    let brightness = source(&out, "brightness.level");
    assert_eq!(
        (brightness["value"].clone(), brightness["set"].clone()),
        (json!(60.), json!(true)),
        "the internal panel, not the first output"
    );
    assert_eq!(source(&out, "keyboard.backlight")["value"], 33.);
    assert_eq!(source(&out, "keyboard.backlight")["value_steps"], 3.);
    assert_eq!(source(&out, "appearance.mode")["status"], "Dark");
    assert_eq!(source(&out, "recorder.state")["status"], "Off");
    let profile = source(&out, "power.profile");
    assert_eq!(profile["choices"].as_array().unwrap().len(), 2);
    assert_eq!(profile["choices"][1]["active"], true);

    for (arg, method, params) in [
        (
            "set:brightness.level:70",
            "brightness.set",
            json!({"output": "eDP-1", "percent": 70}),
        ),
        (
            "set:keyboard.backlight:100",
            "keyboard_light.set",
            json!({"level": 3}),
        ),
        (
            "choose:power.profile:power-saver",
            "power.set_profile",
            json!({"profile": "power-saver"}),
        ),
        (
            "toggle:airplane.mode",
            "airplane.set",
            json!({"enabled": true}),
        ),
        (
            "toggle:night-light.state",
            "night_light.set",
            json!({"enabled": true}),
        ),
        (
            "toggle:stay-awake.state",
            "stay_awake.set",
            json!({"enabled": true}),
        ),
        (
            "toggle:appearance.mode",
            "appearance.set_mode",
            json!({"mode": "auto"}),
        ),
        ("press:wallpaper.next", "wallpaper.next", json!({})),
    ] {
        settle(&control, &Stores::default()).await;
        control.act(arg);
        assert_eq!(call(&mut lab).await, (method.into(), params), "{arg}");
        assert!(!control.take_close(), "{arg} needs no closed panel");
    }
    // An absolute keyboard level is sent; unknown profiles and sources send nothing.
    settle(&control, &Stores::default()).await;
    control.act("set:keyboard.backlight:33");
    assert_eq!(
        call(&mut lab).await,
        ("keyboard_light.set".into(), json!({"level":1}))
    );
    control.act("choose:power.profile:turbo");
    control.act("press:vpn.state");
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
}

/// Arch installs the Bluetooth service switched off: the page says so and its switch starts it.
#[tokio::test(flavor = "current_thread")]
async fn a_stopped_bluetooth_service_is_named_and_the_switch_starts_it() {
    let mut lab = lab(&["bluetooth.start"]).await;
    let mut data = controls();
    data["bluetooth_service"] = json!({"enabled": false});
    let stopped = json!({"health": {"available": false, "stale": false}, "adapters": {"order": [], "items": {}},
        "devices": {"order": [], "items": {}}});
    let topics = [("controls", data), ("bluetooth", stopped)]
        .map(|(name, data)| {
            (
                name,
                Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
            )
        })
        .into_iter()
        .collect();
    let control = ControlCenter::new(Some(lab.client.clone()), topics, None, views());
    settle(&control, &Stores::default()).await;
    let out = control.project(&Stores::default());
    let bluetooth = source(&out, "bluetooth.power");
    assert_eq!(bluetooth["on"], false);
    assert_eq!(bluetooth["status"], "Turned off");
    assert_eq!(bluetooth["toggle"], true);
    assert!(bluetooth["note"].as_str().unwrap().contains("turned off"));
    control.act("toggle:bluetooth.power");
    assert_eq!(call(&mut lab).await, ("bluetooth.start".into(), json!({})));
}

#[tokio::test(flavor = "current_thread")]
async fn interactive_tools_close_the_panel_first_and_call_after() {
    let mut lab = lab(&CONTROLS).await;
    let control = control_for(&lab).await;
    let tools = [
        (
            "press:screenshot.capture",
            "screenshot.capture",
            json!({"mode": "region"}),
        ),
        ("press:color-picker.pick", "color_picker.pick", json!({})),
        (
            "toggle:recorder.state",
            "recorder.start",
            json!({"mode": "region"}),
        ),
    ];
    for (arg, method, params) in tools.clone() {
        control.act(arg);
        assert!(
            control.take_close(),
            "{arg} asks the host to close the panel"
        );
        assert!(!control.take_close(), "once");
        assert!(
            lab.calls.try_recv().is_err(),
            "{arg} waits for the panel to go"
        );
        assert_eq!(call(&mut lab).await, (method.into(), params), "{arg}");
    }
    // A centre window stays open: the tool starts at once, with nothing to wait for.
    control.set_window(true);
    for (arg, method, params) in tools {
        let asked = std::time::Instant::now();
        control.act(arg);
        assert!(!control.take_close(), "{arg} keeps the window");
        assert_eq!(call(&mut lab).await, (method.into(), params), "{arg}");
        assert!(
            asked.elapsed() < std::time::Duration::from_millis(300),
            "{arg}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_running_recording_is_stopped_without_closing_anything() {
    let mut running = controls();
    running["recorder"] = json!({"recording": true});
    let mut lab = lab_with(&CONTROLS, running).await;
    let control = control_for(&lab).await;
    let out = control.project(&Stores::default());
    assert_eq!(source(&out, "recorder.state")["on"], true);
    assert_eq!(source(&out, "recorder.state")["status"], "Recording");
    control.act("toggle:recorder.state");
    assert_eq!(call(&mut lab).await, ("recorder.stop".into(), json!({})));
    assert!(!control.take_close());
}

#[tokio::test(flavor = "current_thread")]
async fn tiles_exist_exactly_when_their_member_and_method_are_published() {
    // Members without a method: shown read-only where the member itself is the capability.
    let mut lab = lab(&["airplane.set", "wallpaper.next"]).await;
    let control = control_for(&lab).await;
    let out = control.project(&Stores::default());
    assert_eq!(source(&out, "airplane.mode")["toggle"], true);
    assert_eq!(source(&out, "stay-awake.state")["toggle"], false);
    assert_eq!(source(&out, "keyboard.backlight")["set"], false);
    assert_eq!(source(&out, "wallpaper.next")["press"], true);
    let Value::List(all) = &out["cc.src"] else {
        panic!()
    };
    assert!(
        all.iter()
            .all(|s| s["id"] != "screenshot.capture" && s["id"] != "color-picker.pick")
    );
    control.act("toggle:stay-awake.state");
    control.act("press:screenshot.capture");
    assert!(!control.take_close());
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    // A backend that is absent leaves no member: no source, no tile.
    let mut bare = controls();
    for member in [
        "keyboard",
        "airplane",
        "night_light",
        "stay_awake",
        "recorder",
        "appearance",
    ] {
        bare.as_object_mut().unwrap().remove(member);
    }
    bare["brightness"] = json!({});
    let topics = TOPICS
        .iter()
        .map(|name| {
            let data = if *name == "controls" {
                bare.clone()
            } else {
                topic_data(name)
            };
            (
                *name,
                Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    let out = ControlCenter::new(None, topics, None, views()).project(&Stores::default());
    let Value::List(all) = &out["cc.src"] else {
        panic!()
    };
    let ids: Vec<&str> = all.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(
        ids,
        [
            "audio.output",
            "audio.input",
            "network.wifi",
            "bluetooth.power",
            "vpn.state",
            "power.profile",
            "notifications.dnd"
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_edit_draft_is_written_to_the_tile_store_one_revision_at_a_time() {
    let mut lab = lab(&ALL).await;
    let control = control_for(&lab).await;
    // Unedited stores write nothing, however often the panel projects.
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());

    let first = draft(vec!["network", "volume", "dnd"]);
    control.project(&first);
    assert_eq!(
        call(&mut lab).await,
        (
            SET.into(),
            json!({"store": "control-center", "key": ["tiles"], "value": ["network", "volume", "dnd"], "rev": 3})
        )
    );
    // The same draft is not sent twice.
    settle(&control, &first).await;
    assert!(lab.calls.try_recv().is_err());
    // The next one uses the revision the daemon returned.
    let second = draft(vec!["network", "dnd"]);
    let out = settle(&control, &second).await;
    let (method, params) = call(&mut lab).await;
    assert_eq!(
        (method.as_str(), &params["value"], &params["rev"]),
        (SET, &json!(["network", "dnd"]), &json!(4))
    );
    assert_eq!(out["cc.message"], Value::Text(String::new()));
    // The saved order follows the store topic once the daemon publishes it.
    // Removing everything is a valid layout.
    settle(&control, &draft(vec![])).await;
    let (_, params) = call(&mut lab).await;
    assert_eq!(params["value"], json!([]));
    // Invalid ids never reach the daemon.
    settle(&control, &draft(vec!["Bad Id"])).await;
    settle(&control, &draft(vec!["../x"])).await;
    assert!(lab.calls.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn a_refused_write_shows_the_error_and_is_not_retried_until_the_draft_changes() {
    let mut lab = lab(&ALL).await;
    let control = control_for(&lab).await;
    lab.fail
        .lock()
        .unwrap()
        .insert(SET.into(), ErrorCode::PermissionDenied);
    let first = draft(vec!["dnd"]);
    control.project(&first);
    call(&mut lab).await;
    let out = settle(&control, &first).await;
    assert_eq!(out["cc.message"], Value::Text("Request failed".into()));
    assert!(lab.calls.try_recv().is_err(), "no retry loop");
    lab.fail.lock().unwrap().clear();
    let out = settle(&control, &draft(vec!["dnd", "network"])).await;
    let (_, params) = call(&mut lab).await;
    assert_eq!(params["value"], json!(["dnd", "network"]));
    assert_eq!(out["cc.writable"], Value::Bool(true));
}

#[tokio::test(flavor = "current_thread")]
async fn a_stale_revision_is_retried_once_then_reported() {
    let mut lab = lab(&ALL).await;
    let control = control_for(&lab).await;
    lab.fail
        .lock()
        .unwrap()
        .insert(SET.into(), ErrorCode::StaleRevision);
    let first = draft(vec!["dnd"]);
    control.project(&first);
    call(&mut lab).await;
    settle(&control, &first).await;
    // One automatic retry with the topic's revision, then the message.
    call(&mut lab).await;
    let out = settle(&control, &first).await;
    assert_eq!(
        out["cc.message"],
        Value::Text("Changed elsewhere; try again".into())
    );
    assert!(lab.calls.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn without_the_write_route_the_editor_is_visible_but_does_not_persist() {
    let mut lab = lab(&ALL[..5]).await;
    let control = control_for(&lab).await;
    let out = settle(&control, &draft(vec!["dnd"])).await;
    assert_eq!(out["cc.writable"], Value::Bool(false));
    assert!(lab.calls.try_recv().is_err());
    assert_eq!(out["cc.saved"], ids(vec!["volume", "network", "dnd"]));
}

// ---- the Luau view ----------------------------------------------------------------------

fn base() -> BTreeMap<String, Value> {
    let mut out = offline().project(&Stores::default());
    // The offline adapter has no daemon link; the view tests want armed verbs.
    let Value::List(items) = out["cc.src"].clone() else {
        panic!()
    };
    let armed: Vec<Json> = items
        .iter()
        .map(|item| {
            let mut item = item.clone();
            let toggles = item["id"] != "power.profile";
            item["toggle"] = json!(toggles);
            item["set"] = json!(
                item["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("audio."))
            );
            item
        })
        .collect();
    out.insert("cc.src".into(), Value::list(armed));
    out.insert("cc.writable".into(), Value::Bool(true));
    out.insert("cc.max_height".into(), Value::Number(640.));
    // The Calendar page's month is fixed (the host projects the system date).
    out.insert("calendar.today".into(), Value::Text("2026-12-17".into()));
    out.insert("calendar.year".into(), Value::Number(2026.));
    out.insert("calendar.month".into(), Value::Number(12.));
    out.insert(
        "cc.saved".into(),
        ids(vec![
            "volume",
            "mic-volume",
            "network",
            "bluetooth",
            "battery",
            "dnd",
            "mic",
            "clipboard",
            "updates",
            "brightness",
        ]),
    );
    out
}
fn harness(mut out: BTreeMap<String, Value>, page: &str, scale: f32) -> bead_test::Result<Harness> {
    out.insert("cc.page".into(), Value::Text(page.into()));
    // The host gives the 480 px width (frame drawer or no-border card); the surface adds a 32 px margin each side.
    out.entry("view.width".into())
        .or_insert(Value::Number(480.));
    let width = 544;
    Harness::load(
        &root(),
        Path::new("control/main.luau"),
        &root().join("palette.json"),
        out,
        bead_test::Config {
            width,
            height: 704,
            scale,
        },
    )
}
fn golden(name: &str, h: &mut Harness, scale: f32) -> bead_test::Result<()> {
    let frame = h.render()?;
    let path = root().join(format!("tests/goldens/control-{name}-{scale}.png"));
    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
        frame.save(&path)?;
    }
    frame.compare(
        &path,
        Default::default(),
        &std::env::temp_dir().join(format!("bead-control-{name}-{scale}-diff")),
    )
}
fn node_ids(h: &Harness) -> Vec<String> {
    h.session
        .view_nodes()
        .iter()
        .map(|n| n.id.clone())
        .collect()
}
fn centre(h: &Harness, id_part: &str) -> (f32, f32) {
    let node = h
        .session
        .view_nodes()
        .iter()
        .find(|n| n.id.contains(id_part))
        .unwrap_or_else(|| panic!("no node {id_part} in {:?}", node_ids(h)));
    let r = bead::ui::rect(&node.draw);
    (r.x + r.w / 2., r.y + r.h / 2.)
}

/// Orient faithful colour (L1): an ON chip (the Do-not-disturb pill) fills with the vivid accent.
#[test]
fn an_on_chip_fills_with_the_vivid_accent() -> bead_test::Result<()> {
    let mut palette: Json = serde_json::from_slice(&std::fs::read(root().join("palette.json"))?)?;
    palette["colours"]["primaryVivid"] = json!("ff00ff");
    palette["colours"]["onPrimaryVivid"] = json!("000000");
    let path = std::env::temp_dir().join(format!("vivid-control-{}.json", std::process::id()));
    std::fs::write(&path, palette.to_string())?;
    let mut out = base();
    out.insert("cc.detail".into(), Value::Text("notifications".into()));
    let Value::List(items) = out["cc.src"].clone() else {
        panic!()
    };
    let on: Vec<Json> = items
        .iter()
        .map(|item| {
            let mut item = item.clone();
            item["on"] = json!(true);
            item
        })
        .collect();
    out.insert("cc.src".into(), Value::list(on));
    out.insert("cc.page".into(), Value::Text("detail".into()));
    out.entry("view.width".into())
        .or_insert(Value::Number(480.));
    let h = Harness::load(
        &root(),
        Path::new("control/main.luau"),
        &path,
        out,
        bead_test::Config {
            width: 544,
            height: 704,
            scale: 1.,
        },
    );
    std::fs::remove_file(&path).ok();
    let h = h?;
    assert!(
        h.scene().primitives.iter().any(|p| matches!(p,
            bead::render::Primitive::Rounded { fill, .. } if fill[..3] == [255, 0, 255])),
        "no chip or switch track takes the vivid accent"
    );
    Ok(())
}

#[test]
fn control_center_pages_match_goldens() -> bead_test::Result<()> {
    for scale in [1., 1.5] {
        for (name, page, detail) in [
            ("overview", "home", ""),
            ("detail", "detail", "notifications"),
            ("edit", "edit", ""),
            ("catalog", "catalog", ""),
            ("calendar", "detail", "calendar"),
        ] {
            let mut out = base();
            out.insert("cc.detail".into(), Value::Text(detail.into()));
            // The Updates row's count badge sits in the switch column.
            out.insert("cc.updates".into(), Value::Number(3.));
            let mut h = harness(out, page, scale)?;
            let ids = node_ids(&h);
            match page {
                // Tiles whose source is published are live; the others are dimmed and inert.
                "home" => {
                    assert!(ids.iter().any(|i| i.contains("tile-volume")), "{ids:?}");
                    assert!(ids.iter().any(|i| i.contains("tile-clipboard")));
                    // An unavailable tile is drawn dimmed (as in the QML), under a veil, and inert.
                }
                "edit" => assert!(ids.iter().any(|i| i.contains(".slot-1"))),
                "catalog" => assert!(ids.iter().any(|i| i.contains("add-notifications"))),
                _ if detail == "calendar" => assert!(ids.iter().any(|i| i.contains("agenda"))),
                _ => assert!(ids.iter().any(|i| i.contains("notices-dnd"))),
            }
            let icons = crate::icon_centre_tests::assert_buttons(&h, scale, false)?;
            if page == "home" {
                assert!(icons >= 2, "missing control-centre icon samples");
            }
            golden(name, &mut h, scale)?;
        }
    }
    Ok(())
}

/// Every route reaches its page: a status route's detail page opens that page's body, an unknown id or a tab name of
/// the old compact card shows the overview, and the overview's rows open their pages.
#[test]
fn routes_select_their_page_and_the_overview_lists_its_sections() -> bead_test::Result<()> {
    let body = |detail: &str| {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text(detail.into()));
        let page = if detail.is_empty() { "home" } else { "detail" };
        node_ids(&harness(out, page, 1.).unwrap())
    };
    for (detail, marker) in [
        ("", "tile-network"),
        ("network", "detail.header.back"),
        ("bluetooth", "detail.header.back"),
        ("audio", "detail.header.back"),
        ("battery", "detail.header.back"),
        ("notifications", "history-scroll"),
        ("calendar", "calendar.next"),
        ("updates", "updates-check"),
        ("connect", "tile-network"),
        ("alerts", "tile-network"),
    ] {
        assert!(
            body(detail).iter().any(|i| i.contains(marker)),
            "{detail:?} shows {marker}"
        );
    }
    // The overview is one page: no tab strip, no quick row.
    let ids = body("");
    for gone in ["tab-strip", "quick-network", "body-scroll"] {
        assert!(!ids.iter().any(|i| i.contains(gone)), "{gone}");
    }
    for section in [
        "tile-network",
        "tile-volume",
        "tile-battery",
        "tile-clipboard",
        "bell.notifications",
    ] {
        assert!(ids.iter().any(|i| i.contains(section)), "{section}");
    }
    Ok(())
}

/// A control centre whose `dashboard.calendar` topic publishes `data`.
fn with_calendar(data: Json) -> ControlCenter {
    let topics = TOPICS
        .iter()
        .map(|name| {
            let data = if *name == "dashboard.calendar" {
                data.clone()
            } else {
                topic_data(name)
            };
            (
                *name,
                Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    ControlCenter::new(None, topics, None, views())
}

/// The Calendar page's data: today's month and the daemon's agenda rows (the dashboard's), an empty state when there
/// are no events and the Settings pointer when no calendar file is configured.
#[test]
fn the_calendar_page_projects_the_month_and_the_agenda_with_its_empty_states() {
    let out = offline().project(&Stores::default());
    let Value::List(rows) = &out["cc.agenda"] else {
        panic!("cc.agenda");
    };
    let labels: Vec<_> = rows
        .iter()
        .map(|row| row["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Dentist", "Team lunch"]);
    assert_eq!(rows[0]["value"], "09:30");
    assert_eq!(rows[0]["detail"], "2026-12-18");
    assert_eq!(out["cc.agenda_note"], Value::Text(String::new()));
    let Value::Text(today) = &out["calendar.today"] else {
        panic!("calendar.today");
    };
    assert_eq!(today.len(), 10, "{today}");
    assert_eq!(out["calendar.initialized"], Value::Bool(true));

    let none =
        json!({"health": health(), "configured": true, "events": {"order": [], "items": {}}});
    let out = with_calendar(none).project(&Stores::default());
    assert_eq!(out["cc.agenda"], Value::list(Vec::new()));
    assert_eq!(
        out["cc.agenda_note"],
        Value::Text(tr("bead.dashboard.calendar-none", &[]))
    );

    // Without a calendar file the page is just as usable: events can be added to Nacre's own.
    let unset =
        json!({"health": health(), "configured": false, "events": {"order": [], "items": {}}});
    let out = with_calendar(unset).project(&Stores::default());
    assert_eq!(
        out["cc.agenda_note"],
        Value::Text(tr("bead.dashboard.calendar-none", &[]))
    );
}

/// Choosing a day shows its events and the fields; the fields make one `cc.do` argument, and an own event opens in them.
#[test]
fn the_calendar_page_adds_and_changes_events() -> bead_test::Result<()> {
    let row = |id: &str, label: &str, day: &str, clock: &str, own: &str| {
        json!({"id": id, "label": label, "title": label, "value": clock, "detail": day, "day": day,
            "clock": clock, "own": own})
    };
    let page = |stores: &[(&str, &str)]| -> bead_test::Result<Harness> {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text("calendar".into()));
        out.insert("cc.agenda_writable".into(), Value::Bool(true));
        out.insert(
            "cc.agenda".into(),
            Value::list(vec![
                row("a", "Dentist", "2026-12-18", "09:30", "own-1"),
                row("b", "Lunch", "2026-12-19", "12:00", ""),
            ]),
        );
        for (key, value) in stores {
            out.insert((*key).into(), Value::Text((*value).into()));
        }
        harness(out, "detail", 1.)
    };
    let texts = |h: &Harness| -> Vec<String> {
        h.scene()
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let has = |h: &Harness, text: &str| texts(h).iter().any(|t| t == text);
    let click = |h: &mut Harness, id: &str| -> bead_test::Result<()> {
        let (x, y) = centre(h, id);
        h.script([Input::Click { x, y }, Input::Release])
    };
    // A repeated row's node carries its key in hexadecimal.
    let day = |key: &str| {
        let hex: String = key.bytes().map(|byte| format!("{byte:02x}")).collect();
        format!("dates.k{hex}.cell")
    };
    let mut h = page(&[])?;
    assert!(has(&h, "Dentist") && has(&h, "Lunch") && has(&h, "Add event"));
    assert!(!node_ids(&h).iter().any(|id| id.contains("event-title")));
    click(&mut h, &day("2026-12-18"))?;
    assert!(has(&h, "Friday, 18 December") && has(&h, "Dentist") && !has(&h, "Lunch"));
    // The event added in Nacre opens in the fields.
    click(&mut h, "rows.k61.event")?;
    assert_eq!(
        h.session.stores.get("cc.event_title"),
        Some(&Value::Text("Dentist".into()))
    );
    assert_eq!(
        h.session.stores.get("cc.event_time"),
        Some(&Value::Text("09:30".into()))
    );
    assert!(has(&h, "Save") && has(&h, "Delete"));
    golden("calendar-event", &mut h, 1.)?;
    // The same day again goes back to what comes next.
    click(&mut h, &day("2026-12-18"))?;
    assert!(has(&h, "Upcoming events") && has(&h, "Lunch"));

    let empty = page(&[("cc.event_day", "2026-12-20")])?;
    assert!(has(&empty, "Nothing planned") && has(&empty, "No time means all day"));
    let save = |time: &str| -> bead_test::Result<Option<Value>> {
        let h = page(&[
            ("cc.event_day", "2026-12-20"),
            ("cc.event_title", " Board | meeting "),
            ("cc.event_time", time),
        ])?;
        // A button that cannot act is no target.
        if !node_ids(&h).iter().any(|id| id.ends_with("event-save")) {
            return Ok(None);
        }
        let (x, y) = centre(&h, "event-save");
        let action = h.session.action_at(x, y);
        let action = action
            .filter(|(_, name, _)| name == "cc.do")
            .map(|(_, _, value)| value);
        Ok(action)
    };
    for (typed, time) in [
        ("", ""),
        ("9", "09:00"),
        ("9.30", "09:30"),
        ("1845", "18:45"),
        ("12:15 am", "00:15"),
        ("7pm", "19:00"),
    ] {
        assert_eq!(
            save(typed)?,
            Some(Value::Text(format!(
                "save:calendar:2026-12-20|{time}||Board | meeting"
            ))),
            "{typed}"
        );
    }
    for typed in ["25:00", "9:75", "soon", "13pm"] {
        assert_eq!(save(typed)?, None, "{typed}");
    }
    Ok(())
}

/// The Calendar page lays out the month and the agenda at the dock's width, with the states the host gives it.
#[test]
fn the_calendar_page_renders_the_month_the_agenda_and_the_notes() -> bead_test::Result<()> {
    let page = |agenda: Vec<Json>, note: &str| -> bead_test::Result<(Vec<String>, Vec<String>)> {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text("calendar".into()));
        out.insert("cc.agenda".into(), Value::list(agenda));
        out.insert("cc.agenda_note".into(), Value::Text(note.into()));
        let h = harness(out, "detail", 1.)?;
        let texts = h
            .scene()
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        Ok((node_ids(&h), texts))
    };
    let row = |id: &str, label: &str| json!({"id": id, "label": label, "value": "09:30", "detail": "2026-12-18"});
    let (ids, texts) = page(vec![row("a", "Dentist"), row("b", "Lunch")], "")?;
    for part in [
        "detail.header.back",
        "calendar.previous",
        "calendar.next",
        "agenda",
    ] {
        assert!(ids.iter().any(|id| id.contains(part)), "{part}: {ids:?}");
    }
    for text in [
        "Calendar",
        "December 2026",
        "Upcoming events",
        "Dentist",
        "Lunch",
    ] {
        assert!(texts.iter().any(|t| t == text), "{text}: {texts:?}");
    }
    for note in ["No upcoming events", "Request failed"] {
        let (ids, texts) = page(Vec::new(), note)?;
        assert!(texts.iter().any(|t| t.contains(note)), "{note}: {texts:?}");
        assert!(!texts.iter().any(|t| t == "Dentist"));
        assert!(
            !ids.iter().any(|id| id.ends_with(".agenda")),
            "no list when empty"
        );
        assert!(
            ids.iter().any(|id| id.contains("calendar.previous")),
            "the month stays"
        );
    }
    Ok(())
}

/// An order saved by the compact tabbed card lists toggles only: the overview still loads it and shows each of them
/// in its section, and the tiles it does not list stay in the catalog.
#[test]
fn a_saved_order_from_the_tabbed_card_still_loads_and_hides_no_tile() -> bead_test::Result<()> {
    let mut out = base();
    out.insert(
        "cc.saved".into(),
        ids(vec![
            "dnd",
            "network",
            "bluetooth",
            "airplane",
            "battery",
            "awake",
        ]),
    );
    let h = harness(out.clone(), "home", 1.)?;
    let present = node_ids(&h);
    for tile in [
        "dnd",
        "network",
        "bluetooth",
        "airplane",
        "battery",
        "awake",
    ] {
        assert!(
            present.iter().any(|i| i.contains(&format!("tile-{tile}"))),
            "{tile} in {present:?}"
        );
    }
    let catalog = node_ids(&harness(out, "catalog", 1.)?);
    for tile in ["volume", "clipboard", "wallpaper"] {
        assert!(
            catalog.iter().any(|i| i.contains(&format!("add-{tile}"))),
            "{tile} can be added again"
        );
    }
    Ok(())
}

/// Back from a detail, Edit, Updates and Session pages returns to the overview ("‹ Control centre").
#[test]
fn back_returns_to_the_overview() -> bead_test::Result<()> {
    for (detail, page) in [
        ("network", "detail"),
        ("audio", "detail"),
        ("battery", "detail"),
        ("notifications", "detail"),
        ("updates", "detail"),
        ("session", "detail"),
        ("", "edit"),
        ("audio", "edit"),
    ] {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text(detail.into()));
        let mut h = harness(out, page, 1.)?;
        let (x, y) = centre(&h, "header.back");
        h.script([Input::Click { x, y }, Input::Release])?;
        assert_eq!(
            h.session.stores.get("cc.page"),
            Some(&Value::Text("home".into())),
            "{page} {detail}"
        );
    }
    Ok(())
}

/// A `cc.detail` left over from another page (Edit keeps it) never picks the body on the overview: Bluetooth's body
/// would show while the host projects no status page.
#[tokio::test(flavor = "current_thread")]
async fn a_stale_detail_does_not_pick_the_overviews_body() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let (lab, mut runtime) = wifi_dock("dock-stale-detail").await?;
    for (page, detail) in [("detail", "audio"), ("home", "bluetooth")] {
        runtime.stage(UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), Value::Text(page.into())),
            ("cc.detail".into(), Value::Text(detail.into())),
        ])))?;
        runtime.commit();
    }
    let nodes = runtime.session.view_nodes();
    assert!(
        nodes.iter().any(|n| n.id.contains("tile-network")),
        "the overview shows its sections"
    );
    assert!(
        !nodes.iter().any(|n| n.id.ends_with("available-action")),
        "no status body on the overview"
    );
    drop(lab);
    Ok(())
}

/// Owner 2026-11-26: an open control centre (its scene keeps its reveal motion at rest) must not have the frame's
/// straight rim drawn across it (leaving every revealing panel out of the tiles drew a line under the bar title over
/// the dashboard). S3: it grows out of its lip and draws its own join. R1: the frame keeps its rim, which the panel
/// covers where it meets the frame (its right edge and, at rest, the top frame): none is cut ahead of the panel.
#[test]
fn no_frame_rim_crosses_an_open_control_centre() -> bead_test::Result<()> {
    use crate::placement::{Attachment, Chrome, Frame};
    let _live = crate::placement::LIVE_TEST
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let h = harness(base(), "home", 1.)?;
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let mut scene = h.scene().clone();
    assert!(scene.motion.as_ref().is_some_and(|m| m.reveal));
    Chrome::new(Attachment::ControlCenter, &colors)?.decorate_with(Frame::DEFAULT, &mut scene)?;
    let output = (1920u32, 1200u32);
    let origin = Frame::DEFAULT.positioner(Attachment::ControlCenter)(&scene, None, (1920, 1200));
    let frame = Chrome::new(Attachment::Attached(bead::core::Edge::Top), &colors)?;
    let open = frame.tiles(
        Frame::DEFAULT,
        output,
        Some(bead::wayland::DecorationPanel {
            scene: &scene,
            origin,
        }),
    )?;
    let bare = frame.tiles(Frame::DEFAULT, output, None)?;
    assert!(
        open.len() == bare.len()
            && open
                .iter()
                .zip(&bare)
                .all(|(tile, without)| tile.rect == without.rect && tile.svg == without.svg),
        "the frame changes its tiles (or cuts its rim) for the open control centre"
    );
    // Its body reaches 1 px behind the right and the top frame, over their rim (its fillets cover the rest).
    let motion = scene.motion.as_ref().ok_or("motion")?;
    let (body, clip) = (motion.body.ok_or("body")?, scene.clips[&motion.parts[0].0]);
    assert!(
        clip.y == body.y - 1. && clip.x + clip.w == body.x + body.w + 1.,
        "the frame's straight rim crosses the open control centre: {clip:?} over {body:?}"
    );
    Ok(())
}

/// The power button's Session page: the session menu's actions with their inline confirmation and the power mode
/// tile. The frame drawer at both scales; the no-border card (rim and lit edge) at 1.
#[test]
fn session_page_matches_goldens() -> bead_test::Result<()> {
    for (suffix, sheet, scale) in [("", false, 1.), ("", false, 1.5), ("-sheet", true, 1.)] {
        for (name, asking) in [("session", ""), ("session-confirm", "reboot")] {
            let mut out = base();
            out.insert("cc.detail".into(), Value::Text("session".into()));
            out.insert("session.enabled".into(), Value::Bool(true));
            if !asking.is_empty() {
                out.insert(
                    "session.confirm".into(),
                    Value::Text("Confirm restart".into()),
                );
                out.insert("session.confirm_action".into(), Value::Text(asking.into()));
            }
            if sheet {
                out.insert("cc.sheet".into(), Value::Bool(true));
                out.insert("view.width".into(), Value::Number(480.));
            }
            let mut h = harness(out, "detail", scale)?;
            let ids = node_ids(&h);
            assert!(ids.iter().any(|i| i.contains("act-lock")), "{ids:?}");
            assert!(ids.iter().any(|i| i.contains("act-shutdown")));
            assert_eq!(
                ids.iter().any(|i| i.contains("confirmation")),
                !asking.is_empty()
            );
            let node = h
                .session
                .view_nodes()
                .iter()
                .find(|n| n.id.contains("act-reboot"))
                .map(|n| (n.action.clone(), n.action_arg.clone()))
                .ok_or("no restart tile")?;
            assert_eq!(
                node,
                if asking.is_empty() {
                    (
                        Some("session.select".into()),
                        Some(Value::Text("reboot".into())),
                    )
                } else {
                    (Some("session.confirm".into()), None)
                }
            );
            golden(&format!("{name}{suffix}"), &mut h, scale)?;
        }
    }
    Ok(())
}

/// D1 sections 5 and 9: the control centre as a window, at its 400 x 480 minimum and taller. On the overview its header
/// is the status row (title, battery, Edit, Settings, Power, Dock) and the page takes the height; on another
/// page the header is a row of its own over the page.
#[test]
fn control_centre_window_header_is_its_status_row_on_the_overview() -> bead_test::Result<()> {
    let model = |page: &str| {
        let mut out = base();
        out.insert("cc.page".into(), Value::Text(page.into()));
        out.insert("cc.battery".into(), Value::Text("87%".into()));
        out.insert(
            "cc.battery_estimate".into(),
            Value::Text("3 h 20 min left".into()),
        );
        // A window draws no card chrome, even when the host also says no-border card.
        out.insert("cc.sheet".into(), Value::Bool(true));
        out
    };
    crate::headless::panel_stage_tests::header(
        "control",
        "control/main.luau",
        "control-center",
        "bead.panel.control-window-title",
        &[(400., 480.), (400., 760.)],
        |_| model("home"),
        &BTreeMap::new(),
        |h| {
            let ids = node_ids(h);
            assert!(!ids.iter().any(|i| i == "control-center.status"), "{ids:?}");
            for tool in ["battery-status", "edit", "settings", "power"] {
                let id = format!("control-center.window-header.{tool}");
                assert!(ids.contains(&id), "{id} in {ids:?}");
            }
            assert!(ids.iter().any(|i| i.contains("tile-network")), "{ids:?}");
            // The battery button opens the dock's battery page, which needs no catalog view.
            let battery = h
                .session
                .view_nodes()
                .iter()
                .find(|n| n.id == "control-center.window-header.battery-status")
                .map(|n| (n.action.clone(), n.action_arg.clone()));
            assert_eq!(
                battery,
                Some((Some("detail".into()), Some(Value::Text("battery".into()))))
            );
            crate::icon_centre_tests::assert_buttons(h, 1., false).unwrap();
        },
    )?;
    crate::headless::panel_stage_tests::header(
        "control-edit",
        "control/main.luau",
        "control-center",
        "bead.panel.control-window-title",
        &[(400., 480.)],
        |_| model("edit"),
        &BTreeMap::new(),
        |h| {
            let ids = node_ids(h);
            assert!(ids.iter().any(|i| i.contains(".slot-1")), "{ids:?}");
        },
    )
}

/// The no-border control centre: the overview and a detail page in the 480 px card, with the "Control centre"
/// chip that returns to the overview (the frame drawer has the same layout without the card chrome).
#[test]
fn sheet_pages_match_goldens() -> bead_test::Result<()> {
    for (name, page, detail, card) in [
        ("overview", "home", "", true),
        ("notifications", "detail", "notifications", true),
        ("notifications", "detail", "notifications", false),
    ] {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text(detail.into()));
        out.insert("cc.sheet".into(), Value::Bool(card));
        let mut h = harness(out, page, 1.)?;
        if page == "detail" {
            let back = h
                .session
                .view_nodes()
                .iter()
                .find(|n| n.id.ends_with("header.back"))
                .map(|n| (n.action.clone(), n.action_arg.clone()))
                .ok_or("no back chip")?;
            assert_eq!(
                back,
                (Some("page".into()), Some(Value::Text("home".into())))
            );
            let chip = h
                .session
                .view_nodes()
                .iter()
                .find(|n| n.id.ends_with("header.back"))
                .map(|n| bead::ui::rect(&n.draw));
            assert!(
                chip.is_some_and(|r| r.w > 80.),
                "a chip, not the 32 px arrow: {chip:?}"
            );
        }
        let motion = h.scene().motion.as_ref().ok_or("no panel motion")?;
        assert_eq!(
            (
                motion.edge,
                motion.fade,
                motion.reveal,
                motion.slide_distance
            ),
            (bead::core::Edge::Right, false, true, None),
            "card or drawer, the view authors no opening; the chrome slides it"
        );
        if card {
            golden(&format!("sheet-{name}"), &mut h, 1.)?;
        }
    }
    Ok(())
}

/// The Updates page: the status popout's summary, checked line and package list inside the dock.
fn updates_view(packages: usize, scale: f32) -> bead_test::Result<Harness> {
    let mut out = base();
    let rows: Vec<Json> = (0..packages)
        .map(|i| {
            json!({"id": i.to_string(), "name": format!("package-{i}"), "old": format!("1.{i}.0-1"),
                "new": format!("1.{}.0-1", i + 1), "repo": "extra"})
        })
        .collect();
    let mut text = |key: &str, v: String| out.insert(key.into(), Value::Text(v));
    text(
        "cc.updates_summary",
        if packages > 0 {
            format!("{packages} updates pending")
        } else {
            "Everything is up to date".into()
        },
    );
    text("cc.updates_checked", "Last checked 2026-11-15 10:00".into());
    text("cc.updates_health", String::new());
    text("cc.detail", "updates".into());
    out.insert("cc.updates_packages".into(), Value::list(rows));
    out.insert("cc.updates_can_open".into(), Value::Bool(packages > 0));
    out.insert("cc.updates_can_refresh".into(), Value::Bool(true));
    harness(out, "detail", scale)
}

#[test]
fn the_updates_page_lists_packages_and_matches_goldens() -> bead_test::Result<()> {
    assert!(
        offline()
            .project(&Stores::default())
            .contains_key("cc.updates_packages")
    );
    for scale in [1., 1.5] {
        for (name, packages) in [("updates-packages", 8), ("updates-none", 0)] {
            let mut h = updates_view(packages, scale)?;
            let ids = node_ids(&h);
            // `Update now` is armed only while updates wait; `Check again` always is.
            assert!(ids.iter().any(|i| i.contains("updates-check")), "{ids:?}");
            assert_eq!(
                ids.iter().any(|i| i.contains("updates-now")),
                packages > 0,
                "{ids:?}"
            );
            golden(name, &mut h, scale)?;
        }
    }
    Ok(())
}

#[test]
fn dragging_a_tile_over_another_reorders_the_draft_and_a_new_press_starts_a_new_drag()
-> bead_test::Result<()> {
    let mut h = harness(base(), "home", 1.)?;
    let (ex, ey) = centre(&h, "status.edit");
    h.script([Input::Click { x: ex, y: ey }, Input::Release])?;
    assert_eq!(
        h.session.stores.get("cc.page"),
        Some(&Value::Text("edit".into()))
    );
    let Some(Value::List(entered)) = h.session.stores.get("cc.order").cloned() else {
        panic!()
    };
    assert_eq!(entered.len(), 10, "the whole stored order, shown or not");
    assert_eq!(
        h.session.stores.get("cc.edited"),
        Some(&Value::Bool(false)),
        "entering saves nothing"
    );
    let (ax, ay) = centre(&h, ".slot-1");
    let (bx, by) = centre(&h, ".slot-2");
    let (cx, cy) = centre(&h, ".slot-3");
    h.script([Input::Click { x: ax, y: ay }])?;
    assert_eq!(
        h.session.stores.get("cc.drag"),
        Some(&Value::Text("volume".into()))
    );
    assert_eq!(
        h.session.stores.get("cc.edited"),
        Some(&Value::Bool(false)),
        "a press alone changes nothing"
    );
    h.script([Input::Drag { x: bx, y: by }])?;
    // The draft is the shown order with `volume` moved down one place.
    let moved = h.session.stores.get("cc.order").cloned().unwrap();
    let Value::List(list) = &moved else { panic!() };
    assert_eq!(list[0]["id"], "mic-volume");
    assert_eq!(list[1]["id"], "volume");
    assert_eq!(h.session.stores.get("cc.edited"), Some(&Value::Bool(true)));
    h.script([Input::Release])?;
    // A new press on another tile starts another drag instead of moving the old one.
    let before = moved.clone();
    h.script([Input::Click { x: cx, y: cy }])?;
    assert_eq!(h.session.stores.get("cc.order"), Some(&before));
    let third = list[2]["id"].as_str().unwrap().to_owned();
    assert_eq!(h.session.stores.get("cc.drag"), Some(&Value::Text(third)));
    // Remove and reset.
    let (rx, ry) = centre(&h, ".over-1");
    h.script([
        Input::Release,
        Input::Click { x: rx, y: ry },
        Input::Release,
    ])?;
    let Some(Value::List(after)) = h.session.stores.get("cc.order") else {
        panic!()
    };
    assert!(after.iter().all(|item| item["id"] != "mic-volume"));
    Ok(())
}

#[test]
fn wifi_bluetooth_and_sound_pages_carry_their_own_switch() -> bead_test::Result<()> {
    crate::i18n::init();
    for (page, source) in [
        ("network", "network.wifi"),
        ("bluetooth", "bluetooth.power"),
        ("audio", "audio.output"),
        ("battery", ""),
    ] {
        let mut stores = base();
        stores.insert("cc.detail".into(), Value::Text(page.into()));
        let h = harness(stores, "detail", 1.)?;
        let switch = h
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id.ends_with("header.page-switch"));
        assert_eq!(
            switch.map(|n| (n.action.clone(), n.action_arg.clone())),
            (!source.is_empty()).then(|| (
                Some("cc.do".into()),
                Some(Value::Text(format!("toggle:{source}")))
            )),
            "{page}"
        );
    }
    Ok(())
}

#[test]
fn tiles_dispatch_host_actions_and_the_detail_page_opens_in_place() -> bead_test::Result<()> {
    crate::i18n::init();
    let mut h = harness(base(), "home", 1.)?;
    let action = |h: &Harness, part: &str| {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id.contains(part))
            .unwrap_or_else(|| panic!("no node {part}"));
        (node.action.clone(), node.action_arg.clone())
    };
    // Owner 2026-11-25: no chevrons. On Wi-Fi and Bluetooth the switch toggles and the rest of the row opens the
    // page; a toggle-only row toggles from anywhere on it; a page or action row opens or acts from anywhere on it.
    let toggle = |source: &str| {
        (
            Some(String::from("cc.do")),
            Some(Value::Text(format!("toggle:{source}"))),
        )
    };
    for (tile, source) in [
        ("network", "network.wifi"),
        ("bluetooth", "bluetooth.power"),
    ] {
        assert_eq!(
            action(&h, &format!("tile-{tile}.row.main")),
            (Some("detail".into()), Some(Value::Text(tile.into())))
        );
        assert_eq!(
            action(&h, &format!("tile-{tile}.row.switch")),
            toggle(source)
        );
    }
    h.assert_accessible("Open Wi-Fi details", accesskit::Role::Button)?;
    assert_eq!(action(&h, "tile-dnd"), toggle("notifications.dnd"));
    assert_eq!(
        action(&h, "tile-battery.row.main"),
        (Some("detail".into()), Some(Value::Text("battery".into())))
    );
    assert_eq!(
        action(&h, "tile-clipboard"),
        (
            Some("cc.do".into()),
            Some(Value::Text("open:clipboard".into()))
        )
    );
    let nodes = h.session.view_nodes();
    assert!(!nodes.iter().any(|n| n.id.ends_with(".row.detail")));
    // One switch column at the row's right edge: the main button is the rest of the row (all of a page row),
    // and the row and its switch are separate focus targets.
    let rect = |part: &str| {
        let node = nodes.iter().find(|n| n.id.ends_with(part)).unwrap();
        assert!(node.focusable, "{part}");
        bead::ui::rect(&node.draw)
    };
    let full = rect("tile-battery.row.main");
    for tile in ["network", "bluetooth"] {
        let main = rect(&format!("tile-{tile}.row.main"));
        let switch = rect(&format!("tile-{tile}.row.switch"));
        for (got, want) in [
            (main.x, full.x),
            (main.x + main.w, switch.x),
            (switch.x + switch.w, full.x + full.w),
        ] {
            assert!((got - want).abs() < 0.5, "{tile}: {got} != {want}");
        }
    }
    // The level slider sends percent steps for its own source.
    assert_eq!(
        action(&h, "tile-volume.level.hits.value-10"),
        (
            Some("cc.do".into()),
            Some(Value::Text("set:audio.output:50".into()))
        )
    );
    // The volume row leads to the Sound page.
    assert_eq!(
        action(&h, "tile-volume.device"),
        (Some("detail".into()), Some(Value::Text("audio".into())))
    );
    // The bell in the status row opens the in-panel list; the overview itself holds no notifications.
    assert!(
        !h.session
            .view_nodes()
            .iter()
            .any(|n| n.id.contains("notices"))
    );
    let (x, y) = centre(&h, "bell.notifications");
    h.script([Input::Click { x, y }, Input::Release])?;
    assert_eq!(
        h.session.stores.get("cc.page"),
        Some(&Value::Text("detail".into()))
    );
    assert_eq!(
        h.session.stores.get("cc.detail"),
        Some(&Value::Text("notifications".into()))
    );
    Ok(())
}

#[test]
fn control_center_slider_drag_visual_maps_thumb_to_hit_range() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};

    let h = harness(base(), "home", 1.)?;
    let mut runtime = crate::reload::Runtime::new(h.session).with_control_center(offline())?;
    let scene = runtime
        .stage(UiEvent::Relayout)?
        .expect("control-center relayout scene");
    runtime.commit();

    let visuals = runtime.drag_visuals();
    let visual = visuals
        .iter()
        .find(|visual| visual.id.contains("tile-volume") && visual.id.ends_with(".thumb"))
        .expect("live volume slider exports its thumb visual");
    let layer = scene
        .layers
        .iter()
        .find(|layer| layer.id == visual.id)
        .expect("thumb has a matching scene layer");
    assert_eq!(
        layer.own.len(),
        1,
        "thumb must map to exactly one primitive"
    );
    assert_eq!(
        layer.subtree_end, layer.own.end,
        "thumb layer must have no children"
    );

    let bead::render::Primitive::Rounded { rect, fill, .. } = &scene.primitives[layer.own.start]
    else {
        panic!("kit slider thumb must be a rounded primitive");
    };
    assert!(fill[3] > 0, "the scene primitive must be visible");
    assert!(
        (rect.w - 8.).abs() < 0.01,
        "thumb width must remain 8 layout px"
    );
    assert!(
        (rect.h - 16.).abs() < 0.01,
        "thumb height must remain 16 layout px"
    );

    let node = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| node.id == visual.id)
        .expect("thumb view node");
    let bead::core::Value::List(records) = node.metadata.as_ref().expect("thumb metadata") else {
        panic!("thumb metadata records");
    };
    let motion = records[0]
        .get("pointer_motion")
        .expect("pointer-motion metadata");
    let key = motion
        .get("key")
        .and_then(Json::as_str)
        .expect("slider preview key");
    let fraction = motion
        .get("fraction")
        .and_then(Json::as_f64)
        .expect("slider fraction") as f32;
    let hits: Vec<_> = runtime
        .session
        .view_nodes()
        .iter()
        .filter(|node| node.preview_key == key)
        .collect();
    let first = hits.first().expect("slider hit regions");
    let first_rect = bead::ui::rect(&first.draw);
    let expected_pointer_start = first_rect.x + first.preview_inset;
    let expected_pointer_end = hits
        .iter()
        .map(|hit| {
            let rect = bead::ui::rect(&hit.draw);
            rect.x + rect.w
        })
        .fold(f32::NEG_INFINITY, f32::max)
        - first.preview_inset;
    assert!((visual.pointer.0 - expected_pointer_start).abs() < 0.01);
    assert!((visual.pointer.1 - expected_pointer_end).abs() < 0.01);

    let current_left = visual.travel.0 + fraction * (visual.travel.1 - visual.travel.0);
    assert!(
        (rect.x - current_left).abs() < 0.01,
        "thumb left must match slider fraction"
    );
    assert!(
        (rect.x + rect.w / 2.
            - (visual.pointer.0 + fraction * (visual.pointer.1 - visual.pointer.0)))
            .abs()
            < 0.01
    );

    let fill_visual = visual.fill.as_ref().expect("shared slider fill descriptor");
    assert!(fill_visual.id.ends_with(".level"));
    assert!(
        (fill_visual.rect.x + fill_visual.minimum - visual.travel.0 - rect.w / 2.).abs() < 0.001,
        "fill end and handle center share one origin"
    );

    let press_x = rect.x + rect.w / 2.;
    let press_y = visual.grab.y + visual.grab.h / 2.;
    runtime.stage(UiEvent::Click {
        x: press_x,
        y: press_y,
    })?;
    runtime.commit();
    let pressed = runtime
        .drag_visuals()
        .into_iter()
        .find(|candidate| candidate.id == visual.id)
        .expect("slider visual remains available after press");
    let target_fraction = 0.373;
    let target_x = pressed.pointer.0 + target_fraction * (pressed.pointer.1 - pressed.pointer.0);
    let target_y = pressed.grab.y + pressed.grab.h / 2.;
    let travel = pressed.travel;
    let moved_scene = runtime
        .stage(UiEvent::Drag {
            x: target_x,
            y: target_y,
        })?
        .expect("drag scene");
    runtime.commit();
    let moved = runtime
        .drag_visuals()
        .into_iter()
        .find(|candidate| candidate.id == visual.id)
        .expect("slider visual remains available after local drag feedback");
    let moved_layer = moved_scene
        .layers
        .iter()
        .find(|layer| layer.id == moved.id)
        .expect("moved layer");
    let bead::render::Primitive::Rounded {
        rect: moved_rect, ..
    } = &moved_scene.primitives[moved_layer.own.start]
    else {
        panic!("kit slider thumb remains rounded after drag");
    };
    let moved_node = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| node.id == moved.id)
        .expect("moved thumb node");
    let bead::core::Value::List(records) = moved_node.metadata.as_ref().expect("moved metadata")
    else {
        panic!("moved thumb metadata records");
    };
    let moved_fraction = records[0]
        .get("pointer_motion")
        .and_then(|value| value.get("fraction"))
        .and_then(Json::as_f64)
        .expect("moved slider fraction") as f32;
    assert!((moved_fraction - target_fraction).abs() < 0.002);
    assert!(
        moved_fraction.fract() != 0.,
        "drag feedback must retain a continuous value"
    );
    // Layout snaps independently at each pose; preserve the off-step value while
    // comparing the raster position within one logical pixel, not float epsilon.
    assert!(
        (moved_rect.x - (travel.0 + target_fraction * (travel.1 - travel.0))).abs() <= 1.,
        "thumb={} expected={}",
        moved_rect.x,
        travel.0 + target_fraction * (travel.1 - travel.0)
    );
    assert!(
        (moved_rect.x + moved_rect.w / 2. - target_x).abs() <= 1.,
        "centre={} pointer={target_x}",
        moved_rect.x + moved_rect.w / 2.
    );
    Ok(())
}

#[test]
fn the_profile_picker_and_one_shot_tiles_dispatch_their_verbs() -> bead_test::Result<()> {
    let mut out = base();
    let Value::List(items) = out["cc.src"].clone() else {
        panic!()
    };
    let mut items: Vec<Json> = items.to_vec();
    for item in &mut items {
        if item["id"] == "power.profile" {
            item["set"] = json!(false);
            item["choices"] = json!([
                {"id": "power-saver", "name": "Power-saver", "active": false},
                {"id": "balanced", "name": "Balanced", "active": true}
            ]);
        }
    }
    items.push(json!({"id": "screenshot.capture", "available": true, "press": true}));
    out.insert("cc.src".into(), Value::list(items));
    out.insert("cc.saved".into(), ids(vec!["battery", "screenshot"]));
    let mut h = harness(out.clone(), "home", 1.)?;
    let action = |h: &Harness, part: &str| {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id.contains(part))
            .unwrap_or_else(|| panic!("no node {part}: {:?}", node_ids(h)));
        (node.action.clone(), node.action_arg.clone())
    };
    assert_eq!(
        action(&h, "tile-screenshot"),
        (
            Some("cc.do".into()),
            Some(Value::Text("press:screenshot.capture".into()))
        )
    );
    // With a picker the tile opens it in place instead of the battery panel.
    let (x, y) = centre(&h, "tile-battery.row.main");
    h.script([Input::Click { x, y }, Input::Release])?;
    assert_eq!(
        h.session.stores.get("cc.page"),
        Some(&Value::Text("detail".into()))
    );
    assert_eq!(
        h.session.stores.get("cc.detail"),
        Some(&Value::Text("battery".into()))
    );
    assert_eq!(
        action(&h, "profiles.power-saver"),
        (
            Some("cc.do".into()),
            Some(Value::Text("choose:power.profile:power-saver".into()))
        )
    );
    Ok(())
}

#[test]
fn n0046_tiles_and_the_profile_picker_match_goldens() -> bead_test::Result<()> {
    let mut out = offline().project(&Stores::default());
    let Value::List(items) = out["cc.src"].clone() else {
        panic!()
    };
    let mut items: Vec<Json> = items.to_vec();
    for item in &mut items {
        let id = item["id"].as_str().unwrap_or("").to_owned();
        item["toggle"] = json!(!matches!(
            id.as_str(),
            "power.profile" | "brightness.level" | "keyboard.backlight"
        ));
        item["set"] = json!(matches!(
            id.as_str(),
            "audio.output" | "audio.input" | "brightness.level" | "keyboard.backlight"
        ));
        if id == "power.profile" {
            item["choices"] = json!([
                {"id": "power-saver", "name": "Power-saver", "active": false},
                {"id": "balanced", "name": "Balanced", "active": true}
            ]);
        }
        if id == "recorder.state" {
            item["on"] = json!(true);
            item["status"] = json!("Recording");
        }
    }
    for id in ["screenshot.capture", "color-picker.pick", "wallpaper.next"] {
        items.push(json!({"id": id, "available": true, "press": true}));
    }
    out.insert("cc.src".into(), Value::list(items));
    out.insert("cc.writable".into(), Value::Bool(true));
    out.insert("cc.max_height".into(), Value::Number(900.));
    out.insert(
        "cc.saved".into(),
        ids(vec![
            "volume",
            "brightness",
            "mic-volume",
            "keyboard",
            "airplane",
            "night",
            "awake",
            "appearance",
            "record",
            "battery",
            "mic",
            "screenshot",
            "picker",
            "next-wallpaper",
        ]),
    );
    let mut h = harness(out.clone(), "home", 1.)?;
    let present = node_ids(&h);
    for tile in [
        "brightness",
        "keyboard",
        "airplane",
        "night",
        "awake",
        "appearance",
        "record",
        "screenshot",
        "picker",
        "next-wallpaper",
    ] {
        assert!(
            present.iter().any(|i| i.contains(&format!("tile-{tile}"))),
            "{tile}"
        );
    }
    golden("n0046-overview", &mut h, 1.)?;
    out.insert("cc.detail".into(), Value::Text("battery".into()));
    let mut h = harness(out, "detail", 1.)?;
    golden("n0046-profiles", &mut h, 1.)
}

#[tokio::test(flavor = "current_thread")]
async fn audio_picker_rechecks_device_kind_and_uses_the_published_node_id() {
    let mut lab = lab(&["audio.set_default"]).await;
    let control = control_for(&lab).await;
    let devices = control.audio_devices();
    assert_eq!(devices.len(), 2);
    control.act(&format!("choose:audio.output:{IN}"));
    control.act("choose:audio.input:missing");
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    control.act(&format!("choose:audio.output:{OUT}"));
    assert_eq!(
        call(&mut lab).await,
        ("audio.set_default".into(), json!({"node":OUT}))
    );
}

/// The dock opened on Wi-Fi over a lab with one secured network, its list shown (`dir` isolates the saved state).
async fn wifi_dock(dir: &str) -> bead_test::Result<(Lab, crate::reload::Runtime)> {
    wifi_dock_with(dir, &ALL, lab_network(), listed).await
}
fn lab_network() -> Json {
    json!({"health": {"available": true, "stale": false}, "wireless_enabled": true,
        "devices": {"order": ["wifi0"], "items": {"wifi0": {"name": "Wi-Fi", "kind": "wifi", "connected": false}}},
        "access_points": {"order": ["lab"], "items": {
            "lab": {"device": "wifi0", "name": "Lab", "strength": 50, "secured": true, "active": false}}},
        "connections": {"order": [], "items": {}}})
}
/// The Wi-Fi page lists a network to join.
fn listed(runtime: &crate::reload::Runtime) -> bool {
    runtime
        .session
        .view_nodes()
        .iter()
        .any(|n| n.id.ends_with("available-action"))
}
/// The texts of the accepted scene.
fn scene_texts(runtime: &crate::reload::Runtime) -> Vec<String> {
    let scene = runtime.session.current_scene();
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            bead::render::Primitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}
/// [`wifi_dock`] over a daemon that publishes `network` and advertises `methods` and `network.connect`, waiting
/// (up to 5 s) until `ready`.
async fn wifi_dock_with(
    dir: &str,
    methods: &[&str],
    network: Json,
    ready: impl Fn(&crate::reload::Runtime) -> bool,
) -> bead_test::Result<(Lab, crate::reload::Runtime)> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = methods.to_vec();
    methods.push("network.connect");
    let lab = lab_topics(&methods, &[("network", network)]).await;
    let control = control_for(&lab).await;
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    );
    let mut runtime = crate::reload::Runtime::new(session)
        .with_control_center(control)?
        .with_docked_details(lab.client.clone())?;
    runtime.isolate_state(&lab.dir.join(dir));
    runtime.services(Box::new(|_| {}));
    runtime.stage(UiEvent::Reload)?;
    runtime.commit();
    // A status click on a closed dock: it opens, then its model picks the Wi-Fi section.
    runtime.stage(UiEvent::PanelVisibility(false))?;
    runtime.commit();
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("network".into())),
    ])))?;
    runtime.commit();
    for _ in 0..500 {
        if ready(&runtime) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
    }
    Ok((lab, runtime))
}

/// A click on the first node whose id ends with `suffix`.
fn click_node(runtime: &mut crate::reload::Runtime, suffix: &str) -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let nodes = runtime.session.view_nodes();
    let node = nodes
        .iter()
        .find(|node| node.id.ends_with(suffix))
        .unwrap_or_else(|| {
            panic!(
                "no node {suffix}: {:?}",
                nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
            )
        });
    let rect = bead::ui::rect(&node.draw);
    runtime.stage(UiEvent::Click {
        x: rect.x + rect.w / 2.,
        y: rect.y + rect.h / 2.,
    })?;
    runtime.commit();
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    Ok(())
}

/// Lead 2026-12-23: the radio switches are gone, so a daemon that cannot switch the radios (no `network.set_wifi`,
/// no `bluetooth.set_power`) leaves the docked Wi-Fi and Bluetooth pages on their normal state lines.
#[tokio::test(flavor = "current_thread")]
async fn docked_radio_pages_never_say_control_unavailable() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let methods: Vec<&str> = ALL
        .into_iter()
        .filter(|m| !matches!(*m, "network.set_wifi" | "bluetooth.set_power"))
        .collect();
    let (lab, mut runtime) =
        wifi_dock_with("dock-no-switches", &methods, lab_network(), listed).await?;
    let network = scene_texts(&runtime);
    assert!(network.iter().any(|t| t.contains("Lab")), "{network:?}");
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("bluetooth".into())),
    ])))?;
    runtime.commit();
    // Live: fresh data and one adapter (`bluetooth.power_visible`, which gated the old line).
    let live = |runtime: &crate::reload::Runtime| {
        runtime.session.stores.get("bluetooth.power_visible") == Some(&Value::Bool(true))
    };
    for _ in 0..500 {
        if live(&runtime) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
    }
    assert!(live(&runtime), "the Bluetooth page never went live");
    runtime.stage(UiEvent::Model(BTreeMap::new()))?;
    runtime.commit();
    let bluetooth = scene_texts(&runtime);
    assert!(
        bluetooth.iter().any(|t| t.contains("Buds")),
        "{bluetooth:?}"
    );
    let said: Vec<&String> = network
        .iter()
        .chain(&bluetooth)
        .filter(|t| t.contains("control unavailable"))
        .collect();
    assert!(said.is_empty(), "{said:?}");
    drop(lab);
    Ok(())
}

/// Lead 2026-12-23: the Wi-Fi page's adapter line comes from the topic's devices, not the write methods. An adapter
/// with its radio off says "Wi-Fi off" without `network.set_wifi`; no Wi-Fi device says "No Wi-Fi adapter" with it.
#[tokio::test(flavor = "current_thread")]
async fn the_docked_wifi_page_reads_the_adapter_from_the_devices() -> bead_test::Result<()> {
    let empty = json!({"order": [], "items": {}});
    let off = json!({"health": {"available": true, "stale": false}, "wireless_enabled": false,
        "devices": {"order": ["wifi0"], "items": {"wifi0": {"name": "Wi-Fi", "kind": "wifi", "connected": false}}},
        "access_points": empty, "connections": empty});
    let none = json!({"health": {"available": true, "stale": false}, "wireless_enabled": true,
        "devices": empty, "access_points": empty, "connections": empty});
    let no_switch: Vec<&str> = ALL
        .into_iter()
        .filter(|m| *m != "network.set_wifi")
        .collect();
    let mut wrong = Vec::new();
    for (dir, methods, network, says, not) in [
        (
            "dock-radio-off",
            &no_switch[..],
            off,
            "Wi-Fi off",
            "No Wi-Fi adapter",
        ),
        (
            "dock-no-adapter",
            &ALL[..],
            none,
            "No Wi-Fi adapter",
            "Wi-Fi off",
        ),
    ] {
        let said = |runtime: &crate::reload::Runtime| {
            scene_texts(runtime).iter().any(|t| t.contains(says))
        };
        let (lab, runtime) = wifi_dock_with(dir, methods, network, said).await?;
        let texts = scene_texts(&runtime);
        if !said(&runtime) || texts.iter().any(|t| t.contains(not)) {
            wrong.push(format!("{dir}: {texts:?}"));
        }
        drop(lab);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

/// Lead 2026-12-23: a docked page routed before its own projection builds from the stores the dock declares
/// (control/behavior.luau), never failing on an unknown binding. Luau prints CONTROL_BODY_ERROR to the process's
/// stdout, past the test capture, so a child renders the pages and this test reads what it printed.
#[test]
fn every_docked_body_builds_from_the_docks_own_stores() -> bead_test::Result<()> {
    let out = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "control_center::tests::docked_bodies_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    assert!(!text.contains("CONTROL_BODY_ERROR"), "{text}");
    Ok(())
}
#[test]
#[ignore = "private child of every_docked_body_builds_from_the_docks_own_stores"]
fn docked_bodies_child() -> bead_test::Result<()> {
    crate::i18n::init();
    for page in ["network", "bluetooth", "battery", "audio", "vpn"] {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text(page.into()));
        harness(out, "detail", 1.)?;
    }
    Ok(())
}

/// The focused field is a node of the scene (so typing reaches it), whatever the body's wrapping.
fn focused_field(runtime: &crate::reload::Runtime) -> String {
    let Some(Value::Text(focused)) = runtime.session.stores.get("bead.focused") else {
        panic!("nothing focused")
    };
    assert!(
        runtime
            .session
            .view_nodes()
            .iter()
            .any(|n| &n.id == focused),
        "focus {focused:?} is no node: {:?}",
        runtime
            .session
            .view_nodes()
            .iter()
            .filter(|n| n.id.contains("status-popout"))
            .map(|n| &n.id)
            .collect::<Vec<_>>()
    );
    focused.clone()
}

/// The routed open leaves focus alone: it never lands on the Edit pencil, where Enter would open the editor.
#[tokio::test(flavor = "current_thread")]
async fn a_routed_open_does_not_focus_the_edit_pencil() -> bead_test::Result<()> {
    let (lab, runtime) = wifi_dock("dock-no-pull").await?;
    assert!(
        !matches!(runtime.session.stores.get("bead.focused"),
            Some(Value::Text(id)) if id.ends_with("status.edit") || id.ends_with(".edit")),
        "{:?}",
        runtime.session.stores.get("bead.focused")
    );
    drop(lab);
    Ok(())
}

/// The hidden-network form always scrolls (it is taller than the body): its SSID field still takes the keys.
#[tokio::test(flavor = "current_thread")]
async fn docked_hidden_network_form_takes_the_keys_at_once() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let (lab, mut runtime) = wifi_dock("dock-hidden").await?;
    // The footer with the form's opener sits below the visible body: scroll it into view.
    runtime.stage(UiEvent::Model(BTreeMap::from([(
        "cc.scroll".into(),
        Value::Number(10_000.),
    )])))?;
    runtime.commit();
    click_node(&mut runtime, ".hidden")?;
    // The adapter opens the form on its next projection.
    for _ in 0..200 {
        if runtime.session.stores.get("network.view") == Some(&Value::Text("hidden".into())) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
    }
    assert_eq!(
        runtime.session.stores.get("network.view"),
        Some(&Value::Text("hidden".into())),
        "can_hidden {:?}, nodes {:?}",
        runtime.session.stores.get("network.can_hidden"),
        runtime
            .session
            .view_nodes()
            .iter()
            .filter(|n| n.id.contains("hidden") || n.id.contains("more"))
            .map(|n| (&n.id, &n.action))
            .collect::<Vec<_>>()
    );
    assert!(focused_field(&runtime).ends_with("status-popout.ssid"));
    for ch in "xyz".chars() {
        runtime.stage(UiEvent::Key {
            text: ch.to_string(),
            backspace: false,
        })?;
        runtime.commit();
    }
    assert_eq!(
        runtime.session.stores.get("network.hidden_ssid"),
        Some(&Value::Text("xyz".into()))
    );
    drop(lab);
    Ok(())
}

/// VM rig 2026-12-07: the docked Wi-Fi page's password prompt takes the keys as soon as it opens.
#[tokio::test(flavor = "current_thread")]
async fn docked_wifi_prompt_takes_the_keys_at_once() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let (lab, mut runtime) = wifi_dock("dock-prompt").await?;
    click_node(&mut runtime, "available-action")?;
    assert_eq!(
        runtime.session.stores.get("network.view"),
        Some(&Value::Text("prompt".into()))
    );
    assert!(focused_field(&runtime).ends_with("status-popout.secret.field"));
    for ch in "abc".chars() {
        runtime.stage(UiEvent::Key {
            text: ch.to_string(),
            backspace: false,
        })?;
        runtime.commit();
    }
    assert_eq!(
        runtime.session.stores.get("network.secret"),
        Some(&Value::Text("abc".into())),
        "focus is {:?}, fields {:?}",
        runtime.session.stores.get("bead.focused"),
        runtime
            .session
            .view_nodes()
            .iter()
            .filter(|n| n.id.ends_with("field"))
            .map(|n| &n.id)
            .collect::<Vec<_>>()
    );
    drop(lab);
    Ok(())
}

// B0076: the real dock composes the same controlled adapters as bar popouts.
#[tokio::test(flavor = "current_thread")]
async fn docked_pages_keep_the_surface_route_actions() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = ALL.to_vec();
    methods.push("power.set_profile");
    let mut lab = lab(&methods).await;
    let control = control_for(&lab).await;
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    );
    let mut runtime = crate::reload::Runtime::new(session)
        .with_control_center(control)?
        .with_docked_details(lab.client.clone())?;
    runtime.isolate_state(&lab.dir.join("dock-recovery"));
    runtime.services(Box::new(|_| {}));
    runtime.stage(UiEvent::Reload)?;
    runtime.commit();
    for (page, part, action, arg) in [
        // The overview row's switch turns Wi-Fi and Bluetooth on and off; their pages have none (owner 2026-11-25).
        ("bluetooth", "bluetooth-power", "", ""),
        ("network", "wifi-radio", "", ""),
        (
            "battery",
            "profiles.power-saver",
            "cc.do",
            "choose:power.profile:power-saver",
        ),
        ("audio", "audio.output.mute", "cc.do", "toggle:audio.output"),
    ] {
        let flip = runtime.session.stores.get("cc.flip").cloned();
        runtime.stage(UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), Value::Text("detail".into())),
            ("cc.detail".into(), Value::Text(page.into())),
            ("bead.focused".into(), Value::Text(String::new())),
        ])))?;
        runtime.commit();
        assert_ne!(
            runtime.session.stores.get("cc.flip"),
            flip.as_ref(),
            "{page}: a page change slides the new page in"
        );
        // At both reference scales the dock's new page is a reviewed golden.
        for scale in [1., 1.5] {
            let mut h = harness(runtime.session.stores.values().clone(), "detail", scale)?;
            golden(&format!("docked-{page}"), &mut h, scale)?;
        }
        // No border: the same page in the 480 px sheet (Wi-Fi is the reviewed one).
        if page == "network" {
            let mut values = runtime.session.stores.values().clone();
            values.insert("cc.sheet".into(), Value::Bool(true));
            values.insert("view.width".into(), Value::Number(480.));
            golden("sheet-network", &mut harness(values, "detail", 1.)?, 1.)?;
        }
        let nodes = runtime.session.view_nodes();
        assert!(
            nodes
                .iter()
                .any(|node| node.id == "control-center.scroll.detail.header.back"),
            "{page}"
        );
        if action.is_empty() {
            assert!(!nodes.iter().any(|node| node.id.contains(part)), "{page}");
            continue;
        }
        let node = nodes
            .iter()
            .find(|node| node.id.contains(part))
            .unwrap_or_else(|| {
                panic!(
                    "{page}: missing {part}: {:?}",
                    nodes.iter().map(|n| (&n.id, &n.action)).collect::<Vec<_>>()
                )
            });
        assert_eq!(node.action.as_deref(), Some(action), "{page}");
        if !arg.is_empty() {
            assert_eq!(node.action_arg, Some(Value::Text(arg.into())));
        }
        let rect = bead::ui::rect(&node.draw);
        runtime.stage(UiEvent::Click {
            x: rect.x + rect.w / 2.,
            y: rect.y + rect.h / 2.,
        })?;
        runtime.commit();
        let expected = match page {
            "battery" => ("power.set_profile", json!({"profile":"power-saver"})),
            _ => ("audio.set_mute", json!({"target":"sink","muted":true})),
        };
        assert_eq!(
            call(&mut lab).await,
            (expected.0.into(), expected.1),
            "{page}"
        );
    }
    for event in [
        UiEvent::Model(BTreeMap::from([(
            "cc.page".into(),
            Value::Text("home".into()),
        )])),
        UiEvent::PanelVisibility(false),
    ] {
        runtime.session.stores = runtime.session.stores.reconcile(&BTreeMap::from([
            (
                "network.secret".into(),
                Value::Text("private wifi password".into()),
            ),
            ("bluetooth.secret".into(), Value::Text("123456".into())),
        ]))?;
        runtime.stage(event)?;
        runtime.commit();
        for key in ["network.secret", "bluetooth.secret"] {
            assert_eq!(
                runtime.session.stores.get(key),
                Some(&Value::Text(String::new()))
            );
        }
    }
    drop(runtime);
    let mut retired = std::collections::BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while retired.len() < TOPICS.len() + 1 {
            retired.extend(lab.unsubs.recv().await.expect("lease release"));
        }
    })
    .await?;
    assert!(
        TOPICS
            .iter()
            .chain([&STORE_TOPIC])
            .all(|topic| retired.contains(*topic))
    );
    Ok(())
}

#[test]
fn unsupported_tiles_hide_and_catalog_order_is_the_unsaved_default() -> bead_test::Result<()> {
    let mut out = base();
    out.insert("cc.saved_known".into(), Value::Bool(false));
    let mut h = harness(out.clone(), "home", 1.)?;
    let y = |needle: &str| {
        bead::ui::rect(
            &h.session
                .view_nodes()
                .iter()
                .find(|node| node.id.contains(needle))
                .unwrap()
                .draw,
        )
        .y
    };
    assert!(y("tile-volume.toggle") < y("tile-brightness.toggle"));
    golden("default-order", &mut h, 1.)?;
    let Value::List(items) = out["cc.src"].clone() else {
        panic!()
    };
    out.insert(
        "cc.src".into(),
        Value::list(
            items
                .iter()
                .filter(|item| {
                    !matches!(
                        item["id"].as_str(),
                        Some("audio.output" | "brightness.level" | "keyboard.backlight")
                    )
                })
                .cloned()
                .collect(),
        ),
    );
    let mut h = harness(out, "home", 1.)?;
    golden("unsupported", &mut h, 1.)?;
    Ok(())
}

// ---- B0082: the N0059 producers' real shapes ---------------------------------------------

const BLUEZ: &str = "bluez_output.AA_BB_CC_DD_EE_FF.1";
const USB_IN: &str = "alsa_input.usb-Other_Mic-00.analog-stereo";
/// What the daemon publishes with several devices: ids are PipeWire `node.name`s, labels are the
/// device descriptions, the Bluetooth sink is not ready yet and has no readback.
fn busy_audio() -> Json {
    json!({"health": health(), "default_output": OUT, "default_input": IN, "nodes": {
        "order": [OUT, BLUEZ, IN, USB_IN],
        "items": {
            OUT: {"name": "Built-in Audio Analog Stereo", "kind": "output", "volume": 0.125, "muted": false, "ready": true,
                "readback": {"linear_volume": 0.125, "perceptual_volume": 0.5, "muted": false}},
            BLUEZ: {"name": "Fixture Headphones", "kind": "output", "volume": 0.0, "muted": false, "ready": false, "readback": {}},
            IN: {"name": "Fixture Mic", "kind": "input", "volume": 0.512, "muted": false, "ready": true,
                "readback": {"linear_volume": 0.512, "perceptual_volume": 0.8, "muted": false}},
            USB_IN: {"name": "Other Mic", "kind": "input", "volume": 1.0, "muted": true, "ready": true,
                "readback": {"linear_volume": 1.0, "perceptual_volume": 1.0, "muted": true}}}}})
}
const AUDIO_CALLS: [&str; 3] = ["audio.set_volume", "audio.set_mute", "audio.set_default"];

#[tokio::test(flavor = "current_thread")]
async fn audio_from_the_daemon_is_live_choosable_and_addressed_by_node_name() {
    let mut lab = lab_topics(&AUDIO_CALLS, &[("audio", busy_audio())]).await;
    let control = control_with(&lab, 3).await;
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(source(&out, "audio.output")["status"], "50%");
    assert_eq!(source(&out, "audio.output")["set"], true);
    assert_eq!(source(&out, "audio.input")["value"], 80.);
    // Devices in the daemon's order, the defaults selected, a device that is not ready listed but inert.
    let devices = control.audio_devices();
    let row = |id: &str| {
        devices
            .iter()
            .find(|d| d["id"] == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    assert_eq!(
        devices
            .iter()
            .map(|d| d["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [OUT, BLUEZ, IN, USB_IN]
    );
    assert_eq!(row(OUT)["label"], "Built-in Audio Analog Stereo");
    assert_eq!(
        (row(OUT)["selected"].clone(), row(OUT)["enabled"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(
        (
            row(BLUEZ)["selected"].clone(),
            row(BLUEZ)["enabled"].clone()
        ),
        (json!(false), json!(false))
    );
    assert_eq!(
        (
            row(USB_IN)["selected"].clone(),
            row(USB_IN)["enabled"].clone()
        ),
        (json!(false), json!(true))
    );
    control.act(&format!("choose:audio.output:{BLUEZ}"));
    control.act(&format!("choose:audio.output:{USB_IN}"));
    settle(&control, &Stores::default()).await;
    assert!(
        lab.calls.try_recv().is_err(),
        "not ready, or the wrong kind"
    );
    control.act(&format!("choose:audio.input:{USB_IN}"));
    assert_eq!(
        call(&mut lab).await,
        ("audio.set_default".into(), json!({"node": USB_IN}))
    );
    settle(&control, &Stores::default()).await;
    control.act("toggle:audio.output");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_mute".into(),
            json!({"target": "sink", "muted": true})
        )
    );
    settle(&control, &Stores::default()).await;
    control.act("set:audio.input:50");
    let (method, params) = call(&mut lab).await;
    assert_eq!(
        (method.as_str(), &params["target"]),
        ("audio.set_volume", &json!("source"))
    );
    assert!((params["value"].as_f64().unwrap() - 0.125).abs() < 1e-9);
}

// B0086 (N0061): application streams are listed from the `audio` topic and addressed by their id.
#[tokio::test(flavor = "current_thread")]
async fn application_streams_list_with_perceptual_levels_and_call_the_stream_target() {
    let mut data = busy_audio();
    for (id, node) in [
        (
            "sink-input:7",
            json!({"name": "Fixture player", "kind": "playback", "volume": 0.25, "muted": false,
            "ready": true, "icon": "no-such-theme-icon-b0086"}),
        ),
        (
            "source-output:3",
            json!({"name": "", "kind": "capture", "volume": 1.0, "muted": true, "ready": true}),
        ),
        (
            "sink-input:9",
            json!({"name": "Not ready", "kind": "playback", "volume": 0.0, "muted": false, "ready": false}),
        ),
    ] {
        data["nodes"]["order"]
            .as_array_mut()
            .unwrap()
            .push(json!(id));
        data["nodes"]["items"][id] = node;
    }
    let mut lab = lab_topics(&AUDIO_CALLS, &[("audio", data)]).await;
    let control = control_with(&lab, 3).await;
    settle(&control, &Stores::default()).await;
    let rows = control.audio_streams();
    // Devices are not streams; a stream that is not ready has no level to show.
    assert_eq!(
        rows.iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["sink-input:7", "source-output:3"]
    );
    assert_eq!(rows[0]["label"], "Fixture player");
    assert_eq!(
        rows[0]["icon"], "",
        "an icon the theme lacks falls back to the apps glyph"
    );
    assert_eq!(
        (rows[0]["value"].clone(), rows[0]["status"].clone()),
        (json!(63.), json!("63%"))
    );
    assert_eq!(rows[0]["enabled"], true);
    assert_eq!(
        (rows[1]["muted"].clone(), rows[1]["label"].clone()),
        (json!(true), json!("Application"))
    );
    // Mute and volume name the stream target; the slider is perceptual and the call linear, as for a device (B0095).
    control.act("toggle:stream:sink-input:7");
    assert_eq!(
        call(&mut lab).await,
        (
            "audio.set_mute".into(),
            json!({"target": "stream", "node": "sink-input:7", "muted": true})
        )
    );
    settle(&control, &Stores::default()).await;
    control.act("set:stream:source-output:3:40");
    let (method, params) = call(&mut lab).await;
    assert_eq!(method, "audio.set_volume");
    assert_eq!(
        (&params["target"], &params["node"]),
        (&json!("stream"), &json!("source-output:3"))
    );
    assert!((params["value"].as_f64().unwrap() - 0.064).abs() < 1e-9);
    settle(&control, &Stores::default()).await;
    // Unknown or malformed stream ids send nothing.
    for arg in [
        "toggle:stream:sink-input:99",
        "toggle:stream:sink:7",
        "set:stream:sink-input:7;x:50",
        "set:stream:sink-input:7:nan",
        "toggle:stream:alsa_output.fake",
    ] {
        control.act(arg);
    }
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
}

#[test]
fn audio_that_is_not_ready_or_unavailable_has_no_tiles() {
    let sources = |audio: Json| {
        let topics = TOPICS
            .iter()
            .map(|name| {
                let data = if *name == "audio" {
                    audio.clone()
                } else {
                    topic_data(name)
                };
                (
                    *name,
                    Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
                )
            })
            .collect();
        let control = ControlCenter::new(None, topics, None, views());
        let out = control.project(&Stores::default());
        let Value::List(items) = &out["cc.src"] else {
            panic!()
        };
        let ids = items
            .iter()
            .filter_map(|s| s["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        (ids, control.audio_devices().len())
    };
    // A default output that is not ready and has no readback is not shown as 0% or unmuted.
    let mut unready = busy_audio();
    unready["default_output"] = json!(BLUEZ);
    let (ids, devices) = sources(unready);
    assert!(!ids.iter().any(|id| id == "audio.output") && ids.iter().any(|id| id == "audio.input"));
    assert_eq!(devices, 4);
    // Only the legacy members of a ready node: the cube root of the linear volume.
    let mut legacy = busy_audio();
    legacy["nodes"]["items"][OUT]["readback"] = json!(null);
    legacy["nodes"]["items"][OUT]
        .as_object_mut()
        .unwrap()
        .remove("readback");
    assert!(sources(legacy).0.iter().any(|id| id == "audio.output"));
    // No default input (no microphone): the microphone tiles disappear, the output stays.
    let mut no_mic = busy_audio();
    no_mic.as_object_mut().unwrap().remove("default_input");
    let (ids, _) = sources(no_mic);
    assert!(ids.iter().any(|id| id == "audio.output") && !ids.iter().any(|id| id == "audio.input"));
    // The topic says the backend is unavailable (no PipeWire/pactl): nothing is offered.
    let mut down = json!({"health": {"available": false, "stale": false}, "nodes": {"items": {}, "order": []}});
    let (ids, devices) = sources(down.clone());
    assert!(!ids.iter().any(|id| id.starts_with("audio.")));
    assert_eq!(devices, 0);
    down["health"]["stale"] = json!(true);
    assert_eq!(sources(down).1, 0);
}

fn profiles_as_daemon_names_them(active: &str) -> Json {
    json!({"health": health(), "active": active, "degraded": "thermal",
        "holds": [{"profile": "balanced", "reason": "Fixture hold", "application_id": "org.example.fixture"}],
        "profiles": {"order": ["balanced", "performance", "power-saver"], "items": {
            "balanced": {"name": "Balanced", "available": true},
            "performance": {"name": "Performance", "available": false, "reason": "Unavailable on this device"},
            "power-saver": {"name": "Power saver", "available": true}}}})
}

#[tokio::test(flavor = "current_thread")]
async fn power_profiles_follow_the_daemon_ids_availability_and_degradation() {
    let mut lab = lab_topics(
        &["power.set_profile"],
        &[(
            "power.profiles",
            profiles_as_daemon_names_them("power-saver"),
        )],
    )
    .await;
    let control = control_with(&lab, 3).await;
    let out = settle(&control, &Stores::default()).await;
    let profile = source(&out, "power.profile");
    assert_eq!(
        (profile["status"].clone(), profile["icon"].clone()),
        (json!("Power saver"), json!("eco"))
    );
    assert_eq!(profile["note"], "thermal");
    // Display names do not matter, ids do; an unavailable profile is not offered.
    let choices: Vec<_> = profile["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap(),
                c["name"].as_str().unwrap(),
                c["active"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        choices,
        [
            ("balanced", "Balanced", false),
            ("power-saver", "Power saver", true)
        ]
    );
    control.act("choose:power.profile:performance");
    control.act("choose:power.profile:turbo");
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    control.act("choose:power.profile:balanced");
    assert_eq!(
        call(&mut lab).await,
        ("power.set_profile".into(), json!({"profile": "balanced"}))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_system_without_a_profile_daemon_keeps_an_explained_inert_tile() {
    // The producer's unavailable state: no active profile, no entries.
    let none = json!({"health": {"available": false, "stale": false}, "profiles": {"items": {}, "order": []}});
    let lab = lab_topics(&["power.set_profile"], &[("power.profiles", none)]).await;
    let control = control_with(&lab, 3).await;
    let out = settle(&control, &Stores::default()).await;
    let profile = source(&out, "power.profile");
    assert_eq!(profile["status"], "Power profiles unavailable");
    assert_eq!(
        (
            profile["set"].clone(),
            profile["choices"].clone(),
            profile["toggle"].clone()
        ),
        (json!(false), json!([]), json!(false))
    );
    // The dimmed, stale state of a lost daemon is still no source at all.
    let mut stale = profiles_as_daemon_names_them("balanced");
    stale["health"]["stale"] = json!(true);
    let topics = TOPICS
        .iter()
        .map(|name| {
            (
                *name,
                Arc::new(
                    FakeSource::new(if *name == "power.profiles" {
                        stale.clone()
                    } else {
                        topic_data(name)
                    })
                    .unwrap(),
                ) as Arc<dyn Source>,
            )
        })
        .collect();
    let out = ControlCenter::new(None, topics, None, views()).project(&Stores::default());
    let Value::List(items) = &out["cc.src"] else {
        panic!()
    };
    assert!(items.iter().all(|s| s["id"] != "power.profile"));
}

#[test]
fn the_battery_header_reads_the_producers_state_and_estimate() {
    let header = |battery: Json| {
        let topics = TOPICS
            .iter()
            .map(|name| {
                (
                    *name,
                    Arc::new(
                        FakeSource::new(if *name == "battery" {
                            battery.clone()
                        } else {
                            topic_data(name)
                        })
                        .unwrap(),
                    ) as Arc<dyn Source>,
                )
            })
            .collect();
        let out = ControlCenter::new(None, topics, None, views()).project(&Stores::default());
        let text = |key: &str| match &out[key] {
            Value::Text(t) => t.clone(),
            other => panic!("{key} {other:?}"),
        };
        (
            text("cc.battery"),
            text("cc.battery_icon"),
            text("cc.battery_estimate"),
        )
    };
    let s = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
    assert_eq!(
        header(battery()),
        s("78%", "battery_full", "2h 3m remaining")
    );
    let mut mains = battery();
    mains["on_battery"] = json!(false);
    mains["state"] = json!(1);
    mains["charging"] = json!(true);
    mains["time_to_full_seconds"] = json!(1800);
    assert_eq!(
        header(mains),
        s("78%", "battery_charging_full", "30m until full")
    );
    // Only the always-present members: the percentage is shown, time and source are unknown.
    let bare = json!({"health": health(), "percentage": 55.4});
    assert_eq!(
        header(bare),
        s("55%", "battery_charging_full", "Connected to power")
    );
    // A desktop (no battery) or a backend that is down: the QML text, no estimate.
    let desktop = json!({"health": {"available": false, "stale": false}});
    assert_eq!(
        header(desktop),
        s("Connected to power", "battery_charging_full", "")
    );
    let mut stale = battery();
    stale["health"]["stale"] = json!(true);
    assert_eq!(
        header(stale),
        s("Connected to power", "battery_charging_full", "")
    );
}

fn first_snap(text: &str) -> Json {
    match framing::decode(text.lines().next().unwrap().as_bytes()).unwrap() {
        Message::Snap { data, .. } => data,
        _ => panic!("snapshot expected"),
    }
}

/// Nacre's own audio and power transcripts, byte for byte, drive the tiles and the pickers.
#[tokio::test(flavor = "current_thread")]
async fn nacre_transcripts_drive_the_audio_and_power_tiles() {
    let audio = first_snap(include_str!("../tests/protocol-v1/core-audio.jsonl"));
    let power = first_snap(include_str!(
        "../tests/protocol-v1/core-power-profiles.jsonl"
    ));
    let mut lab = lab_topics(
        &[
            "audio.set_volume",
            "audio.set_mute",
            "audio.set_default",
            "power.set_profile",
        ],
        &[("audio", audio), ("power.profiles", power)],
    )
    .await;
    let control = control_with(&lab, 3).await;
    let out = settle(&control, &Stores::default()).await;
    // No readback members: ready nodes show their linear volume as the slider's cube root.
    assert_eq!(source(&out, "audio.output")["value"], 79.);
    assert_eq!(source(&out, "audio.input")["on"], true);
    assert_eq!(source(&out, "audio.input")["icon"], "mic_off");
    // Streams are not devices.
    let devices = control.audio_devices();
    assert_eq!(
        devices
            .iter()
            .map(|d| d["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["output-1", "input-1"]
    );
    let power = source(&out, "power.profile");
    assert_eq!(
        (power["status"].clone(), power["note"].clone()),
        (json!("Balanced"), json!("thermal"))
    );
    control.act("choose:power.profile:power-saver");
    assert_eq!(
        call(&mut lab).await,
        (
            "power.set_profile".into(),
            json!({"profile": "power-saver"})
        )
    );
}

// ---- B0087: the VPN tile and page ------------------------------------------------------

fn row<'a>(out: &'a BTreeMap<String, Value>, id: &str) -> &'a Json {
    let Value::List(items) = &out["cc.vpn"] else {
        panic!("cc.vpn");
    };
    items
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no vpn row {id}"))
}
fn vpn_with(state: Json, profiles: Json) -> Json {
    let mut data = vpn();
    data["connections"]["items"]["home"]["state"] = json!(state);
    data["connections"]["items"]["home"]["active"] = json!(matches!(
        state.as_str(),
        Some("connecting" | "connected" | "disconnecting")
    ));
    if !profiles.is_null() {
        data["connections"] = profiles;
    }
    data
}
fn offline_vpn(data: Json) -> ControlCenter {
    let topics = TOPICS
        .iter()
        .map(|name| {
            let data = if *name == "vpn" {
                data.clone()
            } else {
                topic_data(name)
            };
            (
                *name,
                Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>,
            )
        })
        .collect();
    ControlCenter::new(None, topics, None, views())
}

#[test]
fn the_vpn_tile_names_the_first_active_profile_and_the_page_lists_every_profile() {
    let out = offline().project(&Stores::default());
    let tile = source(&out, "vpn.state");
    assert_eq!(tile["on"], true);
    assert_eq!(tile["status"], "Home WG");
    assert_eq!(tile["icon"], "vpn_key");
    assert_eq!(
        tile["toggle"], false,
        "a navigation tile: the press opens the page"
    );
    // The daemon's order; "Connected" / "Off" as QML; nothing is switchable without a daemon link.
    let (home, work) = (row(&out, "home"), row(&out, "work"));
    assert_eq!(
        (
            home["label"].as_str(),
            home["detail"].as_str(),
            home["on"].as_bool()
        ),
        (Some("Home WG"), Some("Connected"), Some(true))
    );
    assert_eq!(
        (
            work["label"].as_str(),
            work["detail"].as_str(),
            work["on"].as_bool()
        ),
        (Some("Work VPN"), Some("Off"), Some(false))
    );
    assert_eq!(home["enabled"], false);
    assert_eq!(out["cc.vpn_message"], Value::Text(String::new()));
    // Nothing active: "Off", not on.
    let idle = offline_vpn(vpn_with(json!("disconnected"), Json::Null)).project(&Stores::default());
    assert_eq!(
        (
            source(&idle, "vpn.state")["on"].clone(),
            source(&idle, "vpn.state")["status"].clone()
        ),
        (json!(false), json!("Off"))
    );
    // A profile that is still connecting is active (QML: it has a device) and says so.
    let busy = offline_vpn(vpn_with(json!("connecting"), Json::Null)).project(&Stores::default());
    assert_eq!(source(&busy, "vpn.state")["on"], true);
    assert_eq!(row(&busy, "home")["detail"], "Connecting…");
    let leaving =
        offline_vpn(vpn_with(json!("disconnecting"), Json::Null)).project(&Stores::default());
    assert_eq!(row(&leaving, "home")["detail"], "Disconnecting…");
}

#[test]
fn the_vpn_page_says_what_is_wrong_and_the_tile_hides_when_the_topic_is_unavailable() {
    // No saved profiles: the tile stays (QML) and the page says so.
    let none = offline_vpn(vpn_with(
        json!("disconnected"),
        json!({"order": [], "items": {}}),
    ))
    .project(&Stores::default());
    assert_eq!(source(&none, "vpn.state")["status"], "Off");
    assert_eq!(
        none["cc.vpn_message"],
        Value::Text("No saved VPN profiles found.".into())
    );
    // NetworkManager gone (stale or unavailable): no source, no rows, the QML wording.
    for (available, stale) in [(false, false), (true, true)] {
        let mut data = vpn();
        data["health"] = json!({"available": available, "stale": stale});
        let out = offline_vpn(data).project(&Stores::default());
        let Value::List(all) = &out["cc.src"] else {
            panic!()
        };
        assert!(
            all.iter().all(|s| s["id"] != "vpn.state"),
            "{available} {stale}"
        );
        assert_eq!(out["cc.vpn"], Value::list(Vec::new()));
        assert_eq!(
            out["cc.vpn_message"],
            Value::Text("NetworkManager VPN controls are unavailable.".into())
        );
    }
    // A profile whose last activation failed shows the QML failure text.
    let failed = offline_vpn(vpn_with(json!("failed"), Json::Null)).project(&Stores::default());
    assert_eq!(row(&failed, "home")["detail"], "Off");
    assert_eq!(
        failed["cc.vpn_message"],
        Value::Text(
            "Could not change the VPN connection. Check its saved credentials and try again."
                .into()
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn vpn_rows_connect_or_disconnect_by_published_id_and_a_refusal_is_shown_until_the_next_try()
{
    let mut lab = lab(&["vpn.connect", "vpn.disconnect"]).await;
    let control = control_for(&lab).await;
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(row(&out, "home")["enabled"], true);
    assert_eq!(row(&out, "work")["enabled"], true);
    control.act("switch:vpn.state:work");
    assert_eq!(
        call(&mut lab).await,
        ("vpn.connect".into(), json!({"connection": "work"}))
    );
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(out["cc.vpn_message"], Value::Text(String::new()));
    control.act("switch:vpn.state:home");
    assert_eq!(
        call(&mut lab).await,
        ("vpn.disconnect".into(), json!({"connection": "home"}))
    );
    settle(&control, &Stores::default()).await;
    // Only IDs the daemon published, and only for the vpn source.
    control.act("switch:vpn.state:../x");
    control.act("switch:network.wifi:home");
    settle(&control, &Stores::default()).await;
    assert!(lab.calls.try_recv().is_err());
    // A refused change shows the QML failure text, not the generic one, and the next attempt clears it.
    lab.fail
        .lock()
        .unwrap()
        .insert("vpn.connect".into(), ErrorCode::Unavailable);
    control.act("switch:vpn.state:work");
    call(&mut lab).await;
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(
        out["cc.vpn_message"],
        Value::Text(
            "Could not change the VPN connection. Check its saved credentials and try again."
                .into()
        )
    );
    assert_eq!(
        out["cc.message"],
        Value::Text(String::new()),
        "the dock's own line is not used"
    );
    lab.fail.lock().unwrap().clear();
    control.act("switch:vpn.state:work");
    call(&mut lab).await;
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(out["cc.vpn_message"], Value::Text(String::new()));
}

#[tokio::test(flavor = "current_thread")]
async fn without_the_vpn_methods_the_rows_are_inert() {
    let lab = lab(&["network.set_wifi"]).await;
    let control = control_for(&lab).await;
    let out = settle(&control, &Stores::default()).await;
    assert_eq!(row(&out, "home")["enabled"], false);
    assert_eq!(row(&out, "work")["enabled"], false);
    drop(lab);
}

fn vpn_view(page: &str, detail: &str, scale: f32) -> bead_test::Result<Harness> {
    let mut out = base();
    let Value::List(rows) = offline().project(&Stores::default())["cc.vpn"].clone() else {
        panic!()
    };
    // The offline adapter has no daemon link; the view wants armed rows.
    let armed = rows
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r["enabled"] = json!(true);
            r
        })
        .collect();
    out.insert("cc.vpn".into(), Value::list(armed));
    out.insert("cc.vpn_message".into(), Value::Text(String::new()));
    out.insert("cc.detail".into(), Value::Text(detail.into()));
    out.insert(
        "cc.saved".into(),
        ids(vec![
            "volume",
            "network",
            "bluetooth",
            "vpn",
            "battery",
            "dnd",
        ]),
    );
    harness(out, page, scale)
}

#[test]
fn the_vpn_tile_opens_its_page_and_each_row_switches_its_profile() -> bead_test::Result<()> {
    let h = vpn_view("home", "", 1.)?;
    let action = |h: &Harness, part: &str| {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id.contains(part))
            .unwrap_or_else(|| panic!("no node {part} in {:?}", node_ids(h)));
        (node.action.clone(), node.action_arg.clone())
    };
    assert_eq!(
        action(&h, "tile-vpn.row.main"),
        (Some("detail".into()), Some(Value::Text("vpn".into())))
    );
    let h = vpn_view("detail", "vpn", 1.)?;
    assert_eq!(
        action(&h, "vpn-work.main"),
        (
            Some("cc.do".into()),
            Some(Value::Text("switch:vpn.state:work".into()))
        )
    );
    assert_eq!(
        action(&h, "vpn-home.main"),
        (
            Some("cc.do".into()),
            Some(Value::Text("switch:vpn.state:home".into()))
        )
    );
    Ok(())
}

#[test]
fn the_vpn_tile_and_page_match_goldens() -> bead_test::Result<()> {
    for scale in [1., 1.5] {
        for (name, page, detail) in [
            ("vpn-overview", "home", ""),
            ("vpn-detail", "detail", "vpn"),
        ] {
            let mut h = vpn_view(page, detail, scale)?;
            golden(name, &mut h, scale)?;
        }
    }
    Ok(())
}

/// Nacre's own `vpn` transcript, byte for byte, drives the tile and the page rows and the two calls.
#[tokio::test(flavor = "current_thread")]
async fn nacre_vpn_transcript_drives_the_tile_the_rows_and_the_calls() {
    let vpn = first_snap(include_str!("../tests/protocol-v1/core-vpn.jsonl"));
    let mut lab = lab_topics(&["vpn.connect", "vpn.disconnect"], &[("vpn", vpn)]).await;
    let control = control_for(&lab).await;
    let out = settle(&control, &Stores::default()).await;
    let tile = source(&out, "vpn.state");
    assert_eq!(
        (tile["on"].clone(), tile["status"].clone()),
        (json!(true), json!("Fixture office"))
    );
    assert_eq!(row(&out, "vpn-1")["detail"], "Connected");
    assert_eq!(row(&out, "vpn-2")["detail"], "Off");
    control.act("switch:vpn.state:vpn-2");
    assert_eq!(
        call(&mut lab).await,
        ("vpn.connect".into(), json!({"connection": "vpn-2"}))
    );
    settle(&control, &Stores::default()).await;
    control.act("switch:vpn.state:vpn-1");
    assert_eq!(
        call(&mut lab).await,
        ("vpn.disconnect".into(), json!({"connection": "vpn-1"}))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn returning_to_origin_survives_a_reply_before_the_topic_echo() {
    for after_reply in [false, true] {
        let mut lab = lab(&["audio.set_volume"]).await;
        let control = control_for(&lab).await;
        // The daemon acknowledges calls but keeps its original 50% snapshot.
        control.act("set:audio.output:100");
        assert_eq!(
            call(&mut lab).await,
            (
                "audio.set_volume".into(),
                json!({"target":"sink","value":1.0})
            )
        );
        if after_reply {
            settle(&control, &Stores::default()).await;
        }
        control.act("set:audio.output:50");
        settle(&control, &Stores::default()).await;
        assert_eq!(
            call(&mut lab).await,
            (
                "audio.set_volume".into(),
                json!({"target":"sink","value":0.125})
            )
        );
        settle(&control, &Stores::default()).await;
        assert!(
            lab.calls.try_recv().is_err(),
            "a settled final target must not loop"
        );
    }
}

/// B0127: do not confuse the dock's two-row preview with the full retained list.
#[test]
fn notification_dropdown_projects_all_retained_rows_in_service_order() -> bead_test::Result<()> {
    let source = Arc::new(FakeSource::new(json!({
        "health": health(), "history_count": 4, "history_more": false,
        "active": {"order": ["active", "transient", "feedback"], "items": {
            "active": {"retained": true, "summary": "Active"},
            "transient": {"retained": false}, "feedback": {"retained": false}}},
        "history": {"order": ["new", "middle", "old"], "items": {
            "new": {"summary": "Newest"}, "middle": {"summary": "Middle"},
            "old": {"summary": "Oldest"}}},
        "history_storage": {"ready": true, "writable": true}
    }))?);
    let control = ControlCenter::new(None, vec![("notifications", source.clone())], None, vec![]);
    let out = control.project(&Stores::default());
    let Value::List(rows) = &out["cc.notices"] else {
        panic!("rows")
    };
    assert_eq!(
        rows.iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["active", "new", "middle", "old"]
    );
    assert_eq!(out["cc.notice_count"], Value::Number(rows.len() as f64));
    assert_eq!(out["cc.notice_note"], Value::Text(String::new()));
    let mut truncated = (*source.snapshot().data).clone();
    truncated["history_more"] = json!(true);
    truncated["history_count"] = json!(18);
    source.publish(truncated)?;
    let out = control.project(&Stores::default());
    assert_eq!(out["cc.notice_count"], Value::Number(18.));
    assert_eq!(
        out["cc.notice_note"],
        Value::Text("Newest 4 of 18 stored are shown".into())
    );
    Ok(())
}

#[test]
fn notification_dropdown_scrolls_every_published_row() -> bead_test::Result<()> {
    for scale in [1., 1.5] {
        let mut out = base();
        out.insert("view.edge".into(), Value::Text("top".into()));
        out.insert("cc.max_height".into(), Value::Number(320.));
        out.insert("cc.notice_ready".into(), Value::Bool(true));
        out.insert("cc.notices".into(), Value::list((0..18).map(|i| json!({
            "id": format!("n{i}"), "app": "Fixture", "summary": format!("Notification {}", i + 1), "body": "Retained"
        })).collect()));
        let mut h = harness(out, "home", scale)?;
        assert_eq!(h.session.scroll_regions().len(), 1);
        assert!(
            h.scene()
                .layers
                .iter()
                .filter(|l| l
                    .id
                    .rsplit('.')
                    .next()
                    .is_some_and(|id| id.starts_with("notice-n")))
                .count()
                < 18,
            "the retained history must window its cards"
        );
        golden("notifications-full", &mut h, scale)?;
        let toolbar = centre(&h, "notices-dnd");
        h.script([Input::Scroll {
            x: 100.,
            y: 180.,
            delta: 2000.,
        }])?;
        assert!(matches!(h.session.stores.get("cc.scroll"), Some(Value::Number(n)) if *n > 0.));
        assert_eq!(
            centre(&h, "notices-dnd"),
            toolbar,
            "toolbar stays visible while history scrolls"
        );
        golden("notifications-scrolled", &mut h, scale)?;
    }
    Ok(())
}

#[test]
fn shared_slider_origins_match_at_fractional_scale() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    for scale in [1., 1.5, 2.] {
        let h = harness(base(), "home", scale)?;
        let mut runtime = crate::reload::Runtime::new(h.session).with_control_center(offline())?;
        runtime.stage(UiEvent::Relayout)?;
        runtime.commit();
        let visuals = runtime.drag_visuals();
        assert!(!visuals.is_empty());
        for visual in visuals {
            let fill = visual.fill.expect("kit exports its shared fill");
            assert!(
                (fill.rect.x + fill.minimum - visual.travel.0 - 4.).abs() < 0.001,
                "scale={scale}"
            );
        }
    }
    Ok(())
}

#[test]
fn local_slider_drag_defers_projection_and_releases_once() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};

    fn text<'a>(scene: &'a bead::render::Scene, id: &str) -> Option<&'a str> {
        let layer = scene.layers.iter().find(|layer| layer.id == id)?;
        scene.primitives[layer.own.clone()]
            .iter()
            .find_map(|primitive| {
                if let bead::render::Primitive::Text { text, .. } = primitive {
                    Some(text.as_str())
                } else {
                    None
                }
            })
    }
    fn assert_text_only_change(before: &bead::render::Scene, after: &bead::render::Scene) {
        assert_eq!(after.width, before.width);
        assert_eq!(after.bounds, before.bounds);
        assert_eq!(after.offset, before.offset);
        assert_eq!(after.resource_revision, before.resource_revision);
        assert_eq!(
            after
                .layers
                .iter()
                .map(|layer| (
                    &layer.id,
                    &layer.parent,
                    &layer.own,
                    layer.subtree_end,
                    layer.bounds
                ))
                .collect::<Vec<_>>(),
            before
                .layers
                .iter()
                .map(|layer| (
                    &layer.id,
                    &layer.parent,
                    &layer.own,
                    layer.subtree_end,
                    layer.bounds
                ))
                .collect::<Vec<_>>(),
            "local labels preserve retained layer geometry"
        );
        let normalized = |scene: &bead::render::Scene| {
            scene
                .primitives
                .iter()
                .map(|primitive| {
                    let mut value = serde_json::to_value(primitive).expect("primitive serializes");
                    if value.get("type").and_then(Json::as_str) == Some("text") {
                        value["text"] = json!("<local-label>");
                    }
                    value
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            normalized(before),
            normalized(after),
            "only text contents may change in a local label scene"
        );
        assert!(
            after.prepared.is_empty(),
            "old prepared glyph frames are invalidated"
        );
    }

    let h = harness(base(), "home", 1.)?;
    let mut runtime = crate::reload::Runtime::new(h.session).with_control_center(offline())?;
    let projections = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let observed = projections.clone();
    // Keep fixture controls armed, and observe projection independently of transport.
    runtime.session.set_projector(Box::new(move |_| {
        observed.set(observed.get() + 1);
        Ok(BTreeMap::new())
    }));
    let scene = runtime
        .stage(UiEvent::Relayout)?
        .expect("control-center scene");
    runtime.commit();

    let visual = runtime
        .drag_visuals()
        .into_iter()
        .find(|visual| visual.id.contains("tile-volume") && visual.id.ends_with(".thumb"))
        .expect("volume slider exports a drag visual");
    assert!(
        visual.local_feedback,
        "volume accepts local slider feedback"
    );
    let layer = scene
        .layers
        .iter()
        .find(|layer| layer.id == visual.id)
        .expect("volume thumb layer");
    let bead::render::Primitive::Rounded { rect, .. } = &scene.primitives[layer.own.start] else {
        panic!("volume thumb is rounded");
    };
    let press_x = rect.x + rect.w / 2.;
    let press_y = visual.grab.y + visual.grab.h / 2.;
    let press_scene = runtime.stage(UiEvent::Click {
        x: press_x,
        y: press_y,
    })?;
    runtime.commit();
    let mut accepted_scene = press_scene.unwrap_or(scene);

    let pressed_visual = runtime
        .drag_visuals()
        .into_iter()
        .find(|candidate| candidate.id == visual.id)
        .expect("pressed slider visual");
    let release_serial = pressed_visual.release_serial;
    let node_snapshot: Vec<_> = runtime
        .session
        .view_nodes()
        .iter()
        .map(|node| (node.id.clone(), bead::ui::rect(&node.draw)))
        .collect();
    let fill_bounds = pressed_visual
        .fill
        .as_ref()
        .map(|fill| runtime.session.paint_bounds(&fill.id).expect("fill bounds"));

    let before_projection = projections.get();
    for fraction in [0.23f32, 0.57, 0.81] {
        let x = pressed_visual.pointer.0
            + fraction * (pressed_visual.pointer.1 - pressed_visual.pointer.0);
        let y = pressed_visual.grab.y + pressed_visual.grab.h / 2.;
        let local_scene = runtime
            .stage(UiEvent::LocalDrag { x, y })?
            .expect("a changed value label emits a text-only scene");
        let Some(bead::core::Value::Number(value)) =
            runtime.session.stores.get("bead.preview.value")
        else {
            panic!("local continuous preview value is stored");
        };
        assert!(
            ((*value as f32) - fraction * 100.).abs() < 0.2,
            "fraction={fraction}, value={value}"
        );
        let slider_id = visual.id.strip_suffix(".thumb").expect("thumb suffix");
        let label_id = format!("{}.value", slider_id.rsplit_once('.').unwrap().0);
        let expected_label = format!("{value:.0}%");
        assert_eq!(text(&local_scene, &label_id), Some(expected_label.as_str()));
        assert_text_only_change(&accepted_scene, &local_scene);
        accepted_scene = local_scene;

        assert!(
            runtime.stage(UiEvent::LocalDrag { x, y })?.is_none(),
            "the same formatted label value emits no duplicate scene"
        );
        let current_nodes: Vec<_> = runtime
            .session
            .view_nodes()
            .iter()
            .map(|node| (node.id.clone(), bead::ui::rect(&node.draw)))
            .collect();
        assert_eq!(
            current_nodes, node_snapshot,
            "local drag must retain the accepted node tree"
        );
        if let (Some(fill), Some(before)) = (&pressed_visual.fill, fill_bounds) {
            assert_eq!(runtime.session.paint_bounds(&fill.id), Some(before));
        }
    }

    assert!(
        runtime.stage(UiEvent::Model(BTreeMap::new()))?.is_none(),
        "service wakeups do not rebuild the held slider view"
    );
    assert_eq!(
        projections.get(),
        before_projection,
        "held values and service wakeups skip projection"
    );

    let released_scene = runtime
        .stage(UiEvent::Release)?
        .expect("release ends the pressed range and projects the latest source data");
    runtime.commit();
    let Some(bead::core::Value::Number(latest)) = runtime.session.stores.get("bead.preview.value")
    else {
        panic!("the latest local preview remains available through release");
    };
    let slider_id = visual.id.strip_suffix(".thumb").expect("thumb suffix");
    let label_id = format!("{}.value", slider_id.rsplit_once('.').unwrap().0);
    let expected_label = format!("{latest:.0}%");
    assert_eq!(
        text(&released_scene, &label_id),
        Some(expected_label.as_str())
    );
    assert!(
        projections.get() > before_projection,
        "release projects the source again"
    );
    let released_visual = runtime
        .drag_visuals()
        .into_iter()
        .find(|candidate| candidate.id == visual.id)
        .expect("slider descriptor survives the release frame");
    assert_eq!(
        released_visual.release_serial,
        release_serial.wrapping_add(1),
        "one physical release advances its descriptor serial once"
    );
    assert!(
        runtime.stage(UiEvent::Release)?.is_none(),
        "duplicate release is harmless"
    );
    assert_eq!(
        runtime
            .drag_visuals()
            .into_iter()
            .find(|candidate| candidate.id == visual.id)
            .expect("slider descriptor after duplicate release")
            .release_serial,
        release_serial.wrapping_add(1),
        "duplicate release must not increment the serial"
    );

    let next = runtime
        .drag_visuals()
        .into_iter()
        .find(|v| v.id == visual.id)
        .unwrap();
    let x = next.pointer.0 + 0.45 * (next.pointer.1 - next.pointer.0);
    let y = next.grab.y + next.grab.h / 2.;
    runtime.stage(UiEvent::Click { x, y })?;
    runtime.commit();
    assert!(runtime.stage(UiEvent::LocalDrag { x, y })?.is_none());
    assert!(
        runtime
            .stage(UiEvent::Model(BTreeMap::from([(
                "panel.open".into(),
                Value::Bool(false)
            )])))?
            .is_some(),
        "an explicit close stays responsive while the gesture is held"
    );
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(false))
    );
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    assert!(
        runtime
            .stage(UiEvent::Model(BTreeMap::from([(
                "panel.open".into(),
                Value::Bool(true)
            )])))?
            .is_some()
    );
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    let _ = released_scene;

    Ok(())
}

#[test]
fn downward_slider_drag_ignores_full_and_delayed_echoes_until_final_readback()
-> bead_test::Result<()> {
    for (source, tile) in [
        ("audio.output", "volume"),
        ("audio.input", "mic-volume"),
        ("brightness.level", "brightness"),
    ] {
        let mut model = base();
        model.insert("cc.saved".into(), ids(vec![tile]));
        let Value::List(rows) = model["cc.src"].clone() else {
            panic!("sources")
        };
        let rows: Vec<_> = rows
            .iter()
            .map(|row| {
                let mut row = row.clone();
                if row["id"] == source {
                    row["set"] = json!(true);
                    row["value"] = json!(100.);
                }
                row
            })
            .collect();
        model.insert("cc.src".into(), Value::list(rows.clone()));
        let mut h = harness(model, "home", 1.)?;
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.action_arg.as_ref().is_some_and(
                    |arg| matches!(arg, Value::Text(text) if text == &format!("set:{source}:100")),
                )
            })
            .expect("armed slider hit");
        let id = node.id.clone();
        let slider = id.rsplit_once(".hits.").unwrap().0;
        let bounds = h.session.paint_bounds(slider).unwrap();
        let thumb = format!("{slider}.thumb");
        let start = bounds.x + 10.;
        let travel = bounds.w - 20.;
        let press = h
            .session
            .pointer_focus_id(&id, true, Some(start + travel))?
            .unwrap();
        h.session.commit(press);
        let mut previous = 101.;
        for motion in 1..=40 {
            let value = 100. - motion as f32 * 2.;
            let x = start + travel * value / 100.;
            let frame = h.session.pointer_focus_id(&id, false, Some(x))?.unwrap();
            h.session.commit(frame);
            // Includes full-scale, older writes and even a matching echo while
            // held: none may retire the pointer's preview before release.
            for echo in [100., (value + 12.).min(100.), value] {
                let mut delayed = rows.clone();
                for row in &mut delayed {
                    if row["id"] == source {
                        row["value"] = json!(echo);
                    }
                }
                if let Some(frame) = h
                    .session
                    .update_model(BTreeMap::from([("cc.src".into(), Value::list(delayed))]))?
                {
                    h.session.commit(frame);
                }
                let painted = h.session.paint_bounds(&thumb).unwrap();
                let shown = (painted.x + painted.w / 2. - start) / travel * 100.;
                assert!(
                    (shown - value).abs() < 1.,
                    "{source} motion={motion} echo={echo} shown={shown}"
                );
                assert!(shown <= previous && shown < 100.);
                previous = shown;
            }
        }
        // Release with an older value in the topic: wait for the final 20%.
        let echo = |value| {
            let mut delayed = rows.clone();
            for row in &mut delayed {
                if row["id"] == source {
                    row["value"] = json!(value);
                }
            }
            BTreeMap::from([("cc.src".into(), Value::list(delayed))])
        };
        let frame = h.session.update_model(echo(100.))?.unwrap();
        h.session.commit(frame);
        let frame = h.session.release()?.unwrap();
        h.session.commit(frame);
        for stale in [80., 100.] {
            let frame = h.session.update_model(echo(stale))?.unwrap();
            h.session.commit(frame);
            let painted = h.session.paint_bounds(&thumb).unwrap();
            let shown = (painted.x + painted.w / 2. - start) / travel * 100.;
            assert!((shown - 20.).abs() < 1., "late post-release echo {stale}");
        }
        assert!(
            matches!(h.session.stores.get("bead.preview.key"), Some(Value::Text(key)) if !key.is_empty())
        );
        let frame = h.session.update_model(echo(20.))?.unwrap();
        h.session.commit(frame);
        assert_eq!(
            h.session.stores.get("bead.preview.key"),
            Some(&Value::Text(String::new()))
        );
    }
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn local_slider_ticks_send_latest_level_while_held_and_after_release() {
    async fn next_call(control: &ControlCenter, lab: &mut Lab) -> (String, Json) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(call) = lab.calls.try_recv() {
                    break call;
                }
                control.tick_calls();
                tokio::select! {
                    call=lab.calls.recv()=>break call.expect("fixture call channel closed"),
                    _=tokio::time::sleep(Duration::from_millis(5))=>{},
                }
            }
        })
        .await
        .expect("control tick did not dispatch the queued level")
    }

    let mut lab = lab(&["audio.set_volume"]).await;
    let control = control_for(&lab).await;

    // First local drag starts a request. No await occurs until the burst below has
    // queued its latest targets behind that in-flight call.
    control.act("set:audio.output:20");
    control.tick_calls();

    // Several continuous updates arrive while the first call is in flight. Each
    // event calls tick_calls, but the controller coalesces their target to the latest.
    for percent in [35, 58, 75] {
        control.tick_calls();
        control.act(&format!("set:audio.output:{percent}"));
    }
    let (method, params) = call(&mut lab).await;
    assert_eq!(method, "audio.set_volume");
    assert!((params["value"].as_f64().unwrap() - 0.008).abs() < 1e-9);
    let (method, params) = next_call(&control, &mut lab).await;
    assert_eq!(method, "audio.set_volume");
    assert!(
        (params["value"].as_f64().unwrap() - 0.421875).abs() < 1e-9,
        "only the newest in-flight target (75%) should follow the first call"
    );

    // Final motion is queued during the second write. The runtime's release flush
    // ticks call tickets again, so the final daemon write carries the release target.
    control.act("set:audio.output:82");
    control.act("set:audio.output:95");
    control.tick_calls(); // release flush polls the previous ticket and sends the final target
    let (method, params) = next_call(&control, &mut lab).await;
    assert_eq!(method, "audio.set_volume");
    assert!(
        (params["value"].as_f64().unwrap() - 0.857375).abs() < 1e-9,
        "the final 95% target must be sent after the earlier request completes: {params:?}"
    );

    // Drain the final ticket without a view projection and ensure it does not loop.
    for _ in 0..10 {
        control.tick_calls();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(
        lab.calls.try_recv().is_err(),
        "settled level has no duplicate write"
    );
}

/// Owner 2026-11-14: the hover-opened dock shows the whole overview, sized to its real content.
#[test]
fn hover_opened_dock_shows_the_full_overview() {
    crate::i18n::init();
    let h = Harness::load(
        &root(),
        Path::new("control/main.luau"),
        &root().join("palette.json"),
        std::collections::BTreeMap::from([
            ("view.edge".into(), bead::core::Value::Text("right".into())),
            ("cc.page".into(), bead::core::Value::Text("detail".into())),
            ("cc.detail".into(), bead::core::Value::Text("alerts".into())),
        ]),
        bead_test::Config {
            width: 1920,
            height: 1200,
            scale: 1.,
        },
    )
    .unwrap();
    let nodes = h.session.view_nodes();
    let bottom = nodes
        .iter()
        .map(|node| bead::ui::rect(&node.draw))
        .map(|rect| rect.y + rect.h)
        .fold(0., f32::max);
    assert!(
        bottom >= 400.,
        "the overview is sized to its content, not a stub: {bottom}"
    );
    for section in [
        "home.status",
        "tile-network",
        "tile-battery",
        "bell.notifications",
    ] {
        assert!(
            nodes.iter().any(|node| node.id.contains(section)),
            "overview section {section} missing among {:?}",
            nodes
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>()
        );
    }
}

/// Owner 2026-11-14 round 4: a status click picks Wi-Fi; after the dock closes, the right lip (hover,
/// push or key, all plain PanelVisibility opens) shows the full overview again.
#[tokio::test]
async fn a_closed_dock_reopens_on_the_overview_after_a_status_click() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = ALL.to_vec();
    methods.push("power.set_profile");
    let lab = lab(&methods).await;
    let control = control_for(&lab).await;
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    );
    let mut runtime = crate::reload::Runtime::new(session)
        .with_control_center(control)?
        .with_docked_details(lab.client.clone())?;
    runtime.isolate_state(&lab.dir.join("dock-reopen"));
    runtime.services(Box::new(|_| {}));
    runtime.stage(UiEvent::Reload)?;
    runtime.commit();
    // The docked width follows the output (`Frame::side_width`).
    runtime.viewport(1920, 1200);
    assert_eq!(
        runtime.session.stores.get("view.width"),
        Some(&Value::Number(458.))
    );
    // The status click on a closed dock: it opens, then its model picks the Wi-Fi section.
    runtime.stage(UiEvent::PanelVisibility(false))?;
    runtime.commit();
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("network".into())),
    ])))?;
    runtime.commit();
    assert!(
        runtime
            .session
            .view_nodes()
            .iter()
            .any(|node| node.id.contains("detail.header.back")),
        "the click opened the Wi-Fi section"
    );
    runtime.stage(UiEvent::PanelVisibility(false))?;
    runtime.commit();
    // Owner 2026-11-16: the close slides out the section it shows, not the overview.
    assert_eq!(
        runtime.session.stores.get("cc.detail"),
        Some(&Value::Text("network".into()))
    );
    // The lip (hover, push or key) opens on the overview, which has no status page.
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("cc.page"),
        Some(&Value::Text("home".into()))
    );
    assert!(
        runtime.active_status().is_none(),
        "the overview has no status page"
    );
    let nodes = runtime.session.view_nodes();
    assert!(
        nodes.iter().any(|node| node.id.contains("home.status"))
            && !nodes
                .iter()
                .any(|node| node.id.contains("detail.header.back")),
        "the lip reopened the overview"
    );
    // A status icon's click while the overview shows goes to its section and leaves the panel open ...
    let click = BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("network".into())),
    ]);
    runtime.stage(UiEvent::Model(click.clone()))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        runtime.session.stores.get("cc.page"),
        Some(&Value::Text("detail".into()))
    );
    assert!(runtime.active_status().is_some(), "Wi-Fi has its data");
    // ... and 0280: the second click on the section on screen closes it.
    runtime.stage(UiEvent::Model(click))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(false))
    );
    // A status click whose model lands before the open keeps its section.
    runtime.stage(UiEvent::PanelVisibility(false))?;
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("network".into())),
    ])))?;
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("cc.detail"),
        Some(&Value::Text("network".into()))
    );
    drop(lab);
    Ok(())
}

/// NCV2: `nacre controls home` (the CLI, and Settings' Dock button) always shows its page. Its model used to
/// look like a status icon's second click (0280), so a panel that was open on the overview, or reopening right
/// after a hand-over to Settings, closed again.
#[tokio::test]
async fn the_controls_route_never_closes_the_page_it_asks_for() -> bead_test::Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    let lab = lab(&ALL).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("controls-route"));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let events = sent.clone();
    centre.services(Box::new(move |event| events.lock().unwrap().push(event)));
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    centre.stage(UiEvent::PanelVisibility(true))?;
    centre.commit();
    for page in ["home", "bluetooth"] {
        sent.lock().unwrap().clear();
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        centre.stage(UiEvent::Remote(Arc::new(Remote {
            call: bead::services::ipc::Call {
                version: 1,
                id: 1,
                target: "nacre".into(),
                method: "controls".into(),
                args: vec![page.into()],
                output: None,
            },
            reply,
            context: CommandContext {
                panel_open: true,
                panel_configured: true,
                panel_view: Some("control".into()),
                hidden: false,
            },
        })))?;
        centre.commit();
        let response = received.recv_timeout(Duration::from_secs(1))?;
        assert!(response.error.is_none(), "{page}: {:?}", response.error);
        let model = sent
            .lock()
            .unwrap()
            .drain(..)
            .find_map(|event| match event {
                UiEvent::CompanionView { view, event } if view == "control" => match *event {
                    UiEvent::CompanionModel(model) => Some(model),
                    _ => None,
                },
                _ => None,
            });
        let model = model.ok_or("the route sent the control centre no page")?;
        // Twice: the first shows the page, the second finds it on screen already.
        for _ in 0..2 {
            centre.stage(UiEvent::Model(model.clone()))?;
            centre.commit();
            assert_eq!(
                centre.session.stores.get("panel.open"),
                Some(&Value::Bool(true)),
                "{page}"
            );
        }
        let detail = if page == "home" { "" } else { page };
        assert_eq!(
            centre.session.stores.get("cc.detail"),
            Some(&Value::Text(detail.into())),
            "{page}"
        );
    }
    drop(lab);
    Ok(())
}

/// NCV2: the Settings tab's rows come from the settings registry: every top-level page under its group, or what
/// the query finds (a setting's target is `page#row`). The registry is held only while the tab shows.
#[test]
fn the_settings_tab_lists_every_page_and_finds_settings() {
    let control = ControlCenter::new(None, Vec::new(), None, views());
    control.set_root(&root());
    let tab = |page: &str, query: &str| -> (bool, Vec<Json>) {
        let out = control.project(&stores(&[
            ("panel.open", Value::Bool(true)),
            ("cc.page", Value::Text(page.into())),
            ("cc.settings_query", Value::Text(query.into())),
        ]));
        match (out.get("cc.settings_ready"), out.get("cc.settings_rows")) {
            (Some(Value::Bool(ready)), Some(Value::List(rows))) => (*ready, rows.to_vec()),
            (None, None) => (false, Vec::new()),
            other => panic!("{other:?}"),
        }
    };
    assert!(tab("home", "").1.is_empty(), "nothing off the tab");
    assert!(control.st.borrow().registry.is_none());
    let (ready, index) = tab("settings", "");
    assert!(ready);
    let labels = |kind: &str| -> Vec<String> {
        index
            .iter()
            .filter(|row| row["kind"] == kind)
            .map(|row| row["label"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        labels("group"),
        ["Look & feel", "Desktop", "Devices", "System"]
    );
    let pages = labels("link");
    assert_eq!(pages.len(), 20, "{pages:?}");
    assert_eq!(
        (pages[0].as_str(), pages[19].as_str()),
        ("Wallpaper", "About")
    );
    assert_eq!(index[0]["kind"], "group");
    assert_eq!(index[1]["target"], "wallpaper");
    assert!(
        index
            .iter()
            .all(|row| row["kind"] == "group" || row["icon"].is_string())
    );
    // A page by its keyword, a setting by its synonym, and nothing.
    let night = tab("settings", "night").1;
    assert!(
        night.iter().any(|row| row["target"] == "displays"),
        "{night:?}"
    );
    let profile = tab("settings", "automatic power profile").1;
    assert_eq!(profile[0]["target"], "power#power.profiles.enabled");
    assert_eq!(profile[0]["description"], "Power & battery");
    assert_eq!(tab("settings", "zzzz"), (true, Vec::new()));
    // A host without Bluetooth (its capability flag is false): no Bluetooth page in the index or the search,
    // by the rule Settings itself applies. Unpublished flags hide nothing (above).
    let flags = json!({"flags": {"bluetooth": false, "battery": true}});
    control.st.borrow_mut().caps = Some((
        Arc::new(FakeSource::new(flags).unwrap()) as Arc<dyn Source>,
        None,
    ));
    let targets = |query: &str| -> Vec<String> {
        let rows = tab("settings", query).1;
        rows.iter()
            .filter_map(|row| row["target"].as_str().map(str::to_owned))
            .collect()
    };
    let index = targets("");
    assert_eq!(index.len(), 19, "{index:?}");
    assert!(index.contains(&"power".to_owned()) && !index.contains(&"bluetooth".to_owned()));
    let found = targets("bluetooth");
    assert!(
        found.iter().all(|target| !target.starts_with("bluetooth")),
        "{found:?}"
    );
    // Leaving the tab, or closing the panel, lets the registry go.
    assert!(control.st.borrow().registry.is_some());
    tab("home", "");
    assert!(control.st.borrow().registry.is_none());
    tab("settings", "");
    control.project(&stores(&[
        ("panel.open", Value::Bool(false)),
        ("cc.page", Value::Text("settings".into())),
    ]));
    assert!(control.st.borrow().registry.is_none());
    // A registry that cannot be read is said, not a crash.
    let broken = ControlCenter::new(None, Vec::new(), None, views());
    broken.set_root(Path::new("/nonexistent"));
    let out = broken.project(&stores(&[
        ("panel.open", Value::Bool(true)),
        ("cc.page", Value::Text("settings".into())),
    ]));
    assert_eq!(out["cc.settings_ready"], Value::Bool(false));
}

/// NCV2 in the docked view: the tabs, the index, a search, the hand-over from a row and from a section's header.
#[tokio::test]
async fn the_settings_tab_and_the_detach_tool_hand_over_to_settings() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let lab = lab(&ALL).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("settings-tab"));
    centre.services(Box::new(|_| {}));
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    let open = |centre: &mut crate::reload::Runtime| -> bead_test::Result<()> {
        centre.stage(UiEvent::PanelVisibility(false))?;
        centre.commit();
        centre.stage(UiEvent::PanelVisibility(true))?;
        centre.commit();
        Ok(())
    };
    let is_open = |centre: &crate::reload::Runtime| {
        centre.session.stores.get("panel.open") == Some(&Value::Bool(true))
    };
    // The view's nodes are its controls: a row is a button `settings-rows.r<n>`.
    let row_count = |nodes: &[bead::ui::Node]| {
        nodes
            .iter()
            .filter(|n| {
                n.id.rsplit_once("settings-rows.r")
                    .is_some_and(|(_, n)| n.parse::<usize>().is_ok())
            })
            .count()
    };
    let has = |centre: &crate::reload::Runtime, suffix: &str| {
        centre
            .session
            .view_nodes()
            .iter()
            .any(|node| node.id.ends_with(suffix))
    };
    // What a control hands over: its `cc.do` argument names the route and the Settings page.
    let hands_over = |centre: &crate::reload::Runtime, suffix: &str| {
        let nodes = centre.session.view_nodes();
        let node = nodes
            .iter()
            .find(|node| node.id.ends_with(suffix))
            .unwrap_or_else(|| panic!("no {suffix}"));
        assert_eq!(node.action.as_deref(), Some("cc.do"), "{suffix}");
        node.action_arg.clone()
    };
    for height in [1200, 760] {
        centre.viewport(1920, height);
        open(&mut centre)?;
        assert!(has(&centre, "home.tabs-box.tabs.tab-settings"), "{height}");
        click_node(&mut centre, "tabs.tab-settings")?;
        assert_eq!(
            centre.session.stores.get("cc.page"),
            Some(&Value::Text("settings".into()))
        );
        // The field takes the keys at once; the index is 4 captions and 20 rows inside the panel.
        assert!(
            focused_field(&centre).ends_with("search-box.search"),
            "{height}"
        );
        let nodes = centre.session.view_nodes();
        assert_eq!(row_count(nodes), 20, "{height}");
        for node in nodes.iter().filter(|n| n.id.contains("settings.")) {
            let rect = bead::ui::rect(&node.draw);
            // (The page is still sliding in, so only the widths are judged: the panel less its padding.)
            assert!(
                rect.w <= 426.5,
                "{height}: {} is wider than the panel's room: {rect:?}",
                node.id
            );
        }
    }
    // A search replaces the index; Enter in the field opens the first result.
    centre.stage(UiEvent::Model(BTreeMap::from([(
        "cc.settings_query".into(),
        Value::Text("automatic power profile".into()),
    )])))?;
    centre.commit();
    let found = row_count(centre.session.view_nodes());
    assert!((1..20).contains(&found), "{found} results");
    assert_eq!(
        hands_over(&centre, "settings-rows.r1"),
        Some(Value::Text(
            "open:settings:power#power.profiles.enabled".into()
        ))
    );
    centre.stage(UiEvent::Command {
        command: "enter".into(),
        shift: false,
    })?;
    centre.commit();
    assert!(!is_open(&centre), "Enter handed over and closed the panel");
    // No match says so; the next open starts on Controls with an empty field.
    open(&mut centre)?;
    assert_eq!(
        centre.session.stores.get("cc.page"),
        Some(&Value::Text("home".into()))
    );
    click_node(&mut centre, "tabs.tab-settings")?;
    assert_eq!(
        centre.session.stores.get("cc.settings_query"),
        Some(&Value::Text(String::new()))
    );
    centre.stage(UiEvent::Model(BTreeMap::from([(
        "cc.settings_query".into(),
        Value::Text("zzzz".into()),
    )])))?;
    centre.commit();
    assert_eq!(row_count(centre.session.view_nodes()), 0, "no match");
    centre.stage(UiEvent::Model(BTreeMap::from([(
        "cc.settings_query".into(),
        Value::Text(String::new()),
    )])))?;
    centre.commit();
    assert_eq!(row_count(centre.session.view_nodes()), 20);
    // A row hands over: the panel closes (the route itself is unconfigured in unit tests).
    assert_eq!(
        hands_over(&centre, "settings-rows.r2"),
        Some(Value::Text("open:settings:wallpaper".into()))
    );
    click_node(&mut centre, "settings-rows.r2")?;
    assert!(!is_open(&centre), "a row handed over and closed the panel");
    // A section's header has the Detach tool; the overview's header-less pages have none.
    open(&mut centre)?;
    assert!(!has(&centre, "header.detach"));
    // Every mapped section names its own Settings page; Bluetooth is last and is the one clicked.
    for (section, page) in [
        ("network", "network"),
        ("vpn", "network"),
        ("battery", "power"),
        ("audio", "sound"),
        ("calendar", "date-time-language"),
        ("notifications", "notifications"),
        ("dnd", "notifications"),
        ("updates", "system"),
        ("session", "power"),
        ("bluetooth", "bluetooth"),
    ] {
        centre.stage(UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), Value::Text("detail".into())),
            ("cc.detail".into(), Value::Text(section.into())),
        ])))?;
        centre.commit();
        assert_eq!(
            hands_over(&centre, "header.detach"),
            Some(Value::Text(format!("open:settings:{page}"))),
            "{section}"
        );
    }
    let nodes = centre.session.view_nodes();
    let detach = nodes
        .iter()
        .find(|n| n.id.ends_with("header.detach"))
        .ok_or("the Bluetooth section has no Detach tool")?;
    assert_eq!(detach.label, "Open in Settings");
    click_node(&mut centre, "header.detach")?;
    assert!(!is_open(&centre), "Detach handed over and closed the panel");
    drop(lab);
    Ok(())
}

/// The docked control centre over the lab, built as its spec builds it (`popouts`). Boxed and built here: two
/// runtimes overflow an async test's stack.
fn lab_view(lab: &Lab, control: ControlCenter) -> bead_test::Result<Box<crate::reload::Runtime>> {
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let view = crate::reload::Runtime::new(bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    ));
    Ok(Box::new(
        view.with_control_center(control)?
            .with_docked_details(lab.client.clone())?,
    ))
}

/// A status icon's route with no warm control centre (before its prewarm, or evicted): the centre is built for the open,
/// and the bar's model reaches it before any `PanelVisibility(true)`, which keeps the page instead of resetting to
/// the overview.
#[tokio::test]
async fn a_cold_control_centre_opens_on_the_routed_page() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = ALL.to_vec();
    methods.push("power.set_profile");
    let lab = lab(&methods).await;
    let control = control_for(&lab).await;
    let Some([_, UiEvent::CompanionView { event, .. }]) =
        crate::widgets::status_quick::open_control("battery", None)
    else {
        return Err("battery routes no model to the control centre's group".into());
    };
    let UiEvent::CompanionModel(model) = *event else {
        return Err("no model".into());
    };
    let mut centre = lab_view(&lab, control)?;
    centre.isolate_state(&lab.dir.join("open-control-cold"));
    centre.services(Box::new(|_| {}));
    // A cold open's first event is its Reload (the worker commits each stage before the next); the bar's
    // model follows the select.
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    centre.stage(UiEvent::Model(model))?;
    centre.commit();
    let battery = Some(&Value::Text("battery".into()));
    assert_eq!(centre.session.stores.get("cc.detail"), battery);
    centre.stage(UiEvent::PanelVisibility(true))?;
    centre.commit();
    assert_eq!(centre.session.stores.get("cc.detail"), battery);
    assert!(centre.active_status().is_some(), "Battery has its data");
    drop(lab);
    Ok(())
}

/// The docked control centre is `Frame::side_width` wide: from the output once its size arrives, and again from
/// the live frame when the frame settings change (Bead reports a viewport only when the output changes).
#[tokio::test]
async fn the_docked_width_follows_the_output_and_a_frame_settings_change() -> bead_test::Result<()>
{
    use crate::placement::{Frame, FrameSettings};
    use bead::wayland::SceneSource;
    let methods = ALL.to_vec();
    let lab = lab(&methods).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    let width = |centre: &crate::reload::Runtime| match centre.session.stores.get("view.width") {
        Some(Value::Number(width)) => *width as f32,
        other => panic!("{other:?}"),
    };
    let frame = Frame::current();
    let thick = Frame::from_settings(&FrameSettings {
        width: 60.,
        rounding: 25.,
        left: true,
        right: true,
        bottom: true,
        top: true,
        bar: true,
        border: true,
    });
    assert_ne!(thick.side_width(1920.), frame.side_width(1920.));
    centre.viewport(1920, 1200);
    assert_eq!(width(&centre), frame.side_width(1920.));
    centre.follow_frame(thick);
    assert_eq!(width(&centre), thick.side_width(1920.));
    centre.viewport(2560, 1440);
    assert_eq!(width(&centre), frame.side_width(2560.));
    drop(lab);
    Ok(())
}

/// CCBIG2 (owner 2026-12-14): the dock fills the room inside the frame, 1140 on 1920 x 1200 and 1020 on 1920 x 1080
/// (flush with the top bar and the bottom edge), shorter on a short output. The AI chat keeps its own, shorter height.
#[test]
fn the_dock_fills_the_room_inside_the_frame() {
    let control = offline();
    for (width, height, expected) in [(1920, 1200, 1140.), (1920, 1080, 1020.), (1366, 768, 708.)] {
        control.set_viewport(width, height);
        let dock = control.project(&Stores::default())["cc.max_height"].clone();
        assert_eq!(dock, Value::Number(expected), "{width}x{height}");
    }
    // A portrait output: the dock runs under the 650 px dashboard, so it stays below it.
    control.set_viewport(1080, 1920);
    let dock = control.project(&Stores::default())["cc.max_height"].clone();
    assert_eq!(dock, Value::Number(560.));
}

/// B0521: as a window the centre is as wide as its window, a frame change leaves it alone, and docking back (Bead
/// sends the output's viewport, then the dock) gives it the side width again.
#[tokio::test]
async fn a_window_takes_its_own_width_and_docking_back_restores_the_side_width()
-> bead_test::Result<()> {
    use crate::placement::{Frame, FrameSettings};
    use bead::wayland::{SceneSource, UiEvent};
    let methods = ALL.to_vec();
    let lab = lab(&methods).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("window-width"));
    centre.services(Box::new(|_| {}));
    let store =
        |centre: &crate::reload::Runtime, key: &str| centre.session.stores.get(key).cloned();
    let frame = Frame::current();
    centre.viewport(1920, 1200);
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    let side = Some(Value::Number(f64::from(frame.side_width(1920.))));
    assert_eq!(store(&centre, "view.width"), side);
    // The window's first configure, then the detach.
    centre.viewport(450, 700);
    centre.stage(UiEvent::PanelDetached(true))?;
    centre.commit();
    assert_eq!(
        store(&centre, "view.form"),
        Some(Value::Text("window".into()))
    );
    assert_eq!(store(&centre, "view.width"), Some(Value::Number(450.)));
    assert_eq!(store(&centre, "view.height"), Some(Value::Number(700.)));
    // The tiling resizes it to its 400 px minimum: it lays out at 400, not at the side width it was docked at.
    centre.viewport(400, 480);
    centre.stage(UiEvent::Relayout)?;
    centre.commit();
    assert_eq!(store(&centre, "view.width"), Some(Value::Number(400.)));
    centre.viewport(450, 700);
    centre.stage(UiEvent::Relayout)?;
    centre.commit();
    let thick = Frame::from_settings(&FrameSettings {
        width: 60.,
        rounding: 25.,
        left: true,
        right: true,
        bottom: true,
        top: true,
        bar: true,
        border: true,
    });
    centre.follow_frame(thick);
    assert_eq!(store(&centre, "view.width"), Some(Value::Number(450.)));
    centre.viewport(1920, 1200);
    centre.stage(UiEvent::PanelDetached(false))?;
    centre.commit();
    assert_eq!(
        store(&centre, "view.form"),
        Some(Value::Text("docked".into()))
    );
    assert_eq!(store(&centre, "view.width"), side);
    drop(lab);
    Ok(())
}

/// Docking back re-reads Settings' panel windows (`detachablePanels`) for the Detach button: Bead's dock sends
/// `PanelDetached(false)` without a `panel_form`, so the value from the open before the window must not stick. (The
/// setting is on here: a live gate with it off would leak into the tests running beside this one.)
#[tokio::test]
async fn docking_back_follows_the_panel_windows_setting() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let methods = ALL.to_vec();
    let lab = lab(&methods).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("dock-detachable"));
    centre.services(Box::new(|_| {}));
    let detach = |centre: &crate::reload::Runtime| {
        centre
            .session
            .view_nodes()
            .iter()
            .any(|node| node.id.ends_with("home.status.detach"))
    };
    centre.viewport(1920, 1200);
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    // The window form ships off: the default has no Detach button.
    assert!(!detach(&centre));
    let on = BTreeMap::from([("view.detachable".into(), Value::Bool(true))]);
    centre.stage(UiEvent::Model(on))?;
    centre.commit();
    assert!(detach(&centre));
    // Opened while the setting was off, then made a window and the setting turned on.
    let off = BTreeMap::from([("view.detachable".into(), Value::Bool(false))]);
    centre.stage(UiEvent::Model(off))?;
    centre.commit();
    assert!(!detach(&centre));
    centre.viewport(450, 700);
    centre.stage(UiEvent::PanelDetached(true))?;
    centre.commit();
    centre.viewport(1920, 1200);
    centre.stage(UiEvent::PanelDetached(false))?;
    centre.commit();
    assert!(
        !detach(&centre),
        "the docked centre shows the host's value of now (no window form: off)"
    );
    drop(lab);
    Ok(())
}

/// D1 section 5: Esc in a centre window steps back from a sub-page (its header's back) and never closes the window,
/// also with nothing left to step back from. The window header's Dock button is the centre's host action.
#[tokio::test]
async fn esc_in_a_window_steps_back_and_never_closes_it() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let methods = ALL.to_vec();
    let lab = lab(&methods).await;
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("window-escape"));
    centre.services(Box::new(|_| {}));
    centre.viewport(450, 700);
    centre.panel_form(true);
    centre.stage(UiEvent::Reload)?;
    centre.commit();
    let power = BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("session".into())),
    ]);
    centre.stage(UiEvent::Model(power))?;
    centre.commit();
    let store =
        |centre: &crate::reload::Runtime, key: &str| centre.session.stores.get(key).cloned();
    for _ in 0..2 {
        centre.stage(UiEvent::Command {
            command: "escape".into(),
            shift: false,
        })?;
        centre.commit();
        // The power page's back is the overview.
        assert_eq!(store(&centre, "cc.page"), Some(Value::Text("home".into())));
        assert_eq!(store(&centre, "panel.open"), Some(Value::Bool(true)));
    }
    click_node(&mut centre, "window-header.dock")?;
    assert_eq!(store(&centre, "panel.open"), Some(Value::Bool(true)));
    drop(lab);
    Ok(())
}

/// Rule 3 for the control centre. Platform's soak on main 48ea7a415 pressed the desktop at (1700, 980) on a
/// 1920x1080 output and the centre stayed open (3/3): the dock is as tall as the frame (0280), so that press
/// lands on the centre's own body, its hit region, and never reaches the catcher; a press on the desktop beside
/// it does. Nothing else exempts it: its spec asks for the keyboard and the outside catcher like every panel
/// app, it is an app group, and its view lets the press dismiss it however it was opened (key or lip hover)
/// and on whichever page it shows.
#[tokio::test]
async fn an_outside_press_may_close_the_control_centre() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let methods = ALL.to_vec();
    let lab = lab(&methods).await;
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette)?;
    let spec =
        crate::popouts::control_center(lab.client.clone(), palette, colors, Vec::new(), false)?;
    assert!(spec.keyboard_focus && !spec.passive && !spec.text_focus_only && !spec.overlay);
    assert_eq!(crate::popouts::panel_app("control"), Some("control"));
    let mut centre = lab_view(&lab, control_for(&lab).await)?;
    centre.isolate_state(&lab.dir.join("outside-press"));
    centre.services(Box::new(|_| {}));
    centre.viewport(1920, 1080);
    let scene = centre.stage(UiEvent::Reload)?.ok_or("no scene")?;
    centre.commit();
    let body = crate::placement::body(&scene);
    let docked = crate::placement::Frame::DEFAULT.panel(
        crate::placement::Attachment::Attached(bead::core::Edge::Right),
        (1920., 1080.),
        (body.w, body.h),
        None,
    );
    // The dock fills the room inside the frame: flush with the bar, the right edge and the bottom edge.
    assert_eq!(
        (docked.x + docked.w, docked.y, docked.y + docked.h),
        (1910., 50., 1070.),
        "{docked:?}"
    );
    assert!(
        body.h >= 500. && docked.x > 700. && docked.x < 1700.,
        "a desktop press at (700, 540) is outside the docked centre {docked:?}"
    );
    // The cold fallback is the live body's size, so nothing jumps at the hand-over.
    let factory = spec
        .fallback_factory
        .as_ref()
        .ok_or("no fallback factory")?;
    let cold = factory((1920, 1080)).ok_or("no cold body")?;
    assert_eq!(
        (cold.width, crate::placement::body(&cold).h),
        (body.w, body.h)
    );
    assert!(centre.outside_dismiss(), "opened by its key");
    for opened in [true, false] {
        centre.stage(UiEvent::PanelHover {
            opened: Some(opened),
            anchor: opened,
        })?;
        centre.commit();
        assert!(centre.outside_dismiss(), "hover-opened: {opened}");
    }
    let detail = BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("network".into())),
    ]);
    centre.stage(UiEvent::Model(detail))?;
    centre.commit();
    assert!(centre.outside_dismiss(), "on a detail page");
    drop(lab);
    Ok(())
}

/// Owner 2026-11-25: Esc closes the dock on the page it shows. Bead closes the panel (PanelVisibility(false)) and
/// then hands the view the key; neither may swap a status variant or a sub-page for the overview during the
/// slide-out. The next plain open shows the overview, the next status click its own section.
#[tokio::test]
async fn escape_closes_the_dock_on_the_page_it_shows() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = ALL.to_vec();
    methods.push("power.set_profile");
    let lab = lab(&methods).await;
    let control = control_for(&lab).await;
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    );
    let mut runtime = crate::reload::Runtime::new(session)
        .with_control_center(control)?
        .with_docked_details(lab.client.clone())?;
    runtime.isolate_state(&lab.dir.join("dock-escape"));
    runtime.services(Box::new(|_| {}));
    runtime.stage(UiEvent::Reload)?;
    runtime.commit();
    // The page the scene paints: `detail:<id>` for a section, `home` for the overview.
    fn shown(runtime: &crate::reload::Runtime) -> String {
        let scene = runtime.session.current_scene();
        let has = |part: &str| scene.layers.iter().any(|layer| layer.id.contains(part));
        match (has("detail.header.back"), has("home.status")) {
            (true, false) => format!("detail:{:?}", runtime.session.stores.get("cc.detail")),
            (false, true) => "home".to_owned(),
            other => format!("{other:?}"),
        }
    }
    // Bead's Esc on a panel: the close, then the key for the view.
    fn close(runtime: &mut crate::reload::Runtime, want: &str) -> bead_test::Result<()> {
        for event in [
            UiEvent::PanelVisibility(false),
            UiEvent::Command {
                command: "escape".into(),
                shift: false,
            },
        ] {
            runtime.stage(event)?;
            runtime.commit();
            assert_eq!(shown(runtime), want, "during the close");
        }
        assert_eq!(
            runtime.session.stores.get("panel.open"),
            Some(&Value::Bool(false))
        );
        Ok(())
    }
    let section = |page: &str| format!("detail:{:?}", Some(Value::Text(page.into())));
    let pick = |page: &str| {
        UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), Value::Text("detail".into())),
            ("cc.detail".into(), Value::Text(page.into())),
        ]))
    };
    // Two status variants: the click opens the dock on its section, then Esc.
    for page in ["battery", "network"] {
        runtime.stage(UiEvent::PanelVisibility(true))?;
        runtime.stage(pick(page))?;
        runtime.commit();
        assert_eq!(shown(&runtime), section(page));
        close(&mut runtime, &section(page))?;
    }
    // The full control centre, then its Wi-Fi page, then Esc.
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(
        shown(&runtime),
        "home",
        "a plain open lands on the overview"
    );
    runtime.stage(pick("battery"))?;
    runtime.commit();
    close(&mut runtime, &section("battery"))?;
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(
        shown(&runtime),
        "home",
        "the next plain open lands on the overview"
    );
    close(&mut runtime, "home")?;
    // The next status click opens its own section (its model may land before the open).
    runtime.stage(pick("bluetooth"))?;
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(shown(&runtime), section("bluetooth"));
    drop(lab);
    Ok(())
}

/// The topics named in the lab's next `Sub` (`subs`) or `Unsub` messages, `count` of them.
pub(crate) async fn changed(
    rx: &mut mpsc::UnboundedReceiver<Vec<String>>,
    count: usize,
) -> BTreeSet<String> {
    let mut topics = BTreeSet::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while topics.len() < count {
            topics.extend(rx.recv().await.expect("lease change"));
        }
    })
    .await
    .expect("the leases changed");
    topics
}
/// Leased `names`, once each has its first snapshot.
async fn leased(lab: &Lab, names: &[&'static str]) -> Vec<(&'static str, Arc<dyn Source>)> {
    let topics: Vec<_> = names
        .iter()
        .map(|name| (*name, lab.client.view_topic(name).unwrap()))
        .collect();
    for _ in 0..500 {
        if topics.iter().all(|(_, topic)| topic.snapshot().connected) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    topics
}

/// Row 73: a closed control centre or notification history holds none of its own daemon leases (`controls` reads lights and runs tools every 2 s while leased); reopening leases
/// them again and the first frame draws the values the panel closed on, never a missing tile.
#[tokio::test(flavor = "current_thread")]
async fn closed_control_panels_hold_no_lease_and_reopen_on_the_values_they_showed()
-> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let session = |view: &str| -> bead_test::Result<bead::ui::Session> {
        let palette = root().join("palette.json");
        let colors = bead::render::Palette::read(&palette)?;
        let cold = crate::sound::fallback(colors.get("surface")?);
        Ok(bead::ui::Session::new(
            root(),
            view.into(),
            palette,
            colors,
            cold,
        ))
    };
    let shown = |runtime: &crate::reload::Runtime| {
        ["cc.src", "cc.saved", "cc.writable"].map(|key| runtime.session.stores.get(key).cloned())
    };
    // The dock's own status leases (network, Bluetooth, battery, audio) are the bar's topics.
    for (panel, own) in [
        (
            "control",
            &[
                "controls",
                "vpn",
                "power.profiles",
                "notifications",
                "displays",
                "dashboard.updates",
                "dashboard.calendar",
                STORE_TOPIC,
            ][..],
        ),
        ("notifications", &["notifications", "controls"][..]),
    ] {
        let mut lab = lab(&ALL).await;
        let mut runtime = match panel {
            "control" => crate::reload::Runtime::new(session("control/main.luau")?)
                .with_control_center(control_for(&lab).await)?
                .with_docked_details(lab.client.clone())?,
            _ => {
                let topics = leased(&lab, &["notifications", "controls"]).await;
                crate::reload::Runtime::new(session("control/main.luau")?)
                    .with_view_edge("top")?
                    .with_control_center(ControlCenter::new(
                        Some(lab.client.clone()),
                        topics,
                        None,
                        Vec::new(),
                    ))?
            }
        };
        let own: BTreeSet<String> = own.iter().map(|name| name.to_string()).collect();
        runtime.isolate_state(&lab.dir.join("row73"));
        runtime.services(Box::new(|_| {}));
        runtime.stage(UiEvent::Reload)?;
        runtime.commit();
        runtime.stage(UiEvent::PanelVisibility(true))?;
        runtime.commit();
        let open = shown(&runtime);
        assert!(open[0].is_some(), "{panel}: its sources are projected");
        while lab.subs.try_recv().is_ok() {}
        for _ in 0..2 {
            runtime.stage(UiEvent::PanelVisibility(false))?;
            runtime.commit();
            assert_eq!(shown(&runtime), open, "{panel}: closing changes no value");
            assert_eq!(
                changed(&mut lab.unsubs, own.len()).await,
                own,
                "{panel}: a closed panel holds none of its own leases"
            );
            // No await before this frame: the fresh leases have no data yet.
            runtime.stage(UiEvent::PanelVisibility(true))?;
            runtime.commit();
            assert_eq!(
                shown(&runtime),
                open,
                "{panel}: the first frame after reopening draws the values it closed on"
            );
            assert_eq!(
                changed(&mut lab.subs, own.len()).await,
                own,
                "{panel}: leased again"
            );
        }
        drop(runtime);
        drop(lab);
    }
    Ok(())
}

/// Row 73: a closed launcher, kept alive or parked warm (N0231), holds none of its quick
/// controls' leases and nothing it holds wakes it; a model change while closed leases nothing.
/// Reopening, cold or through Bead's PanelVisibility(true) + resume(), leases them again, and
/// the first frame draws the tiles the launcher closed on.
// A sync test: the launcher Runtime must not drop inside an async context.
#[test]
fn a_closed_launcher_holds_no_quick_lease_and_reopens_on_its_tiles() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let _guard = rt.enter();
    crate::i18n::init();
    let mut lab = rt.block_on(lab(&[
        "notifications.set_dnd",
        "night_light.set",
        "stay_awake.set",
    ]));
    // The client gives the handshake 5 s and the fake daemon answers only while this runtime is driven: connect
    // before the slow synchronous setup below, or a loaded host times the first connection out.
    for _ in 0..500 {
        if lab.client.snapshot().connected {
            break;
        }
        rt.block_on(tokio::time::sleep(Duration::from_millis(10)));
    }
    let h = Harness::load(
        &root(),
        Path::new("ui/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        bead_test::Config {
            width: 1920,
            height: 1200,
            scale: 1.,
        },
    )?;
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_launcher(None)?
        .with_launcher_quick(Quick::lease(lab.client.clone()).unwrap())?;
    runtime.isolate_state(&lab.dir.join("row73"));
    let wakes = Arc::new(AtomicUsize::new(0));
    let woken = wakes.clone();
    runtime.services(Box::new(move |_| {
        woken.fetch_add(1, Ordering::Relaxed);
    }));
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    let shown = |runtime: &crate::reload::Runtime| {
        [
            "launcher.quick",
            "launcher.updates.count",
            "launcher.hint_ai",
        ]
        .map(|key| runtime.session.stores.get(key).cloned())
    };
    let ready = |shown: &[Option<Value>; 3]| {
        matches!(&shown[0], Some(Value::List(rows)) if rows.iter().all(|row| row["status"] != "—"))
            && shown[1] == Some(Value::Number(0.))
            && shown[2] == Some(Value::Bool(true))
    };
    for _ in 0..500 {
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
        if ready(&shown(&runtime)) {
            break;
        }
        rt.block_on(tokio::time::sleep(Duration::from_millis(10)));
    }
    let open = shown(&runtime);
    assert!(ready(&open), "the quick controls are projected: {open:?}");
    let own: BTreeSet<String> = [
        "controls",
        "notifications",
        "dashboard.updates",
        "capabilities",
    ]
    .map(String::from)
    .into();
    while lab.subs.try_recv().is_ok() {}
    for resume in [false, true] {
        runtime.stage(UiEvent::PanelVisibility(false))?;
        runtime.commit();
        let closed = wakes.load(Ordering::Relaxed);
        assert_eq!(shown(&runtime), open, "closing changes no tile");
        assert_eq!(
            rt.block_on(changed(&mut lab.unsubs, own.len())),
            own,
            "a closed launcher holds none of its quick-control leases"
        );
        runtime.stage(UiEvent::Model(BTreeMap::new()))?;
        runtime.commit();
        rt.block_on(tokio::time::sleep(Duration::from_millis(50)));
        assert!(
            lab.subs.try_recv().is_err(),
            "a closed model change leases nothing"
        );
        assert_eq!(
            wakes.load(Ordering::Relaxed),
            closed,
            "nothing wakes a closed launcher"
        );
        // No await before this frame: the fresh leases have no data yet.
        runtime.stage(UiEvent::PanelVisibility(true))?;
        if resume {
            runtime.resume()?;
        }
        runtime.commit();
        assert_eq!(
            shown(&runtime),
            open,
            "the first frame after reopening (resume={resume}) draws the tiles it closed on"
        );
        assert_eq!(
            rt.block_on(changed(&mut lab.subs, own.len())),
            own,
            "leased again"
        );
    }
    Ok(())
}

/// 0280: the dock keeps the frame height on every page, and `cc.page=detail` with an empty or
/// unknown `cc.detail` renders the overview, so a bare back row cannot occur.
#[test]
fn the_dock_keeps_one_height_and_never_renders_a_bare_back_row() -> bead_test::Result<()> {
    let panel_height = |h: &Harness| {
        h.session
            .paint_bounds("control-center")
            .expect("panel layer")
            .h
    };
    // base() publishes cc.max_height 640: the frame height the dock fills
    let max = panel_height(&harness(base(), "home", 1.)?);
    assert_eq!(max, 640.);
    for detail in ["dnd", "updates", "", "nonsense"] {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text(detail.into()));
        let h = harness(out, "detail", 1.)?;
        assert_eq!(panel_height(&h), max, "{detail}");
        let ids = node_ids(&h);
        let back = ids.iter().any(|id| id.contains("detail.header.back"));
        let overview = ids.iter().any(|id| id.contains("home.status"));
        assert_eq!(
            back,
            matches!(detail, "dnd" | "updates"),
            "{detail}: {ids:?}"
        );
        assert_ne!(overview, back, "{detail}");
    }
    // The popup variant (the notification history under the bar) still sizes to its content.
    let mut out = base();
    out.insert("view.edge".into(), Value::Text("top".into()));
    assert!(panel_height(&harness(out, "home", 1.)?) < max);
    Ok(())
}

/// 0280: the dock declares no close-on-leave of its own (the grace timer and the pin are Bead's edge
/// controller), so a pointer leave never closes it from the view side: a page opened by a click stays.
#[tokio::test]
async fn a_pointer_leave_never_closes_the_dock_by_itself() -> bead_test::Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    let mut methods = ALL.to_vec();
    methods.push("power.set_profile");
    let lab = lab(&methods).await;
    let control = control_for(&lab).await;
    let palette_path = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette_path)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        root(),
        "control/main.luau".into(),
        palette_path,
        colors,
        cold,
    );
    let mut runtime = crate::reload::Runtime::new(session)
        .with_control_center(control)?
        .with_docked_details(lab.client.clone())?;
    runtime.isolate_state(&lab.dir.join("dock-leave"));
    runtime.services(Box::new(|_| {}));
    runtime.stage(UiEvent::Reload)?;
    runtime.commit();
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.stage(UiEvent::PointerRegion(true))?;
    runtime.commit();
    // The Bluetooth chevron: a click inside, which pins the panel.
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("detail".into())),
        ("cc.detail".into(), Value::Text("bluetooth".into())),
    ])))?;
    runtime.commit();
    runtime.stage(UiEvent::PointerRegion(false))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    assert!(runtime.session.hover_close_deadline().is_none());
    assert!(
        runtime
            .session
            .view_nodes()
            .iter()
            .any(|node| node.id.contains("detail.header.back")),
        "the page the click opened is still shown"
    );
    // Another status icon switches the section; the icon of the shown section closes the panel. The clock is one
    // of them (Calendar, 2026-12-17): it switches from another section, an icon switches from Calendar, and its
    // second click closes.
    for (page, open) in [("network", true), ("network", false)] {
        runtime.stage(UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), Value::Text("detail".into())),
            ("cc.detail".into(), Value::Text(page.into())),
        ])))?;
        runtime.commit();
        assert_eq!(
            runtime.session.stores.get("panel.open"),
            Some(&Value::Bool(open))
        );
    }
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    for (kind, page, open) in [
        ("calendar", "calendar", true),
        ("network", "network", true),
        ("calendar", "calendar", true),
        ("sound", "audio", true),
        ("calendar", "calendar", true),
        ("calendar", "calendar", false),
    ] {
        let Some([_, UiEvent::CompanionView { event, .. }]) =
            crate::widgets::status_quick::open_control(kind, None)
        else {
            return Err(format!("{kind} routes no model").into());
        };
        let UiEvent::CompanionModel(model) = *event else {
            return Err("no model".into());
        };
        runtime.stage(UiEvent::Model(model))?;
        runtime.commit();
        let stores = &runtime.session.stores;
        assert_eq!(stores.get("cc.detail"), Some(&Value::Text(page.into())));
        assert_eq!(stores.get("panel.open"), Some(&Value::Bool(open)), "{kind}");
    }
    drop(lab);
    Ok(())
}

/// A prepared (never shown) control centre lays out its sections on their data, so the prewarm's surface
/// has the open height; once shown, a closed one projects nothing (row 73).
#[test]
fn a_prepared_control_centre_projects_until_it_has_been_shown() {
    let control = offline();
    let mut stores = Stores::default()
        .reconcile(&BTreeMap::from([("panel.open".into(), Value::Bool(false))]))
        .unwrap();
    assert!(
        control.project(&stores).contains_key("cc.src"),
        "a never-shown control centre projects while closed"
    );
    stores
        .commit(BTreeMap::from([("panel.open".into(), Value::Bool(true))]))
        .unwrap();
    assert!(control.project(&stores).contains_key("cc.src"));
    stores
        .commit(BTreeMap::from([("panel.open".into(), Value::Bool(false))]))
        .unwrap();
    assert!(
        control.project(&stores).is_empty(),
        "a shown control centre freezes while closed"
    );
}

/// The page `page` of the docked control centre over `stores` (the dock's projection of that page), golden at both
/// reference scales as `control-{name}`.
fn page_goldens(page: &str, name: &str, stores: &[(&str, Value)]) -> bead_test::Result<()> {
    crate::i18n::init();
    let mut out = base();
    out.insert("cc.detail".into(), Value::Text(page.into()));
    out.extend(stores.iter().map(|(k, v)| ((*k).into(), v.clone())));
    for scale in [1., 1.5] {
        golden(name, &mut harness(out.clone(), "detail", scale)?, scale)?;
    }
    Ok(())
}

/// B0050 goldens: the Wi-Fi page's password prompt, hidden-network form and saved list, and Scan networks enabled.
#[test]
fn network_join_pages_have_goldens_at_both_scales() -> bead_test::Result<()> {
    let idle = [
        ("network.wifi_checked", Value::Bool(true)),
        ("network.wifi_message", Value::Text(String::new())),
        ("network.health_message", Value::Text(String::new())),
        ("network.rows", Value::list(Vec::new())),
        ("network.link_visible", Value::Bool(false)),
        ("network.link_message", Value::Text(String::new())),
        ("network.view", Value::Text("list".into())),
        ("network.prompt_label", Value::Text(String::new())),
        ("network.form_error", Value::Text(String::new())),
        ("network.form_busy", Value::Bool(false)),
        ("network.can_hidden", Value::Bool(true)),
        ("network.can_forget", Value::Bool(true)),
        ("network.saved", Value::list(Vec::new())),
        ("network.scan_enabled", Value::Bool(false)),
    ];
    let saved = |confirming: bool| {
        Value::list(vec![
            json!({"id":"forget:c0","label":"Home","caption":"Secured","confirming":false,"enabled":true}),
            json!({"id":"forget:c9","label":"Old flat","caption":"Secured","confirming":confirming,"enabled":true}),
            json!({"id":"forget:c4","label":"Guest","caption":"Open","confirming":false,"enabled":true}),
        ])
    };
    let prompt = ("network.view", Value::Text("prompt".into()));
    let label = ("network.prompt_label", Value::Text("Lab network".into()));
    let secret = ("network.secret", Value::Text("hunter2pass".into()));
    let error = (
        "network.form_error",
        Value::Text("Wrong password. Try again.".into()),
    );
    let pages: [(&str, Vec<(&str, Value)>); 6] = [
        (
            "prompt",
            vec![prompt.clone(), label.clone(), secret.clone()],
        ),
        ("reprompt", vec![prompt, label, error]),
        (
            "hidden",
            vec![
                ("network.view", Value::Text("hidden".into())),
                ("network.hidden_ssid", Value::Text("Hidden Lab".into())),
                ("network.hidden_security", Value::Text("sae".into())),
                secret,
                ("network.reveal", Value::Bool(false)),
            ],
        ),
        (
            "saved",
            vec![
                ("network.view", Value::Text("saved".into())),
                ("network.saved", saved(false)),
            ],
        ),
        (
            "saved-confirm",
            vec![
                ("network.view", Value::Text("saved".into())),
                ("network.saved", saved(true)),
            ],
        ),
        ("scan", vec![("network.scan_enabled", Value::Bool(true))]),
    ];
    for (name, extra) in pages {
        let mut stores = idle.to_vec();
        stores.extend(extra);
        page_goldens("network", &format!("network-{name}"), &stores)?;
    }
    Ok(())
}

/// B0055 goldens: the Bluetooth page's device list (idle, scanning and off) and every pairing page.
#[test]
fn bluetooth_pairing_pages_have_goldens_at_both_scales() -> bead_test::Result<()> {
    let idle = [
        ("bluetooth.power_visible", Value::Bool(true)),
        ("bluetooth.view", Value::Text("list".into())),
        ("bluetooth.devices", Value::list(Vec::new())),
        ("bluetooth.list_message", Value::Text(String::new())),
        ("bluetooth.scan_label", Value::Text("Find devices".into())),
        ("bluetooth.scan_enabled", Value::Bool(true)),
        ("bluetooth.scanning", Value::Bool(false)),
        ("bluetooth.empty_text", Value::Text(String::new())),
        ("bluetooth.pair_title", Value::Text(String::new())),
        ("bluetooth.pair_kind", Value::Text("waiting".into())),
        ("bluetooth.pair_text", Value::Text(String::new())),
        ("bluetooth.pair_countdown", Value::Text(String::new())),
        ("bluetooth.pair_error", Value::Text(String::new())),
        ("bluetooth.pair_busy", Value::Bool(false)),
        ("bluetooth.pair_retry", Value::Bool(false)),
    ];
    let devices = Value::list(vec![
        json!({"id":"dev:dev_A","label":"Fixture headphones","caption":"80%","battery":"battery_full","icon":"headphones","kind":"link","action":"Disconnect","active":true,"enabled":true}),
        json!({"id":"dev:dev_B","label":"Fixture keyboard","caption":"Ready to pair","battery":"","icon":"keyboard","kind":"pair","action":"Pair","active":false,"enabled":true}),
        json!({"id":"dev:dev_C","label":"Fixture phone","caption":"Paired","battery":"","icon":"smartphone","kind":"link","action":"Connect","active":false,"enabled":true}),
    ]);
    // Scanning with a connection in flight: the busy row and the other buttons dimmed.
    let busy = Value::list(vec![
        json!({"id":"dev:dev_A","label":"Fixture headphones","caption":"80%","battery":"battery_full","icon":"headphones","kind":"link","action":"Disconnect","active":true,"enabled":false}),
        json!({"id":"dev:dev_B","label":"Fixture keyboard","caption":"Ready to pair","battery":"","icon":"keyboard","kind":"pair","action":"Pair","active":false,"enabled":false}),
        json!({"id":"dev:dev_C","label":"Fixture phone","caption":"15%","battery":"battery_full","icon":"smartphone","kind":"link","action":"Connecting…","active":false,"enabled":false}),
    ]);
    let pair = |kind: &str, text: &str, extra: Vec<(&'static str, Value)>| {
        let mut page = vec![
            ("bluetooth.view", Value::Text("pair".into())),
            (
                "bluetooth.pair_title",
                Value::Text("Pair with Fixture keyboard".into()),
            ),
            ("bluetooth.pair_kind", Value::Text(kind.into())),
            ("bluetooth.pair_text", Value::Text(text.into())),
        ];
        page.extend(extra);
        page
    };
    let countdown = (
        "bluetooth.pair_countdown",
        Value::Text("Expires in 52 s".into()),
    );
    let pages: [(&str, Vec<(&str, Value)>); 9] = [
        ("list", vec![("bluetooth.devices", devices)]),
        (
            "scanning",
            vec![
                ("bluetooth.devices", busy),
                ("bluetooth.scan_label", Value::Text("Scanning…".into())),
                ("bluetooth.scanning", Value::Bool(true)),
                (
                    "bluetooth.list_message",
                    Value::Text("Bluetooth is busy. Try again.".into()),
                ),
            ],
        ),
        (
            "off",
            vec![
                ("bluetooth.scan_enabled", Value::Bool(false)),
                (
                    "bluetooth.empty_text",
                    Value::Text("Bluetooth is off".into()),
                ),
            ],
        ),
        (
            "waiting",
            pair("waiting", "Confirm pairing on your device.", vec![]),
        ),
        (
            "pin",
            pair(
                "pin",
                "Enter the pairing code from your device.",
                vec![
                    countdown.clone(),
                    ("bluetooth.secret", Value::Text("1234".into())),
                ],
            ),
        ),
        (
            "confirm",
            pair(
                "confirm",
                "Does 123456 match the code on your device?",
                vec![countdown.clone()],
            ),
        ),
        (
            "display",
            pair(
                "display",
                "Type 654321 on your device, then press Enter.",
                vec![countdown.clone()],
            ),
        ),
        (
            "authorize",
            pair(
                "authorize",
                "Allow this device to connect?",
                vec![countdown],
            ),
        ),
        (
            "error",
            pair(
                "error",
                "Wrong code. Try again.",
                vec![("bluetooth.pair_retry", Value::Bool(true))],
            ),
        ),
    ];
    for (name, extra) in pages {
        let mut stores = idle.to_vec();
        stores.extend(extra);
        page_goldens("bluetooth", &format!("bluetooth-{name}"), &stores)?;
    }
    Ok(())
}

/// B0086 golden: the Sound page with application cards and a live microphone meter.
#[test]
fn the_sound_page_with_streams_has_goldens_at_both_scales() -> bead_test::Result<()> {
    let streams = Value::list(vec![
        json!({"id":"sink-input:7","label":"Fixture player","icon":"","value":65.0,"status":"65%","muted":false,"enabled":true}),
        json!({"id":"source-output:3","label":"Fixture recorder","icon":"","value":30.0,"status":"30%","muted":true,"enabled":true}),
    ]);
    page_goldens(
        "audio",
        "audio-streams",
        &[
            ("status.device", Value::Text("Speakers".into())),
            ("audio.input_device", Value::Text("Microphone".into())),
            ("cc.streams", streams),
            ("audio.peak", Value::Number(0.6)),
            ("audio.peak_on", Value::Bool(true)),
        ],
    )
}

/// N0059: the power page shows the profile daemon's degradation reason under the picker, and a failed call's
/// message takes that line instead.
#[test]
fn the_power_page_shows_the_degradation_reason_until_a_message_replaces_it() -> bead_test::Result<()>
{
    let line = |message: &str| -> bead_test::Result<bool> {
        let mut out = base();
        out.insert("cc.detail".into(), Value::Text("battery".into()));
        out.insert("cc.message".into(), Value::Text(message.into()));
        let Value::List(items) = out["cc.src"].clone() else {
            panic!()
        };
        let noted: Vec<Json> = items
            .iter()
            .map(|item| {
                let mut item = item.clone();
                if item["id"] == "power.profile" {
                    item["note"] = json!("thermal");
                }
                item
            })
            .collect();
        out.insert("cc.src".into(), Value::list(noted));
        let h = harness(out, "detail", 1.)?;
        Ok(h.scene()
            .primitives
            .iter()
            .any(|p| matches!(p, bead::render::Primitive::Text { text, .. } if text == "thermal")))
    };
    assert!(line("")?);
    assert!(!line("Request failed")?);
    Ok(())
}
