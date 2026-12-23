// SPDX-License-Identifier: GPL-3.0-only
//! Existing hosted types, deterministic fonts, no hardware or compositor.
use crate::status_views::{Kind, Status};
use bead::core::{Value, source::Source};
use bead_test::{Config, Harness, Result, source::FakeSource};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
fn data() -> serde_json::Value {
    let mut snapshot = bead::services::Snapshot::default();
    snapshot.network = bead::services::Network {
        available: true,
        connected: true,
        wireless_enabled: true,
        name: "Fixture network".into(),
        strength: Some(86),
    };
    snapshot.bluetooth = bead::services::Bluetooth {
        available: true,
        powered: true,
        connected_devices: vec!["Fixture headphones".into(), "Fixture keyboard".into()],
    };
    snapshot.battery = bead::services::Battery {
        available: true,
        percentage: Some(83.),
        charging: true,
        ..Default::default()
    };
    serde_json::to_value(snapshot).unwrap()
}
fn core_network() -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "wireless_enabled":true,
        "devices":{"items":{"wifi0":{"name":"Wi-Fi","kind":"wireless","connected":true}},"order":["wifi0"]},
        "access_points":{"items":{"ap0":{"device":"wifi0","name":"Home Wi-Fi","strength":86,"secured":true,"active":true,"connection":"wifi-connection"}},"order":["ap0"]},
        "connections":{"items":{"wired":{"name":"Ethernet","kind":"wired","active":true},"wifi-connection":{"name":"Wi-Fi profile","kind":"wireless","active":true}},"order":["wired","wifi-connection"]},
        "primary_connection":"wifi-connection"
    })
}
fn core_bluetooth() -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "adapters":{"items":{
            "adapter-off":{"name":"Off adapter","powered":false,"discovering":false},
            "adapter-on-a":{"name":"Adapter A","powered":true,"discovering":false},
            "adapter-on-b":{"name":"Adapter B","powered":true,"discovering":false}
        },"order":["adapter-on-a","adapter-off","adapter-on-b"]},
        "devices":{"items":{
            "a-empty":{"adapter":"adapter-on-b","name":"","connected":true,"paired":true,"trusted":false,"pairing":false},
            "m-first":{"adapter":"adapter-on-a","name":"Headphones Studio","connected":true,"paired":true,"trusted":true,"pairing":false,"battery":82},
            "z-off":{"adapter":"adapter-off","name":"Off device","connected":true,"paired":true,"trusted":false,"pairing":false},
            "paired-only":{"adapter":"adapter-on-a","name":"Paired only","connected":false,"paired":true,"trusted":true,"pairing":false}
        },"order":["m-first","a-empty","z-off","paired-only"]}
    })
}
fn core_battery() -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "percentage":83.0,
        "charging":true,
        "state":1,
        "time_to_full_seconds":5400,
        "on_battery":false
    })
}
fn core_audio() -> serde_json::Value {
    serde_json::json!({
        "health":{"available":true,"stale":false},
        "default_output":"out",
        "default_input":"mic",
        "nodes":{"items":{
            "out":{"name":"Studio speakers","kind":"output","volume":0.125,"muted":false,"ready":true,"readback":{"linear_volume":0.125,"perceptual_volume":0.5,"muted":false}},
            "mic":{"name":"Microphone","kind":"input","volume":0.0,"muted":false,"ready":true},
            "play":{"name":"Playback stream","kind":"playback","volume":1.0,"muted":false,"ready":true}
        },"order":["mic","play","out"]}
    })
}
fn core_updates() -> serde_json::Value {
    include_str!("../tests/protocol-v1/core-dashboard-updates.jsonl")
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find_map(|value| value.get("data").cloned())
        .expect("dashboard updates fixture snapshot")
}
fn text_value<'a>(values: &'a BTreeMap<String, Value>, key: &str) -> &'a str {
    let Value::Text(value) = &values[key] else {
        panic!("{key} must be text")
    };
    value
}
#[test]
fn updates_popout_projects_the_existing_daemon_topic() -> Result<()> {
    let status = Status::core_updates(Arc::new(FakeSource::new(core_updates())?), None);
    let values = status.project();
    assert_eq!(
        text_value(&values, "status.updates_summary"),
        "3 updates available"
    );
    assert_eq!(text_value(&values, "status.updates_detail"), "");
    assert_eq!(
        text_value(&values, "status.peek.summary"),
        "3 updates available"
    );
    Ok(())
}

#[test]
fn updates_dropdown_handles_optional_packages_health_and_empty_state() -> Result<()> {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../shell/tests/fixtures/status/updates-packages.json"
    ))?;
    let source = Arc::new(FakeSource::new(data.clone())?);
    let status = Status::core_updates(source.clone(), None);
    let values = status.project();
    let Value::List(rows) = &values["status.updates_packages"] else {
        panic!("package rows")
    };
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["name"], "linux");
    assert_eq!(rows[0]["old"], "6.17.4-1");
    assert_eq!(rows[0]["new"], "6.17.5-1");
    assert_eq!(rows[2]["repo"], "AUR");
    assert!(text_value(&values, "status.updates_checked").starts_with("Last checked "));
    let mut empty = data.clone();
    empty.as_object_mut().unwrap().remove("packages");
    empty["count"] = serde_json::json!(0);
    empty["checked"] = serde_json::Value::Null;
    source.publish(empty.clone())?;
    let values = status.project();
    assert_eq!(values["status.updates_packages"], Value::list(vec![]));
    assert_eq!(text_value(&values, "status.updates_summary"), "Up to date");
    assert_eq!(
        text_value(&values, "status.updates_checked"),
        "Not checked yet"
    );
    assert_eq!(values["status.updates_can_open"], Value::Bool(false));
    empty["refreshing"] = serde_json::json!(true);
    source.publish(empty.clone())?;
    let values = status.project();
    assert_eq!(
        text_value(&values, "status.updates_health"),
        "Checking for updates…"
    );
    assert_eq!(values["status.updates_can_refresh"], Value::Bool(false));
    empty["health"] = serde_json::json!({"available":false,"stale":true,"error":{"code":"unavailable","message":"Offline","retry":true}});
    empty["refreshing"] = serde_json::json!(false);
    source.publish(empty)?;
    assert_eq!(
        text_value(&status.project(), "status.updates_health"),
        "Offline"
    );
    let mut invalid = data;
    invalid["packages"][0]["name"] = serde_json::json!("bad\nname");
    source.publish(invalid)?;
    let Value::List(rows) = &status.project()["status.updates_packages"] else {
        panic!("package rows")
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(source.calls(), 0, "projections never run package commands");
    Ok(())
}

fn harness(scale: f32) -> Result<Harness> {
    Harness::load(
        &root(),
        Path::new("status/peek.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 380,
            height: 300,
            scale,
        },
    )
}

#[test]
fn status_peeks_stay_small_and_centred_under_the_bar() -> Result<()> {
    use std::sync::{Arc, OnceLock};
    let palette_path = root().join("palette.json");
    let colors = Arc::new(bead::render::Palette::read(&palette_path)?);
    let palette = Arc::new(palette_path);
    let owner = Arc::new(OnceLock::new());
    let peek =
        crate::popouts::status_peek(Kind::Battery, palette, colors, owner, None, 16., false)?;
    let position = peek.position.as_ref().ok_or("peek positioner missing")?;
    let (x, y) = position(&peek.fallback, None, (1920, 1200));
    assert_eq!(x + 32 + 155, 960, "a peek is centered over the bar");
    assert_eq!(y + 32, 50, "a peek begins at the usable top edge");
    assert_eq!(peek.fallback.width, 310.);
    assert!(matches!(
        peek.fallback.motion.as_ref().map(|motion| motion.edge),
        Some(bead::core::Edge::Top)
    ));
    assert_eq!(
        peek.fallback.motion.as_ref().map(|motion| motion.duration),
        Some(crate::popouts::PANEL_MOTION_SECONDS)
    );
    assert!(!peek.passive, "pointer may cross into the quick-info panel");
    assert!(
        !peek.keyboard_focus,
        "hover previews do not claim keyboard focus"
    );
    Ok(())
}

