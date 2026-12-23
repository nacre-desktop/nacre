//! UPower and power-profiles-daemon readback topics.
use super::{
    behaviours::{signals, PROFILE_SERVICES},
    hub::Shared,
};
use crate::Result;
use nacre_protocol::core_services::{
    BatteryState, CoreSnapshot, Entities, EntityId, Health, PowerProfile, PowerProfilesState,
    ProfileHold,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock, PoisonError,
    },
    time::{Duration, Instant},
};
use zbus::zvariant::OwnedValue;

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const DISPLAY: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const BATTERY: &str = "battery";
const PROFILES: &str = "power.profiles";
/// The kernel's power-supply class; a parameter everywhere so tests read fixtures, not the host.
pub(super) const POWER_SUPPLY: &str = "/sys/class/power_supply";

/// What the kernel says: whether a `type=Mains` supply is online, and (only while plugged, or `usb`)
/// the laptop batteries' statuses.
#[derive(Debug)]
struct Kernel {
    plugged: bool,
    status: Vec<String>,
    /// While a USB supply is online and no Mains one is: the laptop batteries' summed energy (or
    /// charge), which `usb_charging` compares across reads.
    usb: Option<u64>,
}

/// UPower's `OnBattery` and device `State`, corrected by the kernel (owner 2026-12-10: a wedged ACPI EC
/// left a phantom UCSI charger online and the battery's status stale both ways). The ACPI mains supply
/// decides plugged (a USB one only by `usb_charging`); the battery's status only refines it while
/// plugged. No kernel facts (no mains supply, a failed or late read) keep UPower's values.
fn correct(
    kernel: Option<&Kernel>,
    on_battery: Option<bool>,
    state: Option<u32>,
) -> (Option<bool>, Option<u32>) {
    let Some(kernel) = kernel else {
        return (on_battery, state);
    };
    if !kernel.plugged {
        // Unplugged: discharging whatever the battery says; UPower's empty and pending discharge stay,
        // and so does its unknown (a 0 % transient that must not become a critical-battery sample).
        return (
            Some(true),
            Some(state.filter(|s| matches!(s, 0 | 3 | 6)).unwrap_or(2)),
        );
    }
    let state = if kernel.status.iter().any(|s| s == "Charging") {
        Some(1)
    } else if kernel.status.iter().any(|s| s == "Full") {
        Some(4)
    } else if kernel.status.is_empty() || matches!(state, Some(4 | 5)) {
        state // no laptop battery (a desktop) or no readable status; or UPower's own plugged state
    } else {
        Some(5) // plugged, not charging: "Not charging", or a stale "Discharging"
    };
    (Some(false), state)
}

/// The kernel's power-supply facts, read on an offload thread through `read_firmware_file` (`online`
/// and `status` are ACPI _PSR and _BST, which block uninterruptibly on a wedged EC). `type` is static
/// in the power-supply core (no driver call), so the plan is read directly. A child may take up to
/// `LAST_KNOWN` to answer: callers stop waiting at `READ_TIMEOUT`, and a late answer becomes the last
/// known one.
fn read_kernel(root: &Path) -> Option<Kernel> {
    let read = |path: PathBuf| crate::process::read_firmware_file(&path, LAST_KNOWN);
    let (mut mains, mut usb, mut batteries) = (vec![], vec![], vec![]);
    for entry in std::fs::read_dir(root).ok()?.flatten().take(64) {
        match std::fs::read_to_string(entry.path().join("type"))
            .unwrap_or_default()
            .trim()
        {
            "Mains" => mains.push(entry.path()),
            "Battery" => batteries.push(entry.path()),
            kind if kind.starts_with("USB") => usb.push(entry.path()),
            _ => {}
        }
    }
    if mains.is_empty() {
        return None; // USB-C-only laptops and desktops without a mains supply keep UPower's word
    }
    let mut plugged = false;
    for supply in &mains {
        plugged |= read(supply.join("online"))? == "1";
    }
    // `online` 2 is a programmable (PPS) source.
    let on_usb = !plugged
        && usb
            .iter()
            .any(|supply| matches!(read(supply.join("online")).as_deref(), Some("1" | "2")));
    let (mut status, mut energy) = (vec![], on_usb.then_some(0));
    for battery in batteries.iter().filter(|_| plugged || on_usb) {
        // A peripheral's battery (a mouse, a headset) is not the laptop's.
        if read(battery.join("scope")).as_deref() != Some("Device") {
            status.extend(read(battery.join("status")));
            if let Some(sum) = energy {
                energy = read(battery.join("energy_now"))
                    .or_else(|| read(battery.join("charge_now")))
                    .and_then(|now| now.parse::<u64>().ok())
                    .map(|now| sum + now);
            }
        }
    }
    Some(Kernel {
        plugged,
        status,
        usb: energy,
    })
}

