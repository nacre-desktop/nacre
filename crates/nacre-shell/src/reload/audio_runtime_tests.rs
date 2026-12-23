// SPDX-License-Identifier: GPL-3.0-only
//! B0086: the control centre's Sound page leases `audio.peak` (N0061) for its microphone meter only
//! while the default input is live and the page is shown, and shows application streams.
use super::wifi_runtime_tests::{Lab, docked_runtime, next, project, show, until};
use super::*;
use crate::nacre_source::{Client, Config};
use bead::core::{Value, source::Source};
use nacre_protocol::{Message, framing};
use std::sync::Arc;
use tokio::io::BufReader;

fn audio(muted: bool) -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "default_output":"out","default_input":"mic",
        "nodes":{"order":["out","mic","sink-input:7"],"items":{
            "out":{"name":"Speakers","kind":"output","volume":0.125,"muted":false,"ready":true},
            "mic":{"name":"Microphone","kind":"input","volume":0.5,"muted":muted,"ready":true},
            "sink-input:7":{"name":"Fixture player","kind":"playback","volume":0.25,"muted":false,"ready":true}}}
    })
}
fn welcome() -> Message {
    Message::Welcome {
        proto: 1,
        min: 1,
        boot: "audio-boot-a".into(),
        topics: BTreeMap::from([("audio".into(), 1), ("audio.peak".into(), 1)]),
        methods: nacre_protocol::core_methods(),
        frame_ms: None,
    }
}
fn number(runtime: &Runtime, name: &str) -> f64 {
    match runtime.session.stores.get(name) {
        Some(Value::Number(value)) => *value,
        other => panic!("{name} missing: {other:?}"),
    }
}
fn flag(runtime: &Runtime, name: &str) -> bool {
    runtime.session.stores.get(name) == Some(&Value::Bool(true))
}
async fn expect_topics(
    reader: &mut framing::Reader<BufReader<tokio::net::unix::OwnedReadHalf>>,
    unsub: bool,
    topic: &str,
) {
    match (next(reader).await, unsub) {
        (Message::Sub { topics }, false) | (Message::Unsub { topics }, true) => {
            assert_eq!(topics, [topic.to_owned()])
        }
        other => panic!("expected the {topic} lease change, got {other:?}"),
    }
}

/// The control centre's Sound page as its factory docks it, opened over an `audio` topic that already
/// has data.
async fn sound(client: &Client, lab: &Lab) -> Result<Box<Runtime>, Box<dyn std::error::Error>> {
    let source: Arc<dyn Source> = Arc::new(client.lease_topic("audio")?);
    // The view is opened over a topic that already has data, as the popout is in practice.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !(source.snapshot().connected && source.snapshot().data.is_object()) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    // The page's devices and streams are the control centre's (`cc.audio_devices`, `cc.streams`).
    let control = crate::control_center::ControlCenter::new(
        Some(client.clone()),
        vec![("audio", source.clone())],
        None,
        Vec::new(),
    );
    docked_runtime(
        client,
        &lab.0.join("recovery"),
        ("audio", control),
        move |runtime| runtime.with_core_audio_status(source, Some(client.clone())),
    )
}
fn peak(level: f64) -> serde_json::Value {
    serde_json::json!({"health":{"available":true,"stale":false},"level":level})
}