#[test]
fn status_peek_projects_qml_summary_detail_and_connected_devices() -> Result<()> {
    crate::i18n::init();
    let network = Status::new(Kind::Network, Arc::new(FakeSource::new(data())?)).project();
    assert_eq!(text_value(&network, "status.peek.detail"), "Signal 86%");

    let mut wifi_off = data();
    wifi_off["network"]["connected"] = serde_json::json!(false);
    wifi_off["network"]["wireless_enabled"] = serde_json::json!(false);
    let off = Status::new(Kind::Network, Arc::new(FakeSource::new(wifi_off.clone())?)).project();
    assert_eq!(text_value(&off, "status.peek.title"), "Wi-Fi");
    assert_eq!(text_value(&off, "status.peek.summary"), "Off");
    assert_eq!(text_value(&off, "status.peek.detail"), "");
    wifi_off["network"]["available"] = serde_json::json!(false);
    let unavailable = Status::new(Kind::Network, Arc::new(FakeSource::new(wifi_off)?)).project();
    assert_eq!(
        unavailable["status.peek.summary"],
        unavailable["status.primary"]
    );
    assert_eq!(text_value(&unavailable, "status.peek.detail"), "");

    let source = Arc::new(FakeSource::new(data())?);
    let values = Status::new(Kind::Bluetooth, source).project();
    assert_eq!(text_value(&values, "status.peek.title"), "Bluetooth");
    assert_eq!(
        text_value(&values, "status.peek.summary"),
        "2 connected devices"
    );
    assert_eq!(text_value(&values, "status.peek.detail"), "");
    let Value::List(devices) = &values["status.peek.devices"] else {
        panic!("peek devices must be a list")
    };
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0]["name"], "Fixture headphones");
    assert_eq!(devices[1]["name"], "Fixture keyboard");

    let mut many = data();
    many["bluetooth"]["connected_devices"] = serde_json::json!([
        "Device 1", "Device 2", "Device 3", "Device 4", "Device 5", "Device 6"
    ]);
    let values = Status::new(Kind::Bluetooth, Arc::new(FakeSource::new(many)?)).project();
    let Value::List(devices) = &values["status.peek.devices"] else {
        panic!("peek devices must be a list")
    };
    assert_eq!(
        devices.len(),
        6,
        "the projection retains all connected devices"
    );
    assert_eq!(devices[5]["name"], "Device 6");

    let mut powered_off = data();
    powered_off["bluetooth"]["powered"] = serde_json::json!(false);
    let values = Status::new(Kind::Bluetooth, Arc::new(FakeSource::new(powered_off)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Bluetooth off");
    assert_eq!(text_value(&values, "status.peek.summary"), "Off");
    let Value::List(devices) = &values["status.peek.devices"] else {
        panic!("peek devices must be a list")
    };
    assert!(
        devices.is_empty(),
        "powered-off peeks hide stale device rows"
    );
    Ok(())
}

#[test]
fn battery_peek_rebuilds_when_profile_source_arrives_after_initial_markup() -> Result<()> {
    crate::i18n::init();
    fn scene_texts(h: &Harness) -> Vec<String> {
        h.scene()
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
    let mut battery = core_battery();
    battery["percentage"] = serde_json::json!(63.0);
    battery["time_to_full_seconds"] = serde_json::json!(7800);
    let status = Status::core_battery(Arc::new(FakeSource::new(battery)?));
    let mut initial = status.project();
    initial.insert("status.peek.detail".into(), Value::Text(String::new()));
    initial.insert("cc.src".into(), Value::list(Vec::new()));
    let mut harness = Harness::load(
        &root(),
        Path::new("status/peek.luau"),
        &root().join("palette.json"),
        initial,
        Config {
            width: 310,
            height: 120,
            scale: 1.,
        },
    )?;
    assert!(
        !scene_texts(&harness)
            .iter()
            .any(|text| text.contains("until full"))
    );

    harness.update(BTreeMap::from([(
        "status.peek.detail".into(),
        Value::Text("2h 10m until full".into()),
    )]))?;
    assert!(
        scene_texts(&harness)
            .iter()
            .any(|text| text == "2h 10m until full")
    );

    harness.update(BTreeMap::from([(
        "cc.src".into(),
        Value::list(vec![serde_json::json!({
            "id": "power.profile",
            "available": true,
            "status": "Balanced"
        })]),
    )]))?;
    assert!(
        scene_texts(&harness)
            .iter()
            .any(|text| text == "2h 10m until full · Balanced")
    );
    Ok(())
}

#[test]
fn core_bluetooth_peek_distinguishes_missing_adapter_from_power_off() -> Result<()> {
    let mut state = core_bluetooth();
    state["adapters"]["items"] = serde_json::json!({});
    state["adapters"]["order"] = serde_json::json!([]);
    state["devices"]["items"] = serde_json::json!({});
    state["devices"]["order"] = serde_json::json!([]);
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(
        text_value(&values, "status.peek.summary"),
        "No Bluetooth adapter"
    );
    assert_eq!(text_value(&values, "status.primary"), "Bluetooth off");
    Ok(())
}

/// A hover peek is never an empty card: over a topic with no usable data (no NetworkManager, no battery
/// reading, no audio server) the peek still names its service and says why, as the Bluetooth peek does.
#[test]
fn a_peek_over_an_unavailable_topic_names_its_service_and_says_why() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    for (kind, wanted) in [
        ("battery", ["Battery", "Battery unavailable"]),
        ("audio", ["Sound", "Audio unavailable"]),
        ("network", ["Wi-Fi", "Network unavailable"]),
    ] {
        let source: Arc<dyn Source> = Arc::new(FakeSource::new(serde_json::json!({}))?);
        let runtime = crate::reload::Runtime::new(bead::ui::Session::new(
            root(),
            "status/peek.luau".into(),
            palette.clone(),
            colors.clone(),
            cold.clone(),
        ));
        let mut runtime = match kind {
            "battery" => runtime.with_core_battery_status(source)?,
            "audio" => runtime.with_core_audio_status(source, None)?,
            _ => runtime.with_core_network_status(source)?,
        };
        runtime.services(Box::new(|_| {}));
        let scene = runtime
            .stage(UiEvent::Reload)?
            .ok_or("the peek did not render")?;
        let texts: Vec<&str> = scene
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for text in wanted {
            assert!(
                texts.contains(&text),
                "{kind} peek: no {text:?} in {texts:?}"
            );
        }
    }
    Ok(())
}

/// Lead 2026-12-23: the Wi-Fi peek says "Off" for an adapter with its radio off and "No Wi-Fi adapter" only when the
/// topic lists no Wi-Fi device; it reads no write methods.
#[test]
fn the_wifi_peek_reads_the_adapter_from_the_devices() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    crate::i18n::init();
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette)?;
    let cold = crate::sound::fallback(colors.get("surface")?);
    let mut off = core_network();
    off["wireless_enabled"] = serde_json::json!(false);
    off.as_object_mut().unwrap().remove("primary_connection");
    let mut none = core_network();
    none["devices"] = serde_json::json!({"order": [], "items": {}});
    none["access_points"] = serde_json::json!({"order": [], "items": {}});
    for (data, says) in [(off, "Off"), (none, "No Wi-Fi adapter")] {
        let mut runtime = crate::reload::Runtime::new(bead::ui::Session::new(
            root(),
            "status/peek.luau".into(),
            palette.clone(),
            colors.clone(),
            cold.clone(),
        ))
        .with_core_network_status(Arc::new(FakeSource::new(data)?))?;
        runtime.services(Box::new(|_| {}));
        let scene = runtime
            .stage(UiEvent::Reload)?
            .ok_or("the peek did not render")?;
        let texts: Vec<&str> = scene
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.contains(&"Wi-Fi") && texts.contains(&says),
            "{says}: {texts:?}"
        );
    }
    Ok(())
}

