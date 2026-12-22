//! N0414: the time zone follows travel. At daemon start and ten seconds after each change of the
//! `network` topic's primary connection, one check asks GeoClue for a precise fix and, failing
//! that, the network's country (one zone.tab row only). A zone picked by hand in Settings sticks
//! on the network it was picked on. Nothing about the location is stored or logged.
use super::*;
use crate::{device_location, weather};
use serde::{Deserialize, Serialize};
use std::{future::Future, path::Path};

pub(super) const DEBOUNCE: Duration = Duration::from_secs(10);
const MANUAL: &str = "timezone-manual.json";
const COUNTRY_URL: &str = "https://ipinfo.io/country";
const SETTING: &str = "timezoneFromCountry";

/// The only thing stored: the zone picked in Settings and the network it was picked on.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Manual {
    zone: String,
    connection: Option<String>,
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Source {
    Device,
    Country,
    None,
    SkippedVpn,
    SkippedManual,
    Off,
}
impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Country => "country",
            Self::None => "none",
            Self::SkippedVpn => "skipped-vpn",
            Self::SkippedManual => "skipped-manual",
            Self::Off => "off",
        }
    }
}

/// The primary connection's profile name (NetworkManager's connection id; the topic's entity
/// ids change with every daemon start).
pub(super) fn primary(hub: &Shared) -> Option<String> {
    let network = hub.borrow().snapshot("network")?;
    let id = network["primary_connection"].as_str()?;
    network["connections"]["items"][id]["name"]
        .as_str()
        .map(str::to_owned)
}
/// Off until the settings store has loaded, so a lookup never runs against a stored "off".
fn country_allowed(hub: &Shared) -> bool {
    hub.borrow()
        .snapshot("settings.store.desktop")
        .filter(|store| store["error"].is_null())
        .is_some_and(|store| store["data"][SETTING].as_bool().unwrap_or(true))
}
fn vpn_active(hub: &Shared, route: &str) -> bool {
    let up = hub.borrow().snapshot("vpn").is_some_and(|vpn| {
        vpn["connections"]["items"]
            .as_object()
            .is_some_and(|items| items.values().any(|c| c["active"] == true))
    });
    // /proc/net/route: Iface Destination Gateway Flags RefCnt Use Metric Mask ...
    let default = route
        .lines()
        .skip(1)
        .map(|row| row.split_whitespace().collect::<Vec<_>>())
        .filter(|f| f.len() > 7 && f[1] == "00000000" && f[7] == "00000000")
        .min_by_key(|f| f[6].parse::<u64>().unwrap_or(u64::MAX));
    up || default.is_some_and(|f| f[0].starts_with("tun") || f[0].starts_with("wg"))
}
fn manual(state_dir: &Path) -> Option<Manual> {
    serde_json::from_slice(&std::fs::read(state_dir.join(MANUAL)).ok()?).ok()
}
/// A zone chosen in Settings: remember it with the network it was chosen on.
pub(super) fn remember(hub: &Shared, state_dir: &Path, zone: &str) {
    let manual = Manual {
        zone: zone.to_owned(),
        connection: primary(hub),
    };
    let write = || -> Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let tmp = state_dir.join(format!("{MANUAL}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(&manual)?)?;
        std::fs::rename(tmp, state_dir.join(MANUAL))?;
        Ok(())
    };
    if write().is_err() {
        tracing::warn!("Cannot remember the chosen time zone");
    }
}

pub(super) struct Env<'a> {
    pub state_dir: &'a Path,
    pub zone_tab: &'a str,
    /// tzdata's links: an alias (Asia/Calcutta) is the zone it names (Asia/Kolkata).
    pub links: &'a str,
    pub route: &'a str,
}
async fn choose<D, C>(
    hub: &Shared,
    env: &Env<'_>,
    device: impl FnOnce() -> D,
    country: impl FnOnce() -> C,
) -> (Source, Option<String>)
where
    D: Future<Output = Option<String>>,
    C: Future<Output = Option<String>>,
{
    if manual(env.state_dir).is_some_and(|m| m.connection == primary(hub)) {
        return (Source::SkippedManual, None);
    }
    if let Some(zone) = device().await {
        return (Source::Device, Some(zone));
    }
    if !country_allowed(hub) {
        return (Source::Off, None);
    }
    if vpn_active(hub, env.route) {
        return (Source::SkippedVpn, None);
    }
    match country()
        .await
        .and_then(|code| device_location::single_zone(env.zone_tab, &code))
    {
        Some(zone) => (Source::Country, Some(zone)),
        None => (Source::None, None),
    }
}
/// One check. Never prompts and never retries: a refusal ends the attempt with one log line.
pub(super) async fn check<D, C>(
    hub: &Shared,
    connection: &Connection,
    env: &Env<'_>,
    device: impl FnOnce() -> D,
    country: impl FnOnce() -> C,
) where
    D: Future<Output = Option<String>>,
    C: Future<Output = Option<String>>,
{
    let Some(current) = refresh(hub, connection).await else {
        return;
    };
    let (source, zone) = choose(hub, env, device, country).await;
    let mut result = current.timezone.clone();
    let same = |zone: &String| {
        device_location::same_zone(env.zone_tab, env.links, zone, &current.timezone)
    };
    if let Some(zone) = zone.filter(|zone| !same(zone) && zone_valid(zone)) {
        let set = connection
            .call_method(
                Some(DEST),
                PATH,
                Some(DEST),
                "SetTimezone",
                &(zone.as_str(), false),
            )
            .await;
        match set {
            Ok(_) => {
                result = zone;
                refresh(hub, connection).await;
            }
            Err(error) => {
                tracing::warn!(error = %map_error(&error).message, "Automatic time zone refused")
            }
        }
    }
    tracing::info!(source = source.name(), zone = %result, "Automatic time zone");
}
/// Run `check` in the background unless the previous one is still running (then `false`: the
/// caller tries again later). GeoClue and the country request must not hold up the time topic.
pub(super) fn spawn_single(
    running: &mut Option<tokio::task::JoinHandle<()>>,
    check: impl Future<Output = ()> + 'static,
) -> bool {
    if running.as_ref().is_some_and(|task| !task.is_finished()) {
        return false;
    }
    *running = Some(tokio::task::spawn_local(check));
    true
}
/// The daemon's check: GeoClue, then one HTTPS request for the country code.
pub(super) async fn check_live(hub: &Shared, connection: &Connection, state_dir: &Path) {
    let zone_tab = device_location::zone_table().unwrap_or_default();
    let links = device_location::zone_links();
    let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let env = Env {
        state_dir,
        zone_tab: &zone_tab,
        links: &links,
        route: &route,
    };
    let country = || async {
        let text = crate::process::offload(|| weather::fetch_text(COUNTRY_URL).ok())
            .await
            .ok()??;
        let code = text.trim();
        (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| code.to_owned())
    };
    check(hub, connection, &env, device_location::device_zone, country).await;
}
