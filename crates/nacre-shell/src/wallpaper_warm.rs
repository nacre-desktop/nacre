// SPDX-License-Identifier: GPL-3.0-only
//! Predecode visible wallpaper rasters from the same Luau scene the picker renders.
use bead::{
    core::{Stores, Value, source::Source},
    render::{ImageFit, Palette, Primitive},
};
use serde_json::{Value as Json, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};

type WarmIdentity = (String, String, Vec<[u32; 5]>);
type DesiredRaster = (Option<PathBuf>, Option<PathBuf>, u32, u32, ImageFit);
const WARM_CATALOGUE_LIMIT: usize = bead::core::cache::MIB;

pub(crate) struct PreparedCatalogue {
    pub(crate) boot: String,
    pub(crate) active_path: String,
    viewport: (u32, u32),
    pub(crate) entries: Arc<[Json]>,
    scene: bead::render::Scene,
    _charge: bead::core::cache::Charge,
}

fn prepared_catalogue_slot() -> &'static std::sync::Mutex<Option<Arc<PreparedCatalogue>>> {
    static CATALOGUE: std::sync::OnceLock<std::sync::Mutex<Option<Arc<PreparedCatalogue>>>> =
        std::sync::OnceLock::new();
    CATALOGUE.get_or_init(|| std::sync::Mutex::new(None))
}

fn prepared_catalogue_budget() -> &'static bead::core::cache::Budget {
    static BUDGET: std::sync::OnceLock<bead::core::cache::Budget> = std::sync::OnceLock::new();
    BUDGET.get_or_init(|| {
        bead::core::cache::Budget::new("wallpaper-warm-catalogue", WARM_CATALOGUE_LIMIT)
    })
}

pub(crate) fn prepared_catalogue() -> Option<Arc<PreparedCatalogue>> {
    prepared_catalogue_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

pub(crate) fn prepared_fallback_scene(viewport: (u32, u32)) -> Option<bead::render::Scene> {
    let Some(prepared) = prepared_catalogue() else {
        bead::core::vprintln!("WALLPAPER_FALLBACK ready=false reason=cache_missing");
        return None;
    };
    if prepared.viewport != viewport {
        bead::core::vprintln!(
            "WALLPAPER_FALLBACK ready=false reason=identity prepared={}x{} requested={}x{}",
            prepared.viewport.0,
            prepared.viewport.1,
            viewport.0,
            viewport.1
        );
        return None;
    }
    let mut scene = prepared.scene.clone();
    if let Some(motion) = &mut scene.motion {
        // Keep the first CPU snapshot visible while native GL prepares its own image set.
        motion.fade = false;
    }
    bead::core::vprintln!(
        "WALLPAPER_FALLBACK ready=true primitives={} viewport={}x{}",
        scene.primitives.len(),
        viewport.0,
        viewport.1
    );
    Some(scene)
}

fn publish_catalogue(
    identity: &WarmIdentity,
    viewport: (f32, f32),
    entries: Vec<Json>,
    scene: bead::render::Scene,
) -> bool {
    let Ok(bytes) = serde_json::to_vec(&entries) else {
        return false;
    };
    let Ok(scene_bytes) = serde_json::to_vec(&scene.primitives) else {
        return false;
    };
    let charged_bytes = bytes.len().saturating_add(scene_bytes.len());
    if charged_bytes > WARM_CATALOGUE_LIMIT {
        return false;
    }
    let mut slot = prepared_catalogue_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = None;
    let Ok(charge) = prepared_catalogue_budget().reserve(charged_bytes) else {
        return false;
    };
    *slot = Some(Arc::new(PreparedCatalogue {
        boot: identity.0.clone(),
        active_path: identity.1.clone(),
        viewport: (viewport.0 as u32, viewport.1 as u32),
        entries: entries.into(),
        scene,
        _charge: charge,
    }));
    true
}
struct WarmResult {
    warmed: usize,
    requested: usize,
    hydrate_ids: Vec<String>,
    fallback_scene: Option<bead::render::Scene>,
}
#[derive(Clone, Copy, Default, PartialEq)]
struct WarmGeometry {
    viewport: (f32, f32),
    inner: (f32, f32),
    scale: f32,
}

impl WarmGeometry {
    fn valid(&self) -> bool {
        [
            self.viewport.0,
            self.viewport.1,
            self.inner.0,
            self.inner.1,
            self.scale,
        ]
        .iter()
        .all(|value| value.is_finite() && *value > 0.)
    }

    fn bits(&self) -> [u32; 5] {
        [
            self.viewport.0.to_bits(),
            self.viewport.1.to_bits(),
            self.inner.0.to_bits(),
            self.inner.1.to_bits(),
            self.scale.to_bits(),
        ]
    }
}

type Outputs = std::sync::Mutex<BTreeMap<String, WarmGeometry>>;

/// One geometry per distinct output (size and scale): a 1.0 output opens on its own 1.0 rasters.
/// The largest comes first; it owns the fallback scene.
fn distinct_geometries(outputs: &Outputs) -> Vec<WarmGeometry> {
    let mut geometries: Vec<WarmGeometry> = Vec::new();
    for geometry in outputs
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .filter(|geometry| geometry.valid())
    {
        if !geometries.contains(geometry) {
            geometries.push(*geometry);
        }
    }
    geometries
        .sort_by(|a, b| (b.viewport.0 * b.viewport.1).total_cmp(&(a.viewport.0 * a.viewport.1)));
    geometries
}

fn cached_file(path: &Path, bytes: &mut HashMap<PathBuf, Vec<u8>>) -> Option<PathBuf> {
    let file = path.to_path_buf();
    let data = bytes
        .entry(file.clone())
        .or_insert_with(|| crate::extras::read_wallpaper_image(path).unwrap_or_default());
    (!data.is_empty()).then_some(file)
}

fn notify(wake: &SyncSender<()>) {
    match wake.try_send(()) {
        Ok(()) | Err(TrySendError::Full(())) | Err(TrySendError::Disconnected(())) => {}
    }
}

static WAKE: std::sync::Mutex<Option<SyncSender<()>>> = std::sync::Mutex::new(None);

/// Wakes the warmer for the two events it cannot subscribe to: the picker closing and the catalogue snapshot landing.
pub(crate) fn poke() {
    if let Some(wake) = WAKE.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        notify(wake);
    }
}