#[test]
fn status_peek_luau_limits_rows_and_localizes_the_overflow() -> Result<()> {
    crate::i18n::init();
    let devices = (1..=6)
        .map(|index| {
            serde_json::json!({
                "id": format!("device-{index}"),
                "name": format!("Device {index}"),
                "battery": ""
            })
        })
        .collect();
    let initial = BTreeMap::from([
        ("panel.open".into(), Value::Bool(true)),
        ("status.ready".into(), Value::Bool(true)),
        ("status.active".into(), Value::Bool(true)),
        ("status.kind".into(), Value::Text("bluetooth".into())),
        ("status.heading".into(), Value::Text("Bluetooth".into())),
        (
            "status.primary".into(),
            Value::Text("6 connected devices".into()),
        ),
        ("status.peek.title".into(), Value::Text("Bluetooth".into())),
        (
            "status.peek.summary".into(),
            Value::Text("6 connected devices".into()),
        ),
        ("status.peek.detail".into(), Value::Text(String::new())),
        ("status.peek.devices".into(), Value::list(devices)),
    ]);
    let h = Harness::load(
        &root(),
        Path::new("status/peek.luau"),
        &root().join("palette.json"),
        initial,
        Config {
            width: 380,
            height: 300,
            scale: 1.,
        },
    )?;
    let texts = h
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    for index in 1..=4 {
        let expected = format!("Device {index}");
        assert!(texts.contains(&expected.as_str()));
    }
    assert!(!texts.contains(&"Device 5"));
    assert!(!texts.contains(&"Device 6"));
    assert!(texts.contains(&"2 more devices"));
    Ok(())
}
#[test]
fn status_source_wakes_are_noop_when_unchanged_keep_last_data_and_release_on_drop() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::{sync::mpsc, time::Duration};
    for kind in Kind::ALL {
        let source = Arc::new(FakeSource::new(data())?);
        let weak = Arc::downgrade(&source);
        let h = harness(1.)?;
        let mut runtime =
            crate::reload::Runtime::new(h.session).with_status(kind, source.clone())?;
        let (send, receive) = mpsc::channel();
        runtime.services(Box::new(move |event| {
            let _ = send.send(event);
        }));
        let scene = runtime
            .stage(receive.recv_timeout(Duration::from_millis(200))?)?
            .ok_or("Source wake did not project status")?;
        runtime.session.commit(scene);
        assert!(
            runtime.stage(UiEvent::Model(BTreeMap::new()))?.is_none(),
            "unchanged Source must not layout or raster"
        );
        let primary = runtime.session.stores.get("status.primary").cloned();
        let previous_data = Arc::downgrade(&source.snapshot().data);
        source.disconnect()?;
        assert!(
            runtime
                .stage(receive.recv_timeout(Duration::from_millis(200))?)?
                .is_none(),
            "disconnect keeps the last snapshot"
        );
        assert_eq!(
            runtime.session.stores.get("status.primary"),
            primary.as_ref()
        );
        source.publish(serde_json::json!({}))?;
        let scene = runtime
            .stage(receive.recv_timeout(Duration::from_millis(200))?)?
            .ok_or("missing data must invalidate availability")?;
        runtime.session.commit(scene);
        assert_eq!(
            runtime.session.stores.get("status.ready"),
            Some(&Value::Bool(false))
        );
        assert!(
            previous_data.upgrade().is_none(),
            "view caches must not retain replaced Source payloads"
        );
        let current_data = Arc::downgrade(&source.snapshot().data);
        assert_eq!(source.calls(), 0);
        drop(source);
        assert!(weak.upgrade().is_some());
        drop(runtime);
        assert!(
            weak.upgrade().is_none(),
            "closed worker must release its Source and subscription"
        );
        assert!(
            current_data.upgrade().is_none(),
            "closed worker must release the last payload too"
        );
    }
    Ok(())
}
#[test]
fn coarse_status_rejects_invalid_numbers_and_bounds_external_labels() -> Result<()> {
    let mut snapshot = data();
    snapshot["battery"]["percentage"] = serde_json::json!(101);
    snapshot["bluetooth"]["connected_devices"] = serde_json::json!([null]);
    snapshot["network"]["wireless_enabled"] = serde_json::Value::Null;
    for kind in Kind::ALL {
        let source = Arc::new(FakeSource::new(snapshot.clone())?);
        assert_eq!(
            Status::new(kind, source).project()["status.ready"],
            Value::Bool(false)
        );
    }
    let mut off = data();
    off["network"]["wireless_enabled"] = serde_json::json!(false);
    off["network"]["connected"] = serde_json::json!(false);
    off["bluetooth"]["powered"] = serde_json::json!(false);
    for kind in [Kind::Network, Kind::Bluetooth] {
        let source = Arc::new(FakeSource::new(off.clone())?);
        let values = Status::new(kind, source).project();
        assert_eq!(values["status.ready"], Value::Bool(true));
        assert_eq!(values["status.active"], Value::Bool(false));
    }
    let mut snapshot = data();
    snapshot["network"]["name"] = serde_json::json!("界\n".repeat(200));
    let source = Arc::new(FakeSource::new(snapshot)?);
    let projected = Status::new(Kind::Network, source).project();
    let Value::Text(label) = &projected["status.primary"] else {
        panic!("text label")
    };
    assert!(label.chars().count() <= 33 && !label.contains('\n') && label.ends_with('…'));
    Ok(())
}

#[test]
fn status_registry_keeps_only_cold_metadata_and_never_starts_another_service() -> Result<()> {
    let palette = Arc::new(root().join("palette.json"));
    let colors = Arc::new(bead::render::Palette::read(&palette)?);
    let scale: serde_json::Value =
        serde_json::from_str(include_str!("../../../shell/size-scale.json"))?;
    let radius = scale["radii"]["medium"]
        .as_f64()
        .ok_or("shared radius missing")? as f32;
    let owner = Arc::new(std::sync::OnceLock::new());
    let specs = Kind::ALL
        .into_iter()
        .map(|kind| {
            crate::popouts::status_peek(
                kind,
                palette.clone(),
                colors.clone(),
                owner.clone(),
                None,
                radius,
                false,
            )
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    assert!(owner.get().is_none());
    for spec in specs {
        assert!(!spec.initial_open && !spec.passive);
        assert!(matches!(spec.renderer, bead::render::RendererKind::Cpu));
        assert!(spec.fallback.asset_data.is_empty() && spec.fallback.font_files.is_empty());
        assert!(
            (spec.factory)(true).is_err(),
            "an absent shared owner must not start a second backend"
        );
        assert!(owner.get().is_none());
    }
    Ok(())
}

#[test]
fn each_status_source_selects_its_existing_service_before_copying_data() -> Result<()> {
    let mut snapshot: bead::services::Snapshot = serde_json::from_value(data())?;
    snapshot.tray = vec![bead::services::TrayItem {
        icon_pixmap: vec![(1024, 1024, vec![255; 4 * 1024 * 1024])],
        ..Default::default()
    }];
    for kind in Kind::ALL {
        let selected = kind.projection()(&snapshot);
        let object = selected.as_object().ok_or("object projection")?;
        assert_eq!(object.len(), 1);
        assert_eq!(selected[kind.name()], data()[kind.name()]);
        let full = Status::new(kind, Arc::new(FakeSource::new(data())?)).project();
        let subset = Status::new(kind, Arc::new(FakeSource::new(selected.clone())?)).project();
        assert_eq!(
            full, subset,
            "view bindings must not depend on unrelated services"
        );
        assert!(selected.get("tray").is_none() && selected.get("clock").is_none());
        assert!(
            serde_json::to_vec(&selected)?.len() < 1024,
            "bulk tray data must never be copied into the view Source"
        );
    }
    Ok(())
}

#[test]
fn network_core_primary_is_explicit_not_map_order() -> Result<()> {
    let mut state = core_network();
    state["primary_connection"] = serde_json::json!("wired");
    // The active Wi-Fi profile and AP are first in the explicit collection order.
    state["connections"]["order"] = serde_json::json!(["wifi-connection", "wired"]);
    let source = Arc::new(FakeSource::new(state)?);
    let values = Status::core_network(source).project();
    assert_eq!(text_value(&values, "status.primary"), "Ethernet");
    assert_eq!(text_value(&values, "status.secondary"), "Wi-Fi on");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(true));

    let mut no_primary = core_network();
    no_primary
        .as_object_mut()
        .unwrap()
        .remove("primary_connection");
    let values = Status::core_network(Arc::new(FakeSource::new(no_primary)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Not connected");
    assert_eq!(values["status.ready"], Value::Bool(true));
    Ok(())
}

#[test]
fn core_network_peek_uses_active_ap_when_primary_is_missing() -> Result<()> {
    let mut state = core_network();
    state.as_object_mut().unwrap().remove("primary_connection");
    let values = Status::core_network(Arc::new(FakeSource::new(state)?)).project();

    // The full status projection remains tied to primary_connection, while the
    // hover preview follows the AP that is still reported active.
    assert_eq!(text_value(&values, "status.primary"), "Not connected");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );
    assert_eq!(text_value(&values, "status.peek.summary"), "Home Wi-Fi");
    assert_eq!(text_value(&values, "status.peek.detail"), "Signal 86%");
    Ok(())
}

#[test]
fn core_network_peek_prioritizes_wired_unavailable_and_radio_off_states() -> Result<()> {
    let mut wired = core_network();
    wired["devices"]["items"]["eth0"] = serde_json::json!(
        {"name":"Ethernet","kind":"ethernet","connected":true}
    );
    wired["devices"]["order"] = serde_json::json!(["wifi0", "eth0"]);
    wired["primary_connection"] = serde_json::json!("wired");
    let values = Status::core_network(Arc::new(FakeSource::new(wired)?)).project();
    assert_eq!(text_value(&values, "status.peek.title"), "Ethernet");
    assert_eq!(
        text_value(&values, "status.peek.summary"),
        "Connected by cable"
    );
    assert_eq!(text_value(&values, "status.peek.detail"), "");
    assert_eq!(text_value(&values, "status.primary"), "Ethernet");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );

    let mut unavailable = core_network();
    unavailable["devices"]["items"] = serde_json::json!({});
    unavailable["devices"]["order"] = serde_json::json!([]);
    unavailable["access_points"]["items"] = serde_json::json!({});
    unavailable["access_points"]["order"] = serde_json::json!([]);
    let values = Status::core_network(Arc::new(FakeSource::new(unavailable)?)).project();
    assert_eq!(text_value(&values, "status.peek.title"), "Wi-Fi");
    assert_eq!(
        text_value(&values, "status.peek.summary"),
        "No Wi-Fi adapter"
    );
    assert_eq!(text_value(&values, "status.peek.detail"), "");

    let mut off = core_network();
    off["wireless_enabled"] = serde_json::json!(false);
    off.as_object_mut().unwrap().remove("primary_connection");
    let values = Status::core_network(Arc::new(FakeSource::new(off)?)).project();
    assert_eq!(text_value(&values, "status.peek.title"), "Wi-Fi");
    assert_eq!(text_value(&values, "status.peek.summary"), "Off");
    assert_eq!(text_value(&values, "status.peek.detail"), "");
    assert_eq!(text_value(&values, "status.primary"), "Not connected");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );
    Ok(())
}

