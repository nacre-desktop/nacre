// SPDX-License-Identifier: GPL-3.0-only
//! The media strip's visualizer: over a fake daemon, the `audio.spectrum` lease (N0072) follows
//! placement, cover and playback, its configure call, the band decode, and a frame that
//! re-projects no widget view; and the strip renders with and without bands.
use super::*;
use crate::nacre_source::{Client, Config as ClientConfig};
use crate::widgets::SPECTRUM;
use base64::Engine;
use bead::core::{Stores, source::Source};
use nacre_protocol::{Message, Reply, framing};
use std::{os::unix::fs::PermissionsExt, sync::Arc, time::Duration};
use tokio::{io::BufReader, net::UnixListener, sync::mpsc};

const TOPIC: &str = "audio.spectrum";
const PLAYER: &str = "dashboard.player";

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

/// The spectrum stores for these 32 band bytes: live, `.1` = byte 0 / 255 … `.32`; or for no
/// live frame (`None`): not live, all zero.
fn shown(bytes: Option<&[u8]>) -> BTreeMap<String, Value> {
    let live = Value::Bool(bytes.is_some());
    let mut stores = BTreeMap::from([("media.spectrum.live".to_string(), live)]);
    for band in 1..=32 {
        let byte = bytes.map_or(0, |bytes| bytes[band - 1]);
        let value = Value::Number(f64::from(byte) / 255.);
        stores.insert(format!("media.spectrum.{band}"), value);
    }
    stores
}

fn off() -> BTreeMap<String, Value> {
    shown(None)
}

