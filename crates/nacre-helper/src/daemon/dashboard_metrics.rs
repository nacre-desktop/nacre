//! `dashboard.system`: process/disk snapshot plus CPU, memory, GPU and network
//! readings. Sampling runs only while a client subscribes and stops with it; the
//! process scan and the GPU read only while a subscription asks for them (`dashboard.system.configure`).
use super::hub::{failure, Shared};
use crate::{dashboard_system, resource_state, Result};
use nacre_protocol::{
    core_services::{
        CoreSnapshot, DashboardSystemState, Entities, EntityId, Health, NetworkSample, SystemDisk,
        SystemGpu, SystemHost, SystemMemory, SystemProcess,
    },
    ErrorCode, Failure,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn compositor_label(
    environment: &BTreeMap<String, String>,
    niri_version: Option<&str>,
) -> Option<String> {
    match crate::niri_session_gate::compositor(environment) {
        "hyprland" => Some("Hyprland".into()),
        "niri" if niri_version.is_some_and(crate::niri_identity::is_nacre_niri_version) => {
            Some("nacre-niri".into())
        }
        "niri" if niri_version.is_some() => Some("niri".into()),
        _ => None,
    }
}

fn running_niri_version() -> Option<String> {
    let output = std::process::Command::new("niri")
        .args(["msg", "--json", "version"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| running_version_text(&String::from_utf8_lossy(&output.stdout)))?
}

fn running_version_text(output: &str) -> Option<String> {
    serde_json::from_str::<Value>(output)
        .ok()
        .and_then(|value| {
            value.as_str().map(str::to_owned).or_else(|| {
                value
                    .get("compositor")
                    .or_else(|| value.get("Version"))
                    .or_else(|| value.get("version"))?
                    .as_str()
                    .map(str::to_owned)
            })
        })
}
use tokio::{task::JoinHandle, time::MissedTickBehavior};

pub const TOPIC: &str = "dashboard.system";
const TICK: Duration = Duration::from_secs(2);
const WARM: Duration = Duration::from_millis(120);
/// GPU sysfs/NVML reads are the heaviest source: every fifth tick (10 s).
const GPU_EVERY: u32 = 5;
const NETWORK_SAMPLES: usize = 32;

#[derive(Clone)]
pub struct Sources {
    pub proc: PathBuf,
    pub sys: PathBuf,
    /// Holds `os-release`.
    pub etc: PathBuf,
    pub user: Option<String>,
}
impl Sources {
    pub fn system() -> Self {
        Self {
            proc: "/proc".into(),
            sys: crate::light_devices::sys_root(),
            etc: "/etc".into(),
            user: nix::unistd::User::from_uid(nix::unistd::getuid())
                .ok()
                .flatten()
                .map(|user| user.name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cpu {
    total: u64,
    idle: u64,
}
fn parse_cpu(text: &str) -> Option<Cpu> {
    let row = text
        .lines()
        .find(|line| line.split_whitespace().next() == Some("cpu"))?;
    let columns: Vec<u64> = row
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(|v| v.parse().ok())
        .collect::<Option<_>>()?;
    (columns.len() >= 4).then(|| Cpu {
        total: columns.iter().sum(),
        idle: columns[3] + columns.get(4).copied().unwrap_or(0),
    })
}
fn cpu_percent(before: Cpu, after: Cpu) -> Option<f64> {
    let total = after.total.checked_sub(before.total).filter(|t| *t > 0)?;
    let idle = after
        .idle
        .checked_sub(before.idle)
        .filter(|i| *i <= total)?;
    Some((total - idle) as f64 * 100.0 / total as f64)
}
fn parse_memory(text: &str) -> Option<SystemMemory> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if let (Some(name), Some(value), Some("kB")) = (fields.next(), fields.next(), fields.next())
        {
            if let (Some(name), Ok(value)) = (name.strip_suffix(':'), value.parse::<u64>()) {
                values.insert(name.to_owned(), value);
            }
        }
    }
    let total = *values.get("MemTotal").filter(|t| **t > 0)?;
    let available = match values.get("MemAvailable") {
        Some(value) => *value,
        None => {
            let part = |name: &str| values.get(name).copied().unwrap_or(0);
            (part("MemFree") + part("Buffers") + part("Cached") + part("SReclaimable"))
                .saturating_sub(part("Shmem"))
        }
    };
    Some(SystemMemory {
        used: (total - available.min(total)) * 1024,
        total: total * 1024,
    })
}
/// The default route's interface; the dashboard graphs that link only.
fn route_interface(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        (fields.get(1) == Some(&"00000000")).then(|| fields[0].to_owned())
    })
}
/// Summed receive and transmit byte counters, loopback excluded.
fn parse_network(text: &str, interface: Option<&str>) -> Option<(u64, u64)> {
    let (mut received, mut sent, mut seen) = (0u64, 0u64, false);
    for line in text.lines() {
        let Some((name, counters)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name == "lo" || interface.is_some_and(|wanted| wanted != name) {
            continue;
        }
        let fields: Vec<u64> = counters
            .split_whitespace()
            .map(|v| v.parse().unwrap_or(0))
            .collect();
        if fields.len() >= 16 {
            received = received.saturating_add(fields[0]);
            sent = sent.saturating_add(fields[8]);
            seen = true;
        }
    }
    seen.then_some((received, sent))
}

/// Delta state for the cheap `/proc` readings.
#[derive(Default)]
struct Metrics {
    cpu: Option<Cpu>,
    net: Option<(Instant, Option<String>, u64, u64)>,
    samples: VecDeque<NetworkSample>,
    cpu_percent: Option<f64>,
    memory: Option<SystemMemory>,
}
impl Metrics {
    fn sample(&mut self, sources: &Sources, now: Instant) {
        let read = |name: &str| fs::read_to_string(sources.proc.join(name)).ok();
        let cpu = read("stat").as_deref().and_then(parse_cpu);
        // No baseline yet (a fresh subscription): keep the carried reading, which the panel already shows.
        if self.cpu.is_some() {
            self.cpu_percent = self.cpu.zip(cpu).and_then(|(a, b)| cpu_percent(a, b));
        }
        self.cpu = cpu;
        self.memory = read("meminfo").as_deref().and_then(parse_memory);
        let interface = read("net/route").as_deref().and_then(route_interface);
        let counters = read("net/dev")
            .as_deref()
            .and_then(|t| parse_network(t, interface.as_deref()));
        let Some((received, sent)) = counters else {
            self.net = None;
            return;
        };
        if let Some((at, previous_interface, before_received, before_sent)) = &self.net {
            let elapsed = now.saturating_duration_since(*at).as_secs_f64();
            if *previous_interface != interface {
                self.samples.clear();
            } else if elapsed > 0.0 && received >= *before_received && sent >= *before_sent {
                if self.samples.len() == NETWORK_SAMPLES {
                    self.samples.pop_front();
                }
                self.samples.push_back(NetworkSample {
                    down_bps: ((received - before_received) as f64 / elapsed).round() as u64,
                    up_bps: ((sent - before_sent) as f64 / elapsed).round() as u64,
                });
            }
        }
        self.net = Some((now, interface, received, sent));
    }
}

/// The host card's static facts, read once per subscription.
fn host_state(sources: &Sources, now_ms: u64, niri_version: Option<&str>) -> Option<SystemHost> {
    let read = |path: PathBuf| fs::read_to_string(path).ok();
    let field = |text: &str, name: &str| {
        text.lines().find_map(|line| {
            let value = line.strip_prefix(name)?.strip_prefix('=')?.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value);
            (!value.is_empty()).then(|| value.to_owned())
        })
    };
    let clean = |text: String, max: usize| {
        let text = text.trim().to_owned();
        (!text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control))
            .then_some(text)
    };
    let os = read(sources.etc.join("os-release"))
        .and_then(|t| field(&t, "PRETTY_NAME").or_else(|| field(&t, "NAME")));
    let uptime = read(sources.proc.join("uptime"))
        .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
        .filter(|u| u.is_finite() && *u >= 0.0 && *u < 1e12);
    let environment: BTreeMap<String, String> = std::env::vars().collect();
    let compositor = match crate::compositor::backend::select(&environment) {
        Ok("niri") => compositor_label(&environment, niri_version),
        Ok(_) => compositor_label(&environment, None),
        Err(_) => None,
    };
    let host = SystemHost {
        user: sources.user.clone().and_then(|u| clean(u, 64)),
        os: os.and_then(|o| clean(o, 128)),
        compositor,
        kernel: read(sources.proc.join("sys/kernel/osrelease")).and_then(|k| clean(k, 128)),
        uptime_s: uptime.map(|u| u as u64),
        boot_ms: uptime.and_then(|u| now_ms.checked_sub((u * 1000.0) as u64)),
    };
    (host
        != SystemHost {
            user: None,
            os: None,
            compositor: None,
            kernel: None,
            uptime_s: None,
            boot_ms: None,
        })
    .then_some(host)
}

fn gpu_state(sys: &std::path::Path) -> Option<SystemGpu> {
    let report = resource_state::sensors(sys, &mut resource_state::nvidia_samples);
    let busiest = report["gpus"].as_array()?.iter().max_by(|a, b| {
        a["usage"]
            .as_f64()
            .unwrap_or(-1.0)
            .total_cmp(&b["usage"].as_f64().unwrap_or(-1.0))
    })?;
    let vram = |name: &str| {
        let card = busiest["card"].as_str().filter(|card| {
            card.strip_prefix("card")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })?;
        fs::read_to_string(sys.join("class/drm").join(card).join("device").join(name))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
    };
    let (memory_used, memory_total) = match (
        busiest["memoryUsed"].as_u64(),
        busiest["memoryTotal"].as_u64(),
    ) {
        (Some(used), Some(total)) => (Some(used), Some(total)),
        _ => (vram("mem_info_vram_used"), vram("mem_info_vram_total")),
    };
    let memory_total = memory_total.filter(|t| *t > 0);
    let memory_used = memory_used.filter(|u| memory_total.is_some_and(|t| *u <= t));
    let gpu = SystemGpu {
        percent: busiest["usage"]
            .as_f64()
            .filter(|u| (0.0..=1.0).contains(u))
            .map(|u| u * 100.0),
        memory_used: memory_total.and(memory_used),
        memory_total,
    };
    (gpu.percent.is_some() || gpu.memory_total.is_some()).then_some(gpu)
}

fn entities<T>(rows: Vec<(String, T)>) -> Entities<T> {
    let mut items = BTreeMap::new();
    let mut order = Vec::new();
    for (id, row) in rows {
        let id = EntityId(id);
        if id.valid() && !items.contains_key(&id) {
            order.push(id.clone());
            items.insert(id, row);
        }
    }
    Entities { items, order }
}
/// Convert the helper's process/disk JSON into contract entities.
fn listings(snapshot: &Value) -> Option<(Entities<SystemProcess>, Entities<SystemDisk>)> {
    let processes = snapshot["processes"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            let (pid, start) = (p["pid"].as_u64()?, p["start"].as_str()?);
            Some((
                format!("process-{pid}-{start}"),
                SystemProcess {
                    pid: u32::try_from(pid).ok()?,
                    name: p["name"].as_str()?.to_owned(),
                    start: start.to_owned(),
                    uid: u32::try_from(p["uid"].as_u64()?).ok()?,
                    memory: p["memory"].as_u64()?,
                    cpu_seconds: p["cpuSeconds"]
                        .as_f64()
                        .filter(|c| c.is_finite() && *c >= 0.0)?,
                    parent: u32::try_from(p["parent"].as_u64()?).ok()?,
                },
            ))
        })
        .collect();
    let disks = snapshot["disks"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(index, d)| {
            let (total, used) = (d["total"].as_u64()?, d["used"].as_u64()?);
            let path = d["path"].as_str()?.to_owned();
            (used <= total).then(|| {
                (
                    format!("disk-{}", index + 1),
                    SystemDisk { path, total, used },
                )
            })
        })
        .collect();
    Some((entities(processes), entities(disks)))
}

