//! Short-lived GeoClue fixes; no coordinates are persisted.
//! The offline resolver uses zone.tab representative points and zone-derived
//! labels because this crate has no safe GWeather Rust binding. This can differ
//! from GWeather's nearest populated-city choice while retaining boundary checks.
use crate::{i18n::tr, Result};
use futures_lite::StreamExt;
use serde_json::{json, Value};
use std::{collections::BTreeSet, time::Duration};

pub fn validate_fix(fix: &Value, now: f64) -> Result<Value> {
    let latitude = fix["latitude"].as_f64().ok_or("Invalid device location")?;
    let longitude = fix["longitude"].as_f64().ok_or("Invalid device location")?;
    let accuracy = fix["accuracy"].as_f64().ok_or("Invalid device location")?;
    let timestamp = fix["timestamp"].as_f64().ok_or("Invalid device location")?;
    if !latitude.is_finite()
        || !longitude.is_finite()
        || !accuracy.is_finite()
        || !timestamp.is_finite()
    {
        return Err(tr(
            "helper.device-location.invalid-device-location",
            "Invalid device location",
        )
        .into());
    }
    if !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
        || !(0.0..=5000.0).contains(&accuracy)
    {
        return Err(tr(
            "helper.device-location.device-location-is-too-imprecise",
            "Device location is too imprecise",
        )
        .into());
    }
    if !(-60.0..=300.0).contains(&(now - timestamp)) {
        return Err(tr(
            "helper.device-location.device-location-is-stale",
            "Device location is stale",
        )
        .into());
    }
    if fix["description"]
        .as_str()
        .unwrap_or("")
        .to_lowercase()
        .contains("geoip")
    {
        return Err(tr(
            "helper.device-location.ip-only-location-is-not-trusted",
            "IP-only location is not trusted",
        )
        .into());
    }
    Ok(fix.clone())
}

