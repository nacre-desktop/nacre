// SPDX-License-Identifier: GPL-3.0-only
//! Reconnecting daemon projections for the always-visible bar status icons.
use bead::core::{
    Value,
    source::{self, Snapshot, Source, Subscription},
};
use nacre_protocol::core_services::{
    AudioKind, AudioState, BatteryState, BluetoothState, CoreSnapshot, NetworkState,
};
use std::{collections::BTreeMap, sync::Arc};

const KEYS: [&str; 13] = [
    "bead.desktop.network",
    "bead.desktop.bluetooth",
    "bead.desktop.battery",
    "bead.desktop.battery.value",
    "bead.desktop.battery.value.width",
    "bead.desktop.audio",
    "bead.desktop.audio.percent",
    "bead.desktop.audio.device",
    "bead.desktop.audio.label",
    "bead.desktop.audio.available",
    "bead.desktop.network.vpn",
    "bead.desktop.bluetooth.value",
    "bead.desktop.battery.plugged",
];

fn unavailable() -> BTreeMap<String, Value> {
    BTreeMap::from([
        (KEYS[0].into(), Value::Text("wifi_off".into())),
        (KEYS[1].into(), Value::Text("bluetooth_disabled".into())),
        (KEYS[2].into(), Value::Text("battery_unknown".into())),
        (KEYS[3].into(), Value::Text(String::new())),
        (KEYS[4].into(), Value::Number(3.)),
        (KEYS[12].into(), Value::Bool(false)),
        (KEYS[5].into(), Value::Text("volume_mute".into())),
        (KEYS[6].into(), Value::Number(0.)),
        (KEYS[7].into(), Value::Text("Output unavailable".into())),
        (KEYS[8].into(), Value::Text("Unavailable".into())),
        (KEYS[9].into(), Value::Bool(false)),
        (KEYS[10].into(), Value::Bool(false)),
        (KEYS[11].into(), Value::Text(String::new())),
    ])
}

fn network(snapshot: &Snapshot) -> BTreeMap<String, Value> {
    let state = serde_json::from_value::<NetworkState>((*snapshot.data).clone())
        .ok()
        .filter(|state| {
            snapshot.connected
                && state.health.available
                && !state.health.stale
                && CoreSnapshot::Network(state.clone()).valid()
        });
    let connected = |kinds: &[&str]| {
        state.as_ref().is_some_and(|state| {
            state
                .devices
                .items
                .values()
                .any(|device| device.connected && kinds.contains(&device.kind.as_str()))
        })
    };
    let wifi = state.as_ref().is_some_and(|state| state.wireless_enabled)
        && connected(&["wifi", "wireless"]);
    // D1 (spec 0237): a cable shows `lan` even with Wi-Fi off; an active VPN is a lock on the glyph.
    let glyph = if wifi {
        "wifi"
    } else if connected(&["ethernet", "wired"]) {
        "lan"
    } else {
        "wifi_off"
    };
    let vpn = state.as_ref().is_some_and(|state| {
        state.connections.items.values().any(|connection| {
            connection.active && matches!(connection.kind.as_str(), "vpn" | "wireguard")
        })
    });
    BTreeMap::from([
        (KEYS[0].into(), Value::Text(glyph.into())),
        (KEYS[10].into(), Value::Bool(vpn)),
    ])
}

fn bluetooth(snapshot: &Snapshot) -> BTreeMap<String, Value> {
    let state = serde_json::from_value::<BluetoothState>((*snapshot.data).clone())
        .ok()
        .filter(|state| {
            snapshot.connected
                && CoreSnapshot::Bluetooth(state.clone()).valid()
                && state.health.available
                && !state.health.stale
        });
    let powered = state
        .as_ref()
        .is_some_and(|state| state.adapters.items.values().any(|adapter| adapter.powered));
    // The connected device's battery, when one reports it (D1 "bluetooth_connected 72 %").
    let device = state.as_ref().and_then(|state| {
        state
            .devices
            .items
            .values()
            .filter(|device| device.connected)
            .max_by_key(|device| device.battery.is_some())
    });
    let glyph = if device.is_some() {
        "bluetooth_connected"
    } else if powered {
        "bluetooth"
    } else {
        "bluetooth_disabled"
    };
    BTreeMap::from([
        (KEYS[1].into(), Value::Text(glyph.into())),
        (
            KEYS[11].into(),
            Value::Text(
                device
                    .and_then(|device| device.battery)
                    .map_or(String::new(), |battery| battery.to_string()),
            ),
        ),
    ])
}

