//! Reserved service-v1 contracts, not a runtime capability registry.
//! Implementations advertise these only after their backend and policy gates pass.
use crate::{Failure, MAX_SAFE_INTEGER};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Opaque daemon-issued identifier. Never interpret as a path, address or command.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct EntityId(
    #[schemars(
        length(min = 1, max = 128),
        regex(pattern = "^[A-Za-z0-9_.:-]{1,128}$(?![\\s\\S])")
    )]
    pub String,
);

impl EntityId {
    pub fn valid(&self) -> bool {
        !self.0.is_empty()
            && self.0.len() <= 128
            && self
                .0
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
    }
}

/// Collections use stable IDs and explicit ordering; never arrays of entities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Entities_{T}")]
pub struct Entities<T> {
    #[schemars(extend("maxProperties" = 2048))]
    pub items: BTreeMap<EntityId, T>,
    #[schemars(extend("maxItems" = 2048, "uniqueItems" = true))]
    pub order: Vec<EntityId>,
}

impl<T> Entities<T> {
    pub fn valid(&self) -> bool {
        self.items.len() <= 2048
            && self.items.len() == self.order.len()
            && self.items.keys().all(EntityId::valid)
            && self.order.iter().all(|id| self.items.contains_key(id))
            && self
                .order
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.order.len()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Health {
    pub available: bool,
    /// Retained last-good data may be displayed but is visibly stale.
    pub stale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub name: String,
    pub kind: String,
    pub connected: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccessPoint {
    pub device: EntityId,
    /// Display text only. SSID bytes and credentials stay with NetworkManager.
    pub name: String,
    #[schemars(range(min = 0, max = 100))]
    pub strength: u8,
    pub secured: bool,
    /// What joining asks for: `open`, `wep`, `wpa_psk`, `sae`, `eap`, `owe` or `other`.
    /// Only `open`, `wpa_psk` and `sae` can be joined without a saved profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 16))]
    pub security: Option<String>,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<EntityId>,
    /// Radio frequency in MHz; omitted when the backend does not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 100000))]
    pub frequency_mhz: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub name: String,
    pub kind: String,
    pub active: bool,
    /// Saved Wi-Fi profiles only (N0042). Display text; secrets are never published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 128))]
    pub ssid: Option<String>,
    /// `open`, `wep`, `wpa_psk`, `sae`, `eap` or `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 16))]
    pub security: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autoconnect: Option<bool>,
    /// Seconds since the Unix epoch of the last successful activation; omitted if never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub last_used: Option<u64>,
}
/// N0062: where one saved VPN profile stands. `failed` is the last activation that
/// ended in an error (secrets missing or refused, timeout, service failure); it stays
/// until the profile is activated again or connects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VpnConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
    Failed,
}
/// N0062: a saved NetworkManager `vpn` or `wireguard` profile. Secrets are never published.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VpnConnection {
    /// Display text.
    #[schemars(length(max = 128))]
    pub name: String,
    /// `vpn` (a VPN plugin) or `wireguard`.
    #[schemars(length(max = 16))]
    pub kind: String,
    /// The profile's NetworkManager UUID (stable across restarts; not a secret).
    #[schemars(
        length(min = 36, max = 36),
        regex(
            pattern = "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$(?![\\s\\S])"
        )
    )]
    pub uuid: String,
    pub state: VpnConnectionState,
    /// NetworkManager has an active connection for the profile (connecting, connected or
    /// disconnecting), as `nmcli connection show` reports a device for it.
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VpnState {
    pub health: Health,
    /// Ordered by name, then UUID. The IDs are the `network` topic's connection IDs.
    pub connections: Entities<VpnConnection>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NetworkState {
    pub health: Health,
    pub wireless_enabled: bool,
    pub devices: Entities<Device>,
    pub access_points: Entities<AccessPoint>,
    pub connections: Entities<Connection>,
    /// The backend's primary active connection; never infer it from map order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_connection: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothAdapter {
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothDevice {
    pub adapter: EntityId,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub trusted: bool,
    pub pairing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 100))]
    pub battery: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// N0047: signal strength in dBm while the adapter sees the device (discovery), else absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -127, max = 20))]
    pub rssi: Option<i16>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothState {
    pub health: Health,
    pub adapters: Entities<BluetoothAdapter>,
    pub devices: Entities<BluetoothDevice>,
}