/// zone.tab's `±DDMM[SS]` latitude or `±DDDMM[SS]` longitude, told apart by length.
fn coordinate(text: &str) -> Option<f64> {
    let (sign, body) = text.split_at(1);
    if !matches!(sign, "+" | "-") || !body.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (degrees, seconds) = match body.len() {
        4 => (2, false),
        5 => (3, false),
        6 => (2, true),
        7 => (3, true),
        _ => return None,
    };
    let minutes = body.get(degrees..degrees + 2)?.parse::<f64>().ok()?;
    let seconds = if seconds {
        body.get(degrees + 2..)?.parse::<f64>().ok()?
    } else {
        0.0
    };
    let value = body[..degrees].parse::<f64>().ok()? + minutes / 60.0 + seconds / 3600.0;
    Some(if sign == "-" { -value } else { value })
}
fn coordinates(text: &str) -> Option<(f64, f64)> {
    let split = text
        .char_indices()
        .skip(1)
        .find(|(_, character)| *character == '+' || *character == '-')?
        .0;
    Some((coordinate(&text[..split])?, coordinate(&text[split..])?))
}
const ZONE_TAB: &str = "/usr/share/zoneinfo/zone.tab";
/// zone.tab rows as `(country, (latitude, longitude), zone)`.
fn zone_rows(content: &str) -> impl Iterator<Item = (&str, (f64, f64), &str)> {
    content
        .lines()
        .filter(|row| !row.starts_with('#'))
        .filter_map(|row| {
            let mut fields = row.split('\t');
            let (country, point, zone) = (fields.next()?, fields.next()?, fields.next()?);
            Some((country, coordinates(point)?, zone))
        })
}
/// The zone's representative point in zone.tab; `None` for zones it does not list.
pub(crate) fn zone_point(content: &str, zone: &str) -> Option<(f64, f64)> {
    zone_rows(content)
        .find(|row| row.2 == zone)
        .map(|row| row.1)
}
/// The country's zone when zone.tab lists exactly one for it.
pub(crate) fn single_zone(content: &str, country: &str) -> Option<String> {
    let mut rows = zone_rows(content).filter(|row| row.0 == country);
    let first = rows.next()?;
    rows.next().is_none().then(|| first.2.to_owned())
}
pub(crate) fn zone_table() -> Result<String> {
    Ok(std::fs::read_to_string(ZONE_TAB)?)
}
/// tzdata's compiled source; its `L zone alias` rows are the links (the `backward` file).
pub(crate) fn zone_links() -> String {
    std::fs::read_to_string("/usr/share/zoneinfo/tzdata.zi").unwrap_or_default()
}
/// A zone by its zone.tab name: an alias is the zone it links to (Asia/Calcutta is Asia/Kolkata).
/// A zone zone.tab lists keeps its name, even when tzdata links it to another zone with the same
/// clock since 1970 (Europe/Oslo to Europe/Berlin).
pub(crate) fn canonical_zone<'a>(zone_tab: &str, links: &'a str, zone: &'a str) -> &'a str {
    // Without zone.tab a link cannot tell an alias from a listed zone: keep the name.
    if zone_tab.is_empty() {
        return zone;
    }
    if zone_rows(zone_tab).any(|row| row.2 == zone) {
        return zone;
    }
    links
        .lines()
        .find_map(|row| match row.split_whitespace().collect::<Vec<_>>()[..] {
            ["L", target, alias] if alias == zone => Some(target),
            _ => None,
        })
        .unwrap_or(zone)
}
pub(crate) fn same_zone(zone_tab: &str, links: &str, a: &str, b: &str) -> bool {
    a == b || canonical_zone(zone_tab, links, a) == canonical_zone(zone_tab, links, b)
}
fn nearest_zone(latitude: f64, longitude: f64) -> Result<String> {
    let content = zone_table()?;
    let mut nearest: Option<(f64, &str)> = None;
    for (_, (lat, lon), zone) in zone_rows(&content) {
        let dx = (lon - longitude) * latitude.to_radians().cos();
        let dy = lat - latitude;
        let distance = dx * dx + dy * dy;
        if nearest.is_none_or(|(best, _)| distance < best) {
            nearest = Some((distance, zone));
        }
    }
    let (_, zone) = nearest.ok_or("No reliable local timezone")?;
    Ok(zone.to_owned())
}
fn zone_for_fix_with(
    fix: &Value,
    now: f64,
    mut lookup: impl FnMut(f64, f64) -> Result<String>,
) -> Result<Value> {
    validate_fix(fix, now)?;
    let lat = fix["latitude"].as_f64().ok_or("Invalid device location")?;
    let lon = fix["longitude"].as_f64().ok_or("Invalid device location")?;
    let radius = fix["accuracy"].as_f64().unwrap_or(0.0).max(5000.0);
    let dlat = radius / 111000.0;
    let dlon = dlat / lat.to_radians().cos().abs().max(0.1);
    let mut zones = BTreeSet::new();
    for (north, east) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let y = (lat + north * dlat).clamp(-90.0, 90.0);
        let x = (lon + east * dlon + 180.0).rem_euclid(360.0) - 180.0;
        zones.insert(lookup(y, x)?);
    }
    if zones.len() != 1 {
        return Err("Location is near an uncertain timezone boundary".into());
    }
    let timezone = zones.into_iter().next().unwrap();
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err("No reliable local timezone".into());
    }
    Ok(
        json!({"timezone":timezone,"city":timezone.rsplit('/').next().unwrap_or(""),"accuracyMeters":fix["accuracy"].as_f64().unwrap_or(0.0).round(),"source":"Device location (GeoClue)"}),
    )
}
fn zone_for_fix(fix: &Value) -> Result<Value> {
    zone_for_fix_with(fix, chrono::Utc::now().timestamp() as f64, nearest_zone)
}
/// The zone of a trusted GeoClue fix, or `None`. Nothing about the fix is kept or returned.
pub(crate) async fn device_zone() -> Option<String> {
    let found = tokio::time::timeout(Duration::from_secs(13), detect_async()).await;
    Some(found.ok()?.ok()?["timezone"].as_str()?.to_owned())
}
async fn detect_async() -> Result<Value> {
    use zbus::{zvariant::OwnedObjectPath, Connection, Proxy};
    let connection = Connection::system().await?;
    let manager = Proxy::new(
        &connection,
        "org.freedesktop.GeoClue2",
        "/org/freedesktop/GeoClue2/Manager",
        "org.freedesktop.GeoClue2.Manager",
    )
    .await?;
    let client: OwnedObjectPath = manager.call("CreateClient", &()).await?;
    let proxy = Proxy::new(
        &connection,
        "org.freedesktop.GeoClue2",
        client.clone(),
        "org.freedesktop.GeoClue2.Client",
    )
    .await?;
    proxy.set_property("DesktopId", "nacre-timezone").await?;
    proxy.set_property("RequestedAccuracyLevel", 5u32).await?;
    let mut updates = proxy.receive_signal("LocationUpdated").await?;
    let _: () = proxy.call("Start", &()).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut location: Option<OwnedObjectPath> = None;
    loop {
        let path: OwnedObjectPath = proxy.get_property("Location").await?;
        if path.as_str() != "/" {
            location = Some(path);
            break;
        }
        if tokio::time::timeout_at(deadline, updates.next())
            .await
            .is_err()
        {
            break;
        }
    }
    let result = if let Some(path) = location {
        let place = Proxy::new(
            &connection,
            "org.freedesktop.GeoClue2",
            path,
            "org.freedesktop.GeoClue2.Location",
        )
        .await?;
        let latitude: f64 = place.get_property("Latitude").await?;
        let longitude: f64 = place.get_property("Longitude").await?;
        let accuracy: f64 = place.get_property("Accuracy").await?;
        let (seconds, micros): (u64, u64) = place.get_property("Timestamp").await?;
        let description: String = place.get_property("Description").await?;
        zone_for_fix(
            &json!({"latitude":latitude,"longitude":longitude,"accuracy":accuracy,"timestamp":seconds as f64+micros as f64/1_000_000.0,"description":description}),
        )
    } else {
        Err("No fresh, accurate device location available".into())
    };
    let _: std::result::Result<(), _> = proxy.call("Stop", &()).await;
    result
}