/// A USB supply online with no Mains one is a USB-C charger the ACPI AC adapter doesn't cover (a
/// barrel-jack laptop), or a wedged EC's phantom UCSI source (owner 2026-12-10) whose battery status
/// may be stale either way. Only the battery's energy can't be faked, and only across reads: plugged
/// once it rose since the previous read, unplugged once it fell, the last direction while it holds,
/// and unplugged (the Mains rule) before it has moved.
fn usb_charging(previous: Option<&Kernel>, mut kernel: Kernel) -> Kernel {
    let before = previous.and_then(|previous| Some((previous.usb?, previous.plugged)));
    if let (Some(now), Some((energy, plugged))) = (kernel.usb, before) {
        kernel.plugged = if now == energy { plugged } else { now > energy };
    }
    kernel
}

/// On battery (Some(true)) or AC (Some(false)) right now, for `nacre-helper idle-sleep`: no laptop
/// battery is AC, otherwise the Mains supply decides as in `read_kernel`; anything else is None,
/// including a USB supply online with no Mains one (one read can't see the energy move).
// shortcut: a laptop without a Mains supply (USB-C only), or on a USB-C charger its Mains supply
// doesn't cover, reads None and never sleeps on a split timer; ask UPower's OnBattery here if one
// needs it.
pub fn on_battery_now(root: &Path) -> Option<bool> {
    let laptop_battery = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .take(64)
        .any(|entry| {
            std::fs::read_to_string(entry.path().join("type"))
                .is_ok_and(|kind| kind.trim() == "Battery")
                && crate::process::read_firmware_file(&entry.path().join("scope"), LAST_KNOWN)
                    .as_deref()
                    != Some("Device")
        });
    if !laptop_battery {
        return Some(false);
    }
    read_kernel(root)
        .filter(|kernel| kernel.usb.is_none())
        .map(|kernel| !kernel.plugged)
}

const READ_TIMEOUT: Duration = Duration::from_millis(500);
const LAST_KNOWN: Duration = Duration::from_secs(60);

/// The daemon's one reader of `/sys/class/power_supply`, shared by the battery topic, the automatic
/// power profiles and the battery alerts: one read in flight at a time, and a caller waits at most
/// `READ_TIMEOUT` for it. A stuck or late read falls back to the last read under `LAST_KNOWN` old,
/// then to UPower's values.
#[derive(Clone)]
pub struct PowerSupply(Arc<Reader>);
struct Reader {
    root: PathBuf,
    busy: AtomicBool,
    /// When the latest read finished, and what it found.
    last: Mutex<Option<(Instant, Option<Kernel>)>>,
    done: tokio::sync::Notify,
    reads: AtomicUsize,
}

impl PowerSupply {
    pub(super) fn new(root: impl Into<PathBuf>) -> Self {
        Self(Arc::new(Reader {
            root: root.into(),
            busy: AtomicBool::new(false),
            last: Mutex::new(None),
            done: tokio::sync::Notify::new(),
            reads: AtomicUsize::new(0),
        }))
    }
    pub(super) fn system() -> Self {
        static SYSTEM: OnceLock<PowerSupply> = OnceLock::new();
        SYSTEM.get_or_init(|| Self::new(POWER_SUPPLY)).clone()
    }
    pub(super) async fn truth(
        &self,
        on_battery: Option<bool>,
        state: Option<u32>,
    ) -> (Option<bool>, Option<u32>) {
        let asked = Instant::now();
        let mut done = std::pin::pin!(self.0.done.notified());
        done.as_mut().enable();
        if !self.0.busy.swap(true, Ordering::AcqRel) {
            self.0.reads.fetch_add(1, Ordering::Relaxed);
            let reader = self.0.clone();
            tokio::spawn(async move {
                let root = reader.root.clone();
                let kernel = crate::process::offload(move || read_kernel(&root))
                    .await
                    .ok()
                    .flatten();
                let mut last = reader.last.lock().unwrap_or_else(PoisonError::into_inner);
                let previous = last.as_ref().and_then(|(_, kernel)| kernel.as_ref());
                let kernel = kernel.map(|kernel| usb_charging(previous, kernel));
                *last = Some((Instant::now(), kernel));
                drop(last);
                reader.busy.store(false, Ordering::Release);
                reader.done.notify_waiters();
            });
        }
        let _ = tokio::time::timeout(READ_TIMEOUT, done).await;
        // A fresh read, or else the last one (a stuck read finishes late) while it is under a minute old.
        match &*self.0.last.lock().unwrap_or_else(PoisonError::into_inner) {
            Some((at, kernel)) if *at >= asked || at.elapsed() <= LAST_KNOWN => {
                correct(kernel.as_ref(), on_battery, state)
            }
            _ => (on_battery, state),
        }
    }
}