/// N0045: what the pairing agent is waiting for. `display` and `confirm` carry the code shown
/// on both screens (not a secret); a typed PIN or passkey travels only in
/// `bluetooth.pair.respond` and is never published.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PairingKind {
    /// Ask the user for the device's PIN code (up to 16 characters).
    Pin,
    /// Ask the user for the six-digit passkey the device shows.
    Passkey,
    /// Ask whether `code` matches the code on the device.
    Confirm,
    /// Ask whether the device (or one of its services) may connect.
    Authorize,
    /// Show `code`; the user types it on the device. No response is expected.
    Display,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PairingPrompt {
    pub device: EntityId,
    pub kind: PairingKind,
    /// Device name for the prompt text.
    #[schemars(length(max = 128))]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 16))]
    pub code: Option<String>,
    /// The prompt is withdrawn and the pairing fails with `timeout` after this long.
    #[schemars(range(min = 1, max = 300000))]
    pub timeout_ms: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothPairingState {
    pub health: Health,
    /// Present only while a pairing started by `bluetooth.pair` waits for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<PairingPrompt>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PowerProfile {
    pub name: String,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileHold {
    pub profile: String,
    pub reason: String,
    pub application_id: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PowerProfilesState {
    pub health: Health,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<EntityId>,
    pub profiles: Entities<PowerProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degraded: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<ProfileHold>,
}

/// Battery readback is independent of profile selection. Missing is unknown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatteryState {
    pub health: Health,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub percentage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging: Option<bool>,
    /// UPower state: 0 unknown, 1 charging, 2 discharging, 3 empty,
    /// 4 fully charged, 5 pending charge, 6 pending discharge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 6))]
    pub state: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub time_to_empty_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub time_to_full_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_battery: Option<bool>,
}

/// Independently available backend readings. Unknown members are omitted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioReadback {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub linear_volume: Option<f64>,
    /// Cube root of linear volume, matching the existing Bead slider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub perceptual_volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioKind {
    Output,
    Input,
    Playback,
    Capture,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioNode {
    pub name: String,
    pub kind: AudioKind,
    /// Actual linear backend volume, 0=silent, 1=100%; may exceed 1 externally.
    /// The Nacre setter separately retains its existing 0..1 policy.
    #[schemars(range(min = 0.0))]
    pub volume: f64,
    pub muted: bool,
    pub ready: bool,
    /// Authoritative when present. Legacy volume/muted are readings only when
    /// ready=true; unavailable readback must never be displayed as zero/false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readback: Option<AudioReadback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Current target for a playback/capture stream, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<EntityId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioState {
    pub health: Health,
    pub nodes: Entities<AudioNode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_output: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_input: Option<EntityId>,
}

/// N0061: the default microphone's peak level, published only while a client holds a lease.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioPeakState {
    pub health: Health,
    /// Peak of the latest window, 0 (silent) to 1 (full scale).
    #[schemars(range(min = 0.0, max = 1.0))]
    pub level: f64,
}

/// N0072: compact spectrum of the default output monitor. Bytes run low to high
/// over 20..20000 Hz; divide decoded unsigned bytes by 255 for display values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioSpectrumState {
    pub health: Health,
    #[schemars(
        length(max = 88),
        regex(pattern = r"^([A-Za-z0-9+/]{22}==|[A-Za-z0-9+/]{43}=|[A-Za-z0-9+/]{86}==)$")
    )]
    pub bands: String,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub level: f64,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub peak: f64,
    /// Monotonic onset counter: consumers compare it with their last frame.
    /// Unlike a one-frame pulse this survives delivery coalescing.
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub onset: u64,
    pub beat: bool,
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SpectrumBands {
    #[serde(rename = "16")]
    Sixteen,
    #[serde(rename = "32")]
    #[default]
    ThirtyTwo,
    #[serde(rename = "64")]
    SixtyFour,
}
impl SpectrumBands {
    pub fn count(self) -> usize {
        match self {
            Self::Sixteen => 16,
            Self::ThirtyTwo => 32,
            Self::SixtyFour => 64,
        }
    }
}
fn spectrum_rate() -> u8 {
    60
}
/// Configure the caller's existing subscription; unsubscribe/disconnect releases it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpectrumLease {
    #[serde(default)]
    pub bands: SpectrumBands,
    #[serde(default = "spectrum_rate")]
    #[schemars(range(min = 1, max = 60))]
    pub rate_hz: u8,
}
impl Default for SpectrumLease {
    fn default() -> Self {
        Self {
            bands: SpectrumBands::default(),
            rate_hz: 60,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NotificationAction {
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Notification {
    pub app_name: String,
    pub summary: String,
    /// Display content, never evaluated as code; existing markup policy applies.
    pub body: String,
    #[schemars(schema_with = "notification_urgency_schema")]
    pub urgency: String,
    pub resident: bool,
    pub transient: bool,
    /// Unix milliseconds; no clock formatting in the service.
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Local cached file only, no remote URL or inline image payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    pub actions: Entities<NotificationAction>,
    /// Opaque ID of the freedesktop default action, when present. Null means
    /// card activation has no default action; the native key stays private.
    #[serde(default)]
    pub default_action: Option<EntityId>,
    /// Resolved policy timeout; zero means no automatic expiry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub timeout_ms: Option<u64>,
    /// Remaining lifetime at the last service transition, including hover pause.
    /// Eligibility/expiry belongs to the service, not a client countdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub remaining_ms: Option<u64>,
    /// Producer revision; absent in legacy snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub revision: Option<u64>,
    /// Untrusted display identity hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_entry: Option<String>,
    /// Effective closed-history retention policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retained: Option<bool>,
    /// Projected Unix-ms deadline; producer owns monotonic expiry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub expires_ms: Option<u64>,
    /// Hover pause state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryStorage {
    pub ready: bool,
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NotificationsState {
    pub health: Health,
    pub do_not_disturb: bool,
    pub active: Entities<Notification>,
    /// A bounded window onto the existing history store; no new retention policy.
    pub history: Entities<Notification>,
    /// Service-selected popup eligibility. Missing is unknown, not all active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("maxItems" = 128, "uniqueItems" = true))]
    pub popup_order: Option<Vec<EntityId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inhibited: Option<bool>,
    /// Total retained history including nontransient active notices, not window size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub history_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_storage: Option<HistoryStorage>,
    /// Whether older closed records exist beyond this bounded history window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_more: Option<bool>,
}

impl NotificationsState {
    /// Validate a complete producer snapshot; legacy snapshots use `valid`.
    /// Native admission and actual patch budgets must also be checked by the host.
    pub fn producer_valid(&self) -> bool {
        if !CoreSnapshot::Notifications(self.clone()).valid()
            || self
                .active
                .items
                .keys()
                .any(|id| self.history.items.contains_key(id))
            || self.active.items.len() > 128
            || self.history.items.len() > 64
            || self.popup_order.is_none()
            || self.inhibited.is_none()
            || (self.do_not_disturb && self.inhibited != Some(true))
            || self.history_storage.as_ref().is_none_or(|storage| {
                (storage.writable && !storage.ready)
                    || (storage.ready
                        && (self.history_count.is_none() || self.history_more.is_none()))
                    || (!storage.ready
                        && (self.history_count.is_some() || self.history_more.is_some()))
            })
            || ((self.do_not_disturb || self.inhibited == Some(true))
                && self
                    .popup_order
                    .as_ref()
                    .is_some_and(|order| !order.is_empty()))
        {
            return false;
        }
        let bounded = self
            .active
            .items
            .values()
            .chain(self.history.items.values())
            .all(|n| {
                let text_ok = |value: &str, max: usize| value.len() <= max && !value.contains('\0');
                text_ok(&n.app_name, 8192)
                    && text_ok(&n.summary, 8192)
                    && text_ok(&n.body, 8192)
                    && text_ok(n.icon.as_deref().unwrap_or_default(), 8192)
                    && n.desktop_entry.as_deref().is_none_or(|v| text_ok(v, 1024))
                    && n.image_path.as_deref().is_none_or(|v| text_ok(v, 4096))
                    && n.actions.items.len() <= 16
                    && n.actions.items.values().all(|a| text_ok(&a.label, 1024))
                    && n.default_action
                        .as_ref()
                        .is_none_or(|id| n.actions.items.contains_key(id))
                    && matches!(n.urgency.as_str(), "low" | "normal" | "critical")
                    && n.revision
                        .is_some_and(|revision| revision > 0 && timestamp_valid(revision))
                    && n.retained.is_some()
                    && n.paused.is_some()
                    && !(n.transient && n.retained == Some(true))
                    && !(n.paused == Some(true) && n.expires_ms.is_some())
                    && serde_json::to_vec(n).is_ok_and(|encoded| encoded.len() <= 128 * 1024)
            });
        if !bounded
            || serde_json::to_vec(&self.active).map_or(true, |encoded| encoded.len() > 512 * 1024)
            || serde_json::to_vec(&self.history).map_or(true, |encoded| encoded.len() > 256 * 1024)
        {
            return false;
        }
        serde_json::to_vec(&serde_json::json!({"t":"snap","topic":"notifications","seq":MAX_SAFE_INTEGER,"data":self}))
            .is_ok_and(|encoded| encoded.len() < 1_048_576)
    }
}

fn notification_urgency_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"string","enum":["low","normal","critical"]})
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OsdChannel {
    Volume,
    Brightness,
    Microphone,
    Capslock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OsdUnit {
    Linear,
    Perceptual,
    Fraction,
    Boolean,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OsdItem {
    /// Changes for repeated equal-valued requests; scoped to the daemon boot.
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub serial: u64,
    pub channel: OsdChannel,
    pub unit: OsdUnit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// Absolute same-host Unix milliseconds. Expired snapshots never replay an OSD.
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub expires_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OsdState {
    pub health: Health,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<OsdItem>,
}

impl AudioReadback {
    fn valid(&self) -> bool {
        [self.linear_volume, self.perceptual_volume]
            .into_iter()
            .flatten()
            .all(|value| value.is_finite() && value >= 0.0)
            && self
                .linear_volume
                .zip(self.perceptual_volume)
                .is_none_or(|(linear, perceptual)| {
                    (perceptual.powi(3) - linear).abs() <= 0.00001 * linear.max(1.0)
                })
    }
}

impl OsdItem {
    fn valid(&self) -> bool {
        self.serial > 0
            && timestamp_valid(self.serial)
            && timestamp_valid(self.expires_ms)
            && self
                .value
                .is_none_or(|value| value.is_finite() && value >= 0.0)
            && match (&self.channel, &self.unit) {
                (
                    OsdChannel::Volume | OsdChannel::Microphone,
                    OsdUnit::Linear | OsdUnit::Perceptual,
                ) => true,
                (OsdChannel::Brightness, OsdUnit::Fraction) => {
                    self.muted.is_none() && self.value.is_none_or(|value| value <= 1.0)
                }
                (OsdChannel::Capslock, OsdUnit::Boolean) => {
                    self.muted.is_none()
                        && self.value.is_none_or(|value| value == 0.0 || value == 1.0)
                }
                _ => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrayMenuEntry {
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// Child IDs into the same menu map, not nested entity arrays.
    pub children: Vec<EntityId>,
}
/// The item's StatusNotifierItem `ToolTip` text; `description` may be empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrayTooltip {
    pub title: String,
    pub description: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrayItem {
    pub title: String,
    /// N0317: empty strings when the item has no `ToolTip`; `title` stays the item's name.
    #[serde(default)]
    pub tooltip: TrayTooltip,
    pub visible: bool,
    pub item_is_menu: bool,
    pub attention: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Decoded pixmaps stay in a worker/cache. Never publish pixel arrays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_path: Option<String>,
    pub menu: Entities<TrayMenuEntry>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrayState {
    pub health: Health,
    pub items: Entities<TrayItem>,
}

impl TrayItem {
    fn valid_menu(&self) -> bool {
        if !self.menu.valid() {
            return false;
        }
        let mut children = std::collections::BTreeSet::new();
        if !self
            .menu
            .items
            .values()
            .all(|entry| entry.children.iter().all(|id| children.insert(id)))
        {
            return false;
        }
        for start in self.menu.items.keys() {
            let mut pending = vec![(start, Vec::new())];
            while let Some((id, mut ancestors)) = pending.pop() {
                if ancestors.len() >= 16 || ancestors.contains(&id) {
                    return false;
                }
                let Some(entry) = self.menu.items.get(id) else {
                    return false;
                };
                if entry
                    .children
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != entry.children.len()
                {
                    return false;
                }
                ancestors.push(id);
                pending.extend(
                    entry
                        .children
                        .iter()
                        .map(|child| (child, ancestors.clone())),
                );
            }
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WeatherHour {
    pub time: String,
    pub temperature: Option<f64>,
    pub wmo: Option<u16>,
    #[schemars(range(min = 0.0, max = 100.0))]
    pub rain: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WeatherDay {
    pub date: String,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub wmo: Option<u16>,
    #[schemars(range(min = 0.0, max = 100.0))]
    pub rain: Option<f64>,
    pub sunrise: Option<String>,
    pub sunset: Option<String>,
    pub uv: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WeatherCurrent {
    pub location: String,
    /// Resolved city coordinates, shared with the daemon photo source (N0057).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -90.0, max = 90.0))]
    pub latitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -180.0, max = 180.0))]
    pub longitude: Option<f64>,
    pub timezone: String,
    pub local_time: String,
    pub wmo: Option<u16>,
    pub description: String,
    /// Temperatures in degrees Celsius, wind in km/h, pressure in hPa.
    pub temperature: Option<f64>,
    pub feels_like: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    #[schemars(range(min = 0.0, max = 100.0))]
    pub humidity: Option<f64>,
    pub wind: Option<f64>,
    pub direction: Option<f64>,
    pub pressure: Option<f64>,
    pub aqi: Option<f64>,
    pub is_day: bool,
    pub hours: Entities<WeatherHour>,
    pub days: Entities<WeatherDay>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WeatherState {
    pub health: Health,
    /// A refresh was accepted and is running off the readiness path.
    #[serde(default)]
    pub refreshing: bool,
    /// Unix seconds, matching the existing helper's checked field.
    #[schemars(range(min = 0.0, max = 9007199254740991.0))]
    pub checked: Option<f64>,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<WeatherCurrent>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpdatesState {
    pub health: Health,
    /// A background refresh is running; callers need not wait for package mirrors.
    #[serde(default)]
    pub refreshing: bool,
    #[schemars(range(min = 0.0, max = 9007199254740991.0))]
    pub checked: Option<f64>,
    /// None means unknown, including a failed refresh; never treat as zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    pub text: String,
    /// At most 500 pending upgrades, parsed from the count worker's existing commands.
    #[serde(default)]
    #[schemars(extend("maxItems" = 500))]
    pub packages: Vec<UpdatePackage>,
    /// More package rows were returned than the bounded `packages` list can hold.
    #[serde(default)]
    pub truncated: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdatePackage {
    #[schemars(length(max = 256))]
    pub name: String,
    #[schemars(length(max = 128))]
    pub old: String,
    #[schemars(length(max = 128))]
    pub new: String,
    /// Package repository, or `aur` for the existing `paru/yay -Qua` source.
    #[schemars(length(max = 64))]
    pub repo: String,
}
impl UpdatePackage {
    pub fn valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() <= 256
            && self.old.len() <= 128
            && self.new.len() <= 128
            && self.repo.len() <= 64
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CalendarEvent {
    pub title: String,
    /// Unix seconds; day labels are interpreted in the configured local timezone.
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub start: u64,
    pub time: String,
    pub date: String,
    /// The local day, "YYYY-MM-DD".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_day: bool,
    /// The id to change or delete it by; only events added in Nacre have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}
/// Adds an event to Nacre's own calendar, or changes the one with `id`. No `time` means the whole day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CalendarSave {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
    pub day: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CalendarDelete {
    pub id: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CalendarState {
    pub health: Health,
    pub configured: bool,
    pub events: Entities<CalendarEvent>,
}

/// Existing dashboard-media enrichment result; not a new playback-control API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LyricLine {
    pub time: f64,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DashboardMediaState {
    pub health: Health,
    pub key: String,
    pub lines: Entities<LyricLine>,
    pub plain: String,
    pub palette: BTreeMap<String, String>,
    pub lyrics_message: String,
    pub cache_seconds: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemProcess {
    pub pid: u32,
    pub name: String,
    pub start: String,
    pub uid: u32,
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub memory: u64,
    pub cpu_seconds: f64,
    pub parent: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemDisk {
    pub path: String,
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub total: u64,
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub used: u64,
}
/// Physical memory in bytes; `used` excludes reclaimable cache (MemAvailable).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemMemory {
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub used: u64,
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub total: u64,
}
/// Busiest GPU. Each member is independently optional; omitted means unknown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemGpu {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub memory_used: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub memory_total: Option<u64>,
}
/// One interval rate in **bytes per second** (the `_bps` names are fixed by Bead B0024).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NetworkSample {
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub down_bps: u64,
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub up_bps: u64,
}
/// What the host card shows. Every member is independently optional; omitted means
/// unknown. Static for a subscription: clients count uptime from `boot_ms`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SystemHost {
    /// Login name of the daemon's user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 64))]
    pub user: Option<String>,
    /// `PRETTY_NAME` (else `NAME`) from os-release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub os: Option<String>,
    /// Product name of the running compositor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 32))]
    pub compositor: Option<String>,
    /// Kernel release, for example `6.12.1-arch1-1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub kernel: Option<String>,
    /// Seconds since boot when the subscription started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub uptime_s: Option<u64>,
    /// Boot time in Unix milliseconds; uptime now is `now - boot_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub boot_ms: Option<u64>,
}
/// Configure the caller's existing `dashboard.system` subscription; a repeated subscription,
/// unsubscribe or disconnect resets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SystemLease {
    /// Scan the process listing; while no subscription asks, `processes` stays empty.
    /// A field left out keeps its value (off after a new subscription).
    #[serde(default)]
    pub processes: Option<bool>,
    /// Sample the GPU (NVML, about 21 MiB while loaded); while no subscription asks, `gpu` is unknown.
    #[serde(default)]
    pub gpu: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DashboardSystemState {
    pub health: Health,
    /// Empty unless a subscription asked for it (`dashboard.system.configure`).
    pub processes: Entities<SystemProcess>,
    pub disks: Entities<SystemDisk>,
    /// Whole-machine busy share in [0,100] over the last sample interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 100.0))]
    pub cpu_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<SystemMemory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<SystemGpu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<SystemHost>,
    /// Oldest first, at most 32 samples; absent or empty means no sample yet.
    /// A time series, not entities: order is time, items have no identity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("maxItems" = 32))]
    pub network: Vec<NetworkSample>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlayerStatus {
    Playing,
    Paused,
    Stopped,
}
/// One MPRIS player. Text is display-only and bounded; unknown values are omitted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Player {
    #[schemars(length(max = 256))]
    pub identity: String,
    pub status: PlayerStatus,
    #[schemars(length(max = 512))]
    pub title: String,
    #[schemars(length(max = 512))]
    pub artist: String,
    #[schemars(length(max = 512))]
    pub album: String,
    /// Absolute path of a private cached copy; remote URLs never cross the protocol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 4096))]
    pub art_path: Option<String>,
    /// Position at `position_updated_ms`. While `playing`, clients extrapolate
    /// locally; the daemon republishes on seek, status and track changes only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub position_ms: Option<u64>,
    /// Unix milliseconds of the position reading; present exactly with `position_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub position_updated_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub length_ms: Option<u64>,
    pub can_control: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// MPRIS `DesktopEntry` as the player reports it: a desktop file basename
    /// without `.desktop` (N0323). Untrusted: resolve it against installed entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 255))]
    pub desktop_entry: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerState {
    pub health: Health,
    /// The player the daemon considers current; clients may let the user override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<EntityId>,
    pub players: Entities<Player>,
}

/// Payload alternatives embedded in the existing snap message, not a new frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "topic", content = "data")]
pub enum CoreSnapshot {
    #[serde(rename = "network")]
    Network(NetworkState),
    #[serde(rename = "vpn")]
    Vpn(VpnState),
    #[serde(rename = "bluetooth")]
    Bluetooth(BluetoothState),
    #[serde(rename = "bluetooth.pairing")]
    BluetoothPairing(BluetoothPairingState),
    #[serde(rename = "power.profiles")]
    PowerProfiles(PowerProfilesState),
    #[serde(rename = "battery")]
    Battery(BatteryState),
    #[serde(rename = "audio")]
    Audio(AudioState),
    #[serde(rename = "audio.peak")]
    AudioPeak(AudioPeakState),
    #[serde(rename = "audio.spectrum")]
    AudioSpectrum(AudioSpectrumState),
    #[serde(rename = "notifications")]
    Notifications(NotificationsState),
    #[serde(rename = "osd")]
    Osd(OsdState),
    #[serde(rename = "tray")]
    Tray(TrayState),
    #[serde(rename = "dashboard.weather")]
    Weather(Box<WeatherState>),
    #[serde(rename = "dashboard.updates")]
    Updates(UpdatesState),
    #[serde(rename = "dashboard.calendar")]
    Calendar(CalendarState),
    #[serde(rename = "dashboard.media")]
    Media(DashboardMediaState),
    #[serde(rename = "dashboard.system")]
    System(DashboardSystemState),
    #[serde(rename = "dashboard.player")]
    Player(PlayerState),
}

/// A canonical 8-4-4-4-12 hexadecimal UUID, as NetworkManager reports profile UUIDs.
pub fn uuid_valid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// A desktop file basename: one path component, no control characters.
pub fn desktop_entry_valid(value: &str) -> bool {
    (1..=255).contains(&value.len()) && !value.contains('/') && !value.chars().any(char::is_control)
}

impl CoreSnapshot {
    pub fn valid(&self) -> bool {
        match self {
            Self::Network(s) => {
                s.devices.valid()
                    && s.access_points.valid()
                    && s.connections.valid()
                    && s.primary_connection.as_ref().is_none_or(|id| {
                        s.connections
                            .items
                            .get(id)
                            .is_some_and(|connection| connection.active)
                    })
                    && s.access_points.items.values().all(|ap| {
                        ap.strength <= 100
                            && s.devices.items.contains_key(&ap.device)
                            && ap
                                .connection
                                .as_ref()
                                .is_none_or(|id| s.connections.items.contains_key(id))
                    })
            }
            Self::Vpn(s) => {
                s.connections.valid()
                    && s.connections.items.values().all(|c| {
                        matches!(c.kind.as_str(), "vpn" | "wireguard")
                            && c.name.chars().count() <= 128
                            && uuid_valid(&c.uuid)
                            && c.active
                                == matches!(
                                    c.state,
                                    VpnConnectionState::Connecting
                                        | VpnConnectionState::Connected
                                        | VpnConnectionState::Disconnecting
                                )
                    })
            }
            Self::Bluetooth(s) => {
                s.adapters.valid()
                    && s.devices.valid()
                    && s.devices.items.values().all(|d| {
                        s.adapters.items.contains_key(&d.adapter)
                            && d.battery.is_none_or(|b| b <= 100)
                            && d.rssi.is_none_or(|r| (-127..=20).contains(&r))
                    })
            }
            Self::BluetoothPairing(s) => s.prompt.as_ref().is_none_or(|p| {
                p.device.valid()
                    && p.name.len() <= 128
                    && (1..=300_000).contains(&p.timeout_ms)
                    && match (p.kind, &p.code) {
                        (PairingKind::Confirm | PairingKind::Display, Some(code)) => {
                            pairing_text_valid(code)
                        }
                        (PairingKind::Confirm | PairingKind::Display, None) => false,
                        (_, code) => code.is_none(),
                    }
            }),
            Self::PowerProfiles(s) => {
                s.profiles.valid()
                    && s.active
                        .as_ref()
                        .is_none_or(|id| s.profiles.items.contains_key(id))
            }
            Self::Battery(s) => {
                s.percentage.is_none_or(percent_valid) && s.state.is_none_or(|state| state <= 6)
            }
            Self::Audio(s) => {
                s.nodes.valid()
                    && s.default_output.as_ref().is_none_or(|id| {
                        s.nodes
                            .items
                            .get(id)
                            .is_some_and(|n| n.kind == AudioKind::Output)
                    })
                    && s.default_input.as_ref().is_none_or(|id| {
                        s.nodes
                            .items
                            .get(id)
                            .is_some_and(|n| n.kind == AudioKind::Input)
                    })
                    && s.nodes.items.values().all(|n| {
                        n.volume.is_finite()
                            && n.volume >= 0.0
                            && n.readback.as_ref().is_none_or(|readback| {
                                readback.valid()
                                    && (!n.ready
                                        || (readback
                                            .linear_volume
                                            .is_none_or(|value| value == n.volume)
                                            && readback.muted.is_none_or(|value| value == n.muted)))
                            })
                            && n.target.as_ref().is_none_or(|id| {
                                s.nodes.items.get(id).is_some_and(|target| {
                                    matches!(
                                        (&n.kind, &target.kind),
                                        (AudioKind::Playback, AudioKind::Output)
                                            | (AudioKind::Capture, AudioKind::Input)
                                    )
                                })
                            })
                    })
            }
            Self::AudioPeak(s) => s.level.is_finite() && (0.0..=1.0).contains(&s.level),
            Self::AudioSpectrum(s) => {
                use base64::Engine;
                [s.level, s.peak]
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    && s.bands.len() <= 88
                    && base64::engine::general_purpose::STANDARD
                        .decode(&s.bands)
                        .is_ok_and(|bytes| matches!(bytes.len(), 16 | 32 | 64))
                    && timestamp_valid(s.onset)
            }
            Self::Notifications(s) => {
                s.active.valid()
                    && s.history.valid()
                    && s.popup_order.as_ref().is_none_or(|order| {
                        order.len() <= 128
                            && order.iter().all(|id| s.active.items.contains_key(id))
                            && order
                                .iter()
                                .collect::<std::collections::BTreeSet<_>>()
                                .len()
                                == order.len()
                    })
                    && s.history_count.is_none_or(|count| {
                        timestamp_valid(count)
                            && count
                                >= (s.history.items.len()
                                    + s.active
                                        .items
                                        .values()
                                        .filter(|notice| !notice.transient)
                                        .count()) as u64
                    })
                    && s.active
                        .items
                        .values()
                        .chain(s.history.items.values())
                        .all(|n| {
                            timestamp_valid(n.created_ms)
                                && n.timeout_ms.is_none_or(timestamp_valid)
                                && n.remaining_ms.is_none_or(timestamp_valid)
                                && n.revision.is_none_or(|revision| {
                                    revision > 0 && timestamp_valid(revision)
                                })
                                && n.expires_ms.is_none_or(timestamp_valid)
                                && n.actions.valid()
                                && n.image_path
                                    .as_ref()
                                    .is_none_or(|p| p.starts_with('/') && !p.contains('\0'))
                        })
            }
            Self::Osd(s) => s.current.as_ref().is_none_or(OsdItem::valid),
            Self::Tray(s) => {
                s.items.valid()
                    && s.items.items.values().all(|item| {
                        item.valid_menu()
                            && item
                                .icon_path
                                .as_ref()
                                .is_none_or(|p| p.starts_with('/') && !p.contains('\0'))
                            && item.menu.items.values().all(|e| {
                                e.children.iter().all(|id| item.menu.items.contains_key(id))
                            })
                    })
            }
            Self::Weather(s) => {
                s.checked.is_none_or(timestamp_seconds_valid)
                    && s.current.as_ref().is_none_or(|c| {
                        c.latitude
                            .is_none_or(|n| n.is_finite() && (-90.0..=90.0).contains(&n))
                            && c.longitude
                                .is_none_or(|n| n.is_finite() && (-180.0..=180.0).contains(&n))
                            && c.hours.valid()
                            && c.days.valid()
                            && c.hours.items.len() <= 24
                            && c.days.items.len() <= 10
                            && [
                                c.temperature,
                                c.feels_like,
                                c.high,
                                c.low,
                                c.humidity,
                                c.wind,
                                c.direction,
                                c.pressure,
                                c.aqi,
                            ]
                            .into_iter()
                            .flatten()
                            .all(f64::is_finite)
                            && c.humidity.is_none_or(percent_valid)
                            && c.hours.items.values().all(|h| {
                                h.temperature.is_none_or(f64::is_finite)
                                    && h.rain.is_none_or(percent_valid)
                            })
                            && c.days.items.values().all(|d| {
                                d.high.is_none_or(f64::is_finite)
                                    && d.low.is_none_or(f64::is_finite)
                                    && d.rain.is_none_or(percent_valid)
                                    && d.uv.is_none_or(f64::is_finite)
                            })
                    })
            }
            Self::Updates(s) => {
                s.checked.is_none_or(timestamp_seconds_valid)
                    && s.packages.len() <= 500
                    && s.packages.iter().all(UpdatePackage::valid)
                    && (!s.truncated || s.packages.len() == 500)
            }
            Self::Calendar(s) => {
                s.events.valid() && s.events.items.values().all(|e| timestamp_valid(e.start))
            }
            Self::Media(s) => {
                s.lines.valid()
                    && s.lines
                        .items
                        .values()
                        .all(|l| l.time.is_finite() && l.time >= 0.0)
            }
            Self::System(s) => {
                s.processes.valid()
                    && s.disks.valid()
                    && s.processes.items.values().all(|p| {
                        p.cpu_seconds.is_finite()
                            && p.cpu_seconds >= 0.0
                            && timestamp_valid(p.memory)
                    })
                    && s.disks
                        .items
                        .values()
                        .all(|d| timestamp_valid(d.total) && d.used <= d.total)
                    && s.cpu_percent.is_none_or(percent_valid)
                    && s.memory.as_ref().is_none_or(|m| {
                        m.total > 0 && timestamp_valid(m.total) && m.used <= m.total
                    })
                    && s.gpu.as_ref().is_none_or(|g| {
                        g.percent.is_none_or(percent_valid)
                            && g.memory_total.is_none_or(|t| t > 0 && timestamp_valid(t))
                            && g.memory_used.is_none_or(|u| {
                                timestamp_valid(u) && g.memory_total.is_none_or(|t| u <= t)
                            })
                    })
                    && s.host.as_ref().is_none_or(|h| {
                        let text = |v: &Option<String>, max: usize| {
                            v.as_deref().is_none_or(|t| {
                                (1..=max).contains(&t.chars().count())
                                    && !t.chars().any(char::is_control)
                            })
                        };
                        text(&h.user, 64)
                            && text(&h.os, 128)
                            && text(&h.kernel, 128)
                            && h.uptime_s.is_none_or(timestamp_valid)
                            && h.boot_ms.is_none_or(timestamp_valid)
                    })
                    && s.network.len() <= 32
                    && s.network
                        .iter()
                        .all(|n| timestamp_valid(n.down_bps) && timestamp_valid(n.up_bps))
            }
            Self::Player(s) => {
                s.players.valid()
                    && s.active
                        .as_ref()
                        .is_none_or(|id| s.players.items.contains_key(id))
                    && s.players.items.values().all(|p| {
                        let text = |value: &str, limit| value.chars().count() <= limit;
                        text(&p.identity, 256)
                            && text(&p.title, 512)
                            && text(&p.artist, 512)
                            && text(&p.album, 512)
                            && p.desktop_entry.as_deref().is_none_or(desktop_entry_valid)
                            && p.art_path.as_ref().is_none_or(|path| {
                                path.starts_with('/')
                                    && path.len() <= 4096
                                    && !path.contains(['\0', '\n'])
                                    && !path.contains("://")
                            })
                            && p.position_ms.is_some() == p.position_updated_ms.is_some()
                            && p.position_ms.is_none_or(timestamp_valid)
                            && p.position_updated_ms.is_none_or(timestamp_valid)
                            && p.length_ms.is_none_or(|l| l > 0 && timestamp_valid(l))
                            && p.position_ms
                                .zip(p.length_ms)
                                .is_none_or(|(position, length)| position <= length)
                            && (p.can_control
                                || !(p.can_play_pause
                                    || p.can_next
                                    || p.can_previous
                                    || p.can_seek))
                    })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerTarget {
    pub player: EntityId,
}
/// Absolute seek on the player's current track; the daemon refuses it unless the
/// topic reports `can_seek` and a known length, and clamps nothing silently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerSeek {
    pub player: EntityId,
    #[schemars(range(min = 0, max = 9007199254740991_u64))]
    pub position_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WifiPower {
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum NetworkTarget {
    AccessPoint(EntityId),
    Connection(EntityId),
    /// N0042: join a hidden network; `id` is the SSID text (1..32 bytes), not an entity ID.
    HiddenSsid(#[schemars(length(min = 1, max = 128))] String),
}
/// Security for a hidden SSID with a secret; access points derive it from their flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WifiSecurity {
    Open,
    WpaPsk,
    Sae,
}
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NetworkConnect {
    pub device: EntityId,
    pub target: NetworkTarget,
    /// N0042: sent once, handed to NetworkManager and never stored, echoed or logged.
    /// Valid for `access_point` and `hidden_ssid` targets only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub secret: Option<String>,
    /// Only for `hidden_ssid`; defaults to `wpa_psk` with a secret, otherwise `open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<WifiSecurity>,
}
impl std::fmt::Debug for NetworkConnect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkConnect")
            .field("device", &self.device)
            .field("target", &self.target)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .field("security", &self.security)
            .finish()
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionTarget {
    pub connection: EntityId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceTarget {
    pub device: EntityId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothPower {
    pub adapter: EntityId,
    pub powered: bool,
}
/// N0051: mark one device trusted (it may reconnect without asking) or not. BlueZ `Trusted`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BluetoothTrusted {
    pub device: EntityId,
    pub trusted: bool,
}
/// N0047: start or stop discovery on one adapter. A started discovery stops by itself after a
/// fixed time, so a UI that goes away never leaves the radio scanning.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothDiscovery {
    pub adapter: EntityId,
    pub discovering: bool,
}
/// N0045: the answer to the current pairing prompt. `pin` (kind `pin`, 1..16 printable ASCII
/// characters) and `passkey` (kind `passkey`, 0..999999) are secrets: used once, never
/// stored, echoed or logged. `accept:false` rejects and carries neither.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BluetoothPairRespond {
    pub device: EntityId,
    pub accept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 16))]
    pub pin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 999999))]
    pub passkey: Option<u32>,
}
impl std::fmt::Debug for BluetoothPairRespond {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BluetoothPairRespond")
            .field("device", &self.device)
            .field("accept", &self.accept)
            .field("pin", &self.pin.as_ref().map(|_| "<redacted>"))
            .field("passkey", &self.passkey.map(|_| "<redacted>"))
            .finish()
    }
}
/// Printable ASCII, 1..16 bytes: PIN codes and displayed codes.
pub fn pairing_text_valid(text: &str) -> bool {
    (1..=16).contains(&text.len()) && text.bytes().all(|c| (0x20..=0x7e).contains(&c))
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileTarget {
    pub profile: EntityId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioTarget {
    pub node: EntityId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioVolume {
    pub node: EntityId,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub volume: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioMute {
    pub node: EntityId,
    pub muted: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioRoute {
    pub stream: EntityId,
    pub target: EntityId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refresh {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationDnd {
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationDismiss {
    pub id: EntityId,
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub revision: u64,
    #[serde(default)]
    pub forget: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationClearScope {
    History,
    Retained,
    Popups,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationClear {
    pub scope: NotificationClearScope,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationActionCall {
    pub id: EntityId,
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub revision: u64,
    pub action: EntityId,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationHover {
    pub id: EntityId,
    #[schemars(range(min = 1, max = 9007199254740991_u64))]
    pub revision: u64,
    pub hovered: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationInhibited {
    pub inhibited: bool,
}

/// Reserved method payloads embedded in call.m / call.p. No backend is registered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "m", content = "p")]
pub enum CoreCall {
    #[serde(rename = "audio.spectrum.configure")]
    SpectrumConfigure(SpectrumLease),
    #[serde(rename = "dashboard.system.configure")]
    SystemConfigure(SystemLease),
    #[serde(rename = "notifications.set_dnd")]
    NotificationDnd(NotificationDnd),
    #[serde(rename = "notifications.dismiss")]
    NotificationDismiss(NotificationDismiss),
    #[serde(rename = "notifications.clear")]
    NotificationClear(NotificationClear),
    #[serde(rename = "notifications.invoke_action")]
    NotificationAction(NotificationActionCall),
    #[serde(rename = "notifications.set_hover")]
    NotificationHover(NotificationHover),
    #[serde(rename = "notifications.set_inhibited")]
    NotificationInhibited(NotificationInhibited),
    #[serde(rename = "network.set_wifi")]
    WifiPower(WifiPower),
    #[serde(rename = "network.connect")]
    NetworkConnect(NetworkConnect),
    #[serde(rename = "network.disconnect")]
    NetworkDisconnect(DeviceTarget),
    #[serde(rename = "network.forget")]
    NetworkForget(ConnectionTarget),
    #[serde(rename = "vpn.connect")]
    VpnConnect(ConnectionTarget),
    #[serde(rename = "vpn.disconnect")]
    VpnDisconnect(ConnectionTarget),
    /// N0061: ask NetworkManager to rescan on one Wi-Fi device; the reply follows the scan.
    #[serde(rename = "network.scan")]
    NetworkScan(DeviceTarget),
    #[serde(rename = "bluetooth.set_power")]
    BluetoothPower(BluetoothPower),
    #[serde(rename = "bluetooth.set_discovery")]
    BluetoothDiscovery(BluetoothDiscovery),
    #[serde(rename = "bluetooth.connect")]
    BluetoothConnect(DeviceTarget),
    #[serde(rename = "bluetooth.disconnect")]
    BluetoothDisconnect(DeviceTarget),
    #[serde(rename = "bluetooth.set_trusted")]
    BluetoothTrusted(BluetoothTrusted),
    /// Remove a device and its pairing from its adapter.
    #[serde(rename = "bluetooth.forget")]
    BluetoothForget(DeviceTarget),
    #[serde(rename = "bluetooth.pair")]
    BluetoothPair(DeviceTarget),
    #[serde(rename = "bluetooth.pair.respond")]
    BluetoothPairRespond(BluetoothPairRespond),
    #[serde(rename = "bluetooth.pair.cancel")]
    BluetoothPairCancel(DeviceTarget),
    #[serde(rename = "power.set_profile")]
    PowerProfile(ProfileTarget),
    #[serde(rename = "audio.set_default")]
    AudioDefault(AudioTarget),
    #[serde(rename = "audio.set_volume")]
    AudioVolume(AudioVolume),
    #[serde(rename = "audio.set_mute")]
    AudioMute(AudioMute),
    #[serde(rename = "audio.route")]
    AudioRoute(AudioRoute),
    #[serde(rename = "dashboard.weather.refresh")]
    WeatherRefresh(Refresh),
    #[serde(rename = "dashboard.updates.refresh")]
    UpdatesRefresh(Refresh),
    #[serde(rename = "dashboard.calendar.refresh")]
    CalendarRefresh(Refresh),
    #[serde(rename = "dashboard.calendar.save")]
    CalendarSave(CalendarSave),
    #[serde(rename = "dashboard.calendar.delete")]
    CalendarDelete(CalendarDelete),
    #[serde(rename = "player.play_pause")]
    PlayerPlayPause(PlayerTarget),
    #[serde(rename = "player.next")]
    PlayerNext(PlayerTarget),
    #[serde(rename = "player.previous")]
    PlayerPrevious(PlayerTarget),
    #[serde(rename = "player.seek")]
    PlayerSeek(PlayerSeek),
}

impl CoreCall {
    pub fn valid(&self) -> bool {
        match self {
            Self::SpectrumConfigure(p) => (1..=60).contains(&p.rate_hz),
            Self::WifiPower(_)
            | Self::SystemConfigure(_)
            | Self::NotificationDnd(_)
            | Self::NotificationClear(_)
            | Self::NotificationInhibited(_)
            | Self::WeatherRefresh(_)
            | Self::UpdatesRefresh(_)
            | Self::CalendarRefresh(_) => true,
            Self::CalendarSave(p) => {
                (1..=720).contains(&p.title.len())
                    && p.day.len() == 10
                    && p.time.as_ref().is_none_or(|time| time.len() == 5)
                    && p.id.as_ref().is_none_or(|id| (1..=256).contains(&id.len()))
            }
            Self::CalendarDelete(p) => (1..=256).contains(&p.id.len()),
            Self::NetworkConnect(p) => {
                let secret_ok = p.secret.as_ref().is_none_or(|secret| {
                    (1..=128).contains(&secret.len())
                        && !secret.contains('\0')
                        && matches!(
                            p.target,
                            NetworkTarget::AccessPoint(_) | NetworkTarget::HiddenSsid(_)
                        )
                });
                p.device.valid()
                    && secret_ok
                    && (p.security.is_none() || matches!(p.target, NetworkTarget::HiddenSsid(_)))
                    && match &p.target {
                        NetworkTarget::AccessPoint(id) | NetworkTarget::Connection(id) => {
                            id.valid()
                        }
                        NetworkTarget::HiddenSsid(ssid) => {
                            (1..=32).contains(&ssid.len()) && !ssid.contains('\0')
                        }
                    }
            }
            Self::NetworkForget(p) | Self::VpnConnect(p) | Self::VpnDisconnect(p) => {
                p.connection.valid()
            }
            Self::NetworkDisconnect(p)
            | Self::NetworkScan(p)
            | Self::BluetoothConnect(p)
            | Self::BluetoothDisconnect(p)
            | Self::BluetoothForget(p)
            | Self::BluetoothPair(p)
            | Self::BluetoothPairCancel(p) => p.device.valid(),
            Self::BluetoothPairRespond(p) => {
                p.device.valid()
                    && p.pin.as_deref().is_none_or(pairing_text_valid)
                    && p.passkey.is_none_or(|k| k <= 999_999)
                    && (p.accept || (p.pin.is_none() && p.passkey.is_none()))
                    && (p.pin.is_none() || p.passkey.is_none())
            }
            Self::BluetoothPower(p) => p.adapter.valid(),
            Self::BluetoothTrusted(p) => p.device.valid(),
            Self::BluetoothDiscovery(p) => p.adapter.valid(),
            Self::PowerProfile(p) => p.profile.valid(),
            Self::AudioDefault(p) => p.node.valid(),
            Self::AudioVolume(p) => {
                p.node.valid() && p.volume.is_finite() && (0.0..=1.0).contains(&p.volume)
            }
            Self::AudioMute(p) => p.node.valid(),
            Self::AudioRoute(p) => p.stream.valid() && p.target.valid(),
            Self::PlayerPlayPause(p) | Self::PlayerNext(p) | Self::PlayerPrevious(p) => {
                p.player.valid()
            }
            Self::PlayerSeek(p) => p.player.valid() && timestamp_valid(p.position_ms),
            Self::NotificationDismiss(p) => {
                p.id.valid() && timestamp_valid(p.revision) && p.revision > 0
            }
            Self::NotificationAction(p) => {
                p.id.valid() && p.action.valid() && timestamp_valid(p.revision) && p.revision > 0
            }
            Self::NotificationHover(p) => {
                p.id.valid() && timestamp_valid(p.revision) && p.revision > 0
            }
        }
    }
}

/// Success means the backend acknowledged the operation; topic state is authoritative.
/// No optimistic UI mutation and no automatic replay after a lost reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoreResult {
    pub changed: bool,
}

pub fn timestamp_valid(value: u64) -> bool {
    value <= MAX_SAFE_INTEGER
}
fn timestamp_seconds_valid(value: f64) -> bool {
    value.is_finite() && (0.0..=MAX_SAFE_INTEGER as f64).contains(&value)
}
fn percent_valid(value: f64) -> bool {
    value.is_finite() && (0.0..=100.0).contains(&value)
}