fn battery(snapshot: &Snapshot) -> BTreeMap<String, Value> {
    let state = serde_json::from_value::<BatteryState>((*snapshot.data).clone())
        .ok()
        .filter(|state| {
            snapshot.connected
                && CoreSnapshot::Battery(state.clone()).valid()
                && !state.health.stale
        });
    // No battery: the daemon is connected and reports none, without an error. An empty glyph, so the bar
    // hides the module (and the "?" of an unknown reading stays for a lost daemon or a failed read).
    let absent = state
        .as_ref()
        .is_some_and(|state| !state.health.available && state.health.error.is_none());
    let Some(state) = state.filter(|state| state.health.available) else {
        let mut values: BTreeMap<String, Value> = unavailable()
            .into_iter()
            .filter(|(key, _)| KEYS[2..5].contains(&key.as_str()) || key == KEYS[12])
            .collect();
        if absent {
            values.insert(KEYS[2].into(), Value::Text(String::new()));
        }
        return values;
    };
    let value = state
        .percentage
        .map_or(String::new(), |percentage| format!("{percentage:.0}"));
    // Plugged in follows UPower's root OnBattery, which flips at once on a line-power event; the
    // DisplayDevice State behind `charging` lags it by UPower's battery refresh (often 10-60 s).
    let plugged = state
        .on_battery
        .map_or(state.charging == Some(true), |on| !on);
    BTreeMap::from([
        (
            KEYS[2].into(),
            Value::Text(battery_glyph(state.percentage).into()),
        ),
        // Owner 2026-11-16: the bolt shows whenever the charger is plugged in, full or not.
        (KEYS[12].into(), Value::Bool(plugged)),
        (KEYS[3].into(), Value::Text(value.clone())),
        (
            KEYS[4].into(),
            Value::Number(if value.is_empty() {
                3.
            } else {
                7. + 7.5 * value.len() as f64
            }),
        ),
    ])
}

/// The level glyph (owner 2026-11-14 round 4): the Material Symbols Rounded `battery_*_bar` steps and
/// `battery_full`, whose outlined forms show the fill; the charger is a separate bolt the widget lays
/// over it (`bead.desktop.battery.plugged`), so full + charging reads as full. The outlined
/// `battery_charging_*` family draws an empty case, which is why it is not used. Unknown levels read
/// as full.
pub(crate) fn battery_glyph(percentage: Option<f64>) -> &'static str {
    const STEPS: [(f64, &str); 8] = [
        (95., "battery_full"),
        (85., "battery_6_bar"),
        (70., "battery_5_bar"),
        (55., "battery_4_bar"),
        (40., "battery_3_bar"),
        (25., "battery_2_bar"),
        (8., "battery_1_bar"),
        (f64::MIN, "battery_0_bar"),
    ];
    let level = percentage.unwrap_or(100.);
    STEPS
        .iter()
        .find(|(floor, _)| level > *floor)
        .map_or("battery_0_bar", |(_, glyph)| glyph)
}

fn audio(snapshot: &Snapshot) -> BTreeMap<String, Value> {
    let state = serde_json::from_value::<AudioState>((*snapshot.data).clone())
        .ok()
        .filter(|state| {
            snapshot.connected
                && CoreSnapshot::Audio(state.clone()).valid()
                && state.health.available
                && !state.health.stale
        });
    let node = state.as_ref().and_then(|state| {
        state
            .default_output
            .as_ref()
            .and_then(|id| state.nodes.items.get(id))
            .filter(|node| node.kind == AudioKind::Output)
    });
    let level = node.and_then(|node| {
        if let Some(readback) = &node.readback {
            readback
                .perceptual_volume
                .filter(|value| value.is_finite() && *value >= 0.)
        } else if node.ready {
            Some(node.volume.max(0.).cbrt())
        } else {
            None
        }
    });
    let muted = node.and_then(|node| {
        if let Some(readback) = &node.readback {
            readback.muted
        } else if node.ready {
            Some(node.muted)
        } else {
            None
        }
    });
    let percent = level.map_or(0., |value| value * 100.);
    let label = level.map_or_else(
        || "Unavailable".into(),
        |value| format!("{:.0}%", value * 100.),
    );
    // D1: a headset sink shows the headphones glyph.
    let headset = node.is_some_and(|node| {
        [node.icon.as_deref().unwrap_or_default(), node.name.as_str()]
            .iter()
            .any(|text| {
                let text = text.to_ascii_lowercase();
                text.contains("headphone") || text.contains("headset")
            })
    });
    let icon = match level {
        _ if muted == Some(true) => "volume_off",
        None => "volume_mute",
        Some(_) if headset => "headphones",
        Some(level) => crate::desktop::volume_icon(level, false),
    };
    BTreeMap::from([
        (KEYS[5].into(), Value::Text(icon.into())),
        (KEYS[6].into(), Value::Number(percent)),
        (
            KEYS[7].into(),
            Value::Text(node.map_or_else(
                || "Output unavailable".into(),
                |node| {
                    if node.name.trim().is_empty() {
                        "Default output".into()
                    } else {
                        node.name.clone()
                    }
                },
            )),
        ),
        (KEYS[8].into(), Value::Text(label)),
        (KEYS[9].into(), Value::Bool(level.is_some())),
    ])
}