/// A fake `/sys/class/power_supply` for tests: (entry, [(file, text)]).
#[cfg(test)]
pub(super) fn fake_power_supply(entries: &[(&str, &[(&str, &str)])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, files) in entries {
        std::fs::create_dir(dir.path().join(name)).unwrap();
        for (file, text) in *files {
            std::fs::write(dir.path().join(name).join(file), format!("{text}\n")).unwrap();
        }
    }
    dir
}

fn unavailable_health() -> Health {
    Health {
        available: false,
        stale: false,
        error: None,
    }
}
fn empty_battery() -> BatteryState {
    BatteryState {
        health: unavailable_health(),
        percentage: None,
        charging: None,
        state: None,
        time_to_empty_seconds: None,
        time_to_full_seconds: None,
        on_battery: None,
    }
}
/// A battery that could not be read (before the first read, UPower gone, a percentage out of range): an
/// error, so readers can tell it from a machine without a battery, which is `empty_battery`.
fn unread_battery() -> BatteryState {
    let mut state = empty_battery();
    state.health.error = Some(nacre_protocol::Failure::new(
        nacre_protocol::ErrorCode::Unavailable,
        "battery state was not read",
        true,
    ));
    state
}
fn empty_profiles() -> PowerProfilesState {
    PowerProfilesState {
        health: unavailable_health(),
        active: None,
        profiles: Entities {
            items: BTreeMap::new(),
            order: vec![],
        },
        degraded: None,
        holds: vec![],
    }
}

pub fn initial(hub: &Shared) -> Result<()> {
    hub.borrow_mut()
        .publish(BATTERY, serde_json::to_value(unread_battery())?)?;
    hub.borrow_mut()
        .publish(PROFILES, serde_json::to_value(empty_profiles())?)?;
    Ok(())
}

async fn timed<T>(future: impl std::future::Future<Output = zbus::Result<T>>) -> Option<T> {
    tokio::time::timeout(Duration::from_secs(2), future)
        .await
        .ok()?
        .ok()
}

/// One `GetAll` per interface instead of a round trip per property.
async fn all_properties(
    system: &zbus::Connection,
    destination: &str,
    path: &str,
    interface: &str,
) -> HashMap<String, OwnedValue> {
    let proxy = async {
        zbus::fdo::PropertiesProxy::builder(system)
            .destination(destination.to_owned())?
            .path(path.to_owned())?
            .build()
            .await
    };
    let Some(proxy) = timed(proxy).await else {
        return HashMap::new();
    };
    let Ok(interface) = zbus::names::InterfaceName::try_from(interface) else {
        return HashMap::new();
    };
    timed(async { proxy.get_all(interface).await.map_err(zbus::Error::from) })
        .await
        .unwrap_or_default()
}

fn take<T: TryFrom<OwnedValue>>(
    properties: &mut HashMap<String, OwnedValue>,
    key: &str,
) -> Option<T> {
    properties
        .remove(key)
        .and_then(|value| T::try_from(value).ok())
}

async fn battery(system: &zbus::Connection, power: &PowerSupply) -> BatteryState {
    let (mut device, mut root) = tokio::join!(
        all_properties(system, UPOWER, DISPLAY, "org.freedesktop.UPower.Device"),
        all_properties(system, UPOWER, UPOWER_PATH, UPOWER),
    );
    if device.is_empty() {
        return unread_battery();
    }
    let present: Option<bool> = take(&mut device, "IsPresent");
    let kind: Option<u32> = take(&mut device, "Type");
    let percentage: Option<f64> = take(&mut device, "Percentage");
    let empty: Option<i64> = take(&mut device, "TimeToEmpty");
    let full: Option<i64> = take(&mut device, "TimeToFull");
    let (on_battery, state) = power
        .truth(take(&mut root, "OnBattery"), take(&mut device, "State"))
        .await;
    let charging = match state {
        Some(1) => Some(true),
        Some(2..=4) => Some(false),
        _ => None,
    };
    let mut result = empty_battery();
    if present != Some(true) || kind != Some(2) {
        return result;
    }
    result.health.available =
        percentage.is_some_and(|p| p.is_finite() && (0.0..=100.0).contains(&p));
    if !result.health.available {
        result.health.error = unread_battery().health.error;
    }
    result.percentage =
        percentage.filter(|value| value.is_finite() && (0.0..=100.0).contains(value));
    result.charging = charging;
    result.state = state.filter(|&s| s <= 6);
    result.time_to_empty_seconds = empty.filter(|&v| v > 0).map(|v| v as u64);
    result.time_to_full_seconds = full.filter(|&v| v > 0).map(|v| v as u64);
    result.on_battery = on_battery;
    result
}

