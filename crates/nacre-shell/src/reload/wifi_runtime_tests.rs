// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::nacre_source::{Client, Config};
use bead::core::source::Source;
use nacre_protocol::{Capability, Id, Message, framing};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{io::BufReader, net::UnixListener, sync::oneshot};

pub(super) struct Lab(pub(super) PathBuf);
impl Lab {
    pub(super) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "wifi-runtime-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
    pub(super) fn bind(&self) -> UnixListener {
        let socket = self.0.join("daemon.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600)).unwrap();
        listener
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn network(enabled: bool) -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "wireless_enabled":enabled,
        "devices":{"items":{"wifi0":{"name":"Wi-Fi","kind":"wireless","connected":true}},"order":["wifi0"]},
        "access_points":{"items":{"ap0":{"device":"wifi0","name":"Home Wi-Fi","strength":86,"secured":true,"active":true,"connection":"wifi-connection"}},"order":["ap0"]},
        "connections":{"items":{"wifi-connection":{"name":"Wi-Fi profile","kind":"wireless","active":true}},"order":["wifi-connection"]},
        "primary_connection":"wifi-connection"
    })
}
#[tokio::test(flavor = "current_thread")]
async fn wifi_runtime_surfaces_authoritative_authentication_health_without_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (done_tx, done_rx) = oneshot::channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        framing::write(
            &mut writer,
            &welcome(Some(("network.set_wifi", 1)), Some(1)),
        )
        .await
        .unwrap();
        assert_eq!(
            next(&mut reader).await,
            Message::Sub {
                topics: vec!["network".into()]
            }
        );
        let mut state = network(true);
        state["health"]["error"] = serde_json::json!({
            "code":"unavailable",
            "message":"Network authentication required or cancelled",
            "retry":true
        });
        framing::write(
            &mut writer,
            &Message::Snap {
                topic: "network".into(),
                seq: 0,
                data: state,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            next(&mut reader).await,
            Message::Unsub {
                topics: vec!["network".into()]
            }
        );
        let _ = done_tx.send(());
        let _ = shutdown_rx.await;
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let mut runtime = controlled_runtime(&client, &lab.0.join("runtime-auth"))?;
    until(&mut runtime, |runtime| {
        runtime.session.stores.get("network.wifi_message")
            == Some(&bead::core::Value::Text(
                "Network authentication required or cancelled".into(),
            ))
    })
    .await;
    assert!(flag(&runtime, "network.wifi_enabled"));
    assert!(flag(&runtime, "network.wifi_checked"));
    drop(runtime);
    tokio::time::timeout(Duration::from_secs(5), done_rx).await??;
    Source::stop(&client).await?;
    let _ = shutdown_tx.send(());
    server.await?;
    Ok(())
}
fn welcome(method: Option<(&str, u16)>, network_topic: Option<u16>) -> Message {
    let mut methods = nacre_protocol::core_methods();
    if let Some((name, version)) = method {
        methods.insert(
            name.into(),
            nacre_protocol::Method {
                v: version,
                class: Capability::System,
                timeout: 10_000,
                params: serde_json::json!({"type":"object"}),
                result: serde_json::json!({}),
            },
        );
    }
    Message::Welcome {
        proto: 1,
        min: 1,
        boot: "wifi-boot-a".into(),
        topics: network_topic
            .map(|version| BTreeMap::from([("network".into(), version)]))
            .unwrap_or_default(),
        methods,
        frame_ms: None,
    }
}
pub(super) async fn next(
    reader: &mut framing::Reader<BufReader<tokio::net::unix::OwnedReadHalf>>,
) -> Message {
    tokio::time::timeout(Duration::from_secs(5), reader.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

pub(super) fn isolate_runtime(runtime: &mut Runtime, recovery: &Path) {
    runtime.state_file = None;
    runtime.session.restore_on_start(BTreeMap::new());
    runtime.session.enable_recovery(recovery.into());
}

/// The control centre's detail `page` as its factory docks it (`with_docked_details`), with only the
/// adapter `compose` adds: each fake daemon serves one topic, and the dock's other leases would make
/// the client ask its registry again. Boxed and built here, as `lab_view`: a runtime held across an
/// async test's awaits overflows its stack.
pub(super) fn docked_runtime(
    client: &Client,
    recovery: &Path,
    (page, control): (&str, crate::control_center::ControlCenter),
    compose: impl FnOnce(Runtime) -> Result<Runtime, Box<dyn std::error::Error>>,
) -> Result<Box<Runtime>, Box<dyn std::error::Error>> {
    let palette = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shell/palette.json");
    let colors = bead::render::Palette::read(&palette)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let session = bead::ui::Session::new(
        palette.parent().unwrap().into(),
        "control/main.luau".into(),
        palette,
        colors,
        cold,
    );
    let mut runtime = Box::new(compose(
        Runtime::new(session).with_control_center(control)?,
    )?);
    // The full dock declares its pages' `status.*` stores with its Sound page (`with_core_audio_status`).
    let sound = bead_test::source::FakeSource::new(serde_json::json!({}))?;
    let sound = crate::status_views::Status::core_audio(Arc::new(sound)).project();
    runtime.session.stores = runtime.session.stores.reconcile(&sound)?;
    runtime.docked(page)?;
    runtime.dock(client.clone())?;
    isolate_runtime(&mut runtime, recovery);
    runtime.services(Box::new(|_| {}));
    runtime
        .stage(UiEvent::Reload)?
        .expect("the control centre loads");
    runtime.commit();
    show(&mut runtime, page);
    Ok(runtime)
}
/// The dock shows `page`, as a status click's model does (a reopened dock shows the overview).
pub(super) fn show(runtime: &mut Runtime, page: &str) {
    runtime
        .stage(UiEvent::Model(BTreeMap::from([
            ("cc.page".into(), bead::core::Value::Text("detail".into())),
            ("cc.detail".into(), bead::core::Value::Text(page.into())),
        ])))
        .unwrap();
    runtime.commit();
}
/// Where a docked page's body (`status-popout`) sits among the control centre's nodes.
pub(super) const DOCKED: &str = "control-center.scroll.detail.";

/// The control centre's Wi-Fi page over `client`'s network topic.
pub(super) fn controlled_runtime(
    client: &Client,
    recovery: &Path,
) -> Result<Box<Runtime>, Box<dyn std::error::Error>> {
    let source = Arc::new(client.lease_topic("network")?);
    let runtime = docked_runtime(
        client,
        recovery,
        (
            "network",
            crate::control_center::ControlCenter::new(None, Vec::new(), None, Vec::new()),
        ),
        move |runtime| runtime.with_core_network_control(source, client.clone()),
    )?;
    assert!(
        runtime.session.stores.get("network.wifi_message").is_some(),
        "controlled constructor supplies host store schema"
    );
    Ok(runtime)
}
pub(super) fn project(runtime: &mut Runtime) {
    runtime.stage(UiEvent::Model(BTreeMap::new())).unwrap();
    runtime.commit();
}
fn flag(runtime: &Runtime, name: &str) -> bool {
    runtime.session.stores.get(name) == Some(&bead::core::Value::Bool(true))
}
pub(super) async fn until(runtime: &mut Runtime, predicate: impl Fn(&Runtime) -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            project(runtime);
            if predicate(runtime) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

/// The bar builds its hover peeks at start: building them leases and calls nothing, only an open peek
/// holds its topic.
#[tokio::test(flavor = "current_thread")]
async fn status_peek_factories_are_lazy() -> Result<(), Box<dyn std::error::Error>> {
    let lab = Lab::new();
    let listener = lab.bind();
    let (probe_tx, probe_rx) = oneshot::channel();
    let (probed_tx, probed_rx) = oneshot::channel();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut writer) = stream.into_split();
        let mut reader = framing::Reader::new(BufReader::new(read));
        assert!(matches!(next(&mut reader).await, Message::Hello { .. }));
        let mut greeting = welcome(Some(("network.set_wifi", 1)), Some(1));
        if let Message::Welcome { topics, .. } = &mut greeting {
            for topic in ["bluetooth", "battery", "audio"] {
                topics.insert(topic.into(), 1);
            }
        }
        framing::write(&mut writer, &greeting).await.unwrap();
        probe_rx.await.unwrap();
        framing::write(
            &mut writer,
            &Message::Ping {
                id: Id::Text("cold-factory".into()),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            next(&mut reader).await,
            Message::Pong {
                id: Id::Text("cold-factory".into())
            },
            "constructing factories must not lease or call"
        );
        probed_tx.send(()).unwrap();
        let _ = shutdown_rx.await;
    });
    let client = Client::start(Config::new(lab.0.join("daemon.sock"), vec![]))?;
    let palette =
        Arc::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shell/palette.json"));
    let colors = Arc::new(bead::render::Palette::read(&palette)?);
    let owner = Arc::new(std::sync::OnceLock::new());
    use crate::status_views::Kind;
    let specs = [Kind::Network, Kind::Bluetooth, Kind::Battery, Kind::Audio]
        .into_iter()
        .map(|kind| {
            crate::popouts::status_peek(
                kind,
                palette.clone(),
                colors.clone(),
                owner.clone(),
                Some(client.clone()),
                12.,
                false,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert!(specs.iter().all(|spec| !spec.initial_open));
    probe_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), probed_rx).await??;
    drop(specs);
    Source::stop(&client).await?;
    let _ = shutdown_tx.send(());
    server.await?;
    Ok(())
}