pub fn run(args: &[String]) -> Result<i32> {
    if let [operation, body] = args {
        if operation == "validate_fix" {
            let input: Value = serde_json::from_str(body)?;
            let fix = input["args"]
                .as_array()
                .and_then(|v| v.first())
                .ok_or("Invalid device location")?;
            let now = input["kwargs"]["now"]
                .as_f64()
                .unwrap_or_else(|| chrono::Utc::now().timestamp() as f64);
            match validate_fix(fix, now) {
                Ok(value) => println!("{}", crate::json::encode(&value)?),
                Err(error) => {
                    println!(
                        "{}",
                        crate::json::encode(
                            &json!({"error":error.to_string(),"type":"ValueError"})
                        )?
                    );
                    return Ok(1);
                }
            }
            return Ok(0);
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(13), detect_async()).await })
    {
        Ok(Ok(value)) => {
            println!("{}", crate::json::encode(&value)?);
            Ok(0)
        }
        _ => {
            let message = tr(
                "helper.device-location.no-trustworthy-device-location-available",
                "No trustworthy device location available",
            );
            println!("{}", crate::json::encode(&json!({"error":message}))?);
            Ok(1)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fix_is_checked_without_persisting_coordinates() {
        let fix = json!({"latitude":59.0,"longitude":10.0,"accuracy":100.0,"timestamp":1000.0});
        assert!(validate_fix(&fix, 1000.0).is_ok());
        assert_eq!(
            validate_fix(&fix, 2000.0).unwrap_err().to_string(),
            "Device location is stale"
        );
        assert!(validate_fix(
            &json!({"latitude":100,"longitude":10,"accuracy":100,"timestamp":1000}),
            1000.0
        )
        .is_err());
        assert!(validate_fix(&json!({"latitude":59,"longitude":10,"accuracy":100,"timestamp":1000,"description":"GeoIP"}),1000.0).is_err());
    }
    #[test]
    fn offline_mapping_requires_all_uncertainty_samples_to_agree() {
        let fix = json!({"latitude":29.76,"longitude":-95.37,"accuracy":200,"timestamp":1000});
        let exact = zone_for_fix_with(&fix, 1000.0, |_, _| Ok("America/Chicago".into())).unwrap();
        assert_eq!(exact["timezone"], "America/Chicago");
        let boundary = zone_for_fix_with(&fix, 1000.0, |latitude, _| {
            Ok((if latitude < 29.78 {
                "America/Chicago"
            } else {
                "America/New_York"
            })
            .to_owned())
        });
        assert!(boundary.is_err());
    }
    #[test]
    fn offline_zone_table_resolves_its_representative_point() {
        assert_eq!(coordinate("+415100"), Some(41.85));
        assert_eq!(coordinate("-0648"), Some(-6.8));
        assert_eq!(coordinate("+03917"), Some(39.0 + 17.0 / 60.0));
        assert_eq!(coordinate("-0873900"), Some(-87.65));
        assert_eq!(coordinates("+415100-0873900"), Some((41.85, -87.65)));
        assert!((coordinate("-335200").unwrap() + 33.8666666667).abs() < 1e-9);
        assert_eq!(nearest_zone(41.85, -87.65).unwrap(), "America/Chicago");
    }
    const TAB: &str = "# comment\nTZ\t-0648+03917\tAfrica/Dar_es_Salaam\nUS\t+404251-0740023\tAmerica/New_York\nUS\t+415100-0873900\tAmerica/Chicago\n";
    #[test]
    fn a_country_maps_to_a_zone_only_when_it_has_exactly_one() {
        assert_eq!(
            single_zone(TAB, "TZ").as_deref(),
            Some("Africa/Dar_es_Salaam")
        );
        assert_eq!(single_zone(TAB, "US"), None);
        assert_eq!(single_zone(TAB, "XX"), None);
        let (lat, lon) = zone_point(TAB, "Africa/Dar_es_Salaam").unwrap();
        assert!((lat + 6.8).abs() < 0.01 && (lon - 39.28).abs() < 0.01);
        assert_eq!(zone_point(TAB, "UTC"), None);
    }
    #[test]
    fn an_alias_is_the_zone_it_links_to_unless_zone_tab_lists_it() {
        let tab = format!("{TAB}IN\t+2232+08822\tAsia/Kolkata\nNO\t+5955+01045\tEurope/Oslo\n");
        let links = "# tzdata.zi\nZ Asia/Kolkata 5:53:28 - LMT 1854\nL Asia/Kolkata Asia/Calcutta\nL Europe/Berlin Europe/Oslo\n";
        assert_eq!(canonical_zone(&tab, links, "Asia/Calcutta"), "Asia/Kolkata");
        assert_eq!(canonical_zone(&tab, links, "Asia/Kolkata"), "Asia/Kolkata");
        assert!(same_zone(&tab, links, "Asia/Calcutta", "Asia/Kolkata"));
        // Norway keeps its own zone: tzdata links it to Berlin only for their shared clock.
        assert!(!same_zone(&tab, links, "Europe/Oslo", "Europe/Berlin"));
        assert_eq!(canonical_zone(&tab, links, "Etc/Unknown"), "Etc/Unknown");
        assert!(same_zone(&tab, "", "UTC", "UTC"));
    }
    #[test]
    fn without_zone_tab_no_zone_takes_another_name() {
        // An unreadable zone.tab must not turn Oslo into Berlin: the zones compare as named.
        let links = "L Europe/Berlin Europe/Oslo\n";
        assert_eq!(canonical_zone("", links, "Europe/Oslo"), "Europe/Oslo");
        assert!(!same_zone("", links, "Europe/Oslo", "Europe/Berlin"));
    }
}