#[test]
fn network_core_signal_requires_primary_ap_mapping() -> Result<()> {
    let mut state = core_network();
    state["access_points"]["items"]["ap0"]["strength"] = serde_json::json!(77);
    state["access_points"]["items"]["ap0"]["connection"] = serde_json::json!("wired");
    state["access_points"]["items"]["ap1"] = serde_json::json!({
        "device":"wifi0","name":"First matching AP","strength":32,
        "secured":true,"active":true,"connection":"wifi-connection"
    });
    state["access_points"]["order"] = serde_json::json!(["ap1", "ap0"]);
    let values = Status::core_network(Arc::new(FakeSource::new(state.clone())?)).project();
    assert_eq!(text_value(&values, "status.primary"), "First matching AP");
    assert_eq!(text_value(&values, "status.detail"), "Signal strength 32%");

    state["access_points"]["items"]
        .as_object_mut()
        .unwrap()
        .remove("ap1");
    state["access_points"]["order"] = serde_json::json!(["ap0"]);
    state["access_points"]["items"]["ap0"]["connection"] = serde_json::json!("wifi-connection");
    state["access_points"]["items"]["ap0"]["strength"] = serde_json::json!(0);
    let values = Status::core_network(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Home Wi-Fi");
    assert_eq!(text_value(&values, "status.detail"), "Signal strength 0%");
    Ok(())
}

#[test]
fn network_core_unknown_or_invalid_state_never_becomes_zero() -> Result<()> {
    let missing_topic =
        Status::core_network(Arc::new(FakeSource::new(serde_json::json!({}))?)).project();
    assert_eq!(missing_topic["status.ready"], Value::Bool(false));
    assert_eq!(
        text_value(&missing_topic, "status.primary"),
        "Network unavailable"
    );
    assert_eq!(
        text_value(&missing_topic, "status.secondary"),
        "Status data unavailable"
    );

    let mut no_primary = core_network();
    no_primary
        .as_object_mut()
        .unwrap()
        .remove("primary_connection");
    no_primary["wireless_enabled"] = serde_json::json!(false);
    let values = Status::core_network(Arc::new(FakeSource::new(no_primary)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Not connected");
    assert_eq!(text_value(&values, "status.secondary"), "Wi-Fi off");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );

    let mut invalid_strength = core_network();
    invalid_strength["access_points"]["items"]["ap0"]["strength"] = serde_json::json!(101);
    let values = Status::core_network(Arc::new(FakeSource::new(invalid_strength)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(false));
    assert_eq!(text_value(&values, "status.primary"), "Network unavailable");

    let mut invalid_order = core_network();
    invalid_order["connections"]["order"] = serde_json::json!(["wired"]);
    let values = Status::core_network(Arc::new(FakeSource::new(invalid_order)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(false));

    let mut dangling = core_network();
    dangling["primary_connection"] = serde_json::json!("missing-connection");
    let values = Status::core_network(Arc::new(FakeSource::new(dangling)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(false));

    let mut dangling_device = core_network();
    dangling_device["access_points"]["items"]["ap0"]["device"] =
        serde_json::json!("missing-device");
    let values = Status::core_network(Arc::new(FakeSource::new(dangling_device)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(false));

    let mut oversized = core_network();
    let mut items = serde_json::Map::new();
    let mut order = vec![serde_json::json!("wifi0")];
    items.insert(
        "wifi0".into(),
        serde_json::json!({"name":"Wi-Fi","kind":"wireless","connected":true}),
    );
    for index in 0..2048 {
        let id = format!("dev-{index}");
        items.insert(
            id.clone(),
            serde_json::json!({"name":"Device","kind":"wireless","connected":false}),
        );
        order.push(serde_json::json!(id));
    }
    oversized["devices"] = serde_json::json!({"items":items,"order":order});
    let values = Status::core_network(Arc::new(FakeSource::new(oversized)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(false));
    assert_eq!(text_value(&values, "status.primary"), "Network unavailable");

    let mut controls = core_network();
    controls["connections"]["items"]["wifi-connection"]["name"] =
        serde_json::json!("Home\nWi-Fi\u{0007}");
    controls["access_points"]["items"]["ap0"]["name"] = serde_json::json!("");
    let values = Status::core_network(Arc::new(FakeSource::new(controls)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Home Wi-Fi ");
    Ok(())
}

#[test]
fn network_core_disconnect_retains_last_good_until_recovery() -> Result<()> {
    let source = Arc::new(FakeSource::new(core_network())?);
    let status = Status::core_network(source.clone());
    let good = status.project();
    assert_eq!(text_value(&good, "status.primary"), "Home Wi-Fi");
    source.disconnect()?;
    let stale = status.project();
    assert_eq!(stale["status.ready"], Value::Bool(false));
    assert_eq!(stale["status.active"], Value::Bool(true));
    assert_eq!(text_value(&stale, "status.primary"), "Home Wi-Fi");
    assert_eq!(text_value(&stale, "status.detail"), "Signal strength 86%");
    assert_eq!(text_value(&stale, "status.secondary"), "Status stale");

    let mut recovered = core_network();
    recovered["primary_connection"] = serde_json::json!("wired");
    recovered["wireless_enabled"] = serde_json::json!(false);
    source.publish(recovered)?;
    let current = status.project();
    assert_eq!(current["status.ready"], Value::Bool(true));
    assert_eq!(current["status.active"], Value::Bool(true));
    assert_eq!(text_value(&current, "status.primary"), "Ethernet");
    assert_eq!(text_value(&current, "status.secondary"), "Wi-Fi off");
    Ok(())
}

#[test]
fn network_legacy_preview_remains_unchanged() -> Result<()> {
    let values = Status::new(Kind::Network, Arc::new(FakeSource::new(data())?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(true));
    assert_eq!(text_value(&values, "status.primary"), "Fixture network");
    assert_eq!(text_value(&values, "status.secondary"), "Wi-Fi on");
    assert_eq!(text_value(&values, "status.detail"), "Signal strength 86%");
    Ok(())
}

#[test]
fn bluetooth_core_power_and_connected_order() -> Result<()> {
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(core_bluetooth())?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(true));
    assert_eq!(text_value(&values, "status.primary"), "Headphones Studio");
    assert_eq!(text_value(&values, "status.secondary"), "Bluetooth on");
    assert_eq!(text_value(&values, "status.detail"), "2 connected devices");

    let mut reversed = core_bluetooth();
    reversed["devices"]["order"] =
        serde_json::json!(["a-empty", "m-first", "z-off", "paired-only"]);
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(reversed)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Connected device");

    let mut empty = core_bluetooth();
    for device in empty["devices"]["items"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        device["connected"] = serde_json::json!(false);
    }
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(empty)?)).project();
    assert_eq!(
        text_value(&values, "status.primary"),
        "No connected devices"
    );
    assert_eq!(text_value(&values, "status.secondary"), "Bluetooth on");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );

    let mut off = core_bluetooth();
    off["adapters"]["items"]["adapter-on-a"]["powered"] = serde_json::json!(false);
    off["adapters"]["items"]["adapter-on-b"]["powered"] = serde_json::json!(false);
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(off)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(false));
    assert_eq!(text_value(&values, "status.primary"), "Bluetooth off");
    assert_eq!(text_value(&values, "status.secondary"), "Bluetooth off");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Connection controls unavailable"
    );

    let mut controls = core_bluetooth();
    controls["devices"]["items"]["m-first"]["name"] =
        serde_json::json!("Headphones\nStudio\u{0007}");
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(controls)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Headphones Studio ");

    let mut long_name = core_bluetooth();
    long_name["devices"]["items"]["m-first"]["name"] = serde_json::json!("A".repeat(40));
    let values = Status::core_bluetooth(Arc::new(FakeSource::new(long_name)?)).project();
    let primary = text_value(&values, "status.primary");
    assert_eq!(primary.chars().count(), 33);
    assert!(primary.ends_with('…'));
    Ok(())
}

#[test]
fn bluetooth_core_invalid_is_not_powered_off() -> Result<()> {
    let missing_topic =
        Status::core_bluetooth(Arc::new(FakeSource::new(serde_json::json!({}))?)).project();
    assert_eq!(missing_topic["status.ready"], Value::Bool(false));
    assert_eq!(
        text_value(&missing_topic, "status.primary"),
        "Bluetooth unavailable"
    );
    assert_eq!(
        text_value(&missing_topic, "status.secondary"),
        "Status data unavailable"
    );

    let mut dangling = core_bluetooth();
    dangling["devices"]["items"]["m-first"]["adapter"] = serde_json::json!("missing");
    let mut cases = vec![dangling];

    let mut oversized = core_bluetooth();
    let mut items = serde_json::Map::new();
    let mut order = Vec::new();
    for index in 0..2049 {
        let id = format!("adapter-{index}");
        items.insert(
            id.clone(),
            serde_json::json!({"name":"Adapter","powered":true,"discovering":false}),
        );
        order.push(serde_json::json!(id));
    }
    oversized["adapters"] = serde_json::json!({"items":items,"order":order});
    cases.push(oversized);

    let mut invalid_battery = core_bluetooth();
    invalid_battery["devices"]["items"]["m-first"]["battery"] = serde_json::json!(101);
    cases.push(invalid_battery);

    for state in cases {
        let values = Status::core_bluetooth(Arc::new(FakeSource::new(state)?)).project();
        assert_eq!(values["status.ready"], Value::Bool(false));
        assert_eq!(values["status.active"], Value::Bool(false));
        assert_eq!(
            text_value(&values, "status.primary"),
            "Bluetooth unavailable"
        );
    }
    Ok(())
}

#[test]
fn bluetooth_core_disconnect_retains_last_good_until_recovery() -> Result<()> {
    let source = Arc::new(FakeSource::new(core_bluetooth())?);
    let status = Status::core_bluetooth(source.clone());
    let good = status.project();
    assert_eq!(text_value(&good, "status.primary"), "Headphones Studio");

    let mut invalid = core_bluetooth();
    invalid["devices"]["items"]["m-first"]["battery"] = serde_json::json!(101);
    source.publish(invalid)?;
    let stale_invalid = status.project();
    assert_eq!(stale_invalid["status.ready"], Value::Bool(false));
    assert_eq!(
        text_value(&stale_invalid, "status.primary"),
        "Headphones Studio"
    );
    assert_eq!(
        text_value(&stale_invalid, "status.secondary"),
        "Status stale"
    );

    source.disconnect()?;
    let stale = status.project();
    assert_eq!(stale["status.ready"], Value::Bool(false));
    assert_eq!(stale["status.active"], Value::Bool(true));
    assert_eq!(text_value(&stale, "status.primary"), "Headphones Studio");
    assert_eq!(text_value(&stale, "status.detail"), "2 connected devices");
    assert_eq!(text_value(&stale, "status.secondary"), "Status stale");

    let mut recovered = core_bluetooth();
    recovered["adapters"]["items"]["adapter-on-a"]["powered"] = serde_json::json!(false);
    recovered["adapters"]["items"]["adapter-on-b"]["powered"] = serde_json::json!(false);
    source.publish(recovered)?;
    let current = status.project();
    assert_eq!(current["status.ready"], Value::Bool(true));
    assert_eq!(text_value(&current, "status.primary"), "Bluetooth off");
    assert_eq!(text_value(&current, "status.secondary"), "Bluetooth off");
    Ok(())
}

#[test]
fn bluetooth_power_legacy_preview_unchanged() -> Result<()> {
    let values = Status::new(Kind::Bluetooth, Arc::new(FakeSource::new(data())?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(true));
    assert_eq!(text_value(&values, "status.primary"), "2 devices connected");
    assert_eq!(text_value(&values, "status.secondary"), "Bluetooth on");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Fixture headphones, Fixture keyboard"
    );
    Ok(())
}

#[test]
fn battery_core_optional_readings_remain_unknown() -> Result<()> {
    // The fixture is on mains with 1h30m to full; the estimate follows the system's on-battery flag.
    let cases = [
        (Some(83.0), Some(true), "83%", "1h 30m until full", true),
        (Some(44.0), Some(false), "44%", "1h 30m until full", false),
        (Some(57.0), None, "57%", "1h 30m until full", false),
        (
            None,
            Some(true),
            "Battery level unknown",
            "1h 30m until full",
            true,
        ),
        (
            None,
            None,
            "Battery level unknown",
            "1h 30m until full",
            false,
        ),
    ];
    for (percentage, charging, primary, secondary, active) in cases {
        let mut state = core_battery();
        if let Some(percentage) = percentage {
            state["percentage"] = serde_json::Value::from(percentage);
        } else {
            state.as_object_mut().unwrap().remove("percentage");
        }
        if let Some(charging) = charging {
            state["charging"] = serde_json::Value::from(charging);
        } else {
            state.as_object_mut().unwrap().remove("charging");
        }
        let values = Status::core_battery(Arc::new(FakeSource::new(state)?)).project();
        assert_eq!(values["status.ready"], Value::Bool(true));
        assert_eq!(values["status.active"], Value::Bool(active));
        assert_eq!(text_value(&values, "status.primary"), primary);
        assert_eq!(text_value(&values, "status.secondary"), secondary);
        assert_eq!(
            text_value(&values, "status.detail"),
            "Power profiles unavailable"
        );
    }

    for (percentage, expected) in [(0.0, "0%"), (100.0, "100%"), (12.4, "12%"), (12.6, "13%")] {
        let mut state = core_battery();
        state["percentage"] = serde_json::json!(percentage);
        let values = Status::core_battery(Arc::new(FakeSource::new(state)?)).project();
        assert_eq!(text_value(&values, "status.primary"), expected);
    }
    Ok(())
}

#[test]
fn battery_core_invalid_is_not_zero() -> Result<()> {
    let mut missing_health = core_battery();
    missing_health.as_object_mut().unwrap().remove("health");
    let mut cases = vec![missing_health];
    for percentage in [
        serde_json::json!(-0.1),
        serde_json::json!(100.1),
        serde_json::json!("NaN"),
    ] {
        let mut state = core_battery();
        state["percentage"] = percentage;
        cases.push(state);
    }
    assert!(serde_json::Number::from_f64(f64::NAN).is_none());

    for state in cases {
        let values = Status::core_battery(Arc::new(FakeSource::new(state)?)).project();
        assert_eq!(values["status.ready"], Value::Bool(false));
        assert_eq!(values["status.active"], Value::Bool(false));
        assert_eq!(text_value(&values, "status.primary"), "Battery unavailable");
        assert_eq!(
            text_value(&values, "status.secondary"),
            "Status data unavailable"
        );
    }
    Ok(())
}

#[test]
fn battery_core_disconnect_retains_last_good_until_recovery() -> Result<()> {
    let source = Arc::new(FakeSource::new(core_battery())?);
    let status = Status::core_battery(source.clone());
    let good = status.project();
    assert_eq!(text_value(&good, "status.primary"), "83%");
    assert_eq!(text_value(&good, "status.secondary"), "1h 30m until full");
    assert_eq!(good["status.active"], Value::Bool(true));

    let mut stale = core_battery();
    stale["health"]["stale"] = serde_json::json!(true);
    let mut unavailable = core_battery();
    unavailable["health"]["available"] = serde_json::json!(false);
    let mut invalid = core_battery();
    invalid["percentage"] = serde_json::json!(101.0);
    for state in [stale, unavailable, invalid] {
        source.publish(state)?;
        let values = status.project();
        assert_eq!(values["status.ready"], Value::Bool(false));
        assert_eq!(text_value(&values, "status.primary"), "83%");
        assert_eq!(text_value(&values, "status.secondary"), "Status stale");
        assert_eq!(values["status.active"], Value::Bool(true));
    }

    source.disconnect()?;
    let disconnected = status.project();
    assert_eq!(disconnected["status.ready"], Value::Bool(false));
    assert_eq!(text_value(&disconnected, "status.primary"), "83%");
    assert_eq!(
        text_value(&disconnected, "status.secondary"),
        "Status stale"
    );
    assert_eq!(disconnected["status.active"], Value::Bool(true));

    let mut recovered = core_battery();
    recovered.as_object_mut().unwrap().remove("percentage");
    recovered.as_object_mut().unwrap().remove("charging");
    for key in ["time_to_full_seconds", "on_battery", "state"] {
        recovered.as_object_mut().unwrap().remove(key);
    }
    source.publish(recovered)?;
    let current = status.project();
    assert_eq!(current["status.ready"], Value::Bool(true));
    assert_eq!(
        text_value(&current, "status.primary"),
        "Battery level unknown"
    );
    assert_eq!(
        text_value(&current, "status.secondary"),
        "Connected to power"
    );
    assert_eq!(current["status.active"], Value::Bool(false));
    Ok(())
}

/// QML's estimate: time to empty on battery, time to full on mains, minutes below an hour,
/// and a plain state when the system gives no usable time.
#[test]
fn battery_estimate_follows_the_systems_time_and_power_source() -> Result<()> {
    let estimate = |on_battery: Option<bool>, empty: Option<u64>, full: Option<u64>| {
        let mut state = core_battery();
        let map = state.as_object_mut().unwrap();
        for key in [
            "on_battery",
            "time_to_empty_seconds",
            "time_to_full_seconds",
        ] {
            map.remove(key);
        }
        if let Some(on) = on_battery {
            map.insert("on_battery".into(), on.into());
        }
        if let Some(seconds) = empty {
            map.insert("time_to_empty_seconds".into(), seconds.into());
        }
        if let Some(seconds) = full {
            map.insert("time_to_full_seconds".into(), seconds.into());
        }
        let values = Status::core_battery(Arc::new(FakeSource::new(state).unwrap())).project();
        text_value(&values, "status.secondary").to_owned()
    };
    assert_eq!(
        estimate(Some(true), Some(7200), Some(60)),
        "2h 0m remaining"
    );
    assert_eq!(estimate(Some(true), Some(61), None), "2m remaining");
    assert_eq!(estimate(Some(true), Some(3599), None), "1h 0m remaining");
    assert_eq!(
        estimate(Some(true), None, Some(60)),
        "Remaining time unavailable"
    );
    assert_eq!(
        estimate(Some(true), Some(0), None),
        "Remaining time unavailable"
    );
    assert_eq!(
        estimate(Some(false), Some(7200), Some(1800)),
        "30m until full"
    );
    assert_eq!(
        estimate(Some(false), Some(60), Some(3601)),
        "1h 1m until full"
    );
    assert_eq!(estimate(Some(false), None, None), "Connected to power");
    assert_eq!(estimate(None, Some(60), Some(60)), "1m until full");
    Ok(())
}

#[test]
fn battery_legacy_preview_remains_unchanged() -> Result<()> {
    let values = Status::new(Kind::Battery, Arc::new(FakeSource::new(data())?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(values["status.active"], Value::Bool(true));
    assert_eq!(text_value(&values, "status.primary"), "83%");
    assert_eq!(text_value(&values, "status.secondary"), "Charging");
    assert_eq!(
        text_value(&values, "status.detail"),
        "Power profiles unavailable"
    );
    Ok(())
}

/// A view declares its stores from the first projection (the daemon's topic starts unavailable), so a later
/// live projection must not bring a key the first one lacked ("unknown state audio.level").
#[test]
fn audio_projection_keys_do_not_change_when_the_topic_becomes_available() -> Result<()> {
    let mut down = core_audio();
    down["health"]["available"] = serde_json::json!(false);
    let before = Status::core_audio(Arc::new(FakeSource::new(down)?)).project();
    let live = Status::core_audio(Arc::new(FakeSource::new(core_audio())?)).project();
    assert_eq!(live["status.ready"], Value::Bool(true));
    let missing: Vec<_> = live.keys().filter(|k| !before.contains_key(*k)).collect();
    assert!(missing.is_empty(), "keys first seen when live: {missing:?}");
    Ok(())
}

#[test]
fn audio_core_uses_only_explicit_default_output() -> Result<()> {
    let mut state = core_audio();
    state.as_object_mut().unwrap().remove("default_output");
    let values = Status::core_audio(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(values["status.ready"], Value::Bool(true));
    assert_eq!(text_value(&values, "status.primary"), "Output unavailable");
    assert_eq!(text_value(&values, "status.device"), "Output unavailable");
    Ok(())
}

#[test]
fn audio_core_readback_unknown_is_not_zero_or_unmuted() -> Result<()> {
    let mut state = core_audio();
    state["nodes"]["items"]["out"]["ready"] = serde_json::json!(false);
    state["nodes"]["items"]["out"]["readback"] = serde_json::json!({});
    let values = Status::core_audio(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Volume unknown");
    assert_eq!(text_value(&values, "status.mute"), "Mute state unknown");
    Ok(())
}

#[test]
fn audio_core_partial_readback_and_boosted_volume() -> Result<()> {
    let mut state = core_audio();
    state["nodes"]["items"]["out"]["readback"] = serde_json::json!({"perceptual_volume":1.5});
    state["nodes"]["items"]["out"]["ready"] = serde_json::json!(false);
    let values = Status::core_audio(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "150%");
    assert_eq!(text_value(&values, "status.mute"), "Mute state unknown");

    let mut overflow = core_audio();
    overflow["nodes"]["items"]["out"]["ready"] = serde_json::json!(false);
    overflow["nodes"]["items"]["out"]["readback"] =
        serde_json::json!({"perceptual_volume":f64::MAX,"muted":true});
    let values = Status::core_audio(Arc::new(FakeSource::new(overflow)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "Volume unknown");
    assert_eq!(text_value(&values, "status.mute"), "Muted");
    Ok(())
}

#[test]
fn audio_core_legacy_ready_volume_uses_perceptual_scale() -> Result<()> {
    let mut state = core_audio();
    state["nodes"]["items"]["out"]
        .as_object_mut()
        .unwrap()
        .remove("readback");
    state["nodes"]["items"]["out"]["volume"] = serde_json::json!(0.125);
    let values = Status::core_audio(Arc::new(FakeSource::new(state)?)).project();
    assert_eq!(text_value(&values, "status.primary"), "50%");
    assert_eq!(text_value(&values, "status.mute"), "Not muted");
    Ok(())
}

#[test]
fn audio_core_invalid_snapshot_stays_unavailable() -> Result<()> {
    let wrong_source =
        serde_json::json!({"health":{"available":true,"stale":false},"percentage":50.0});
    let mut invalid_range = core_audio();
    invalid_range["nodes"]["items"]["out"]["volume"] = serde_json::json!(-0.1);
    for state in [wrong_source, invalid_range] {
        let values = Status::core_audio(Arc::new(FakeSource::new(state)?)).project();
        assert_eq!(values["status.ready"], Value::Bool(false));
        assert_eq!(text_value(&values, "status.primary"), "Audio unavailable");
    }
    Ok(())
}

#[test]
fn audio_core_disconnect_retains_last_good_until_recovery() -> Result<()> {
    let source = Arc::new(FakeSource::new(core_audio())?);
    let status = Status::core_audio(source.clone());
    assert_eq!(text_value(&status.project(), "status.primary"), "50%");
    source.disconnect()?;
    let stale = status.project();
    assert_eq!(stale["status.ready"], Value::Bool(false));
    assert_eq!(text_value(&stale, "status.primary"), "50%");
    assert_eq!(text_value(&stale, "status.health"), "Status stale");
    source.publish(core_audio())?;
    assert_eq!(status.project()["status.ready"], Value::Bool(true));
    Ok(())
}

#[test]
fn panel_motion_is_one_standard_curve_and_fallbacks_carry_their_views_id() -> Result<()> {
    use crate::popouts::{PANEL_MOTION_IDS, PANEL_MOTION_SECONDS, panel_motion};
    use bead::core::animation::Curve::Standard;
    // Every panel id resolves to the same curve and equal open and close times; others keep their own motion.
    for id in PANEL_MOTION_IDS {
        let mut motion = crate::sound::fallback([0; 4]).motion.ok_or("motion")?;
        motion.id = id.into();
        panel_motion(&mut motion);
        assert_eq!(motion.curve, Some(Standard), "{id}");
        assert_eq!(motion.return_curve, Some(Standard), "{id}");
        assert_eq!(motion.duration, PANEL_MOTION_SECONDS, "{id}");
        assert_eq!(motion.return_duration, Some(PANEL_MOTION_SECONDS), "{id}");
        assert!(!motion.auto_open && !motion.spring, "{id}");
    }
    let mut other = crate::sound::fallback([0; 4]).motion.ok_or("motion")?;
    other.id = "osd".into();
    panel_motion(&mut other);
    assert_eq!(other.duration, 0.2);
    // A view's motion id equals its cold fallback's, so a restart can continue the slide. The peek needs live bar
    // services to render; its id is in the Luau (the table checks the rest).
    let palette = root().join("palette.json");
    let colors = Arc::new(bead::render::Palette::read(&palette)?);
    let owner = Arc::new(std::sync::OnceLock::new());
    let peek = crate::popouts::status_peek(
        Kind::Battery,
        Arc::new(palette),
        colors,
        owner,
        None,
        16.,
        false,
    )?;
    let id = peek.fallback.motion.ok_or("fallback motion")?.id;
    assert!(PANEL_MOTION_IDS.contains(&id.as_str()), "{id}");
    assert!(
        std::fs::read_to_string(root().join("status/peek.luau"))?.contains(&format!("id=\"{id}\"")),
        "peek lacks {id}"
    );
    Ok(())
}

/// U1 (owner: "all panels should follow the same rules ... same speed, same openings, same way content stays", and
/// "slide in with their full height, not gain like height and width both"): one table over every panel. Each has the
/// one timing token, grows out of the frame as one shape with it (S3, R1) and slides out of its edge at its full span
/// there with no trigger: only its depth grows, and its content slides with the growing edge. Every Luau file that
/// builds a panel names one of these ids or an excluded class, so a panel with its own rule fails here.
#[test]
fn every_panel_follows_one_motion_rule_out_of_the_frame() -> Result<()> {
    let _live = crate::placement::LIVE_TEST
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    use crate::placement::{Attachment, Chrome, Frame};
    use crate::popouts::{PANEL_MOTION_IDS, PANEL_MOTION_SECONDS, panel_motion};
    use bead::{
        core::{Edge, animation::Curve::Standard},
        render::{Primitive, Rect},
    };
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let frame = Chrome::new(Attachment::Attached(Edge::Top), &colors)?;
    let tiles = |panel: Option<bead::wayland::DecorationPanel<'_>>| -> Result<Vec<Arc<[u8]>>> {
        let tiles = frame.tiles(Frame::DEFAULT, (1920, 1200), panel)?;
        Ok(tiles.into_iter().map(|tile| tile.svg).collect())
    };
    let idle = tiles(None)?;
    let (body, r) = (Rect::new(0., 0., 400., 286.), Frame::DEFAULT.rounding);
    let geometry = |parts: &[(usize, Primitive)]| {
        parts
            .iter()
            .map(|(_, p)| bead::ui::rect(p))
            .collect::<Vec<_>>()
    };
    // Every row that breaks the rule, so a failure names them all.
    let mut wrong = Vec::new();
    let check = |wrong: &mut Vec<String>, ok: bool, row: String| {
        if !ok {
            wrong.push(row);
        }
    };
    for id in PANEL_MOTION_IDS {
        let (edge, attachment) = match id {
            "dashboard" => (Edge::Top, Attachment::Attached(Edge::Top)),
            "control-center" => (Edge::Right, Attachment::Attached(Edge::Right)),
            "chat" => (Edge::Left, Attachment::Attached(Edge::Left)),
            "launcher" | "prompt" => (Edge::Bottom, Attachment::Attached(Edge::Bottom)),
            "extras" => (Edge::Bottom, Attachment::SceneEdge(Edge::Bottom)),
            _ => (Edge::Top, Attachment::Popout),
        };
        let chrome = Chrome::new(attachment, &colors)?;
        let mut scene = crate::sound::fallback(colors.get("surface")?);
        let motion = scene.motion.as_mut().ok_or("motion")?;
        (motion.id, motion.edge, motion.reveal, motion.fade) = (id.into(), edge, true, false);
        // As `Runtime::finish_scene` stages every scene.
        panel_motion(motion);
        let mut fallback = scene.clone();
        chrome.decorate_with(Frame::DEFAULT, &mut scene)?;
        // One opening for every form of the panel: grown out of the frame, a card with no frame and, for the panels
        // that detach, a pearl card (C). Each takes the token and slides out of its edge with no trigger: only its
        // depth grows, its span along the edge never changes, and its content slides with the growing edge.
        let along = edge.inward().0 == 0.;
        let depth = if along { 286. } else { 400. };
        let growing = |r: Rect| match edge {
            Edge::Top => r.y + r.h,
            Edge::Bottom => r.y,
            Edge::Left => r.x + r.w,
            Edge::Right => r.x,
        };
        let mut forms = vec![("frame", scene.clone())];
        let mut cards = vec![(
            "no frame",
            Chrome::new(attachment, &colors)?,
            Frame {
                bordered: false,
                ..Frame::DEFAULT
            },
        )];
        if matches!(id, "chat" | "launcher" | "dashboard" | "control-center") {
            cards.push((
                "card",
                Chrome::new(Attachment::Pearl, &colors)?,
                Frame::DEFAULT,
            ));
        }
        for (form, chrome, frame) in cards {
            // Whatever the view authors (a card slid its height with a fade), the shared code sets the opening.
            let mut card = fallback.clone();
            let motion = card.motion.as_mut().ok_or("motion")?;
            (motion.reveal, motion.fade, motion.slide_distance) = (false, true, Some(24.));
            chrome.decorate_with(frame, &mut card)?;
            forms.push((form, card));
        }
        for (form, scene) in &forms {
            let motion = scene.motion.as_ref().ok_or("motion")?;
            // One speed: the token, open and close.
            check(
                &mut wrong,
                (
                    motion.duration,
                    motion.return_duration,
                    motion.curve,
                    motion.return_curve,
                ) == (
                    PANEL_MOTION_SECONDS,
                    Some(PANEL_MOTION_SECONDS),
                    Some(Standard),
                    Some(Standard),
                ),
                format!("{id}: token ({form})"),
            );
            check(
                &mut wrong,
                motion.origin.is_none()
                    && motion.reveal
                    && !motion.fade
                    && motion.slide_distance == Some(depth)
                    && motion.body == Some(body),
                format!("{id}: slides out of its edge ({form})"),
            );
            for progress in [0.05, 0.5, 0.95] {
                let mut posed = scene.clone();
                posed.reveal(progress);
                let (dx, dy) = posed.content_shift();
                let now = posed.motion.as_ref().ok_or("motion")?.posed(body, progress);
                let span = |r: Rect| if along { (r.x, r.w) } else { (r.y, r.h) };
                check(
                    &mut wrong,
                    span(now) == span(body),
                    format!(
                        "{id}: span {:?} along its edge at {progress} ({form})",
                        span(now)
                    ),
                );
                check(
                    &mut wrong,
                    (growing(body.translated(dx, dy)) - growing(now)).abs() <= 1.,
                    format!(
                        "{id}: content off the growing edge at {progress} by {dx},{dy} ({form})"
                    ),
                );
            }
        }
        // Grown out of the frame: no frame art, the fillets of every side it joins as parts.
        let motion = scene.motion.as_ref().ok_or("motion")?;
        check(
            &mut wrong,
            motion.art.is_none() && motion.body == Some(body) && motion.parts.len() == 3,
            format!("{id}: grows out of the frame"),
        );
        if wrong.iter().any(|row| row.starts_with(&format!("{id}:"))) {
            continue;
        }
        // The body box reaches the frame's rounding behind its edge, clipped flush there: square joined corners.
        let joined = match edge {
            Edge::Top => Rect::new(0., -r, 400., 286. + r),
            Edge::Left => Rect::new(-r, 0., 400. + r, 286.),
            Edge::Bottom => Rect::new(0., 0., 400., 286. + r),
            Edge::Right => Rect::new(0., 0., 400. + r, 286.),
        };
        assert_eq!(scene.primitives.len(), 3, "{id}");
        assert!(
            matches!(motion.parts[0].1, Primitive::Rounded { rect, radius, .. } if rect == joined && radius == r),
            "{id}"
        );
        // R1: clipped 1 px behind the sides it joins, where it covers the frame's rim.
        assert_eq!(
            scene.clips.get(&motion.parts[0].0),
            Some(&match edge {
                Edge::Top => Rect::new(0., -1., 400., 287.),
                Edge::Bottom => Rect::new(0., 0., 400., 287.),
                Edge::Left => Rect::new(-1., 0., 401., 286.),
                Edge::Right => Rect::new(0., 0., 401., 286.),
            }),
            "{id}"
        );
        // Two concave fillets of the frame's rounding outside the joined corners, each reaching 1 px behind the edge
        // and 1 px past its end, so it covers the frame's rim along it too (R1; Bead B0504 keeps it there).
        let n = r + 1.;
        let fillets = match edge {
            Edge::Top => [(-n, -1.), (400., -1.)],
            Edge::Bottom => [(-n, 286. - r), (400., 286. - r)],
            Edge::Right => [(400. - r, -n), (400. - r, 286.)],
            Edge::Left => [(-1., -n), (-1., 286.)],
        };
        for ((_, p), (x, y)) in motion.parts[1..].iter().zip(fillets) {
            assert!(
                matches!(p, Primitive::Polyline { rect, closed: true, fill: Some(_), .. } if *rect == Rect::new(x, y, n, n)),
                "{id}: {:?}",
                bead::ui::rect(p)
            );
        }
        // No tile join and no cut: the frame keeps its shape and its rim while the panel is open; the panel covers the
        // rim where it meets it, so no straight rim crosses it (owner 2026-11-26) and none goes missing ahead of it.
        let panel = bead::wayland::DecorationPanel {
            scene: &scene,
            origin: Frame::DEFAULT.positioner(attachment)(&scene, None, (1920, 1200)),
        };
        assert!(
            tiles(Some(panel))? == idle,
            "{id}: the frame changed for the panel"
        );
        // Its cold fallback grows the same, so content-ready continues the same slide (it is not placed yet, so
        // only its own edge is square).
        crate::placement::grow_fallback(&mut fallback);
        let cold = fallback.motion.as_ref().ok_or("fallback motion")?;
        assert_eq!(
            (cold.body, cold.origin, geometry(&cold.parts[1..3])),
            (motion.body, motion.origin, geometry(&motion.parts[1..3])),
            "{id}"
        );
    }
    // Every Luau panel: one of the ids above, or a class excluded with its own one timing (the OSD; Strand, the
    // full-screen wallpaper storyboard), and none authors its own opening (a reveal that is always on, no fade, timing,
    // slide or trigger).
    // shortcut: a text scan of the sources; load each view instead once they all render without live services.
    const EXCLUDED: [&str; 2] = ["osd", "strand"];
    let mut dirs = vec![root()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            let name = path.strip_prefix(root())?.to_string_lossy().into_owned();
            if path.is_dir() {
                if !matches!(name.as_str(), "types" | "tests") {
                    dirs.push(path);
                }
                continue;
            }
            // The panel apps' shared root passes their own props to kit.Panel, so they are checked where they call it
            // (`Panel.Panel`).
            if !name.ends_with(".luau") || name == "ui/components/panel.luau" {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            if !text.contains(".Panel{") && !text.contains(".Panel(") {
                continue;
            }
            let ids: Vec<&str> = text
                .match_indices(".Panel{id=\"")
                .filter_map(|(at, start)| text[at + start.len()..].split('"').next())
                .collect();
            if EXCLUDED
                .iter()
                .any(|id| text.contains(&format!("id=\"{id}\"")))
            {
                continue;
            }
            for id in &ids {
                check(
                    &mut wrong,
                    PANEL_MOTION_IDS.contains(id),
                    format!("{name}: panel {id} is not in the table"),
                );
            }
            check(
                &mut wrong,
                text.contains("fade=false")
                    && text.contains("reveal=")
                    && !text.contains("duration=")
                    && !text.contains("reveal_from")
                    && !text.contains("reveal=not")
                    && !text.contains("slide_distance"),
                format!("{name}: authors its own opening"),
            );
        }
    }
    assert!(wrong.is_empty(), "rows off the one rule: {wrong:#?}");
    Ok(())
}

/// U1 (owner: "slide in with their full height, not gain like height and width both"): the full-height control centre
/// and the dashboard posed through their opening. Their span along the edge never changes, the content's far side
/// stays on the growing edge, and the fillets stay at their corners, sharing the open depth with the body's own radius
/// (Bead B0508): those at the joined edge 1 px into the rim, the control centre's top and bottom ones at its leading
/// corners (Bead B0506) too.
#[test]
fn panels_slide_out_of_their_edge_at_full_span() -> Result<()> {
    let _live = crate::placement::LIVE_TEST
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    use crate::placement::{Attachment, Chrome, Frame};
    use bead::{
        core::Edge,
        render::{Primitive, Rect},
    };
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let (fill, n) = (colors.get("surface")?, Frame::DEFAULT.rounding + 1.);
    let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
    for (id, edge, attachment, size) in [
        (
            "control-center",
            Edge::Right,
            Attachment::Attached(Edge::Right),
            (458., 580.),
        ),
        (
            "dashboard",
            Edge::Top,
            Attachment::Attached(Edge::Top),
            (984., 650.),
        ),
    ] {
        let mut scene = crate::sound::fallback(fill);
        scene.width = size.0;
        scene.bounds = Rect::new(-32., -32., size.0 + 64., size.1 + 64.);
        scene.primitives = vec![Primitive::rounded(
            Rect::new(0., 0., size.0, size.1),
            16.,
            fill,
        )];
        let motion = scene.motion.as_mut().ok_or("motion")?;
        (motion.id, motion.edge, motion.reveal, motion.fade) = (id.into(), edge, true, false);
        crate::popouts::panel_motion(motion);
        Chrome::new(attachment, &colors)?.decorate_with(Frame::DEFAULT, &mut scene)?;
        let motion = scene.motion.clone().ok_or("motion")?;
        let body = motion.body.ok_or("body")?;
        let along = edge.inward().0 == 0.;
        for progress in [0.02, 0.05, 0.25, 0.5, 0.75, 1.] {
            let mut posed = scene.clone();
            posed.reveal(progress);
            let now = motion.posed(body, progress);
            let (dx, dy) = posed.content_shift();
            let content = body.translated(dx, dy);
            // Full span along the edge, the content's far side on the growing edge.
            let (span, far, open) = match edge {
                Edge::Top => (
                    (now.x, now.w),
                    (content.y + content.h, now.y + now.h),
                    now.h,
                ),
                _ => ((now.y, now.h), (content.x, now.x), now.w),
            };
            assert_eq!(
                span,
                if along {
                    (body.x, body.w)
                } else {
                    (body.y, body.h)
                },
                "{id} at {progress}"
            );
            assert!(
                near(far.0, far.1),
                "{id} at {progress}: content {content:?} off {now:?}"
            );
            for (index, rest) in &motion.parts[1..] {
                let (r, rest) = (
                    bead::ui::rect(&posed.primitives[*index]),
                    bead::ui::rect(rest),
                );
                // B0508: until the body is open to both, the fillet and the body's own radius (the frame's rounding)
                // share the open depth, so the fillet runs into the leading corner's arc with no cusp.
                let depth = if along { r.h } else { r.w };
                assert!(
                    near(depth, n * (open / (n + Frame::DEFAULT.rounding)).min(1.)),
                    "{id} at {progress}: {r:?} from {rest:?}"
                );
                let at = match edge {
                    // At the joined edge: 1 px into the top frame, along it where it rests.
                    Edge::Top => near(r.y, body.y - 1.) && near(r.x, rest.x),
                    // At the right side where it rests (the edge's 1 px into the right frame; the top's right fillet
                    // beyond it), keeping its end nearest that side (Bead B0506), or at the leading (left) corners, on
                    // the growing edge.
                    _ if rest.x >= body.x + body.w - n => {
                        let side = body.x + body.w;
                        if (rest.x - side).abs() <= (rest.x + rest.w - side).abs() {
                            near(r.x, rest.x)
                        } else {
                            near(r.x + r.w, rest.x + rest.w)
                        }
                    }
                    _ => near(r.x + r.w, now.x) && near(r.y, rest.y),
                };
                assert!(
                    at,
                    "{id} at {progress}: fillet {r:?} (rests at {rest:?}) off its corner of {now:?}"
                );
            }
        }
    }
    Ok(())
}

/// C (owner: the no-border launcher's rise retired; every card on the same rule): a card (a popout with no frame) posed
/// through its opening. Its span never changes and its content rides the growing edge. Its border pieces are the
/// body's (Bead B0506): those on the joined side stay, those on the far side ride the growing edge, the side strips
/// stretch. Until the card is open twice its radius its corners scale down with its clamped corner while its edge
/// strips keep their border thickness, and a piece with no size draws nothing (Bead B0508, B0509). At rest every piece
/// is where the static card draws it.
#[test]
fn a_card_slides_out_of_its_edge_with_its_border() -> Result<()> {
    let _live = crate::placement::LIVE_TEST
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    use crate::placement::{Attachment, Chrome, Frame};
    use bead::{
        core::Edge,
        render::{Primitive, Rect},
    };
    let colors = bead::render::Palette::read(&root().join("palette.json"))?;
    let mut scene = crate::sound::fallback(colors.get("surface")?);
    let motion = scene.motion.as_mut().ok_or("motion")?;
    (motion.id, motion.edge, motion.reveal, motion.fade) =
        ("popout".into(), Edge::Top, true, false);
    let frame = Frame {
        bordered: false,
        ..Frame::DEFAULT
    };
    Chrome::new(Attachment::Popout, &colors)?.decorate_with(frame, &mut scene)?;
    let body = scene.motion.as_ref().and_then(|m| m.body).ok_or("body")?;
    let pieces: Vec<(usize, Rect)> = scene
        .primitives
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match p {
            Primitive::Image { rect, path, .. }
                if path.to_string_lossy().starts_with("@pearl-edge-") =>
            {
                Some((i, *rect))
            }
            _ => None,
        })
        .collect();
    assert_eq!(pieces.len(), 8, "four corners and four strips");
    // The corner pieces are the card's radius square.
    let r = pieces.iter().map(|(_, p)| p.w.min(p.h)).fold(0., f32::max);
    let near = |a: Rect, b: Rect| {
        [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
            .iter()
            .all(|d| d.abs() <= 0.5)
    };
    for progress in [0., 0.05, 0.25, 0.5, 0.75, 1.] {
        let mut posed = scene.clone();
        posed.reveal(progress);
        let motion = posed.motion.as_ref().ok_or("motion")?;
        let now = motion.posed(body, progress);
        let (dx, dy) = posed.content_shift();
        assert_eq!((now.x, now.w), (body.x, body.w), "span at {progress}");
        assert!(
            (body.y + body.h + dy - (now.y + now.h)).abs() <= 1. && dx == 0.,
            "content off the growing edge at {progress}: {dx},{dy}"
        );
        // Bead B0508, B0509: until the card is open 2R deep its corners scale by k, so a corner's arc is the fill's
        // clamped corner and the corner rows meet at the midline; an edge strip keeps its border thickness (no deeper
        // than the card is open) and its end insets scale by k to meet the corners.
        let k = (now.h / (2. * r)).min(1.);
        let (right, bottom) = (body.x + body.w, now.y + now.h);
        for (index, rest) in &pieces {
            let (drawn, opacity) = if motion.parts.iter().any(|(i, _)| i == index) {
                let posed = &posed.primitives[*index];
                let opacity = match posed {
                    Primitive::Image { opacity, .. } => *opacity,
                    _ => 1.,
                };
                (bead::ui::rect(posed), opacity)
            } else {
                (rest.translated(dx, dy), 1.)
            };
            let (left, top) = (
                rest.x + rest.w / 2. < body.x + body.w / 2.,
                rest.y + rest.h / 2. < body.y + body.h / 2.,
            );
            let strip = rest.w > r + 0.01 || rest.h > r + 0.01;
            let (x, w) = if rest.w > r + 0.01 {
                let (o0, o1) = (rest.x - body.x, right - rest.x - rest.w);
                (body.x + o0 * k, body.w - (o0 + o1) * k)
            } else {
                let w = if strip { rest.w } else { rest.w * k };
                (if left { body.x } else { right - w }, w)
            };
            let (y, h) = if rest.h > r + 0.01 {
                let (o0, o1) = (rest.y - body.y, body.y + body.h - rest.y - rest.h);
                (body.y + o0 * k, (now.h - (o0 + o1) * k).max(0.))
            } else {
                let h = if strip { rest.h.min(now.h) } else { rest.h * k };
                (if top { body.y } else { bottom - h }, h)
            };
            let expected = Rect::new(x, y, w, h);
            assert!(
                near(drawn, expected),
                "at {progress}: border piece {rest:?} drawn at {drawn:?}, not {expected:?}"
            );
            // A piece with no size draws nothing: no 1 px line or tick as the card starts.
            assert_eq!(
                opacity == 0.,
                w < 0.01 || h < 0.01,
                "at {progress}: border piece {rest:?} at opacity {opacity}"
            );
        }
    }
    Ok(())
}