/// How long the warmer sleeps. Every early exit that only an event can change (no geometry, no `boot`, no
/// catalogue snapshot, picker open) sleeps until that event; a failed warm retries 2 s, 4 s ... 64 s later
/// (it may never succeed); a finished warm only polls Bead's eviction count, which has no event.
fn wait(retry: bool, failures: u32, warm: bool) -> Option<Duration> {
    if retry {
        Some(Duration::from_secs(2 << failures.min(5)))
    } else {
        warm.then_some(Duration::from_secs(90))
    }
}
/// Whether a warm that built nothing retries on the timer. A valid but empty catalogue does not: only
/// wallpapers appearing can change it, and the catalogue store pokes the warmer then.
fn retry_unbuilt(catalogue: &[Json]) -> bool {
    !catalogue.is_empty()
}

pub(crate) struct Warmer {
    outputs: Arc<Outputs>,
    stop: Arc<AtomicBool>,
    wake: SyncSender<()>,
    join: Option<thread::JoinHandle<()>>,
}

impl Warmer {
    pub(crate) fn new(
        client: crate::nacre_source::Client,
        source: Arc<dyn Source>,
        settings: Arc<dyn Source>,
        root: PathBuf,
        palette: Palette,
    ) -> Self {
        let outputs = Arc::new(Outputs::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = mpsc::sync_channel(1);
        *WAKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(wake.clone());
        let join = thread::Builder::new()
            .name("bead-wallpaper-warm".into())
            .spawn({
                let outputs = outputs.clone();
                let stop = stop.clone();
                let wake_signal = wake.clone();
                move || {
                    unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as u32, 10) };
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    let Ok(_connection) = client.connection().subscribe(Arc::new({
                        let wake = wake_signal.clone();
                        move |_| notify(&wake)
                    })) else {
                        return;
                    };
                    let Ok(_topic) = source.subscribe(Arc::new({
                        let wake = wake_signal.clone();
                        move |_| notify(&wake)
                    })) else {
                        return;
                    };
                    let Ok(_settings) = settings.subscribe(Arc::new({
                        let wake = wake_signal.clone();
                        move |_| notify(&wake)
                    })) else {
                        return;
                    };
                    notify(&wake_signal);

                    // The identity last warmed and Bead's large-image eviction count after it (B0440).
                    let mut warmed: Option<(WarmIdentity, u64)> = None;
                    let mut deferred = false;
                    let mut retry = false;
                    let mut failures = 0u32;
                    while !stop.load(Ordering::Relaxed) {
                        match wait(retry, failures, warmed.is_some() && !deferred) {
                            Some(timeout) => match receiver.recv_timeout(timeout) {
                                Ok(()) => failures = 0,
                                Err(mpsc::RecvTimeoutError::Timeout) => failures += retry as u32,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            },
                            None => {
                                if receiver.recv().is_err() {
                                    break;
                                }
                                failures = 0;
                            }
                        }
                        retry = false;
                        while receiver.try_recv().is_ok() {}
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        // Strand open: every move changes the active wallpaper, and warming for each one re-built
                        // the picker three times per move under the open picker. Warm once it has closed.
                        deferred = crate::wallpaper_motion::picker_open();
                        if deferred {
                            continue;
                        }

                        let geometries = distinct_geometries(&outputs);
                        let Some(&geometry) = geometries.first() else {
                            continue;
                        };
                        let Some(boot) = client.status().boot.clone() else {
                            continue;
                        };
                        let active = source.snapshot();
                        let active_path = active.data["current"]["motion"]["path"]
                            .as_str()
                            .or_else(|| active.data["current"]["path"].as_str())
                            .unwrap_or_default()
                            .to_owned();
                        let identity = (
                            boot.clone(),
                            active_path,
                            geometries.iter().map(WarmGeometry::bits).collect(),
                        );
                        if still_warm(
                            warmed.as_ref(),
                            &identity,
                            bead::render::large_image_evictions(),
                        ) {
                            continue;
                        }

                        // The UI adapter owns refreshes and persists the catalogue snapshot.
                        // Never start a second catalogue-id scan from this background warmer.
                        let Some(entries) = crate::wallpaper_catalogue_cache::load() else {
                            warmed = None;
                            continue;
                        };
                        let mut catalogue = entries;
                        let warm = |entries: &[Json]| {
                            warm_catalogue(&root, &palette, entries, geometry)
                        };
                        let Some(mut result) = warm(&catalogue) else {
                            warmed = None;
                            retry = retry_unbuilt(&catalogue);
                            continue;
                        };
                        if !result.hydrate_ids.is_empty() {
                            let ids = result
                                .hydrate_ids
                                .iter()
                                .cloned()
                                .map(Json::String)
                                .collect::<Vec<_>>();
                            let Ok(reply) = runtime.block_on(client.call(
                                "wallpaper.catalogue".into(),
                                json!({"ids": ids}),
                                Duration::from_secs(2),
                            )) else {
                                warmed = None;
                                retry = true;
                                continue;
                            };
                            let Some(hydrated) = reply["entries"].as_array() else {
                                warmed = None;
                                retry = true;
                                continue;
                            };
                            for updated in hydrated {
                                let Some(id) = updated["id"].as_str() else {
                                    continue;
                                };
                                if let Some(entry) = catalogue
                                    .iter_mut()
                                    .find(|entry| entry["id"].as_str() == Some(id))
                                {
                                    for field in ["thumbnail", "preview"] {
                                        if updated[field]
                                            .as_str()
                                            .is_some_and(|path| !path.is_empty())
                                        {
                                            entry[field] = updated[field].clone();
                                        }
                                    }
                                }
                            }
                            let Some(hydrated_result) = warm(&catalogue) else {
                                warmed = None;
                                retry = true;
                                continue;
                            };
                            result = hydrated_result;
                        }
                        let mut complete = result.warmed == result.requested
                            && result.hydrate_ids.is_empty()
                            && result.fallback_scene.is_some();
                        // The other outputs only need their rasters; hydration happened above.
                        for other in &geometries[1..] {
                            let extra = warm_catalogue(&root, &palette, &catalogue, *other);
                            complete &= extra.is_some_and(|extra| extra.warmed == extra.requested);
                        }
                        if complete
                            && let Some(scene) = result.fallback_scene.take()
                        {
                            complete = publish_catalogue(&identity, geometry.viewport, catalogue, scene);
                        }
                        let cache = bead::render::large_image_cache_stats();
                        bead::core::vprintln!(
                            "WALLPAPER_WARM ready={} rasters={} requested={} cache_bytes={} cache_limit={} viewport={:.0}x{:.0} size={:.0}x{:.0} scale={:.3}",
                            complete,
                            result.warmed,
                            result.requested,
                            cache.charged_bytes,
                            cache.limit_bytes,
                            geometry.viewport.0,
                            geometry.viewport.1,
                            geometry.inner.0,
                            geometry.inner.1,
                            geometry.scale
                        );
                        // Read after the warm, so its own evictions don't trigger the next one.
                        retry = !complete;
                        warmed = complete.then(|| (identity, bead::render::large_image_evictions()));
                    }
                }
            })
            .ok();
        Self {
            outputs,
            stop,
            wake,
            join,
        }
    }

    // shortcut: an unplugged output keeps its entry (extra warm work, no flip-flop) until restart.
    fn update(&self, output: &str, change: impl FnOnce(&mut WarmGeometry)) {
        let mut outputs = self
            .outputs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = outputs.entry(output.to_owned()).or_default();
        let before = *entry;
        change(entry);
        if *entry != before {
            drop(outputs);
            notify(&self.wake);
        }
    }

    pub(crate) fn set_viewport(&self, output: &str, viewport: (f32, f32), inner: (f32, f32)) {
        self.update(output, |geometry| {
            geometry.viewport = viewport;
            geometry.inner = inner;
        });
    }

    pub(crate) fn set_scale(&self, output: &str, scale: f32) {
        self.update(output, |geometry| geometry.scale = scale);
    }
}