async fn profiles(system: &zbus::Connection) -> PowerProfilesState {
    for (name, path) in PROFILE_SERVICES {
        let mut properties = all_properties(system, name, path, name).await;
        if properties.is_empty() {
            continue;
        }
        let active: Option<String> = take(&mut properties, "ActiveProfile");
        let available: Option<Vec<HashMap<String, OwnedValue>>> = take(&mut properties, "Profiles");
        let degraded: Option<String> = take(&mut properties, "PerformanceDegraded");
        let holds: Option<Vec<HashMap<String, OwnedValue>>> =
            take(&mut properties, "ActiveProfileHolds");
        let Some(active) = active.filter(|a| EntityId(a.clone()).valid()) else {
            continue;
        };
        let Some(profiles) = available else { continue };
        let mut state = empty_profiles();
        for item in profiles.into_iter().take(2048) {
            let mut item = item;
            let Some(value) = item.remove("Profile") else {
                continue;
            };
            let Ok(id) = String::try_from(value) else {
                continue;
            };
            if !EntityId(id.clone()).valid()
                || state.profiles.items.contains_key(&EntityId(id.clone()))
            {
                continue;
            }
            let description = item
                .remove("Name")
                .and_then(|value| String::try_from(value).ok())
                .unwrap_or_else(|| id.clone());
            state.profiles.order.push(EntityId(id.clone()));
            state.profiles.items.insert(
                EntityId(id),
                PowerProfile {
                    name: description,
                    available: true,
                    reason: None,
                },
            );
        }
        if !state.profiles.items.contains_key(&EntityId(active.clone())) {
            continue;
        }
        state.active = Some(EntityId(active));
        state.degraded = degraded;
        state.holds = holds
            .unwrap_or_default()
            .into_iter()
            .take(128)
            .filter_map(|mut hold| {
                let application_id = String::try_from(hold.remove("ApplicationId")?).ok()?;
                let reason = String::try_from(hold.remove("Reason")?).ok()?;
                let profile = String::try_from(hold.remove("Profile")?).ok()?;
                if application_id.len() > 256 || reason.len() > 512 || profile.len() > 128 {
                    return None;
                }
                Some(ProfileHold {
                    profile,
                    reason,
                    application_id,
                })
            })
            .collect();
        state.health.available = true;
        return state;
    }
    empty_profiles()
}

fn publish(hub: &Shared, b: BatteryState, p: PowerProfilesState) -> Result<()> {
    debug_assert!(CoreSnapshot::Battery(b.clone()).valid());
    debug_assert!(CoreSnapshot::PowerProfiles(p.clone()).valid());
    hub.borrow_mut()
        .publish(BATTERY, serde_json::to_value(b)?)?;
    hub.borrow_mut()
        .publish(PROFILES, serde_json::to_value(p)?)?;
    Ok(())
}

async fn run_connection(hub: Shared, system: zbus::Connection, power: PowerSupply) -> Result<()> {
    let mut events = tokio::time::timeout(
        Duration::from_secs(3),
        signals(
            &system,
            &[UPOWER, PROFILE_SERVICES[0].0, PROFILE_SERVICES[1].0],
            None,
            None,
        ),
    )
    .await??;
    hub.borrow_mut().service("system-power", "running", 0)?;
    loop {
        let (b, p) = tokio::join!(battery(&system, &power), profiles(&system));
        publish(&hub, b, p)?;
        match futures_util::StreamExt::next(&mut events).await {
            Some(_) => {}
            None => return Err("Power D-Bus signal stream ended".into()),
        }
    }
}