#[derive(Default)]
struct Latest {
    listing: Option<(Entities<SystemProcess>, Entities<SystemDisk>)>,
    listing_failed: bool,
    gpu: Option<SystemGpu>,
    host: Option<SystemHost>,
}
fn state(latest: &Latest, metrics: &Metrics) -> DashboardSystemState {
    let (processes, disks) = latest
        .listing
        .clone()
        .unwrap_or_else(|| (entities(vec![]), entities(vec![])));
    DashboardSystemState {
        health: Health {
            available: !latest.listing_failed,
            stale: latest.listing_failed && latest.listing.is_some(),
            error: latest.listing_failed.then(|| {
                failure(
                    ErrorCode::Unavailable,
                    "System details are unavailable",
                    true,
                )
            }),
        },
        processes,
        disks,
        cpu_percent: metrics.cpu_percent,
        memory: metrics.memory.clone(),
        gpu: latest.gpu.clone(),
        host: latest.host.clone(),
        network: metrics.samples.iter().cloned().collect(),
    }
}
fn publish(hub: &Shared, state: DashboardSystemState) -> Result<()> {
    if !CoreSnapshot::System(state.clone()).valid() {
        return Err("Invalid system state".into());
    }
    hub.borrow_mut()
        .publish(TOPIC, serde_json::to_value(state)?)?;
    Ok(())
}
/// Nothing is retained while nobody watches: the topic returns to its starting state.
fn publish_idle(hub: &Shared) -> Result<()> {
    let mut state = state(&Latest::default(), &Metrics::default());
    state.health.available = false;
    publish(hub, state)
}
pub fn initial(hub: &Shared) -> Result<()> {
    publish_idle(hub)
}
pub fn configure(hub: &Shared, client: u64, params: Value) -> std::result::Result<Value, Failure> {
    let lease = serde_json::from_value(params)
        .map_err(|_| failure(ErrorCode::InvalidRequest, "Invalid system lease", false))?;
    hub.borrow_mut().configure_system(client, lease)?;
    Ok(json!({"changed":true}))
}
fn take(latest: &mut Latest, snapshot: Option<Value>) {
    match snapshot.as_ref().and_then(listings) {
        Some(rows) => {
            latest.listing = Some(rows);
            latest.listing_failed = false;
        }
        None => latest.listing_failed = true,
    }
}
/// Disks inline (a `mounts` read and a statvfs per local mount) while no subscription wants
/// processes; otherwise the `/proc` scan on the offload worker, which keeps its thread between
/// ticks, one scan in flight at a time.
fn list(latest: &mut Latest, job: &mut Option<JoinHandle<Option<Value>>>, proc: &Path, scan: bool) {
    if !scan {
        take(latest, dashboard_system::snapshot(proc, false).ok());
    } else if job.is_none() {
        let proc = proc.to_owned();
        *job = Some(tokio::task::spawn_local(async move {
            crate::process::offload(move || {
                #[cfg(test)]
                tests::scanned(&proc);
                dashboard_system::snapshot(&proc, true).ok()
            })
            .await
            .ok()
            .flatten()
        }));
    }
}