impl Drop for Warmer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        notify(&self.wake);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn warm_catalogue(
    root: &Path,
    palette: &Palette,
    entries: &[Json],
    geometry: WarmGeometry,
) -> Option<WarmResult> {
    let selectable: Vec<_> = entries.iter().collect();
    if selectable.is_empty() {
        // Catalogue can be valid but empty during daemon startup. Do not mark this identity warm:
        // the catalogue store's poke wakes the warmer when wallpapers appear (`retry_unbuilt`).
        bead::core::vprintln!("WALLPAPER_WARM waiting_catalogue entries={}", entries.len());
        return None;
    }
    let selected = selectable
        .iter()
        .position(|item| item["active"] == true)
        .unwrap_or(0);
    let mut selection_indices = vec![selected];
    // A step either way is the likeliest next frame of the strand: warm its neighbours too.
    if selectable.len() > 1 {
        selection_indices.push((selected + selectable.len() - 1) % selectable.len());
        selection_indices.push((selected + 1) % selectable.len());
    }
    selection_indices.sort_unstable();
    selection_indices.dedup();

    let mut rows = entries.to_vec();
    for item in &mut rows {
        let id = item["id"].as_str()?.to_owned();
        item["thumbnail"] = format!("wallpaper:thumbnail:0:{id}").into();
        item["preview"] = format!("wallpaper:preview:0:{id}").into();
    }

    let mut requests = Vec::new();
    let mut request_keys = HashSet::new();
    let mut hydrate_ids = std::collections::BTreeSet::new();
    let mut fallback_scene = None;
    let (mut scene_images, mut wallpaper_handles, mut matched_rows) = (0, 0, 0);
    for selected_index in selection_indices {
        // A fresh generation makes ui.animate materialize at this selection's
        // settled geometry instead of inheriting the previous warm probe.
        let (generation, defaults) =
            bead::ui::Generation::load(root, Path::new("extras/main.luau"), &Stores::default(), 1)
                .ok()?;
        let item = selectable[selected_index];
        let selected_id = item["id"].as_str()?;
        let mut stores = defaults;
        stores
            .commit(BTreeMap::from([
                ("panel.open".into(), Value::Bool(true)),
                ("extras.kind".into(), Value::Text("wallpaper".into())),
                ("extras.available".into(), Value::Bool(true)),
                ("extras.message".into(), Value::Text(String::new())),
                ("extras.query".into(), Value::Text(String::new())),
                ("extras.rows".into(), Value::list(rows.clone())),
                ("extras.wallpaper.loading".into(), Value::Bool(false)),
                (
                    "extras.wallpaper.selection_id".into(),
                    Value::Text(selected_id.into()),
                ),
                (
                    "extras.wallpaper.position".into(),
                    Value::Number((selected_index + 1) as f64),
                ),
                (
                    "extras.viewport.width".into(),
                    Value::Number(geometry.inner.0 as f64),
                ),
                (
                    "extras.viewport.height".into(),
                    Value::Number(geometry.inner.1 as f64),
                ),
            ]))
            .ok()?;
        // The generation's behavior.luau computes extras.filtered from these
        // committed fixture values using the live selection/filter policy.
        let (scene, _) = generation
            .materialize(&stores, palette, geometry.viewport)
            .ok()?;
        if selected_index == selected {
            let mut prepared = scene.clone();
            resolve_wallpaper_handles(&mut prepared, entries);
            fallback_scene = Some(prepared);
        }
        for primitive in &scene.primitives {
            let Primitive::Image {
                path,
                rect,
                fit,
                bake_size,
                ..
            } = primitive
            else {
                continue;
            };
            // Bead bakes a bake_size image at that size, whatever rect draws it (B0328): warm the size it looks up.
            let rect = &bake_size.map_or(*rect, |(w, h)| bead::render::Rect::new(0., 0., w, h));
            scene_images += 1;
            let Some(handle) = path
                .to_str()
                .and_then(|path| path.strip_prefix("@icon:wallpaper:"))
            else {
                continue;
            };
            wallpaper_handles += 1;
            let Some((id, field)) = crate::extras::parse_wallpaper_handle(handle) else {
                continue;
            };
            if selected_index != selected && id != selected_id {
                continue;
            }
            let Some(entry) = entries.iter().find(|entry| entry["id"] == id) else {
                continue;
            };
            matched_rows += 1;
            let primary = entry[field]
                .as_str()
                .filter(|path| !path.is_empty())
                .map(PathBuf::from);
            let fallback = (field == "preview")
                .then(|| {
                    entry["thumbnail"]
                        .as_str()
                        .filter(|path| !path.is_empty())
                        .map(PathBuf::from)
                })
                .flatten()
                .filter(|fallback| Some(fallback) != primary.as_ref());
            if primary.is_none() && fallback.is_none() {
                hydrate_ids.insert(id.to_owned());
            }
            let key = (
                primary.clone(),
                fallback.clone(),
                rect.w.to_bits(),
                rect.h.to_bits(),
                *fit,
            );
            if request_keys.insert(key) {
                requests.push((primary, fallback, *rect, *fit));
            }
        }
    }
    if requests.is_empty() {
        bead::core::vprintln!(
            "WALLPAPER_WARM no_rasters entries={} selectable={} scene_images={} handles={} rows={}",
            entries.len(),
            selectable.len(),
            scene_images,
            wallpaper_handles,
            matched_rows
        );
        return None;
    }

    let mut byte_cache = HashMap::<PathBuf, Vec<u8>>::new();
    let mut request_results = HashMap::<DesiredRaster, bool>::new();
    for (primary, fallback, rect, fit) in requests {
        let request = (
            primary.clone(),
            fallback.clone(),
            rect.w.to_bits(),
            rect.h.to_bits(),
            fit,
        );
        let file = primary
            .as_deref()
            .and_then(|path| cached_file(path, &mut byte_cache))
            .or_else(|| {
                fallback
                    .as_deref()
                    .and_then(|path| cached_file(path, &mut byte_cache))
            });
        let Some(file) = file else {
            request_results.insert(request, false);
            continue;
        };
        let success = byte_cache.get(&file).is_some_and(|bytes| {
            bead::render::prewarm_image(&file, bytes, rect, geometry.scale, fit).is_ok()
        });
        request_results.insert(request, success);
    }
    let warmed = request_results.values().filter(|success| **success).count();
    Some(WarmResult {
        warmed,
        requested: request_results.len(),
        hydrate_ids: hydrate_ids.into_iter().collect(),
        fallback_scene,
    })
}