fn project(name: &str, snapshot: &Snapshot, speaker: &Speaker) -> BTreeMap<String, Value> {
    match name {
        "network" => network(snapshot),
        "bluetooth" => bluetooth(snapshot),
        "battery" => battery(snapshot),
        "audio" => {
            let mut values = audio(snapshot);
            hold_speaker(&mut values, speaker);
            values
        }
        _ => BTreeMap::new(),
    }
}
/// The last speaker glyph read from a known level.
type Speaker = std::sync::Mutex<Option<Value>>;
/// Owner bug 2026-11-27 ("the sound icon sometimes just shows empty"): an unknown level is not
/// silence. While the daemon restarts, or the default sink's volumes have not arrived yet (the
/// daemon lists no sink without channels, so `default_output` is unset), keep the last glyph
/// instead of `volume_mute`. A known level, a real 0 and mute still change it.
fn hold_speaker(values: &mut BTreeMap<String, Value>, speaker: &Speaker) {
    let mut held = speaker.lock().unwrap_or_else(|p| p.into_inner());
    let known = values.get(KEYS[9]) == Some(&Value::Bool(true))
        || values.get(KEYS[5]) == Some(&Value::Text("volume_off".into()));
    if known {
        *held = values.get(KEYS[5]).cloned();
    } else if let Some(icon) = held.clone() {
        values.insert(KEYS[5].into(), icon);
    }
}