/// One GPU read at a time, off the executor (N0067: GPU sensors read ACPI/hwmon files and NVML).
fn sample_gpu(job: &mut Option<JoinHandle<Option<SystemGpu>>>, sources: &Sources) {
    if job.is_none() {
        let sys = sources.sys.clone();
        *job = Some(tokio::task::spawn_local(async move {
            crate::process::offload(move || {
                #[cfg(test)]
                tests::sampled_gpu(&sys);
                gpu_state(&sys)
            })
            .await
            .ok()
            .flatten()
        }));
    }
}

async fn finished<T>(job: &mut Option<JoinHandle<T>>) -> Option<T> {
    match job {
        Some(handle) => {
            let result = handle.await.ok();
            *job = None;
            result
        }
        None => std::future::pending().await,
    }
}

pub async fn run(hub: Shared, sources: Sources) -> Result<()> {
    let mut interest = hub.borrow_mut().watch_interest(TOPIC);
    let mut wanted = hub.borrow().system_wanted.subscribe();
    hub.borrow_mut().service("dashboard-system", "running", 0)?;
    // The running compositor version cannot change: read it off the executor
    // on the first subscription, again only while it is unknown.
    let mut niri_version = None;
    let mut last_cpu = None;
    loop {
        publish_idle(&hub)?;
        while !*interest.borrow() {
            interest.changed().await?;
        }
        if niri_version.is_none() {
            niri_version = crate::process::offload(running_niri_version)
                .await
                .ok()
                .flatten();
        }
        // No baseline survives a close (an old one makes the first rate an average over minutes), but the last
        // reading does: the shell keeps showing it while closed, and replacing it with none would repaint the
        // reopening panel's ring at its second frame and again when the fresh rate lands.
        let mut metrics = Metrics {
            cpu_percent: last_cpu,
            ..Metrics::default()
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut latest = Latest {
            host: host_state(&sources, now_ms, niri_version.as_deref()),
            ..Latest::default()
        };
        let mut listing: Option<JoinHandle<Option<Value>>> = None;
        let mut gpu_job: Option<JoinHandle<Option<SystemGpu>>> = None;
        let mut ticks = 0u32;
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now(), WARM);
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        while *interest.borrow() {
            tokio::select! {
                changed = interest.changed() => changed?,
                changed = wanted.changed() => {
                    changed?;
                    // Asked for: sample now, not a tick later; the next tick drops released rows.
                    let (processes, gpu) = *wanted.borrow();
                    if processes {
                        list(&mut latest, &mut listing, &sources.proc, true);
                    }
                    if gpu {
                        sample_gpu(&mut gpu_job, &sources);
                    } else if latest.gpu.take().is_some() {
                        publish(&hub, state(&latest, &metrics))?;
                    }
                }
                _ = timer.tick() => {
                    // Warm up quickly: a counter needs two reads before a rate. WARM lands the fresh rate
                    // inside the 360 ms open slide: the gauges are bound scalars, so it patches in place
                    // (~30 us) instead of popping in ~150 ms after the panel has come to rest.
                    if ticks == 1 {
                        timer = tokio::time::interval_at(tokio::time::Instant::now() + TICK, TICK);
                        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
                    }
                    metrics.sample(&sources, Instant::now());
                    last_cpu = metrics.cpu_percent;
                    list(&mut latest, &mut listing, &sources.proc, wanted.borrow().0);
                    if wanted.borrow().1 && ticks.is_multiple_of(GPU_EVERY) {
                        sample_gpu(&mut gpu_job, &sources);
                    }
                    ticks = ticks.wrapping_add(1);
                    publish(&hub, state(&latest, &metrics))?;
                }
                Some(result) = finished(&mut listing) => {
                    // A scan that lands after its last asker left would show rows nobody wants.
                    if wanted.borrow().0 {
                        take(&mut latest, result);
                        publish(&hub, state(&latest, &metrics))?;
                    }
                }
                Some(result) = finished(&mut gpu_job) => {
                    // A sample that lands after its last asker left stays unknown.
                    latest.gpu = result.filter(|_| wanted.borrow().1);
                    publish(&hub, state(&latest, &metrics))?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_label_uses_shared_backend_selection_and_niri_identity() {
        let running_version = running_version_text(
            r#"{"cli":"26.04 (8ed0da4)","compositor":"26.04 (nacre-niri daa117cf)"}"#,
        )
        .expect("compositor version field");
        assert_eq!(
            compositor_label(
                &BTreeMap::from([("XDG_CURRENT_DESKTOP".into(), "niri".into())]),
                Some(&running_version)
            ),
            Some("nacre-niri".into())
        );
        assert_eq!(
            compositor_label(
                &BTreeMap::from([("XDG_CURRENT_DESKTOP".into(), "niri".into())]),
                Some("niri 26.04 (8ed0da4)"),
            ),
            Some("niri".into())
        );
        assert_eq!(
            compositor_label(
                &BTreeMap::from([("HYPRLAND_INSTANCE_SIGNATURE".into(), "instance".into())]),
                None,
            ),
            Some("Hyprland".into())
        );
        assert_eq!(running_version_text("not json"), None);
        assert_eq!(
            compositor_label(
                &BTreeMap::from([("XDG_CURRENT_DESKTOP".into(), "niri".into())]),
                None,
            ),
            None
        );
    }

    fn proc_fixture(stat: &str, dev: &str) -> Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("net"))?;
        fs::write(dir.path().join("stat"), stat)?;
        fs::write(dir.path().join("mounts"), "")?;
        fs::write(
            dir.path().join("meminfo"),
            "MemTotal:       16000 kB\nMemFree: 1000 kB\nMemAvailable:    4000 kB\n",
        )?;
        fs::write(
            dir.path().join("net/route"),
            "Iface\tDestination\tGateway\nwlan0\t00000000\t0100A8C0\neth9\t0000A8C0\t00000000\n",
        )?;
        fs::write(dir.path().join("net/dev"), dev)?;
        fs::write(
            dir.path().join("os-release"),
            "NAME=\"Fixture\"\nPRETTY_NAME='Fixture Linux 1'\n",
        )?;
        fs::write(dir.path().join("uptime"), "90061.25 1000.00\n")?;
        fs::create_dir_all(dir.path().join("sys/kernel"))?;
        fs::write(dir.path().join("sys/kernel/osrelease"), "6.12.1-fixture\n")?;
        Ok(dir)
    }
    fn dev(received: u64, sent: u64, other: u64) -> String {
        let row = |name: &str, rx: u64, tx: u64| {
            format!("{name}: {rx} 1 0 0 0 0 0 0 {tx} 1 0 0 0 0 0 0\n")
        };
        format!(
            "Inter-|   Receive\n face |bytes\n{}{}{}",
            row("lo", 999_999, 999_999),
            row("wlan0", received, sent),
            row("eth9", other, other)
        )
    }

    #[test]
    fn cpu_memory_and_network_need_two_readings_and_ignore_other_links() -> Result<()> {
        let first = proc_fixture("cpu  100 0 100 700 100 0 0 0\n", &dev(1000, 500, 5))?;
        let sources = Sources {
            proc: first.path().into(),
            sys: first.path().into(),
            etc: first.path().into(),
            user: None,
        };
        let mut metrics = Metrics::default();
        let start = Instant::now();
        metrics.sample(&sources, start);
        assert!(metrics.cpu_percent.is_none(), "one reading has no rate");
        assert!(metrics.samples.is_empty());
        let memory = metrics.memory.clone().expect("memory");
        assert_eq!((memory.used, memory.total), (12_000 * 1024, 16_000 * 1024));
        fs::write(first.path().join("stat"), "cpu  200 0 200 1400 200 0 0 0\n")?;
        fs::write(first.path().join("net/dev"), dev(3000, 1500, 9_000_000))?;
        metrics.sample(&sources, start + Duration::from_secs(2));
        // 200 busy of 1000 jiffies; idle counts idle + iowait.
        assert_eq!(metrics.cpu_percent, Some(20.0));
        assert_eq!(
            metrics.samples,
            VecDeque::from([NetworkSample {
                down_bps: 1000,
                up_bps: 500
            }])
        );
        // Counter reset (interface replaced) yields no negative or huge sample.
        fs::write(first.path().join("net/dev"), dev(10, 10, 0))?;
        metrics.sample(&sources, start + Duration::from_secs(4));
        assert_eq!(metrics.samples.len(), 1);
        // A resubscription carries the last reading over its first, baseline-only read, then takes the fresh rate.
        let mut reopened = Metrics {
            cpu_percent: Some(37.0),
            ..Metrics::default()
        };
        reopened.sample(&sources, start + Duration::from_secs(6));
        assert_eq!(reopened.cpu_percent, Some(37.0), "carried, not none");
        fs::write(first.path().join("stat"), "cpu  300 0 300 2100 300 0 0 0\n")?;
        reopened.sample(&sources, start + Duration::from_secs(7));
        assert_eq!(
            reopened.cpu_percent,
            Some(20.0),
            "the fresh window replaces it"
        );
        Ok(())
    }

    #[test]
    fn network_history_is_bounded_and_resets_when_the_route_moves() -> Result<()> {
        let dir = proc_fixture("cpu  1 0 1 1 0 0 0 0\n", &dev(0, 0, 0))?;
        let sources = Sources {
            proc: dir.path().into(),
            sys: dir.path().into(),
            etc: dir.path().into(),
            user: Some("fixture".into()),
        };
        let mut metrics = Metrics::default();
        let start = Instant::now();
        for step in 0..40u64 {
            fs::write(dir.path().join("net/dev"), dev(step * 100, step * 10, 0))?;
            metrics.sample(&sources, start + Duration::from_secs(step));
        }
        assert_eq!(metrics.samples.len(), NETWORK_SAMPLES);
        fs::write(
            dir.path().join("net/route"),
            "Iface\tDestination\neth9\t00000000\n",
        )?;
        metrics.sample(&sources, start + Duration::from_secs(41));
        assert!(metrics.samples.is_empty());
        Ok(())
    }

    #[test]
    fn unreadable_or_malformed_sources_stay_unknown() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("stat"), "cpu garbage\n")?;
        fs::write(dir.path().join("meminfo"), "MemTotal: 0 kB\n")?;
        let sources = Sources {
            proc: dir.path().into(),
            sys: dir.path().into(),
            etc: dir.path().into(),
            user: Some("fixture".into()),
        };
        let mut metrics = Metrics::default();
        metrics.sample(&sources, Instant::now());
        assert!(metrics.cpu_percent.is_none() && metrics.memory.is_none());
        assert!(metrics.samples.is_empty());
        assert_eq!(
            parse_memory("MemTotal: 100 kB\nMemFree: 10 kB\nCached: 20 kB\nShmem: 5 kB\n")
                .map(|m| m.used),
            Some((100 - 25) * 1024),
            "MemAvailable falls back to the QML formula"
        );
        Ok(())
    }

    #[test]
    fn gpu_reports_the_busiest_device_with_independent_optional_members() -> Result<()> {
        let sys = tempfile::tempdir()?;
        let device = sys.path().join("bus/pci/devices/0000:03:00.0");
        fs::create_dir_all(&device)?;
        fs::create_dir_all(sys.path().join("class/drm/card0"))?;
        std::os::unix::fs::symlink(&device, sys.path().join("class/drm/card0/device"))?;
        fs::write(device.join("vendor"), "0x1002\n")?;
        fs::write(device.join("class"), "0x030000\n")?;
        fs::write(device.join("gpu_busy_percent"), "37\n")?;
        fs::write(device.join("mem_info_vram_used"), "1073741824\n")?;
        fs::write(device.join("mem_info_vram_total"), "8589934592\n")?;
        let gpu = gpu_state(sys.path()).expect("gpu");
        assert_eq!(gpu.percent, Some(37.0));
        assert_eq!(
            (gpu.memory_used, gpu.memory_total),
            (Some(1 << 30), Some(8 << 30))
        );
        fs::remove_file(device.join("gpu_busy_percent"))?;
        fs::write(device.join("mem_info_vram_used"), "9999999999999\n")?;
        let gpu = gpu_state(sys.path()).expect("memory only");
        assert_eq!(gpu.percent, None);
        assert_eq!(gpu.memory_used, None, "used above total is unknown");
        assert_eq!(gpu.memory_total, Some(8 << 30));
        assert!(gpu_state(tempfile::tempdir()?.path()).is_none());
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn sampling_runs_only_while_a_client_is_subscribed() -> Result<()> {
        use crate::daemon::hub::Hub;
        let dir = proc_fixture("cpu  100 0 100 700 100 0 0 0\n", &dev(1000, 500, 5))?;
        let sources = Sources {
            proc: dir.path().into(),
            sys: dir.path().into(),
            etc: dir.path().into(),
            user: Some("fixture".into()),
        };
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let hub = Hub::new("boot".into(), false, Duration::from_millis(16)).shared();
                initial(&hub)?;
                let mut service = tokio::task::spawn_local(run(hub.clone(), sources));
                let read = |hub: &Shared| -> DashboardSystemState {
                    serde_json::from_value(hub.borrow().snapshot(TOPIC).unwrap()).unwrap()
                };
                let wait = |hub: Shared,
                            what: &'static str,
                            check: fn(&DashboardSystemState) -> bool| async move {
                    for _ in 0..3000 {
                        if check(
                            &serde_json::from_value(hub.borrow().snapshot(TOPIC).unwrap()).unwrap(),
                        ) {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    panic!(
                        "Timed out waiting for {what}: {}",
                        hub.borrow().snapshot(TOPIC).unwrap()
                    );
                };
                tokio::time::sleep(Duration::from_millis(300)).await;
                let idle = read(&hub);
                assert!(!idle.health.available && idle.memory.is_none() && idle.network.is_empty());
                let (client, _wake) = hub.borrow_mut().add_client()?;
                hub.borrow_mut().subscribe(client, &[TOPIC.into()], false)?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                if service.is_finished() {
                    (&mut service).await??;
                }
                wait(hub.clone(), "first sample", |s| {
                    s.health.available && s.memory.is_some()
                })
                .await;
                assert_eq!(
                    read(&hub).cpu_percent,
                    None,
                    "no stale baseline: no rate yet"
                );
                let host = read(&hub).host.expect("host block");
                assert_eq!(host.os.as_deref(), Some("Fixture Linux 1"));
                assert_eq!(host.uptime_s, Some(90061));
                fs::write(dir.path().join("stat"), "cpu  300 0 300 2100 300 0 0 0\n")?;
                fs::write(dir.path().join("net/dev"), dev(1_000_000, 500_000, 0))?;
                wait(hub.clone(), "warm second sample", |s| {
                    s.cpu_percent == Some(20.0) && !s.network.is_empty()
                })
                .await;
                assert!(CoreSnapshot::System(read(&hub)).valid());
                hub.borrow_mut().unsubscribe(client, &[TOPIC.into()]);
                wait(hub.clone(), "idle reset", |s| {
                    !s.health.available && s.memory.is_none() && s.host.is_none()
                })
                .await;
                let seq = hub.borrow().topic_seq(TOPIC);
                fs::write(dir.path().join("stat"), "cpu  400 0 400 2800 400 0 0 0\n")?;
                tokio::time::sleep(Duration::from_millis(2600)).await;
                assert_eq!(
                    hub.borrow().topic_seq(TOPIC),
                    seq,
                    "no sampling without a subscriber"
                );
                service.abort();
                Ok(())
            })
            .await
    }

    /// Each process scan by fake `/proc` root, with the thread that ran it (`list`'s seam).
    static SCANS: std::sync::Mutex<Vec<(PathBuf, Option<String>)>> =
        std::sync::Mutex::new(Vec::new());
    pub(super) fn scanned(proc: &Path) {
        let thread = std::thread::current().name().map(str::to_owned);
        SCANS.lock().unwrap().push((proc.to_owned(), thread));
    }
    /// Each GPU read by fake `/sys` root (`sample_gpu`'s seam).
    static GPU_READS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    pub(super) fn sampled_gpu(sys: &Path) {
        GPU_READS.lock().unwrap().push(sys.to_owned());
    }
    fn gpu_reads(sys: &Path) -> usize {
        GPU_READS
            .lock()
            .unwrap()
            .iter()
            .filter(|p| *p == sys)
            .count()
    }
    fn scans(proc: &Path) -> Vec<Option<String>> {
        let scans = SCANS.lock().unwrap();
        scans
            .iter()
            .filter(|(p, _)| p == proc)
            .map(|(_, t)| t.clone())
            .collect()
    }
    fn stat(rss: u64) -> String {
        format!("123 (worker) S 1 0 0 0 0 0 0 0 0 0 100 50 0 0 0 0 0 0 1000 0 {rss} 0 0 0")
    }
    fn read(hub: &Shared) -> DashboardSystemState {
        serde_json::from_value(hub.borrow().snapshot(TOPIC).unwrap()).unwrap()
    }
    /// A quarter tick of the paused clock, then real time for the offload threads.
    async fn step() {
        tokio::time::sleep(TICK / 4).await;
        std::thread::sleep(Duration::from_millis(5));
        tokio::task::yield_now().await;
    }
    async fn until(hub: &Shared, what: &str, check: impl Fn(&DashboardSystemState) -> bool) {
        for _ in 0..400 {
            if check(&read(hub)) {
                return;
            }
            step().await;
        }
        panic!("Timed out waiting for {what}: {:?}", read(hub));
    }

    #[test]
    fn processes_follow_the_subscriptions_that_ask_for_them() -> Result<()> {
        use crate::daemon::hub::Hub;
        let hub = Hub::new("boot".into(), false, Duration::from_millis(16)).shared();
        initial(&hub)?;
        let wanted = hub.borrow().system_wanted.subscribe();
        let on = || wanted.borrow().0;
        let gpu = || wanted.borrow().1;
        let ask_gpu =
            |client, on: bool| configure(&hub, client, json!({ "gpu": on })).map_err(|e| e.message);
        let ask = |client, processes: bool| {
            configure(&hub, client, json!({ "processes": processes })).map_err(|e| e.message)
        };
        let (a, _) = hub.borrow_mut().add_client()?;
        let (b, _) = hub.borrow_mut().add_client()?;
        assert!(ask(a, true).is_err(), "the subscription comes first");
        hub.borrow_mut().subscribe(a, &[TOPIC.into()], false)?;
        hub.borrow_mut().subscribe(b, &[TOPIC.into()], false)?;
        assert!(!on(), "a subscription starts without processes");
        assert!(!gpu(), "and without the GPU");
        assert!(configure(&hub, a, json!({"processes":1})).is_err());
        ask(a, true)?;
        assert!(on());
        assert!(!gpu(), "asking for processes leaves the GPU alone");
        ask_gpu(a, true)?;
        assert!(on() && gpu(), "asking for the GPU leaves processes alone");
        ask_gpu(a, false)?;
        assert!(on() && !gpu());
        ask(a, false)?;
        assert!(!on(), "asking off stops them");
        ask(a, true)?;
        ask(b, true)?;
        ask_gpu(a, true)?;
        hub.borrow_mut().unsubscribe(a, &[TOPIC.into()]);
        assert!(
            on() && !gpu(),
            "the other still asks; the departed GPU ask is gone"
        );
        ask_gpu(b, true)?;
        assert!(gpu());
        hub.borrow_mut().subscribe(b, &[TOPIC.into()], false)?;
        assert!(!on(), "a repeated subscription resets to off");
        assert!(!gpu(), "a repeated subscription resets the GPU too");
        ask(b, true)?;
        ask_gpu(b, true)?;
        hub.borrow_mut().remove_client(b);
        assert!(!on() && !gpu(), "a closed connection releases its requests");
        Ok(())
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn processes_are_scanned_off_the_executor_only_while_asked() -> Result<()> {
        use crate::daemon::hub::Hub;
        let dir = proc_fixture("cpu  100 0 100 700 100 0 0 0\n", &dev(1000, 500, 5))?;
        // One process of this user, and the fixture's own filesystem as the one disk.
        fs::create_dir(dir.path().join("123"))?;
        fs::write(dir.path().join("123/stat"), stat(10))?;
        fs::write(
            dir.path().join("mounts"),
            format!("/dev/fixture {} ext4 rw 0 0\n", dir.path().display()),
        )?;
        let sources = Sources {
            proc: dir.path().into(),
            sys: dir.path().into(),
            etc: dir.path().into(),
            user: None,
        };
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let hub = Hub::new("boot".into(), false, Duration::from_millis(16)).shared();
                initial(&hub)?;
                let service = tokio::task::spawn_local(run(hub.clone(), sources));
                let (widget, _wake) = hub.borrow_mut().add_client()?;
                hub.borrow_mut().subscribe(widget, &[TOPIC.into()], false)?;
                until(&hub, "five ticks", |s| s.network.len() >= 5).await;
                let state = read(&hub);
                assert!(state.health.available && state.memory.is_some());
                assert_eq!(state.disks.order, [EntityId("disk-1".into())]);
                assert!(state.processes.order.is_empty());
                assert!(scans(dir.path()).is_empty(), "no scan without a request");
                assert_eq!(gpu_reads(dir.path()), 0, "no GPU read without a request");

                let (page, _wake) = hub.borrow_mut().add_client()?;
                hub.borrow_mut().subscribe(page, &[TOPIC.into()], false)?;
                configure(&hub, page, json!({"processes":true})).map_err(|e| e.message)?;
                until(&hub, "process rows", |s| s.processes.order.len() == 1).await;
                // Every tick scans again: each new reading of the fake process gets published.
                for rss in [11u64, 12, 13] {
                    fs::write(dir.path().join("123/stat"), stat(rss))?;
                    let memory = rss * rustix::param::page_size() as u64;
                    until(&hub, "next scan", |s| {
                        s.processes.items.values().any(|p| p.memory == memory)
                    })
                    .await;
                }
                let threads = scans(dir.path());
                assert!(threads.len() >= 4, "{threads:?}");
                // The offload worker, never a blocking-pool thread made for one tick.
                assert!(
                    threads
                        .iter()
                        .all(|t| t.as_deref() == Some("nacre-offload")),
                    "{threads:?}"
                );
                assert_eq!(read(&hub).disks.order.len(), 1);
                assert_eq!(
                    gpu_reads(dir.path()),
                    0,
                    "processes alone never read the GPU"
                );

                // The asker leaves while the widget stays: the rows go and no scan runs again.
                hub.borrow_mut().unsubscribe(page, &[TOPIC.into()]);
                let count = scans(dir.path()).len();
                until(&hub, "rows dropped", |s| s.processes.order.is_empty()).await;
                for _ in 0..20 {
                    step().await;
                }
                assert_eq!(scans(dir.path()).len(), count, "scans stop with the asker");
                let state = read(&hub);
                assert!(state.memory.is_some() && state.disks.order.len() == 1);

                // The GPU: read at once when asked, then every GPU_EVERY ticks, never again once off.
                let (gpu, _wake) = hub.borrow_mut().add_client()?;
                hub.borrow_mut().subscribe(gpu, &[TOPIC.into()], false)?;
                configure(&hub, gpu, json!({"gpu":true})).map_err(|e| e.message)?;
                for _ in 0..4 {
                    step().await;
                }
                let first = gpu_reads(dir.path());
                assert!(first >= 1, "read when asked");
                for _ in 0..(8 * GPU_EVERY) {
                    step().await;
                }
                let reads = gpu_reads(dir.path()) - first;
                assert!(
                    (1..=3).contains(&reads),
                    "one read per GPU_EVERY ticks: {reads}"
                );
                configure(&hub, gpu, json!({"gpu":false})).map_err(|e| e.message)?;
                step().await;
                let reads = gpu_reads(dir.path());
                for _ in 0..(8 * GPU_EVERY) {
                    step().await;
                }
                assert_eq!(gpu_reads(dir.path()), reads, "reads stop when off");
                service.abort();
                Ok(())
            })
            .await
    }

    #[test]
    fn host_block_reads_fake_files_and_omits_what_is_unknown() -> Result<()> {
        let dir = proc_fixture("cpu  1 0 1 1 0 0 0 0\n", &dev(1, 1, 1))?;
        let sources = Sources {
            proc: dir.path().into(),
            sys: dir.path().into(),
            etc: dir.path().into(),
            user: Some("fixture".into()),
        };
        let host = host_state(&sources, 1_800_000_000_000, None).expect("host");
        assert_eq!(host.user.as_deref(), Some("fixture"));
        assert_eq!(host.os.as_deref(), Some("Fixture Linux 1"));
        assert_eq!(host.kernel.as_deref(), Some("6.12.1-fixture"));
        assert_eq!(host.uptime_s, Some(90061));
        assert_eq!(host.boot_ms, Some(1_800_000_000_000 - 90_061_250));
        fs::write(dir.path().join("os-release"), "NAME=Plain\n")?;
        fs::write(dir.path().join("uptime"), "bad\n")?;
        fs::write(dir.path().join("sys/kernel/osrelease"), "\n")?;
        let host = host_state(
            &Sources {
                user: None,
                ..sources.clone()
            },
            5,
            None,
        )
        .expect("os only");
        assert_eq!(host.os.as_deref(), Some("Plain"));
        assert!(host.user.is_none() && host.kernel.is_none());
        assert!(host.uptime_s.is_none() && host.boot_ms.is_none());
        fs::remove_file(dir.path().join("os-release"))?;
        assert!(host_state(
            &Sources {
                user: None,
                ..sources
            },
            5,
            None,
        )
        .is_none());
        Ok(())
    }

    #[test]
    fn listings_convert_helper_rows_and_drop_invalid_ones() {
        let snapshot = serde_json::json!({
            "processes":[
                {"pid":10,"name":"worker","start":"77","uid":1000,"memory":4096,"cpuSeconds":1.5,"parent":1},
                {"pid":11,"name":"bad","start":"78","uid":1000,"memory":1,"cpuSeconds":-1.0,"parent":1}],
            "disks":[{"path":"/","total":100,"used":40},{"path":"/bad","total":1,"used":2}]});
        let (processes, disks) = listings(&snapshot).expect("rows");
        assert_eq!(processes.order, [EntityId("process-10-77".into())]);
        assert_eq!(disks.order, [EntityId("disk-1".into())]);
        assert!(processes.valid() && disks.valid());
    }
}