fn resolve_wallpaper_handles(scene: &mut bead::render::Scene, entries: &[Json]) {
    for primitive in &mut scene.primitives {
        let Primitive::Image { path, .. } = primitive else {
            continue;
        };
        let Some(handle) = path
            .to_str()
            .and_then(|path| path.strip_prefix("@icon:wallpaper:"))
        else {
            continue;
        };
        let Some((id, field)) = crate::extras::parse_wallpaper_handle(handle) else {
            continue;
        };
        let Some(entry) = entries.iter().find(|entry| entry["id"] == id) else {
            continue;
        };
        let source = entry[field]
            .as_str()
            .filter(|value| !value.is_empty())
            .or_else(|| {
                (field == "preview")
                    .then(|| {
                        entry["thumbnail"]
                            .as_str()
                            .filter(|value| !value.is_empty())
                    })
                    .flatten()
            });
        if let Some(source) = source {
            *path = PathBuf::from(source);
        }
    }
}

/// The same identity stays warm until Bead's large-image cache evicts something (B0440); the old
/// 90 s re-warm redid the whole catalogue on every timeout.
fn still_warm(
    warmed: Option<&(WarmIdentity, u64)>,
    identity: &WarmIdentity,
    evictions: u64,
) -> bool {
    warmed.is_some_and(|(previous, seen)| previous == identity && *seen == evictions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_warmer_sleeps_until_an_event_and_only_failures_retry() {
        // No geometry, no boot, no snapshot, picker open: nothing is pending, so no timed wake.
        assert_eq!(wait(false, 0, false), None);
        assert_eq!(wait(false, 3, false), None);
        // A warmed identity only polls the eviction count.
        assert_eq!(wait(false, 0, true), Some(Duration::from_secs(90)));
        // A failed warm retries soon, backing off to a cap.
        assert_eq!(wait(true, 0, false), Some(Duration::from_secs(2)));
        assert_eq!(wait(true, 2, true), Some(Duration::from_secs(8)));
        assert_eq!(wait(true, 99, false), Some(Duration::from_secs(64)));
        // An empty catalogue is not a failure: no timed wake until its store pokes.
        assert_eq!(wait(retry_unbuilt(&[]), 0, false), None);
        assert!(retry_unbuilt(&[json!({"id": "a"})]));
    }

    #[test]
    fn a_poke_wakes_the_warmer() {
        let (wake, receiver) = mpsc::sync_channel(1);
        *WAKE.lock().unwrap() = Some(wake);
        poke();
        poke();
        assert!(
            receiver.try_recv().is_ok(),
            "the catalogue landing wakes it"
        );
        assert!(receiver.try_recv().is_err(), "pokes coalesce");
        *WAKE.lock().unwrap() = None;
    }

    #[test]
    fn a_warmed_identity_rewarms_only_after_an_eviction() {
        let identity: WarmIdentity = ("boot".into(), "/w/a.png".into(), vec![[1, 2, 3, 4, 5]]);
        let warmed = Some((identity.clone(), 7));
        assert!(
            still_warm(warmed.as_ref(), &identity, 7),
            "no eviction: no re-warm, however long it has been"
        );
        assert!(
            !still_warm(warmed.as_ref(), &identity, 8),
            "an eviction re-warms"
        );
        let other: WarmIdentity = ("boot".into(), "/w/b.png".into(), vec![[1, 2, 3, 4, 5]]);
        assert!(
            !still_warm(warmed.as_ref(), &other, 7),
            "a new wallpaper warms"
        );
        assert!(!still_warm(None, &identity, 7));
    }

    /// A reopened Strand bakes every pearl thumbnail from the warm cache: the warmer warms each at the size Bead bakes
    /// it (B0328 bake_size). At the rest rect, the pearls two slots out and the far ones missed it.
    #[test]
    fn a_reopened_strand_bakes_every_warmed_thumbnail_from_the_cache() {
        use bead::render::tree::{ImagePolicy, TreeCache};
        crate::i18n::init();
        let dir = std::env::temp_dir().join(format!("strand-warm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let entries: Vec<Json> = (0..12)
            .map(|index| {
                let thumbnail = dir.join(format!("thumb-{index:02}.png"));
                image::RgbaImage::from_pixel(320, 200, image::Rgba([40, 90, 20 * index, 255]))
                    .save(&thumbnail)
                    .unwrap();
                json!({"id":format!("/fixture/wallpaper-{index:02}"),"kind":"image","animated":false,
                    "title":"Wallpaper","thumbnail":thumbnail,"preview":"","active":index == 5})
            })
            .collect();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let palette = Palette::read(&root.join("palette.json")).unwrap();
        // The live geometry (WALLPAPER_WARM viewport=1920x1200 size=1900x1140 scale=1.500).
        let geometry = WarmGeometry {
            viewport: (1920., 1200.),
            inner: (1900., 1140.),
            scale: 1.5,
        };
        let warm = warm_catalogue(&root, &palette, &entries, geometry).expect("warmed");
        assert_eq!(warm.warmed, warm.requested);
        // The selected strand at rest with its thumbnails' bytes, as attach_images hands it to the worker.
        let mut scene = warm.fallback_scene.expect("the selected strand");
        scene
            .primitives
            .retain(|p| matches!(p, Primitive::Image { path, .. } if path.starts_with(&dir)));
        (scene.layers, scene.clips) = Default::default();
        for primitive in &scene.primitives {
            if let Primitive::Image { path, .. } = primitive {
                let bytes = std::fs::read(path).unwrap();
                scene.asset_data.insert(path.clone(), bytes.into());
            }
        }
        let thumbnails = scene.primitives.len() as u64;
        let before = bead::render::large_image_cache_stats();
        let mut cache = TreeCache::default().with_image_policy(ImagePolicy::UploadOnly);
        cache.prepare(&scene, geometry.scale).unwrap();
        // The worker prepares each image in its frame, or behind it while it is drawn at opacity 0 (B0377).
        let frame = cache.frame.clone().unwrap();
        for payload in frame.items.iter().filter_map(|item| item.image.clone()) {
            payload.prepare().unwrap();
        }
        while let Some(payload) = cache.next_prefetch() {
            payload.prepare().unwrap();
        }
        let after = bead::render::large_image_cache_stats();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            thumbnails >= 11,
            "the strand shows its pearls: {thumbnails}"
        );
        assert_eq!(after.misses, before.misses, "a pearl missed the warm cache");
        assert_eq!(after.hits - before.hits, thumbnails, "every pearl is a hit");
    }

    fn geometry(width: f32, scale: f32) -> WarmGeometry {
        WarmGeometry {
            viewport: (width, 1000.),
            inner: (width - 20., 980.),
            scale,
        }
    }

    #[test]
    fn every_distinct_output_scale_is_warmed_once_largest_first() {
        let outputs = Outputs::default();
        {
            let mut map = outputs.lock().unwrap();
            map.insert("eDP-1".into(), geometry(1920., 1.5));
            map.insert("DP-1".into(), geometry(3440., 1.0));
            map.insert("DP-2".into(), geometry(3440., 1.0));
            map.insert("half-reported".into(), WarmGeometry::default());
        }
        let first = distinct_geometries(&outputs);
        assert_eq!(first.len(), 2);
        assert_eq!((first[0].viewport.0, first[0].scale), (3440., 1.0));
        assert_eq!((first[1].viewport.0, first[1].scale), (1920., 1.5));
        // Re-reporting never changes the identity, so nothing re-warms.
        assert_eq!(
            first.iter().map(WarmGeometry::bits).collect::<Vec<_>>(),
            distinct_geometries(&outputs)
                .iter()
                .map(WarmGeometry::bits)
                .collect::<Vec<_>>()
        );
    }
}