/// The spectrum stores in a projection.
fn spectrum(out: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    out.iter()
        .filter(|(key, _)| key.starts_with("media.spectrum."))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// 32 rising bands (0, 8 … 248), as the daemon sends them and as the stores show them.
fn ramp() -> (String, BTreeMap<String, Value>) {
    let bytes: Vec<u8> = (0..32).map(|i| i * 8).collect();
    (b64(&bytes), shown(Some(&bytes)))
}

/// The topic's data as the daemon publishes it.
fn frame(bands: &str, available: bool) -> Json {
    json!({"health":{"available":available,"stale":false,"error":null},"bands":bands,
        "level":0.0,"peak":0.0,"onset":0,"beat":false,"paused":false})
}

/// The player fixture with its active player `status`.
fn player(status: &str) -> Json {
    let path = shell().join("tests/fixtures/dashboard-extras/player.json");
    let mut player: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    player["players"]["items"]["player-1"]["status"] = json!(status);
    player
}

/// A canvas of media strips, one per `settings`; a strip whose `settings` leave out `visualizer`
/// has turned it on (it is opt-in).
fn strips(settings: &[Json]) -> Json {
    let mut doc = with_instances(&seed(), &[]);
    doc["hosts"]["canvas"]["instances"] = settings
        .iter()
        .enumerate()
        .map(|(i, settings)| {
            let mut settings = settings.clone();
            if settings.get("visualizer").is_none() {
                settings["visualizer"] = json!(true);
            }
            json!({"iid":format!("strip-{i}"),"widget":"media-strip","host":"canvas",
                "settings":settings,"slot":{"x":0,"y":96 + 100 * i,"w":1440,"h":88}})
        })
        .collect();
    doc
}

/// A daemon advertising the player and spectrum topics and the configure call. It logs what it
/// receives (`sub t`, `unsub t`, `call m p`) and publishes what the test sends; `None` drops the
/// connection (the client reconnects).
struct Daemon {
    dir: std::path::PathBuf,
    client: Client,
    received: mpsc::UnboundedReceiver<String>,
    log: Vec<String>,
    send: mpsc::UnboundedSender<Option<(&'static str, Json)>>,
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Daemon {
    fn publish(&self, topic: &'static str, data: Json) {
        self.send.send(Some((topic, data))).unwrap();
    }
    fn log(&mut self) -> &[String] {
        while let Ok(line) = self.received.try_recv() {
            self.log.push(line);
        }
        &self.log
    }
    fn count(&mut self, line: &str) -> usize {
        self.log().iter().filter(|seen| *seen == line).count()
    }
    /// The rates of the configure calls received, in order.
    fn rates(&mut self) -> Vec<u64> {
        self.log()
            .iter()
            .filter_map(|line| line.strip_prefix("call audio.spectrum.configure "))
            .map(|params| {
                let params: Json = serde_json::from_str(params).unwrap();
                assert_eq!(params["bands"], "32", "{params}");
                params["rate_hz"].as_u64().unwrap()
            })
            .collect()
    }
}

async fn daemon(status: &str) -> Daemon {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "widget-spectrum-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut methods = nacre_protocol::core_methods();
    methods.insert(
        "audio.spectrum.configure".into(),
        nacre_protocol::Method {
            v: 1,
            class: nacre_protocol::Capability::Desktop,
            timeout: 5_000,
            params: json!({"type":"object"}),
            result: json!({}),
        },
    );
    let welcome = Message::Welcome {
        proto: 1,
        min: 1,
        boot: "spectrum-boot".into(),
        topics: BTreeMap::from([(PLAYER.into(), 1), (TOPIC.into(), 1)]),
        methods,
        frame_ms: None,
    };
    let (log, received) = mpsc::unbounded_channel();
    let (send, mut sent) = mpsc::unbounded_channel::<Option<(&'static str, Json)>>();
    let mut data = BTreeMap::from([
        (PLAYER, player(status)),
        (TOPIC, frame(&b64(&[0; 32]), true)),
    ]);
    tokio::spawn(async move {
        let mut seq = 0;
        while let Ok((stream, _)) = listener.accept().await {
            let (read, mut writer) = stream.into_split();
            let mut reader = framing::Reader::new(BufReader::new(read));
            let Ok(Some(Message::Hello { .. })) = reader.next().await else {
                continue;
            };
            let _ = framing::write(&mut writer, &welcome).await;
            let mut subscribed = std::collections::BTreeSet::new();
            loop {
                let mut snaps = Vec::new();
                tokio::select! {
                    message = reader.next() => match message {
                        Ok(Some(Message::Sub { topics })) => for topic in topics {
                            let _ = log.send(format!("sub {topic}"));
                            snaps.push(topic.clone());
                            subscribed.insert(topic);
                        },
                        Ok(Some(Message::Unsub { topics })) => for topic in topics {
                            let _ = log.send(format!("unsub {topic}"));
                            subscribed.remove(&topic);
                        },
                        Ok(Some(Message::Call { id, m, p, .. })) => {
                            let _ = log.send(format!("call {m} {p}"));
                            let reply = Reply::Ok { ok: json!({"changed":true}) };
                            let _ = framing::write(&mut writer, &Message::Ret { id, reply }).await;
                        }
                        Ok(Some(_)) => {}
                        _ => break,
                    },
                    next = sent.recv() => match next {
                        Some(Some((topic, value))) => {
                            data.insert(topic, value);
                            if subscribed.contains(topic) {
                                snaps.push(topic.into());
                            }
                        }
                        _ => break,
                    },
                }
                for topic in snaps {
                    seq += 1;
                    let data = data.get(topic.as_str()).cloned().unwrap_or(json!({}));
                    let _ = framing::write(&mut writer, &Message::Snap { topic, seq, data }).await;
                }
            }
        }
    });
    let client = Client::start(ClientConfig::new(socket, vec![])).unwrap();
    for _ in 0..500 {
        if client.snapshot().connected && client.status().boot.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Daemon {
        dir,
        client,
        received,
        log: Vec::new(),
        send,
    }
}

/// The canvas's data over the daemon, as the runtime wires it.
fn leasing(client: &Client) -> crate::widgets::Data {
    let mut data = crate::widgets::Data::new(
        crate::dashboard::Choice {
            client: Some(client.clone()),
            fixtures: None,
            prefs: None,
        },
        None,
    );
    data.set_wakeup(Arc::new(|_| {}));
    data
}

/// Projects `model` over `stores`, as the canvas does on each wake, until `done` holds.
async fn settle(
    daemon: &mut Daemon,
    data: &mut crate::widgets::Data,
    stores: &Stores,
    model: &BTreeMap<String, Value>,
    done: impl Fn(&BTreeMap<String, Value>, &mut Daemon) -> bool,
) -> BTreeMap<String, Value> {
    for _ in 0..500 {
        let out = data.project(stores, model);
        if done(&out, daemon) {
            return out;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never settled; the daemon saw {:?}", daemon.log);
}

/// Waits, projecting nothing, until the daemon has received `line` `times` times.
async fn heard(daemon: &mut Daemon, line: &str, times: usize) {
    for _ in 0..500 {
        if daemon.count(line) == times {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "never heard {line} x{times}; the daemon saw {:?}",
        daemon.log
    );
}

/// Paused or stopped, the visualizer off or never turned on (it is opt-in), or media without a
/// strip: the player is read and the spectrum never leased.
#[tokio::test(flavor = "current_thread")]
async fn no_spectrum_lease_without_a_visible_playing_strip() {
    let strip = strips(&[json!({})]);
    let off = strips(&[json!({"visualizer":false,"visualizer_hz":60})]);
    let mut unset = strips(&[json!({})]);
    unset["hosts"]["canvas"]["instances"][0]["settings"] = json!({"visualizer_hz":30});
    let media = with_instances(&seed(), &["media"]);
    for (status, doc) in [
        ("paused", &strip),
        ("stopped", &strip),
        ("playing", &off),
        ("playing", &unset),
        ("playing", &media),
    ] {
        let mut daemon = daemon(status).await;
        let mut data = leasing(&daemon.client);
        let model = placed(doc, false);
        let out = settle(
            &mut daemon,
            &mut data,
            &Stores::default(),
            &model,
            |out, _| out.get("dashboard.state") == Some(&text(status)),
        )
        .await;
        assert_eq!(data.live(), ["media"], "{status}");
        assert!(spectrum(&out).is_empty(), "{status}");
    }
    let daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let nothing = placed(&with_instances(&seed(), &[]), false);
    assert!(data.project(&Stores::default(), &nothing).is_empty());
    assert!(data.live().is_empty());
}

/// Placed, uncovered and playing leases; cover, pause and removal each drop the lease and empty
/// the bands in that projection, and every new subscription is configured once it is answered.
#[tokio::test(flavor = "current_thread")]
async fn the_spectrum_lease_follows_placement_cover_and_playback() {
    let mut daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let stores = Stores::default();
    let shown = placed(&strips(&[json!({})]), false);
    settle(&mut daemon, &mut data, &stores, &shown, |_, d| {
        d.rates() == [30]
    })
    .await;
    assert_eq!(data.live(), ["media", TOPIC]);
    let at = |line: &str| daemon.log.iter().position(|seen| seen.starts_with(line));
    assert!(
        at("sub audio.spectrum").unwrap() < at("call audio.spectrum.configure").unwrap(),
        "{:?}",
        daemon.log
    );

    let covered = placed(&strips(&[json!({})]), true);
    assert_eq!(spectrum(&data.project(&stores, &covered)), off());
    assert!(data.live().is_empty());
    heard(&mut daemon, "unsub audio.spectrum", 1).await;
    settle(&mut daemon, &mut data, &stores, &shown, |_, d| {
        d.rates() == [30, 30]
    })
    .await;
    assert_eq!(data.live(), ["media", TOPIC]);

    daemon.publish(PLAYER, player("paused"));
    let out = settle(&mut daemon, &mut data, &stores, &shown, |out, _| {
        out["dashboard.state"] == text("paused")
    })
    .await;
    assert_eq!(spectrum(&out), off());
    assert_eq!(data.live(), ["media"]);
    heard(&mut daemon, "unsub audio.spectrum", 2).await;

    daemon.publish(PLAYER, player("playing"));
    settle(&mut daemon, &mut data, &stores, &shown, |_, d| {
        d.rates() == [30, 30, 30]
    })
    .await;
    let removed = placed(&with_instances(&seed(), &[]), false);
    assert_eq!(spectrum(&data.project(&stores, &removed)), off());
    assert!(data.live().is_empty());
    heard(&mut daemon, "unsub audio.spectrum", 3).await;
}

/// The highest rate a visible strip wants (default 30, clamped to 1..60), configured once per
/// change, and again when a dropped link resubscribes at the daemon's defaults.
#[tokio::test(flavor = "current_thread")]
async fn the_spectrum_runs_at_the_highest_rate_a_strip_wants() {
    let mut daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let stores = Stores::default();
    let mut rates = Vec::new();
    for (settings, rate) in [
        (vec![json!({})], 30),
        (vec![json!({"visualizer_hz":20})], 20),
        (
            vec![json!({"visualizer_hz":20}), json!({"visualizer_hz":45})],
            45,
        ),
        (vec![json!({"visualizer_hz":90})], 60),
        (
            vec![
                json!({"visualizer_hz":"fast"}),
                json!({"visualizer":false,"visualizer_hz":50}),
            ],
            30,
        ),
    ] {
        rates.push(rate);
        let model = placed(&strips(&settings), false);
        settle(&mut daemon, &mut data, &stores, &model, |_, d| {
            d.rates() == rates
        })
        .await;
        for _ in 0..3 {
            data.project(&stores, &model);
        }
    }
    // The link drops; the client resubscribes and the daemon answers before the canvas projects
    // again: the same lease on a new subscription, at the daemon's defaults (the rate stays 30).
    let topics = [PLAYER, TOPIC].map(|topic| daemon.client.view_topic(topic).unwrap());
    daemon.send.send(None).unwrap();
    heard(&mut daemon, "sub audio.spectrum", 2).await;
    for _ in 0..500 {
        if topics.iter().all(|topic| topic.snapshot().connected) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(topics);
    rates.push(30);
    let model = placed(&strips(&[json!({})]), false);
    settle(&mut daemon, &mut data, &stores, &model, |_, d| {
        d.rates() == rates
    })
    .await;
    // Nothing queued between: the next change is the next call, on the same subscription.
    rates.push(20);
    let model = placed(&strips(&[json!({"visualizer_hz":20})]), false);
    settle(&mut daemon, &mut data, &stores, &model, |_, d| {
        d.rates() == rates
    })
    .await;
    assert_eq!(daemon.count("sub audio.spectrum"), 2, "{:?}", daemon.log);
}

/// 32 bands go live as `.1` = byte 0 / 255 … `.32`; an unavailable topic, another band count or
/// bad base64 while leased give not live and zeros; the canvas takes each without an error.
#[tokio::test(flavor = "current_thread")]
async fn spectrum_frames_decode_to_32_scalars_or_zeros() {
    let mut daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let stores = Stores::default();
    let doc = strips(&[json!({})]);
    let model = placed(&doc, false);
    let mut canvas = canvas(&doc, BTreeMap::new());
    let (ramp, live) = ramp();
    for (bands, available, expected) in [
        (ramp.clone(), true, &live),
        (ramp.clone(), false, &off()),
        (ramp.clone(), true, &live),
        (b64(&[200; 16]), true, &off()),
        (ramp.clone(), true, &live),
        ("not base64!".into(), true, &off()),
    ] {
        daemon.publish(TOPIC, frame(&bands, available));
        let out = settle(&mut daemon, &mut data, &stores, &model, |out, _| {
            spectrum(out) == *expected
        })
        .await;
        assert_eq!(data.live(), ["media", TOPIC]);
        canvas.update(out).unwrap();
    }
    daemon.publish(TOPIC, frame(&ramp, true));
    let out = settle(&mut daemon, &mut data, &stores, &model, |out, _| {
        out["media.spectrum.live"] == Value::Bool(true)
    })
    .await;
    for (key, byte) in [("1", 0.), ("2", 8.), ("32", 248.)] {
        assert_eq!(
            out[&format!("media.spectrum.{key}")],
            Value::Number(byte / 255.)
        );
    }
    // What is written is what the behaviors declare.
    let keys: std::collections::BTreeSet<&str> = SPECTRUM.into_iter().collect();
    assert!(spectrum(&out).keys().map(String::as_str).eq(keys));
}

/// A spectrum frame (an empty wake) writes only the spectrum stores: no widget view re-projects,
/// as each would emit its keys, until one of their own inputs moves.
#[tokio::test(flavor = "current_thread")]
async fn a_spectrum_frame_reprojects_no_widget_view() {
    let mut daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let model = placed(&strips(&[json!({})]), false);
    // The canvas's stores hold the placement once its model is committed.
    let stores = Stores::default().reconcile(&model).unwrap();
    settle(&mut daemon, &mut data, &stores, &model, |_, d| {
        d.rates() == [30]
    })
    .await;
    data.project(&stores, &model);
    let (ramp, live) = ramp();
    daemon.publish(TOPIC, frame(&ramp, true));
    let wake = BTreeMap::new();
    settle(&mut daemon, &mut data, &stores, &wake, |out, _| {
        assert_eq!(spectrum(out).len(), out.len(), "{out:?}");
        spectrum(out) == live
    })
    .await;
    daemon.publish(PLAYER, player("paused"));
    let out = settle(&mut daemon, &mut data, &stores, &wake, |out, _| {
        out.get("dashboard.state") == Some(&text("paused"))
    })
    .await;
    assert_eq!(spectrum(&out), off());
}

/// A frame equal to what the stores already hold projects no spectrum store (so no commit, no
/// redraw); a changed frame projects; and after the lease drops, the same frame projects again.
#[tokio::test(flavor = "current_thread")]
async fn an_identical_spectrum_frame_projects_nothing() {
    let mut daemon = daemon("playing").await;
    let mut data = leasing(&daemon.client);
    let mut stores = Stores::default().reconcile(&off()).unwrap();
    let model = placed(&strips(&[json!({})]), false);
    let (a, b): (Vec<u8>, Vec<u8>) = (
        (0..32).map(|i| i * 7 + 1).collect(),
        (0..32).map(|i| 255 - i * 7).collect(),
    );
    daemon.publish(TOPIC, frame(&b64(&a), true));
    let out = settle(&mut daemon, &mut data, &stores, &model, |out, _| {
        spectrum(out) == shown(Some(&a))
    })
    .await;
    stores.commit(spectrum(&out)).unwrap();
    // The same frame again: nothing.
    assert!(spectrum(&data.project(&stores, &model)).is_empty());
    // A changed frame: its bands, not the unchanged `live`.
    daemon.publish(TOPIC, frame(&b64(&b), true));
    let out = settle(&mut daemon, &mut data, &stores, &model, |out, _| {
        !spectrum(out).is_empty()
    })
    .await;
    assert!(!out.contains_key("media.spectrum.live"));
    assert_eq!(out["media.spectrum.1"], Value::Number(255. / 255.));
    stores.commit(spectrum(&out)).unwrap();
    // The lease drops (covered): zeros; then the same frame as before the drop emits again.
    let covered = placed(&strips(&[json!({})]), true);
    let out = data.project(&stores, &covered);
    assert_eq!(spectrum(&out), off());
    stores.commit(spectrum(&out)).unwrap();
    let out = settle(&mut daemon, &mut data, &stores, &model, |out, _| {
        spectrum(out) == shown(Some(&b))
    })
    .await;
    stores.commit(spectrum(&out)).unwrap();
    assert!(spectrum(&data.project(&stores, &model)).is_empty());
}

/// The strip renders with the spectrum off and live, on the canvas, in the Widgets app and as a
/// ghost.
#[test]
fn the_media_strip_renders_with_the_spectrum_off_and_live() {
    let doc = strips(&[json!({})]);
    for data in [off(), ramp().1] {
        assert_eq!(instance_ids(&canvas(&doc, data.clone())), ["strip-0"]);
        let selected = BTreeMap::from([("widgets.selected".into(), text("media-strip"))]);
        let mut app = harness("widgets/app/main.luau", selected, 1200, 800);
        app.update(data.clone()).unwrap();
        assert!(texts(&app).iter().any(|t| t == "Media strip"));
        let mut ghost = ghost(&doc, "media-strip");
        ghost.update(data).unwrap();
        assert!(texts(&ghost).iter().any(|t| t == "Playback unavailable"));
    }
}