#[tokio::test(flavor = "current_thread")]
async fn the_meter_holds_the_peak_lease_only_while_the_input_is_live()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (muted_tx, muted_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        framing::write(&mut writer, &welcome()).await.unwrap();
        expect_topics(&mut reader, false, "audio").await;
        // No microphone data yet: nothing may be captured.
        let snap = |topic: &str, seq, data| Message::Snap {
            topic: topic.into(),
            seq,
            data,
        };
        framing::write(&mut writer, &snap("audio", 0, audio(false)))
            .await
            .unwrap();
        expect_topics(&mut reader, false, "audio.peak").await;
        framing::write(&mut writer, &snap("audio.peak", 0, peak(0.5)))
            .await
            .unwrap();
        muted_rx.await.unwrap();
        // A muted microphone releases the capture.
        framing::write(&mut writer, &snap("audio", 1, audio(true)))
            .await
            .unwrap();
        expect_topics(&mut reader, true, "audio.peak").await;
        expect_topics(&mut reader, true, "audio").await;
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let mut runtime = sound(&client, &lab).await?;
    until(&mut runtime, |r| {
        flag(r, "audio.peak_on") && number(r, "audio.peak") == 0.5
    })
    .await;
    // The application stream is a card with its name and percent, and the meter has its caption.
    let scene = runtime.stage(UiEvent::Reload)?.expect("reload paints");
    runtime.commit();
    let texts: Vec<_> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            bead::render::Primitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for wanted in ["Fixture player", "63%", "Input level"] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted} in {texts:?}");
    }
    muted_tx.send(()).unwrap();
    until(&mut runtime, |r| {
        !flag(r, "audio.peak_on") && number(r, "audio.peak") == 0.
    })
    .await;
    drop(runtime);
    server.await?;
    Source::stop(&client).await?;
    drop(lab);
    Ok(())
}

/// Row 73: a closed Sound page captures nothing (the daemon records the microphone while
/// `audio.peak` is leased); its meter keeps the level it drew, and the reopened page draws that
/// level until the fresh lease has a sample.
#[tokio::test(flavor = "current_thread")]
async fn a_closed_meter_holds_no_peak_lease_and_reopens_on_the_level_it_showed()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (closed_tx, closed_rx) = tokio::sync::oneshot::channel::<()>();
    let (reopen_tx, reopen_rx) = tokio::sync::oneshot::channel::<()>();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        framing::write(&mut writer, &welcome()).await.unwrap();
        expect_topics(&mut reader, false, "audio").await;
        let snap = |topic: &str, seq, data| Message::Snap {
            topic: topic.into(),
            seq,
            data,
        };
        framing::write(&mut writer, &snap("audio", 0, audio(false)))
            .await
            .unwrap();
        expect_topics(&mut reader, false, "audio.peak").await;
        framing::write(&mut writer, &snap("audio.peak", 0, peak(0.5)))
            .await
            .unwrap();
        // Closed: the capture ends (the bar keeps `audio`); reopened: it starts again.
        expect_topics(&mut reader, true, "audio.peak").await;
        closed_tx.send(()).unwrap();
        tokio::select! {
            message = reader.next() => panic!("a closed view leased: {message:?}"),
            _ = reopen_rx => {}
        }
        expect_topics(&mut reader, false, "audio.peak").await;
        framing::write(&mut writer, &snap("audio.peak", 1, peak(0.25)))
            .await
            .unwrap();
        done_rx.await.unwrap();
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let mut runtime = sound(&client, &lab).await?;
    until(&mut runtime, |r| {
        flag(r, "audio.peak_on") && number(r, "audio.peak") == 0.5
    })
    .await;
    runtime.stage(UiEvent::PanelVisibility(false))?;
    runtime.commit();
    assert_eq!(
        number(&runtime, "audio.peak"),
        0.5,
        "closing keeps the meter"
    );
    closed_rx.await?;
    // A projection while closed (any model change) takes no capture.
    project(&mut runtime);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(number(&runtime, "audio.peak"), 0.5);
    reopen_tx.send(()).unwrap();
    runtime.stage(UiEvent::PanelVisibility(true))?;
    runtime.commit();
    assert_eq!(
        number(&runtime, "audio.peak"),
        0.5,
        "the first frame after reopening draws the level it closed on"
    );
    // A reopened dock shows the overview; the Sound page leases the meter again.
    show(&mut runtime, "audio");
    until(&mut runtime, |r| number(r, "audio.peak") == 0.25).await;
    done_tx.send(()).unwrap();
    drop(runtime);
    server.await?;
    Source::stop(&client).await?;
    drop(lab);
    Ok(())
}