pub async fn run(hub: Shared) -> Result<()> {
    loop {
        let system =
            match tokio::time::timeout(Duration::from_secs(3), zbus::Connection::system()).await {
                Ok(Ok(connection)) => connection,
                _ => {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };
        let result = run_connection(hub.clone(), system, PowerSupply::system()).await;
        if result.is_ok() {
            return Ok(());
        }
        initial(&hub)?;
        hub.borrow_mut().service("system-power", "starting", 0)?;
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Before the first read the battery is unknown (an error), which the bar draws as "?"; only a
    /// DisplayDevice that says there is none comes without an error, and the bar hides the module for it.
    #[test]
    fn the_battery_is_unknown_until_it_is_read() {
        let hub = Hub::new("power-initial".into(), false, Duration::from_millis(1)).shared();
        initial(&hub).unwrap();
        let health = hub.borrow().snapshot(BATTERY).unwrap()["health"].clone();
        assert_eq!(health["available"], false);
        assert_eq!(health["error"]["code"], "unavailable");
        assert!(empty_battery().health.error.is_none());
    }
    use crate::daemon::hub::Hub;
    use std::{
        io::{BufRead, BufReader},
        path::Path,
        process::{Child, Command, Stdio},
        sync::{Arc, Mutex},
    };
    use tokio::task::LocalSet;

    struct PrivateBus(Child, String);
    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn private_bus(dir: &Path) -> PrivateBus {
        let mut child = Command::new("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--print-address",
                &format!("--address=unix:path={}", dir.join("bus").display()),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        PrivateBus(child, address.trim().to_owned())
    }
    type BatteryData = Arc<Mutex<(bool, u32, f64, i64, i64, bool)>>;
    #[derive(Clone)]
    struct BatteryFake(BatteryData);
    #[zbus::interface(name = "org.freedesktop.UPower.Device")]
    impl BatteryFake {
        #[zbus(property)]
        fn is_present(&self) -> bool {
            self.0.lock().unwrap().0
        }
        #[zbus(property, name = "Type")]
        fn kind(&self) -> u32 {
            2
        }
        #[zbus(property)]
        fn state(&self) -> u32 {
            self.0.lock().unwrap().1
        }
        #[zbus(property)]
        fn percentage(&self) -> f64 {
            self.0.lock().unwrap().2
        }
        #[zbus(property)]
        fn time_to_empty(&self) -> i64 {
            self.0.lock().unwrap().3
        }
        #[zbus(property)]
        fn time_to_full(&self) -> i64 {
            self.0.lock().unwrap().4
        }
    }
    struct UPowerFake(BatteryData);
    #[zbus::interface(name = "org.freedesktop.UPower")]
    impl UPowerFake {
        #[zbus(property)]
        fn on_battery(&self) -> bool {
            self.0.lock().unwrap().5
        }
    }
    struct ProfilesFake(Arc<Mutex<(String, String, String)>>);
    #[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
    impl ProfilesFake {
        #[zbus(property)]
        fn active_profile(&self) -> String {
            self.0.lock().unwrap().0.clone()
        }
        #[zbus(property)]
        fn profiles(&self) -> Vec<HashMap<String, OwnedValue>> {
            ["power-saver", "balanced", "performance"]
                .into_iter()
                .map(|name| {
                    [(
                        "Profile".to_owned(),
                        OwnedValue::try_from(zbus::zvariant::Value::new(name)).unwrap(),
                    )]
                    .into_iter()
                    .collect()
                })
                .collect()
        }
        #[zbus(property)]
        fn performance_degraded(&self) -> String {
            self.0.lock().unwrap().1.clone()
        }
        #[zbus(property)]
        fn active_profile_holds(&self) -> Vec<HashMap<String, OwnedValue>> {
            let (profile, reason, app) = self.0.lock().unwrap().clone();
            if app.is_empty() {
                return vec![];
            }
            let hold = [
                (
                    "Profile".into(),
                    OwnedValue::try_from(zbus::zvariant::Value::new(profile)).unwrap(),
                ),
                (
                    "Reason".into(),
                    OwnedValue::try_from(zbus::zvariant::Value::new(reason)).unwrap(),
                ),
                (
                    "ApplicationId".into(),
                    OwnedValue::try_from(zbus::zvariant::Value::new(app)).unwrap(),
                ),
            ]
            .into_iter()
            .collect::<HashMap<_, _>>();
            vec![hold]
        }
    }
    async fn wait_snapshot(
        hub: &Shared,
        healthy: bool,
        percentage: Option<f64>,
        active: Option<&str>,
    ) {
        for _ in 0..200 {
            let b = hub.borrow().snapshot(BATTERY).unwrap();
            let p = hub.borrow().snapshot(PROFILES).unwrap();
            if b["health"]["available"] == healthy
                && b["percentage"].as_f64() == percentage
                && p["health"]["available"] == healthy
                && p["active"].as_str() == active
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("power state did not reach expected snapshot");
    }

    type Entry = (&'static str, &'static [(&'static str, &'static str)]);
    const AC_ON: Entry = ("AC0", &[("type", "Mains"), ("online", "1")]);
    const AC_OFF: Entry = ("AC0", &[("type", "Mains"), ("online", "0")]);
    /// The stale UCSI source on the owner's laptop: online, "Charging", 0 V, no port partner.
    const UCSI: Entry = (
        "ucsi-source-psy-USBC000:001",
        &[("type", "USB"), ("online", "1"), ("status", "Charging")],
    );
    const DISCHARGING: Entry = ("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
    const CHARGING: Entry = ("BAT0", &[("type", "Battery"), ("status", "Charging")]);
    const FULL: Entry = ("BAT0", &[("type", "Battery"), ("status", "Full")]);

    async fn truth(
        entries: &[Entry],
        on_battery: Option<bool>,
        state: Option<u32>,
    ) -> (Option<bool>, Option<u32>) {
        let dir = fake_power_supply(entries);
        PowerSupply::new(dir.path()).truth(on_battery, state).await
    }

    /// A FIFO for a power-supply file: reading it blocks, as _PSR or _BST do with a wedged EC.
    fn stuck(path: &Path) {
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
    }
    /// Feeds a blocked reader of the FIFO; never blocks itself (no reader: nothing happens).
    fn release(path: &Path, text: &str) {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let fifo = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(path);
        if let Ok(mut fifo) = fifo {
            let _ = fifo.write_all(text.as_bytes());
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_mains_supply_decides_plugged_and_the_battery_only_refines_it() {
        // (A) unplugged: AC0 offline, the phantom UCSI online, BAT0 discharging; UPower says AC, full.
        let a = [AC_OFF, UCSI, DISCHARGING];
        assert_eq!(truth(&a, Some(false), Some(4)).await, (Some(true), Some(2)));
        // (B) plugged: AC0 online, BAT0 still "Discharging" while it charges; UPower says on battery.
        let b = [AC_ON, UCSI, DISCHARGING];
        assert_eq!(truth(&b, Some(true), Some(2)).await, (Some(false), Some(5)));
        // Real AC with a full battery, and real charging (even if UPower lags).
        assert_eq!(
            truth(&[AC_ON, FULL], Some(false), Some(4)).await,
            (Some(false), Some(4))
        );
        assert_eq!(
            truth(&[AC_ON, CHARGING], Some(true), Some(2)).await,
            (Some(false), Some(1))
        );
        // Plugged and not charging while UPower is already in a plugged state (full, pending charge): it stays.
        assert_eq!(
            truth(&b, Some(false), Some(4)).await,
            (Some(false), Some(4))
        );
        // Unplugged keeps UPower's empty state.
        assert_eq!(truth(&a, Some(true), Some(3)).await, (Some(true), Some(3)));
        // A USB-C-only laptop (no Mains supply): UPower stands.
        assert_eq!(
            truth(&[UCSI, DISCHARGING], Some(false), Some(4)).await,
            (Some(false), Some(4))
        );
        // A desktop without a battery, and a discharging mouse: plugged, UPower's state stays.
        assert_eq!(
            truth(&[AC_ON], Some(false), None).await,
            (Some(false), None)
        );
        let mouse: Entry = (
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(
            truth(&[AC_ON, mouse], Some(false), Some(4)).await,
            (Some(false), Some(4))
        );
        // Read failures keep UPower: a missing root, a Mains supply whose `online` vanished or can't be read.
        let missing = PowerSupply::new("/nonexistent/power_supply");
        assert_eq!(
            missing.truth(Some(false), Some(4)).await,
            (Some(false), Some(4))
        );
        let flaky = fake_power_supply(&[AC_OFF, DISCHARGING]);
        std::fs::remove_file(flaky.path().join("AC0/online")).unwrap();
        let read = PowerSupply::new(flaky.path())
            .truth(Some(false), Some(4))
            .await;
        assert_eq!(read, (Some(false), Some(4)));
        std::fs::create_dir(flaky.path().join("AC0/online")).unwrap();
        let read = PowerSupply::new(flaky.path())
            .truth(Some(false), Some(4))
            .await;
        assert_eq!(read, (Some(false), Some(4)));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_usb_charger_is_plugged_only_while_the_battery_energy_rises() {
        // A barrel-jack laptop on a USB-C charger: AC0 (_PSR covers only the barrel) offline, the UCSI
        // source online, BAT0 charging; UPower says on battery.
        let usb_c = fake_power_supply(&[
            AC_OFF,
            UCSI,
            (
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("status", "Charging"),
                    ("energy_now", "4000000"),
                ],
            ),
        ]);
        let energy = usb_c.path().join("BAT0/energy_now");
        let power = PowerSupply::new(usb_c.path());
        // Before the energy has moved, the Mains rule stands.
        let (on_battery, charging) = ((Some(true), Some(2)), (Some(false), Some(1)));
        assert_eq!(power.truth(Some(true), Some(2)).await, on_battery);
        std::fs::write(&energy, "4100000\n").unwrap();
        assert_eq!(power.truth(Some(true), Some(2)).await, charging);
        // Holding still keeps the last direction.
        assert_eq!(power.truth(Some(true), Some(2)).await, charging);
        // Falling is on battery, even while the status still says "Charging" and UPower says AC.
        std::fs::write(&energy, "4050000\n").unwrap();
        assert_eq!(power.truth(Some(false), Some(1)).await, on_battery);
        // The phantom UCSI source (a wedged EC) with a falling battery stays on battery.
        let phantom = fake_power_supply(&[
            AC_OFF,
            UCSI,
            (
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("status", "Discharging"),
                    ("charge_now", "3000000"),
                ],
            ),
        ]);
        let power = PowerSupply::new(phantom.path());
        assert_eq!(power.truth(Some(false), Some(4)).await, on_battery);
        std::fs::write(phantom.path().join("BAT0/charge_now"), "2990000\n").unwrap();
        assert_eq!(power.truth(Some(false), Some(4)).await, on_battery);
    }

    #[test]
    fn a_stuck_power_supply_read_never_holds_up_the_daemon() {
        let dir = fake_power_supply(&[("AC0", &[("type", "Mains")]), DISCHARGING]);
        let online = dir.path().join("AC0/online");
        stuck(&online);
        let power = PowerSupply::new(dir.path());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            // The read is stuck: callers get UPower's values within the timeout, and no second read starts.
            for _ in 0..2 {
                let asked = Instant::now();
                assert_eq!(
                    power.truth(Some(false), Some(4)).await,
                    (Some(false), Some(4))
                );
                assert!(asked.elapsed() < Duration::from_secs(2));
            }
            assert_eq!(power.0.reads.load(Ordering::Relaxed), 1);
            // It finishes late ("unplugged"); while the next read is stuck again, that is the last known.
            release(&online, "0\n");
            for _ in 0..500 {
                if !power.0.busy.load(Ordering::Acquire) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                !power.0.busy.load(Ordering::Acquire),
                "the released read did not finish"
            );
            assert_eq!(
                power.truth(Some(false), Some(4)).await,
                (Some(true), Some(2))
            );
            assert_eq!(power.0.reads.load(Ordering::Relaxed), 2);
        });
        // Shutdown doesn't wait for the child still stuck on the FIFO.
        let stopped = Instant::now();
        drop(runtime);
        assert!(stopped.elapsed() < Duration::from_secs(1));
        release(&online, "1\n");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn private_bus_power_topics_start_unavailable_then_follow_properties_changed() {
        let dir = tempfile::tempdir().unwrap();
        let bus = private_bus(dir.path());
        let hub = Hub::new("power-test".into(), false, Duration::from_millis(1)).shared();
        initial(&hub).unwrap();
        assert_eq!(
            hub.borrow().snapshot(BATTERY).unwrap()["health"]["available"],
            false
        );
        assert_eq!(
            hub.borrow().snapshot(PROFILES).unwrap()["health"]["available"],
            false
        );
        let service_name = PROFILE_SERVICES[0].0;
        let state = Arc::new(Mutex::new((true, 2, 56.0, 7200, 1800, true)));
        let profile_state = Arc::new(Mutex::new((
            "balanced".to_owned(),
            "".to_owned(),
            "".to_owned(),
        )));
        let client = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .build()
            .await
            .unwrap();
        LocalSet::new().run_until(async {
            let none = PowerSupply::new("/nonexistent/power_supply");
            let worker = tokio::task::spawn_local(run_connection(hub.clone(), client.clone(), none.clone()));
            // Register services after monitoring starts: name-owner signals must
            // recover the initially unavailable topics without a polling timer.
            tokio::time::sleep(Duration::from_millis(100)).await;
        let upower = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .name(UPOWER)
            .unwrap()
            .serve_at(UPOWER_PATH, UPowerFake(state.clone()))
            .unwrap()
            .serve_at(DISPLAY, BatteryFake(state.clone()))
            .unwrap()
            .build()
            .await
            .unwrap();
        let profiles_conn = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .name(service_name)
            .unwrap()
            .serve_at(PROFILE_SERVICES[0].1, ProfilesFake(profile_state.clone()))
            .unwrap()
            .build()
            .await
            .unwrap();

            wait_snapshot(&hub, true, Some(56.0), Some("balanced")).await;
            assert_eq!(hub.borrow().snapshot(BATTERY).unwrap()["time_to_empty_seconds"], 7200);
            assert_eq!(hub.borrow().snapshot(BATTERY).unwrap()["time_to_full_seconds"], 1800);
            assert_eq!(hub.borrow().snapshot(BATTERY).unwrap()["on_battery"], true);
            *state.lock().unwrap() = (true, 1, 81.0, 0, 900, false);
            let server = upower.object_server();
            let device = server.interface::<_, BatteryFake>(DISPLAY).await.unwrap();
            device.get().await.percentage_changed(device.signal_emitter()).await.unwrap();
            let root = server.interface::<_, UPowerFake>(UPOWER_PATH).await.unwrap();
            root.get().await.on_battery_changed(root.signal_emitter()).await.unwrap();
            wait_snapshot(&hub, true, Some(81.0), Some("balanced")).await;
            *profile_state.lock().unwrap() = ("power-saver".into(), "thermal".into(), "org.example.app".into());
            let iface = profiles_conn.object_server().interface::<_, ProfilesFake>(PROFILE_SERVICES[0].1).await.unwrap();
            iface.get().await.active_profile_changed(iface.signal_emitter()).await.unwrap();
            iface.get().await.performance_degraded_changed(iface.signal_emitter()).await.unwrap();
            iface.get().await.active_profile_holds_changed(iface.signal_emitter()).await.unwrap();
            wait_snapshot(&hub, true, Some(81.0), Some("power-saver")).await;
            assert_eq!(hub.borrow().snapshot(PROFILES).unwrap()["degraded"], "thermal");
            assert_eq!(hub.borrow().snapshot(PROFILES).unwrap()["holds"][0], serde_json::json!({"profile":"power-saver","reason":"thermal","application_id":"org.example.app"}));
            let b: BatteryState = serde_json::from_value(hub.borrow().snapshot(BATTERY).unwrap()).unwrap();
            let p: PowerProfilesState = serde_json::from_value(hub.borrow().snapshot(PROFILES).unwrap()).unwrap();
            assert!(CoreSnapshot::Battery(b.clone()).valid());
            assert!(CoreSnapshot::PowerProfiles(p.clone()).valid());
            assert_eq!(b.state, Some(1));
            assert_eq!(b.charging, Some(true));
            assert_eq!(p.profiles.order.len(), 3);
            // DisplayDevice exists on machines without a battery, too.
            state.lock().unwrap().0 = false;
            let absent = battery(&client, &none).await.health;
            assert!(!absent.available && absent.error.is_none());
            state.lock().unwrap().0 = true;
            state.lock().unwrap().1 = 0;
            assert_eq!(battery(&client, &none).await.charging, None);
            // A battery whose percentage cannot be read is unknown, not absent.
            state.lock().unwrap().2 = 150.0;
            assert!(battery(&client, &none).await.health.error.is_some());
            // The wedged-EC states: (A) unplugged while UPower says AC and full; (B) plugged while UPower
            // and the battery's status say discharging.
            *state.lock().unwrap() = (true, 4, 100.0, 0, 0, false);
            let a = fake_power_supply(&[AC_OFF, UCSI, DISCHARGING]);
            let b = battery(&client, &PowerSupply::new(a.path())).await;
            assert_eq!((b.on_battery, b.state, b.charging), (Some(true), Some(2), Some(false)));
            *state.lock().unwrap() = (true, 2, 40.0, 0, 0, true);
            let plugged = fake_power_supply(&[AC_ON, UCSI, DISCHARGING]);
            let b = battery(&client, &PowerSupply::new(plugged.path())).await;
            assert_eq!((b.on_battery, b.state, b.charging), (Some(false), Some(5), None));
            // A stuck read doesn't hold up the topic: UPower's values stand within the timeout.
            let wedged = fake_power_supply(&[("AC0", &[("type", "Mains")])]);
            stuck(&wedged.path().join("AC0/online"));
            let started = std::time::Instant::now();
            let b = battery(&client, &PowerSupply::new(wedged.path())).await;
            assert!(started.elapsed() < Duration::from_secs(2));
            assert_eq!((b.on_battery, b.state), (Some(true), Some(2)));
            release(&wedged.path().join("AC0/online"), "1\n");
            upower.release_name(UPOWER).await.unwrap();
            profiles_conn.release_name(service_name).await.unwrap();
            wait_snapshot(&hub, false, None, None).await;
            worker.abort();
            let _ = worker.await;
        }).await;
    }
}