pub struct BarDaemon {
    topics: Vec<(&'static str, Arc<dyn Source>)>,
    speaker: Arc<Speaker>,
}
impl BarDaemon {
    pub fn new(client: &crate::nacre_source::Client) -> source::Result<Self> {
        let topics = ["network", "bluetooth", "battery", "audio"]
            .into_iter()
            .map(|name| client.view_topic(name).map(|source| (name, source)))
            .collect::<source::Result<Vec<_>>>()?;
        Ok(Self {
            topics,
            speaker: Default::default(),
        })
    }
    pub fn values(&self) -> BTreeMap<String, Value> {
        let mut values = unavailable();
        for (name, source) in &self.topics {
            values.extend(project(name, &source.snapshot(), &self.speaker));
        }
        values
    }
    pub fn subscribe(
        &self,
        wake: Arc<dyn Fn(BTreeMap<String, Value>) + Send + Sync>,
    ) -> source::Result<Vec<Subscription>> {
        let mut subscriptions = Vec::new();
        for (name, source) in &self.topics {
            let name = *name;
            let wake = wake.clone();
            let speaker = self.speaker.clone();
            subscriptions.push(source.subscribe(Arc::new(move |snapshot| {
                wake(project(name, &snapshot, &speaker));
            }))?);
        }
        Ok(subscriptions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(data: serde_json::Value, connected: bool) -> Snapshot {
        Snapshot {
            epoch: "fixture-boot".into(),
            revision: 0,
            data: Arc::new(data),
            connected,
        }
    }

    #[test]
    fn network_and_battery_projections_recover_after_disconnection() {
        let network = serde_json::json!({
            "health":{"available":true,"stale":false}, "wireless_enabled":true,
            "devices":{"items":{"wifi0":{"name":"Wi-Fi","kind":"wireless","connected":true}},"order":["wifi0"]},
            "access_points":{"items":{"ap0":{"device":"wifi0","name":"Home Wi-Fi","strength":86,"secured":true,"active":true,"connection":"wifi-connection"}},"order":["ap0"]},
            "connections":{"items":{"wifi-connection":{"name":"Wi-Fi profile","kind":"wireless","active":true}},"order":["wifi-connection"]},
            "primary_connection":"wifi-connection"
        });
        assert_eq!(
            super::network(&snapshot(network.clone(), false))[KEYS[0]],
            Value::Text("wifi_off".into())
        );
        let live = super::network(&snapshot(network.clone(), true));
        assert_eq!(live[KEYS[0]], Value::Text("wifi".into()));
        assert_eq!(live[KEYS[10]], Value::Bool(false));
        let mut vpn = network;
        vpn["connections"]["items"]["tunnel"] =
            serde_json::json!({"name":"Office","kind":"wireguard","active":true});
        vpn["connections"]["order"] = serde_json::json!(["wifi-connection", "tunnel"]);
        assert_eq!(
            super::network(&snapshot(vpn, true))[KEYS[10]],
            Value::Bool(true)
        );

        let battery_data = serde_json::json!({
            "health":{"available":true,"stale":false}, "percentage":83.0, "charging":true,
            "state":1, "time_to_full_seconds":5400, "on_battery":false
        });
        let charging = battery(&snapshot(battery_data.clone(), true));
        assert_eq!(charging[KEYS[3]], Value::Text("83".into()));
        assert_eq!(charging[KEYS[2]], Value::Text("battery_5_bar".into()));
        assert_eq!(charging[KEYS[12]], Value::Bool(true));
        // Full or threshold-held on AC: UPower says "not charging", the bar still shows the bolt.
        let mut held = battery_data.clone();
        held["charging"] = false.into();
        held["state"] = 4.into();
        let held = battery(&snapshot(held, true));
        assert_eq!(
            (&held[KEYS[2]], &held[KEYS[12]]),
            (&Value::Text("battery_5_bar".into()), &Value::Bool(true))
        );
        // Full on AC (or still "charging" at 100 %): the full glyph keeps the bolt while plugged in.
        for (charging, state) in [(false, 4), (true, 1)] {
            let mut full = battery_data.clone();
            full["percentage"] = 100.0.into();
            full["charging"] = charging.into();
            full["state"] = state.into();
            let full = battery(&snapshot(full, true));
            assert_eq!(
                (&full[KEYS[2]], &full[KEYS[12]]),
                (&Value::Text("battery_full".into()), &Value::Bool(true))
            );
        }
        let mut draining = battery_data.clone();
        draining["charging"] = false.into();
        draining["state"] = 2.into();
        draining["on_battery"] = true.into();
        assert_eq!(
            battery(&snapshot(draining, true))[KEYS[12]],
            Value::Bool(false)
        );
        let unknown = battery(&snapshot(battery_data, false));
        assert_eq!(unknown[KEYS[2]], Value::Text("battery_unknown".into()));
        assert_eq!(unknown[KEYS[12]], Value::Bool(false));
        // A machine without a battery: the daemon is there and says so. No glyph, so the bar hides the module.
        let absent = serde_json::json!({"health":{"available":false,"stale":false}});
        assert_eq!(
            battery(&snapshot(absent.clone(), true))[KEYS[2]],
            Value::Text(String::new())
        );
        // The same data from a lost daemon, or a read that failed, is still unknown.
        assert_eq!(
            battery(&snapshot(absent, false))[KEYS[2]],
            Value::Text("battery_unknown".into())
        );
        let failed = serde_json::json!({"health":{"available":false,"stale":false,
            "error":{"code":"unavailable","message":"battery state was not read","retry":true}}});
        assert_eq!(
            battery(&snapshot(failed, true))[KEYS[2]],
            Value::Text("battery_unknown".into())
        );
        // One level glyph per step; the charger is the widget's bolt overlay, not a glyph change.
        for (percentage, glyph) in [
            (100., "battery_full"),
            (96., "battery_full"),
            (90., "battery_6_bar"),
            (75., "battery_5_bar"),
            (60., "battery_4_bar"),
            (45., "battery_3_bar"),
            (30., "battery_2_bar"),
            (20., "battery_1_bar"),
            (8., "battery_0_bar"),
        ] {
            assert_eq!(
                super::battery_glyph(Some(percentage)),
                glyph,
                "{percentage} %"
            );
        }
        assert_eq!(super::battery_glyph(None), "battery_full");
    }

    #[test]
    fn battery_bolt_follows_on_battery_before_the_lagging_state() {
        let unplugged = serde_json::json!({
            "health":{"available":true,"stale":false}, "percentage":83.0, "charging":true,
            "state":1, "time_to_full_seconds":5400, "on_battery":true
        });
        assert_eq!(
            battery(&snapshot(unplugged, true))[KEYS[12]],
            Value::Bool(false)
        );
        let plugged = serde_json::json!({
            "health":{"available":true,"stale":false}, "percentage":83.0, "charging":false,
            "state":2, "time_to_empty_seconds":7200, "on_battery":false
        });
        assert_eq!(
            battery(&snapshot(plugged, true))[KEYS[12]],
            Value::Bool(true)
        );
    }

    #[test]
    fn connected_wifi_device_does_not_require_a_profile_or_access_point() {
        // Real daemon shape: device kind is "wifi"; profile/AP discovery may be empty.
        let data = serde_json::json!({
            "health":{"available":true,"stale":false}, "wireless_enabled":true,
            "devices":{"items":{"wlan0":{"name":"wlan0","kind":"wifi","connected":true}},"order":["wlan0"]},
            "access_points":{"items":{},"order":[]},
            "connections":{"items":{},"order":[]}, "primary_connection":null
        });
        assert_eq!(
            super::network(&snapshot(data.clone(), true))[KEYS[0]],
            Value::Text("wifi".into())
        );
        for (field, value, glyph) in [
            ("wireless_enabled", serde_json::json!(false), "wifi_off"),
            (
                "health",
                serde_json::json!({"available":true,"stale":true}),
                "wifi_off",
            ),
            // D1: a cable shows `lan` even with Wi-Fi off.
            (
                "devices",
                serde_json::json!({"items":{"eth0":{"name":"Wired","kind":"ethernet","connected":true}},"order":["eth0"]}),
                "lan",
            ),
        ] {
            let mut off = data.clone();
            off[field] = value;
            assert_eq!(
                super::network(&snapshot(off, true))[KEYS[0]],
                Value::Text(glyph.into())
            );
        }
        let mut disconnected = data;
        disconnected["devices"]["items"]["wlan0"]["connected"] = serde_json::json!(false);
        assert_eq!(
            super::network(&snapshot(disconnected, true))[KEYS[0]],
            Value::Text("wifi_off".into())
        );
    }

    #[test]
    fn absent_or_stale_topics_project_unavailable_icons() {
        let unavailable = snapshot(serde_json::json!({}), false);
        assert_eq!(
            super::network(&unavailable)[KEYS[0]],
            Value::Text("wifi_off".into())
        );
        assert_eq!(
            bluetooth(&unavailable)[KEYS[1]],
            Value::Text("bluetooth_disabled".into())
        );
        assert_eq!(
            battery(&unavailable)[KEYS[2]],
            Value::Text("battery_unknown".into())
        );
    }

    #[test]
    fn bluetooth_and_audio_project_fresh_values_and_recover_after_disconnect() {
        let bluetooth_data = serde_json::json!({
            "health":{"available":true,"stale":false},
            "adapters":{"items":{"adapter":{"name":"Adapter","powered":true,"discovering":false}},"order":["adapter"]},
            "devices":{"items":{},"order":[]}
        });
        assert_eq!(
            bluetooth(&snapshot(bluetooth_data.clone(), true))[KEYS[1]],
            Value::Text("bluetooth".into())
        );
        assert_eq!(
            bluetooth(&snapshot(bluetooth_data.clone(), false))[KEYS[1]],
            Value::Text("bluetooth_disabled".into())
        );
        // D1: a connected device shows bluetooth_connected and its battery when it reports one.
        let mut with_device = bluetooth_data;
        with_device["devices"] = serde_json::json!({"items":{"buds":{"adapter":"adapter","name":"Buds","connected":true,"paired":true,"trusted":true,"pairing":false,"battery":72}},"order":["buds"]});
        let connected = bluetooth(&snapshot(with_device, true));
        assert_eq!(
            connected[KEYS[1]],
            Value::Text("bluetooth_connected".into())
        );
        assert_eq!(connected[KEYS[11]], Value::Text("72".into()));

        let audio_data = serde_json::json!({
            "health":{"available":true,"stale":false}, "default_output":"out",
            "default_input":null,
            "nodes":{"items":{"out":{"name":"Studio speakers","kind":"output","volume":0.125,"muted":false,"ready":true,"readback":{"linear_volume":0.125,"perceptual_volume":0.5,"muted":false}}},"order":["out"]}
        });
        let fresh = audio(&snapshot(audio_data.clone(), true));
        assert_eq!(fresh[KEYS[5]], Value::Text("volume_up".into()));
        assert_eq!(fresh[KEYS[6]], Value::Number(50.));
        assert_eq!(fresh[KEYS[7]], Value::Text("Studio speakers".into()));
        assert_eq!(fresh[KEYS[9]], Value::Bool(true));
        let mut headset = audio_data.clone();
        headset["nodes"]["items"]["out"]["name"] = serde_json::json!("WH-1000 headphones");
        assert_eq!(
            audio(&snapshot(headset, true))[KEYS[5]],
            Value::Text("headphones".into())
        );
        // The speaker glyph follows the level and mute, and a new band republishes the icon.
        for (perceptual, muted, icon) in [
            (0.0, false, "volume_mute"),
            (0.3, false, "volume_down"),
            (0.8, false, "volume_up"),
            (0.8, true, "volume_off"),
        ] {
            let mut node = audio_data.clone();
            let out = &mut node["nodes"]["items"]["out"];
            out["volume"] = (perceptual * perceptual * perceptual).into();
            out["readback"]["linear_volume"] = out["volume"].clone();
            out["readback"]["perceptual_volume"] = perceptual.into();
            out["readback"]["muted"] = muted.into();
            out["muted"] = muted.into();
            assert_eq!(
                audio(&snapshot(node, true))[KEYS[5]],
                Value::Text(icon.into()),
                "{perceptual} muted={muted}"
            );
        }
        let down = audio(&snapshot(audio_data, false));
        assert_eq!(down[KEYS[5]], Value::Text("volume_mute".into()));
        assert_eq!(down[KEYS[8]], Value::Text("Unavailable".into()));
        assert_eq!(down[KEYS[9]], Value::Bool(false));
    }

    /// Owner bug 2026-11-27: with sound on, a daemon restart or a default sink whose volumes have
    /// not arrived yet must not show the empty (silent) speaker; a known 0 or mute still does.
    #[test]
    fn an_unknown_level_keeps_the_last_speaker_glyph() {
        let live = serde_json::json!({
            "health":{"available":true,"stale":false}, "default_output":"out", "default_input":null,
            "nodes":{"items":{"out":{"name":"Speakers","kind":"output","volume":0.512,"muted":false,"ready":true,"readback":{"linear_volume":0.512,"perceptual_volume":0.8,"muted":false}}},"order":["out"]}
        });
        let speaker = Speaker::default();
        let icon = |data: &serde_json::Value, connected: bool| {
            project("audio", &snapshot(data.clone(), connected), &speaker)[KEYS[5]].clone()
        };
        let up = Value::Text("volume_up".into());
        assert_eq!(icon(&live, true), up);
        // The daemon restarts: the topic is down, then back before the sink's volumes arrive.
        assert_eq!(
            icon(&live, false),
            up,
            "a daemon restart shows the empty speaker"
        );
        let mut switching = live.clone();
        switching["default_output"] = serde_json::Value::Null;
        assert_eq!(
            icon(&switching, true),
            up,
            "a sink switch shows the empty speaker"
        );
        let mut silent = live.clone();
        let out = &mut silent["nodes"]["items"]["out"];
        out["volume"] = 0.0.into();
        out["readback"]["linear_volume"] = 0.0.into();
        out["readback"]["perceptual_volume"] = 0.0.into();
        assert_eq!(icon(&silent, true), Value::Text("volume_mute".into()));
        let mut muted = live;
        muted["nodes"]["items"]["out"]["muted"] = true.into();
        muted["nodes"]["items"]["out"]["readback"]["muted"] = true.into();
        assert_eq!(icon(&muted, true), Value::Text("volume_off".into()));
        assert_eq!(icon(&switching, true), Value::Text("volume_off".into()));
    }
}