/// Lead 2026-12-23: a hover peek never captures the microphone. Over a live, unmuted default input
/// the Sound peek leases `audio` alone; the live meter is the control centre's Sound page. The peek
/// runs in a child whose working directory is the repository: its view root is the relative `shell`.
#[test]
fn the_sound_peek_over_a_live_microphone_leases_no_meter() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reload::audio_runtime_tests::sound_peek_child",
            "--ignored",
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
#[tokio::test(flavor = "current_thread")]
#[ignore = "private child of the_sound_peek_over_a_live_microphone_leases_no_meter"]
async fn sound_peek_child() -> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (drawn_tx, drawn_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        framing::write(&mut writer, &welcome()).await.unwrap();
        expect_topics(&mut reader, false, "audio").await;
        let snap = Message::Snap {
            topic: "audio".into(),
            seq: 0,
            data: audio(false),
        };
        framing::write(&mut writer, &snap).await.unwrap();
        tokio::select! {
            message = reader.next() => panic!("the peek asked for more: {message:?}"),
            _ = drawn_rx => {}
        }
        expect_topics(&mut reader, true, "audio").await;
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let palette = Arc::new(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shell/palette.json"),
    );
    let colors = Arc::new(bead::render::Palette::read(&palette)?);
    let spec = crate::popouts::status_peek(
        crate::status_views::Kind::Audio,
        palette,
        colors,
        Arc::new(std::sync::OnceLock::new()),
        Some(client.clone()),
        12.,
        false,
    )?;
    let mut peek = (spec.factory)(true)?;
    peek.services(Box::new(|_| {}));
    // The peek has drawn the live input's snapshot (its output device), so it has projected it.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let scene = peek
                .stage(UiEvent::Reload)
                .unwrap()
                .expect("the peek paints");
            peek.commit();
            let drawn = scene.primitives.iter().any(
                |p| matches!(p, bead::render::Primitive::Text { text, .. } if text == "Speakers"),
            );
            if drawn {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await?;
    // A stray lease would reach the daemon well within this.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    drawn_tx.send(()).unwrap();
    drop(peek);
    server.await?;
    Source::stop(&client).await?;
    drop(lab);
    Ok(())
}

/// Leaving the Sound page for the overview, with the dock still open, ends the capture.
#[tokio::test(flavor = "current_thread")]
async fn leaving_the_sound_page_releases_the_meter() -> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (released_tx, released_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        framing::write(&mut writer, &welcome()).await.unwrap();
        expect_topics(&mut reader, false, "audio").await;
        let snap = |topic: &str, seq, data| Message::Snap {
            topic: topic.into(),
            seq,
            data,
        };
        framing::write(&mut writer, &snap("audio", 0, audio(false)))
            .await
            .unwrap();
        expect_topics(&mut reader, false, "audio.peak").await;
        framing::write(&mut writer, &snap("audio.peak", 0, peak(0.5)))
            .await
            .unwrap();
        expect_topics(&mut reader, true, "audio.peak").await;
        released_tx.send(()).unwrap();
        expect_topics(&mut reader, true, "audio").await;
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let mut runtime = sound(&client, &lab).await?;
    until(&mut runtime, |r| {
        flag(r, "audio.peak_on") && number(r, "audio.peak") == 0.5
    })
    .await;
    runtime.stage(UiEvent::Model(BTreeMap::from([
        ("cc.page".into(), Value::Text("home".into())),
        ("cc.detail".into(), Value::Text(String::new())),
    ])))?;
    runtime.commit();
    tokio::time::timeout(std::time::Duration::from_secs(5), released_rx).await??;
    drop(runtime);
    server.await?;
    Source::stop(&client).await?;
    drop(lab);
    Ok(())
}
