//! Shared catalog/preferences/preview behavior. The remaining session front end is ported last.
use crate::{i18n::tr, json, paths::Paths, state, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};
use unicode_casefold::UnicodeCaseFold;
pub const IMAGES: [&str; 7] = ["jpg", "jpeg", "png", "webp", "gif", "tif", "tiff"];
pub const VIDEOS: [&str; 6] = ["mp4", "webm", "mkv", "mov", "avi", "m4v"];
const THUMBNAIL_LIMIT_BYTES: u64 = 256 * 1024;
const PREVIEW_LIMIT_BYTES: u64 = 2 * 1024 * 1024;
/// Cached thumbnails kept beyond the library's own (stale or outside posters); the catalogue keeps every library entry.
const THUMBNAIL_CACHE_COUNT: usize = 128;
/// A single preview outside the catalogue only bounds the cache (the catalogue's row limit); the next
/// catalogue call evicts stale entries.
const THUMBNAIL_CACHE_CEILING: usize = 2048;
/// The picker's catalogue call stops creating thumbnails after this and returns the rest from the cache,
/// inside the daemon's 12 s helper timeout; the shell's thumbnail retries ask for them again.
const CATALOGUE_WORK_BUDGET: Duration = Duration::from_secs(6);

/// What shapes prepared palette data: the pinned Orient engine plus the helper code that
/// assembles the palette from it. Unrelated helper deploys keep every prepared palette.
fn palette_code_identity() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let mut hasher = Sha256::new();
        for source in [
            include_str!("palette_cli.rs"),
            include_str!("orient.rs"),
            include_str!("lacquer.rs"),
        ] {
            hasher.update(source);
        }
        format!("{}:{:x}", crate::orient::engine_id(), hasher.finalize())
    })
}
pub fn atomic(path: &Path, data: &Value) -> Result<()> {
    if state::schema(path).is_some() {
        let mut value = data.clone();
        let entry = state::schema(path).ok_or("Missing state schema")?;
        if value
            .get("version")
            .and_then(Value::as_u64)
            .is_some_and(|version| version > entry.version)
        {
            return Err(state::StateError::Newer.into());
        }
        if entry.shape == "array" {
            if !value.is_array() {
                return Err("Invalid state list".into());
            }
            value = json!({"version":entry.version,"items":value});
        } else {
            value
                .as_object_mut()
                .ok_or("Invalid state object")?
                .insert("version".into(), json!(entry.version));
        }
        state::write_text(path, &(json::dumps(&value, false)? + "\n"))?;
        Ok(())
    } else {
        crate::files::atomic(path, json::dumps(data, false)?.as_bytes())
    }
}
fn nanos(meta: &fs::Metadata) -> i128 {
    i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec())
}

#[derive(Debug)]
pub struct ToolFailure {
    pub command: Vec<String>,
    pub code: i32,
    pub stderr: String,
}
impl std::fmt::Display for ToolFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Command '{}' returned non-zero exit status {}.",
            json::python_repr(&json!(self.command)),
            self.code
        )
    }
}
impl std::error::Error for ToolFailure {}
pub type PaletteCommand = Box<dyn Fn(&[String]) -> Result<Option<String>> + Send + Sync>;

fn cached_thumbnail(path: &Path) -> bool {
    cached_jpeg(path, THUMBNAIL_LIMIT_BYTES)
}

fn cached_preview(path: &Path) -> bool {
    cached_jpeg(path, PREVIEW_LIMIT_BYTES)
}

/// These are written without fsync, so a crash can leave one empty or cut short (compressed
/// btrfs extents are 128 KiB): only a file that ends in the JPEG end-of-image marker counts.
fn cached_jpeg(path: &Path, limit: u64) -> bool {
    use std::os::unix::fs::FileExt;
    let mut end = [0_u8; 2];
    fs::symlink_metadata(path).is_ok_and(|meta| {
        meta.file_type().is_file()
            && (2..=limit).contains(&meta.len())
            && fs::File::open(path)
                .and_then(|file| file.read_exact_at(&mut end, meta.len() - 2))
                .is_ok()
            && end == [0xFF, 0xD9]
    })
}

fn animated_gif(path: &Path, suffix: &str) -> Result<bool> {
    if suffix != "gif" {
        return Ok(false);
    }
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut decoder = options.read_info(fs::File::open(path)?)?;
    let mut count = 0;
    while decoder.read_next_frame()?.is_some() {
        count += 1;
    }
    Ok(count > 1)
}

fn video_poster_key(path: &Path) -> Result<String> {
    let meta = fs::metadata(path)?;
    Ok(format!(
        "{:x}",
        Sha256::digest(format!("{}{}{}", path.display(), meta.len(), nanos(&meta)).as_bytes())
    ))
}

fn trim_thumbnail_cache(
    cache: &Path,
    keep_keys: &std::collections::HashSet<String>,
    spare: usize,
) -> Result<()> {
    let mut files = fs::read_dir(cache)?
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let key = name.strip_suffix("-thumbnail.jpg")?;
            if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some((key.to_owned(), entry.path(), entry.metadata().ok()))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|(_, _, meta)| {
        std::cmp::Reverse(
            meta.as_ref()
                .and_then(|meta| meta.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH),
        )
    });
    let protected = files
        .iter()
        .filter(|(key, _, meta)| {
            keep_keys.contains(key)
                && meta.as_ref().is_some_and(|meta| {
                    meta.file_type().is_file() && meta.len() <= THUMBNAIL_LIMIT_BYTES
                })
        })
        .count()
        .min(spare);
    let mut kept = 0;
    for (key, path, meta) in files {
        let valid = meta
            .as_ref()
            .is_some_and(|meta| meta.file_type().is_file() && meta.len() <= THUMBNAIL_LIMIT_BYTES);
        if !valid {
            let _ = fs::remove_file(path);
            let preview = cache.join(format!("{key}-preview.jpg"));
            if preview.exists() {
                fs::remove_file(preview)?;
            }
        } else if keep_keys.contains(&key) || kept < spare.saturating_sub(protected) {
            if !keep_keys.contains(&key) {
                kept += 1;
            }
        } else {
            fs::remove_file(path)?;
            let preview = cache.join(format!("{key}-preview.jpg"));
            if preview.exists() {
                fs::remove_file(preview)?;
            }
        }
    }
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(key) = name.strip_suffix("-preview.jpg") else {
            continue;
        };
        if key.len() == 64
            && key.bytes().all(|b| b.is_ascii_hexdigit())
            && !cached_thumbnail(&cache.join(format!("{key}-thumbnail.jpg")))
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// The poster-independent state a palette marker hashes (Media::marker_inputs).
struct MarkerInputs {
    active: Value,
    engine: String,
    scheme: Value,
    config: Value,
    settings: Value,
    saved: Value,
}

pub struct Media {
    pub paths: Paths,
    pub assets: PathBuf,
    pub library: PathBuf,
    pub cache_path: PathBuf,
    pub state_path: PathBuf,
    pub prefs_path: PathBuf,
    pub now_ms: Option<i64>,
    pub hour: Option<u32>,
    pub palette_command: Option<PaletteCommand>,
}
/// Prepared palettes kept on disk: a whole library in both modes (the owner's 257 items x 2). At 64, browsing
/// evicted palettes the next visit had to recompute, ~7.5 s of CPU per 4K clip. A file is ~130-190 KB, about half of
/// it Orient's 64-cluster list (which the salient vivid accents read), so 512 is ~65-95 MB.
pub(crate) const PALETTE_CACHE_COUNT: usize = 512;
const PALETTE_PREWARM_COUNT: usize = 32;
const CATALOGUE_PALETTE_LIMIT: usize = 64;

fn trim_palette_cache(cache: &Path, keep: usize) -> Result<()> {
    let mut entries = fs::read_dir(cache)?
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let key = name.strip_suffix(".palette.json")?;
            if key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            Some((
                metadata.modified().unwrap_or(std::time::UNIX_EPOCH),
                entry.path(),
            ))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in entries.into_iter().skip(keep) {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn selection_generation_matches(requested: &str, current: &str) -> Result<bool> {
    Ok(requested.parse::<u64>()? == current.trim().parse::<u64>()?)
}
impl Media {
    pub fn new(paths: Paths, assets: PathBuf) -> Result<Self> {
        let fallback = paths.home.join("Pictures/Wallpapers");
        let config = state::read(&paths.config.join("cli.json"), json!({}))?;
        let library = if let Some(value) = config["wallpaper"]["directory"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains('\0'))
        {
            crate::paths::expand(Path::new(value))?
        } else {
            fallback
        };
        Ok(Self {
            cache_path: paths.cache.join("wallpaper-media"),
            state_path: paths.state.join("wallpaper"),
            prefs_path: paths.config.join("wallpaper-picker.json"),
            paths,
            assets,
            library,
            now_ms: None,
            hour: None,
            palette_command: None,
        })
    }
    pub fn cache(&self) -> PathBuf {
        self.cache_path.clone()
    }
    pub fn wallpaper_state(&self) -> PathBuf {
        self.state_path.clone()
    }
    pub fn preferences_path(&self) -> PathBuf {
        self.prefs_path.clone()
    }
    fn selection_generation_current(&self) -> Result<bool> {
        let Ok(generation) = std::env::var("NACRE_WALLPAPER_GENERATION") else {
            return Ok(true);
        };
        let generation = generation.parse::<u64>()?;
        let current =
            fs::read_to_string(self.wallpaper_state().join("current-selection-generation"))?;
        selection_generation_matches(&generation.to_string(), &current)
    }
    fn atomic_selection_value(&self, path: &Path, value: &Value) -> Result<()> {
        let _publication = crate::classic_state::publication_lock(&self.paths)?;
        if !self.selection_generation_current()? {
            return Err("Wallpaper selection superseded".into());
        }
        atomic(path, value)
    }
    pub fn session() -> Result<Value> {
        Self::session_on(&zbus::blocking::Connection::system()?)
    }
    fn session_on(connection: &zbus::blocking::Connection) -> Result<Value> {
        use zbus::blocking::Proxy;
        use zbus::zvariant::OwnedObjectPath;
        let proxy = |path: &str, interface: &str| -> Result<Proxy<'_>> {
            Ok(zbus::blocking::proxy::Builder::new(connection)
                .destination("org.freedesktop.login1")?
                .path(path.to_owned())?
                .interface(interface.to_owned())?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()?)
        };
        let manager = proxy("/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
        let user: OwnedObjectPath = manager.call("GetUser", &(nix::unistd::getuid().as_raw(),))?;
        let user = proxy(user.as_str(), "org.freedesktop.login1.User")?;
        let (display, path): (String, OwnedObjectPath) = user.get_property("Display")?;
        if display.is_empty() {
            return Ok(json!({"locked":false,"path":""}));
        }
        let session = proxy(path.as_str(), "org.freedesktop.login1.Session")?;
        let locked: bool = session.get_property("LockedHint")?;
        let path: OwnedObjectPath = manager.call("GetSession", &(display,))?;
        Ok(json!({"locked":locked,"path":path.as_str()}))
    }
    /// Preserve Pillow's mode-dependent thumbnail before converting to luminance.
    pub fn wallpaper_mode_pixels(path: &Path) -> Result<image::GrayImage> {
        use image::{DynamicImage, ImageDecoder, ImageFormat};
        let bytes = fs::read(path)?;
        let format = image::guess_format(&bytes)?;
        let color_type = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()?
            .into_decoder()?
            .color_type();
        let alpha = matches!(
            color_type,
            image::ColorType::Rgba8
                | image::ColorType::Rgba16
                | image::ColorType::La8
                | image::ColorType::La16
        );
        let palette =
            format == ImageFormat::Gif || (format == ImageFormat::Png && bytes.get(25) == Some(&3));
        let source = if format == ImageFormat::Jpeg {
            DynamicImage::ImageRgb8(crate::image_paint::draft_source(path, 128, false)?)
        } else {
            DynamicImage::ImageRgba8(orient_decoder::load_rgba(path)?)
        };
        let image = if palette {
            // P-mode thumbnails use nearest sampling, including its aspect rounding.
            let (width, height) = (source.width(), source.height());
            let (w, h) = if width <= 64 && height <= 64 {
                (width, height)
            } else {
                let aspect = f64::from(width) / f64::from(height);
                let choose = |n: f64, horizontal: bool| {
                    let error = |value: f64| {
                        if horizontal {
                            (aspect - value / 64.0).abs()
                        } else if value == 0.0 {
                            0.0
                        } else {
                            (aspect - 64.0 / value).abs()
                        }
                    };
                    if error(n.floor()) <= error(n.ceil()) {
                        n.floor().max(1.0) as u32
                    } else {
                        n.ceil().max(1.0) as u32
                    }
                };
                if width <= height {
                    (choose(64.0 * aspect, true), 64)
                } else {
                    (64, choose(64.0 / aspect, false))
                }
            };
            image::imageops::resize(
                &source.to_rgba8(),
                w,
                h,
                image::imageops::FilterType::Nearest,
            )
        } else if !alpha {
            DynamicImage::ImageRgb8(orient_decoder::thumbnail_rgb(
                &source.to_rgb8(),
                (64, 64),
                orient_decoder::Filter::Bicubic,
            )?)
            .to_rgba8()
        } else {
            orient_decoder::thumbnail_rgba(
                &source.to_rgba8(),
                (64, 64),
                orient_decoder::Filter::Bicubic,
            )?
        };
        Ok(image::GrayImage::from_fn(
            image.width(),
            image.height(),
            |x, y| {
                let p = image[(x, y)];
                image::Luma([((19595 * u32::from(p[0])
                    + 38470 * u32::from(p[1])
                    + 7471 * u32::from(p[2])
                    + 32768)
                    >> 16) as u8])
            },
        ))
    }
    pub fn wallpaper_mode(path: &Path) -> Result<&'static str> {
        let image = Self::wallpaper_mode_pixels(path)?;
        let sum: u64 = image.pixels().map(|p| u64::from(p[0])).sum();
        Ok(
            if sum >= 140 * u64::from(image.width()) * u64::from(image.height()) {
                "light"
            } else {
                "dark"
            },
        )
    }
    pub fn settings(&self) -> Result<Value> {
        let prefs = self.preferences_path();
        let saved = crate::owned_settings::read(&prefs, "wallpaper-picker", json!({}))?;
        self.settings_with(saved)
    }
    fn settings_with(&self, saved: Value) -> Result<Value> {
        let prefs = self.preferences_path();
        let mut result = json!({"kind":"static","paused":false,"motionMode":"full","pauseCovered":true,"rotationEnabled":false,"rotationMinutes":30,"rotationKind":"all","rotationShuffle":true,"palettePreset":"wallpaper","paletteMode":"dark","paletteAutoMode":false,"paletteHarmony":false,"palettePersonality":"natural"});
        // `layout` belonged to the retired carousel/spotlight/hexagon pickers: dropped, never an error.
        for (key, value) in saved.as_object().ok_or("Invalid picker preferences")? {
            if key != "layout" {
                result[key] = value.clone();
            }
        }
        let personality = result["palettePersonality"].clone();
        if result.get("paletteBackgroundFromWallpaper").is_none() {
            result["paletteBackgroundFromWallpaper"] = json!(personality != "natural");
        }
        if personality == "source" {
            result["palettePersonality"] = json!("natural");
        }
        if json::truthy(&result["rotationEnabled"]) && !json::truthy(&result["rotationAnchorMs"]) {
            result["rotationAnchorMs"] = json!(if prefs.exists() {
                let meta = fs::metadata(&prefs)?;
                ((meta.mtime() as f64 + meta.mtime_nsec() as f64 / 1e9) * 1000.0) as i64
            } else {
                0
            });
        }
        Ok(result)
    }
    pub fn media_state(&self) -> Result<Value> {
        let path = self.wallpaper_state().join("media.json");
        let mut value = state::read(&path, json!({}))?;
        if json::truthy(&value) && !json::truthy(&value["appliedAtMs"]) {
            let meta = fs::metadata(&path)?;
            value["appliedAtMs"] =
                json!(((meta.mtime() as f64 + meta.mtime_nsec() as f64 / 1e9) * 1000.0) as i64);
        }
        Ok(value)
    }
    pub fn palette_presets(&self) -> Result<Value> {
        let mut presets = state::read(&self.assets.join("palette-presets.json"), json!([]))?;
        let stored = crate::owned_settings::read(
            &self.paths.config.join("colors.json"),
            "colors",
            json!({}),
        )?;
        let id = regex::Regex::new(r"^[0-9a-f]{16}$")?;
        if let Some(favorites) = stored["favorites"].as_array() {
            for favorite in favorites {
                if !favorite["id"].as_str().is_some_and(|s| id.is_match(s)) {
                    continue;
                }
                presets.as_array_mut().ok_or("Invalid palette presets")?.push(json!({"id":format!("favorite:{}",favorite["id"].as_str().unwrap()),"name":favorite["name"],"seed":favorite["palette"]["colours"]["overtone"],"group":"saved","swatches":favorite["swatches"],"surface":favorite["modes"]["dark"]["frame"],"modes":favorite["modes"]}));
            }
        }
        presets
            .as_array_mut()
            .ok_or("Invalid palette presets")?
            .extend(
                crate::theme_bundles::catalog(&self.assets)?
                    .as_array()
                    .ok_or("Invalid bundles")?
                    .clone(),
            );
        Ok(presets)
    }
    pub fn preference(&self, value: &Value) -> Result<Value> {
        let mut value = value.clone();
        if let Some(object) = value.as_object_mut() {
            object.remove("layout");
        }
        if value["palettePersonality"] == "source" {
            value["palettePersonality"] = json!("natural");
            if value.get("paletteBackgroundFromWallpaper").is_none() {
                value["paletteBackgroundFromWallpaper"] = json!(true);
            }
        }
        let presets = self.palette_presets()?;
        let mut palette_ids = vec![json!("wallpaper")];
        palette_ids.extend(
            presets
                .as_array()
                .ok_or("Invalid presets")?
                .iter()
                .map(|p| p["id"].clone()),
        );
        let choices = [
            ("kind", vec![json!("static"), json!("dynamic")]),
            (
                "motionMode",
                vec![json!("full"), json!("battery"), json!("still")],
            ),
            (
                "rotationKind",
                vec![json!("all"), json!("static"), json!("dynamic")],
            ),
            ("paletteMode", vec![json!("dark"), json!("light")]),
            (
                "palettePersonality",
                [
                    "natural", "pigment", "harmony", "pop", "mist", "vivid", "pearl", "tide",
                ]
                .into_iter()
                .map(|s| json!(s))
                .collect(),
            ),
            ("palettePreset", palette_ids),
        ];
        let booleans = [
            "paused",
            "pauseCovered",
            "rotationEnabled",
            "rotationShuffle",
            "paletteHarmony",
            "paletteAutoMode",
            "paletteBackgroundFromWallpaper",
        ];
        let Some(object) = value.as_object().filter(|values| {
            values.keys().all(|key| {
                choices.iter().any(|(name, _)| *name == key)
                    || booleans.contains(&key.as_str())
                    || key == "rotationMinutes"
            })
        }) else {
            return Err(tr(
                "helper.wallpaper-media.unknown-picker-preference",
                "Unknown picker preference",
            )
            .into());
        };
        for (key, value) in object {
            if choices
                .iter()
                .any(|(name, allowed)| *name == key && !allowed.contains(value))
            {
                return Err(tr(
                    "helper.wallpaper-media.invalid-picker-preference",
                    "Invalid picker preference",
                )
                .into());
            }
            if booleans.contains(&key.as_str()) && !value.is_boolean() {
                return Err(tr(
                    "helper.wallpaper-media.expected-a-boolean-preference",
                    "Expected a boolean preference",
                )
                .into());
            }
            if key == "rotationMinutes" && !value.as_i64().is_some_and(|n| (5..=1440).contains(&n))
            {
                return Err(tr(
                    "helper.wallpaper-media.choose-a-wallpaper-interval-between-5-and-1440-minutes",
                    "Choose a wallpaper interval between 5 and 1440 minutes",
                )
                .into());
            }
        }
        let prefs = self.preferences_path();
        fs::create_dir_all(prefs.parent().ok_or("Missing preference directory")?)?;
        let _guard = crate::files::lock(&prefs.with_extension("lock"))?;
        let mut document =
            crate::owned_settings::Document::open(&prefs, "wallpaper-picker", json!({}))?;
        let mut result = self.settings_with(document.data.clone())?;
        let previous = result.clone();
        for (key, value) in object {
            result[key] = value.clone();
        }
        if (json::truthy(&result["rotationEnabled"]) && !json::truthy(&previous["rotationEnabled"]))
            || ["rotationMinutes", "rotationKind"]
                .iter()
                .any(|key| object.get(*key).is_some_and(|v| *v != previous[*key]))
        {
            result["rotationAnchorMs"] = json!(self
                .now_ms
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()));
        }
        if !document.save(&result)? {
            atomic(&prefs, &result)?;
        }
        Ok(result)
    }
    pub fn preview_key(poster: &Path) -> Result<String> {
        let meta = fs::metadata(poster)?;
        Ok(format!(
            "{:x}",
            Sha256::digest(
                format!(
                    "{}{}{}preview-v1",
                    poster.display(),
                    meta.len(),
                    nanos(&meta)
                )
                .as_bytes()
            )
        ))
    }
    pub fn previews(&self, poster: &Path) -> Result<Value> {
        self.previews_preserving(poster, None)
    }
    fn previews_preserving(
        &self,
        poster: &Path,
        mut keep_keys: Option<&mut std::collections::HashSet<String>>,
    ) -> Result<Value> {
        let key = Self::preview_key(poster)?;
        let cache = self.cache();
        fs::create_dir_all(&cache)?;
        let thumb = cache.join(format!("{key}-thumbnail.jpg"));
        let preview = cache.join(format!("{key}-preview.jpg"));
        if !cached_thumbnail(&thumb) || !cached_preview(&preview) {
            let image =
                image::DynamicImage::ImageRgba8(orient_decoder::load_rgba_oriented(poster)?)
                    .to_rgb8();
            if !cached_thumbnail(&thumb) {
                let resized = orient_decoder::thumbnail_rgb(
                    &image,
                    (640, 400),
                    orient_decoder::Filter::Lanczos,
                )?;
                let mut encoded = None;
                for quality in [88, 80, 72, 64, 56, 48] {
                    let bytes = crate::image_paint::encode_jpeg(&resized, quality)?;
                    if bytes.len() as u64 <= THUMBNAIL_LIMIT_BYTES {
                        encoded = Some(bytes);
                        break;
                    }
                }
                let bytes = encoded.ok_or("Wallpaper thumbnail exceeds the cache entry limit")?;
                crate::files::replace(&thumb, &bytes)?;
            }
            if !cached_preview(&preview) {
                let resized = orient_decoder::thumbnail_rgb(
                    &image,
                    (1600, 1000),
                    orient_decoder::Filter::Lanczos,
                )?;
                let mut encoded = None;
                for quality in [88, 80, 72, 64, 56, 48] {
                    let bytes = crate::image_paint::encode_jpeg(&resized, quality)?;
                    if bytes.len() as u64 <= PREVIEW_LIMIT_BYTES {
                        encoded = Some(bytes);
                        break;
                    }
                }
                let bytes = encoded.ok_or("Wallpaper preview exceeds the cache entry limit")?;
                crate::files::replace(&preview, &bytes)?;
            }
        }
        if let Some(keep_keys) = keep_keys.as_mut() {
            // The catalogue trims once at the end, keeping every library entry.
            keep_keys.insert(key.clone());
        } else {
            trim_thumbnail_cache(
                &cache,
                &std::collections::HashSet::from([key.clone()]),
                THUMBNAIL_CACHE_CEILING,
            )?;
        }
        Ok(json!({"thumbnail":thumb,"preview":preview}))
    }
    pub fn describe(&self, path: &Path) -> Result<Value> {
        self.describe_preserving(path, None)
    }
    fn describe_preserving(
        &self,
        path: &Path,
        keep_keys: Option<&mut std::collections::HashSet<String>>,
    ) -> Result<Value> {
        let path = crate::paths::weak_canonical(&crate::paths::expand(path)?)?;
        let suffix = path
            .extension()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !path.is_file()
            || (!IMAGES.contains(&suffix.as_str()) && !VIDEOS.contains(&suffix.as_str()))
        {
            return Err(tr(
                "helper.wallpaper-media.select-a-local-image-gif-or-video",
                "Select a local image, GIF or video",
            )
            .into());
        }
        let animated = animated_gif(&path, &suffix)?;
        let dynamic = VIDEOS.contains(&suffix.as_str()) || animated;
        let mut poster = path.clone();
        if dynamic {
            let key = video_poster_key(&path)?;
            let cache = self.cache();
            fs::create_dir_all(&cache)?;
            poster = cache.join(format!("{key}.png"));
            if !poster.exists() {
                let temporary = tempfile::Builder::new()
                    .prefix("tmp")
                    .suffix(".png")
                    .tempfile_in(&cache)?;
                if animated {
                    fs::write(
                        temporary.path(),
                        orient_decoder::rgb_preview_png(&path, (1920, 1080), 0.0)?,
                    )?;
                } else {
                    let args = ["-nostdin", "-v", "error", "-threads", "2", "-i"]
                        .map(str::to_owned)
                        .into_iter()
                        .chain([
                            path.to_string_lossy().into_owned(),
                            "-frames:v".into(),
                            "1".into(),
                            "-vf".into(),
                            "scale=1920:1080:force_original_aspect_ratio=decrease".into(),
                            "-y".into(),
                            temporary.path().to_string_lossy().into_owned(),
                        ])
                        .collect::<Vec<_>>();
                    let output =
                        crate::process::run_bytes("ffmpeg", &args, None, Duration::from_secs(30))?;
                    if !output.status.success() {
                        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                        eprintln!("Video poster extraction: {stderr}");
                        return Err(ToolFailure {
                            command: std::iter::once("ffmpeg".into()).chain(args).collect(),
                            code: output.status.code().unwrap_or(1),
                            stderr,
                        }
                        .into());
                    }
                }
                orient_decoder::load_rgba(temporary.path())?;
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(temporary.path(), fs::Permissions::from_mode(0o600))?;
                temporary.persist(&poster)?;
            }
        }
        let preview = self.previews_preserving(&poster, keep_keys)?;
        Ok(
            json!({"path":path,"name":path.file_stem().unwrap_or_default().to_string_lossy().replace('_'," "),"poster":poster,"dynamic":dynamic,"animated":animated,"thumbnail":preview["thumbnail"],"preview":preview["preview"]}),
        )
    }
    pub fn catalog(&self) -> Result<Value> {
        self.catalog_with_ids(None)
    }

    fn catalogue_metadata(&self, path: &Path, suffix: &str) -> Result<Value> {
        let animated = animated_gif(path, suffix).unwrap_or(false);
        let dynamic = VIDEOS.contains(&suffix) || animated;
        let poster = if dynamic {
            let cached = self
                .cache()
                .join(format!("{}.png", video_poster_key(path)?));
            if cached.is_file() {
                cached
            } else {
                path.to_path_buf()
            }
        } else {
            path.to_path_buf()
        };
        let (thumbnail, preview) = if poster.is_file() {
            let key = Self::preview_key(&poster)?;
            let cache = self.cache();
            let thumbnail = cache.join(format!("{key}-thumbnail.jpg"));
            let preview = cache.join(format!("{key}-preview.jpg"));
            (
                if cached_thumbnail(&thumbnail) {
                    thumbnail.to_string_lossy().into_owned()
                } else {
                    String::new()
                },
                if cached_preview(&preview) {
                    preview.to_string_lossy().into_owned()
                } else {
                    String::new()
                },
            )
        } else {
            (String::new(), String::new())
        };
        Ok(json!({
            "path":path,
            "name":path.file_stem().unwrap_or_default().to_string_lossy().replace('_'," "),
            "poster":poster,
            "dynamic":dynamic,
            "animated":animated,
            "thumbnail":thumbnail,
            "preview":preview
        }))
    }

    pub fn catalog_with_ids(&self, ids: Option<&[String]>) -> Result<Value> {
        self.catalog_within(ids, None)
    }

    /// `budget` bounds thumbnail creation (the first requested entry is always attempted); entries
    /// past it come back from the cache, as unrequested ones do.
    pub fn catalog_within(
        &self,
        ids: Option<&[String]>,
        budget: Option<Duration>,
    ) -> Result<Value> {
        let started = std::time::Instant::now();
        let mut attempted = 0usize;
        let inputs = self.marker_inputs()?;
        fs::create_dir_all(&self.library)?;
        // A read-only library still lists, and an unreadable subfolder is skipped; an unreadable
        // library fails here, since an empty picker would hide it.
        fs::read_dir(&self.library)?;
        let _ = fs::create_dir_all(self.library.join("Dynamic"));
        let mut entries = walkdir::WalkDir::new(&self.library)
            .min_depth(1)
            .into_iter()
            .filter_map(|entry| Some(entry.ok()?.into_path()))
            .collect::<Vec<_>>();
        entries.sort_by_key(|path| path.to_string_lossy().case_fold().collect::<String>());
        let (mut rows, mut errors) = (Vec::new(), Vec::new());
        let requested = ids.map(|ids| {
            ids.iter()
                .cloned()
                .collect::<std::collections::HashSet<_>>()
        });
        let mut keep_keys = std::collections::HashSet::new();
        let mut palette_count = 0usize;
        let full_catalogue = requested.as_ref().is_none_or(|ids| ids.is_empty());
        for path in entries {
            let suffix = path
                .extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if path.is_file()
                && (IMAGES.contains(&suffix.as_str()) || VIDEOS.contains(&suffix.as_str()))
            {
                let canonical = crate::paths::weak_canonical(&path)?;
                let id = canonical.to_string_lossy().into_owned();
                let materialize = requested
                    .as_ref()
                    .is_none_or(|requested| requested.contains(&id))
                    && (attempted == 0 || budget.is_none_or(|budget| started.elapsed() < budget));
                if materialize {
                    attempted += 1;
                    match self.describe_preserving(&canonical, Some(&mut keep_keys)) {
                        Ok(mut value) => {
                            let targeted = requested
                                .as_ref()
                                .is_some_and(|requested| requested.contains(&id));
                            if (targeted || full_catalogue)
                                && palette_count < CATALOGUE_PALETTE_LIMIT
                                && self.attach_cached_palette(&mut value, &inputs)?
                            {
                                palette_count += 1;
                            }
                            rows.push(value)
                        }
                        Err(_) => {
                            errors.push(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            );
                            if requested.is_some() {
                                let mut value = self.catalogue_metadata(&canonical, &suffix)?;
                                let targeted = requested
                                    .as_ref()
                                    .is_some_and(|requested| requested.contains(&id));
                                if (targeted || full_catalogue)
                                    && palette_count < CATALOGUE_PALETTE_LIMIT
                                    && self.attach_cached_palette(&mut value, &inputs)?
                                {
                                    palette_count += 1;
                                }
                                rows.push(value);
                            }
                        }
                    }
                } else {
                    let mut value = self.catalogue_metadata(&canonical, &suffix)?;
                    let targeted = requested
                        .as_ref()
                        .is_some_and(|requested| requested.contains(&id));
                    if (targeted || full_catalogue)
                        && palette_count < CATALOGUE_PALETTE_LIMIT
                        && self.attach_cached_palette(&mut value, &inputs)?
                    {
                        palette_count += 1;
                    }
                    rows.push(value);
                }
            }
        }
        if requested.is_none() {
            for row in rows.iter_mut().filter(|row| row["dynamic"] == false) {
                let still = Path::new(row["path"].as_str().unwrap_or_default());
                if let Err(error) = crate::daemon::active_wallpaper::publishable_still(still) {
                    row["refused"] = json!(error.to_string());
                }
            }
        }
        // Keep every library entry's thumbnail: a fixed count below the library size made each call
        // regenerate them all (260 files: 85-122 s).
        keep_keys.extend(rows.iter().filter_map(|row| {
            Path::new(row["thumbnail"].as_str()?)
                .file_name()?
                .to_str()?
                .strip_suffix("-thumbnail.jpg")
                .map(str::to_owned)
        }));
        let cache = self.cache();
        if cache.is_dir() {
            if let Err(error) = trim_thumbnail_cache(&cache, &keep_keys, THUMBNAIL_CACHE_COUNT) {
                eprintln!("Wallpaper thumbnail cache trim: {error}");
            }
            if let Err(error) = self.trim_posters(&rows) {
                eprintln!("Wallpaper poster cache trim: {error}");
            }
        }
        let presets = self.palette_presets()?;
        let palettes=presets.as_array().ok_or("Invalid palette presets")?.iter().map(|item|json!({"id":item["id"],"name":item["name"],"seed":item["seed"],"group":item["group"],"swatches":[item["modes"]["dark"]["primary"],item["modes"]["dark"]["secondary"],item["modes"]["dark"]["tertiary"]],"surface":item["modes"]["dark"]["surface"]})).collect::<Vec<_>>();
        Ok(
            json!({"entries":rows,"preferences":self.settings()?,"media":self.media_state()?,"errors":errors,"palettes":palettes}),
        )
    }
    /// A video's poster is keyed by its size and mtime, so an edited or removed video left one
    /// behind. Keep those of the library's entries and of the current wallpaper.
    fn trim_posters(&self, rows: &[Value]) -> Result<()> {
        let presentation = state::read(&self.paths.state.join("presentation.json"), json!({}))?;
        let current = [self.media_state()?, presentation];
        let keep = rows
            .iter()
            .chain(&current)
            .filter_map(|item| Path::new(item["poster"].as_str()?).file_name())
            .collect::<std::collections::HashSet<_>>();
        for entry in fs::read_dir(self.cache())?.filter_map(std::result::Result::ok) {
            let name = entry.file_name();
            let poster = name
                .to_str()
                .and_then(|name| name.strip_suffix(".png"))
                .is_some_and(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
            // An hour's grace covers a selection that made its poster and has not published it yet.
            let settled = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok()?.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(3600));
            if poster && settled && !keep.contains(name.as_os_str()) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
    fn attach_cached_palette(&self, item: &mut Value, inputs: &MarkerInputs) -> Result<bool> {
        let Some(poster) = item["poster"].as_str().map(Path::new) else {
            return Ok(false);
        };
        let source = item["path"].as_str().map(Path::new);
        let (scheme, settings) = (&inputs.scheme, &inputs.settings);
        let automatic = json::truthy(&settings["paletteAutoMode"]);
        let selected_mode = settings["paletteMode"].as_str().unwrap_or("dark");
        let modes = if automatic {
            vec![
                Some(selected_mode),
                Some(if selected_mode == "dark" {
                    "light"
                } else {
                    "dark"
                }),
            ]
        } else {
            vec![None]
        };
        let mut cached = None;
        for mode in modes {
            let Ok(marker) = self.palette_marker_with(
                inputs,
                poster,
                scheme["flavour"].as_str().unwrap_or("default"),
                None,
                source,
                mode,
                None,
            ) else {
                continue;
            };
            if let Ok(data) = state::read(&marker, json!({})) {
                if data.is_object() && data["input"].is_object() && data["source"].is_object() {
                    cached = Some(data);
                    break;
                }
            }
        }
        let Some(data) = cached else { return Ok(false) };
        let Some(colours) = data["colours"].as_object() else {
            return Ok(false);
        };
        let Some(mode) = data["mode"]
            .as_str()
            .filter(|mode| matches!(*mode, "dark" | "light"))
        else {
            return Ok(false);
        };
        let mut normalized = serde_json::Map::new();
        for name in ["background", "onSurface", "primary"] {
            let Some(value) = colours.get(name).and_then(Value::as_str) else {
                return Ok(false);
            };
            let value = value.strip_prefix('#').unwrap_or(value);
            if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Ok(false);
            }
            normalized.insert(
                name.into(),
                json!(format!("#{}", value.to_ascii_lowercase())),
            );
        }
        if colours.len() > nacre_protocol::wallpaper::PALETTE_ROLES_MAX
            || colours
                .keys()
                .any(|name| name.is_empty() || name.len() > 64)
            || data["mode"].as_str() != Some(mode)
            || !data["input"].is_object()
            || !data["source"].is_object()
        {
            return Ok(false);
        }
        for (name, value) in colours {
            if normalized.contains_key(name) {
                continue;
            }
            let Some(colour) = value
                .as_str()
                .map(|value| value.strip_prefix('#').unwrap_or(value))
            else {
                continue;
            };
            if colour.len() == 6 && colour.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                normalized.insert(
                    name.clone(),
                    json!(format!("#{}", colour.to_ascii_lowercase())),
                );
            }
        }
        item["palette"] = json!({"mode":mode,"colours":normalized});
        Ok(true)
    }
    pub fn prepared_theme(
        &self,
        publisher: &mut crate::classic_state::Publisher,
        poster: &Path,
        live: bool,
    ) -> Result<bool> {
        let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
        let settings = self.settings()?;
        let mode = settings["paletteMode"]
            .as_str()
            .or_else(|| scheme["mode"].as_str())
            .unwrap_or("dark");
        let marker = self.palette_marker(
            poster,
            scheme["flavour"].as_str().unwrap_or("default"),
            None,
            None,
            Some(mode),
            None,
        )?;
        if !marker.exists() {
            return Ok(false);
        }
        let outcome = (|| -> Result<bool> {
            let data = state::read(&marker, json!({}))?;
            if !data.is_object() || !data["input"].is_object() || !data["source"].is_object() {
                return Ok(false);
            }
            if data["input"]["harmony"]
                != settings
                    .get("paletteHarmony")
                    .cloned()
                    .unwrap_or(json!(false))
            {
                return Ok(false);
            }
            let Some(digest) = data["source"]["digest"].as_str().filter(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }) else {
                return Ok(false);
            };
            let thumbnail = self
                .paths
                .cache
                .join("wallpapers")
                .join(digest)
                .join("thumbnail.jpg");
            publisher.commit_prepared(poster, &data, &thumbnail, live, true)
        })();
        match outcome {
            Ok(value) => Ok(value),
            Err(error) => {
                eprintln!("Prepared wallpaper treatment: {error}");
                Ok(false)
            }
        }
    }
    fn execute_cli(
        &self,
        cli: &mut crate::palette_cli::Cli,
        words: Vec<String>,
        command: Vec<String>,
    ) -> Result<()> {
        if let Some(operation) = &self.palette_command {
            return operation(&command).map(|_| ());
        }
        // The previous child had captured/discarded stdout; keep the same stream boundary.
        let stream = std::env::var_os("NACRE_PRESENTATION_STREAM");
        std::env::remove_var("NACRE_PRESENTATION_STREAM");
        let result = crate::palette_cli::parse(&words).and_then(|args| cli.execute(&args));
        if let Some(value) = stream {
            std::env::set_var("NACRE_PRESENTATION_STREAM", value);
        }
        result.map(|_| ()).map_err(|error| {
            let code = if error.is::<crate::palette_cli::Usage>() {
                2
            } else {
                1
            };
            eprintln!("Wallpaper palette publication: {error}");
            Box::new(ToolFailure {
                command,
                code,
                stderr: error.to_string(),
            }) as Box<dyn std::error::Error + Send + Sync>
        })
    }
    pub fn theme(&self, cli: &mut crate::palette_cli::Cli, value: &Value) -> Result<Value> {
        let allowed = [
            "palettePreset",
            "paletteMode",
            "paletteAutoMode",
            "paletteAccent",
            "paletteHarmony",
            "palettePersonality",
            "paletteBackgroundFromWallpaper",
        ];
        let Some(values) = value
            .as_object()
            .filter(|v| !v.is_empty() && v.keys().all(|key| allowed.contains(&key.as_str())))
        else {
            return Err(tr(
                "helper.wallpaper-media.unknown-appearance-preference",
                "Unknown appearance preference",
            )
            .into());
        };
        let accent = values.get("paletteAccent").filter(|v| !v.is_null());
        if accent.is_some_and(|value| {
            !value.as_str().is_some_and(|value| {
                value == "auto"
                    || (value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            })
        }) {
            return Err(tr(
                "helper.wallpaper-media.choose-a-valid-wallpaper-accent",
                "Choose a valid wallpaper accent",
            )
            .into());
        }
        let previous = self.settings()?;
        let mut changes = values.clone();
        changes.shift_remove("paletteAccent");
        if values.contains_key("paletteMode") && !values.contains_key("paletteAutoMode") {
            changes.insert("paletteAutoMode".into(), json!(false));
        } else if values.contains_key("palettePreset") && !values.contains_key("paletteMode") {
            // A picked theme keeps the mode on screen.
            let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
            let mode = scheme.get("mode").unwrap_or(&previous["paletteMode"]);
            changes.insert("paletteMode".into(), mode.clone());
        }
        if let Some(value) = values.get("paletteHarmony") {
            changes.insert(
                "palettePersonality".into(),
                json!(if json::truthy(value) {
                    "harmony"
                } else {
                    "natural"
                }),
            );
        }
        if let Some(value) = values.get("palettePersonality") {
            changes.insert("paletteHarmony".into(), json!(value == "harmony"));
        }
        if accent.is_some() {
            changes.insert("palettePreset".into(), json!("wallpaper"));
        }
        let active = state::read(&self.wallpaper_state().join("media.json"), json!({}))?;
        let poster = match active["poster"].as_str().filter(|v| !v.is_empty()) {
            Some(value) => value.to_owned(),
            None => match fs::read_to_string(self.wallpaper_state().join("last.txt")) {
                Ok(value) => value.trim().to_owned(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(error) => return Err(error.into()),
            },
        };
        if poster.is_empty() || !Path::new(&poster).is_file() {
            return Err(tr(
                "helper.wallpaper-media.choose-a-wallpaper-before-changing-its-palette",
                "Choose a wallpaper before changing its palette",
            )
            .into());
        }
        if json::truthy(
            changes
                .get("paletteAutoMode")
                .unwrap_or(&previous["paletteAutoMode"]),
        ) {
            changes.insert(
                "paletteMode".into(),
                json!(Self::wallpaper_mode(Path::new(&poster))?),
            );
        }
        let result = self.preference(&json!(changes))?;
        let outcome = (|| -> Result<()> {
            if result["palettePreset"] == "wallpaper"
                && accent.is_none()
                && self.prepared_theme(&mut cli.publisher, Path::new(&poster), true)?
            {
                return Ok(());
            }
            let words = if let Some(accent) = accent {
                let mut words = vec!["scheme".into(), "set".into(), "-n".into(), "dynamic".into()];
                if let Some(mode) = changes.get("paletteMode") {
                    words.extend([
                        "-m".into(),
                        mode.as_str().ok_or("Invalid palette mode")?.into(),
                    ]);
                }
                if accent == "auto" {
                    words.push("--auto-accent".into());
                } else {
                    words.extend(["--accent".into(), accent.as_str().unwrap().into()]);
                }
                words
            } else if let Some(mode) = changes.get("paletteMode") {
                vec![
                    "scheme".into(),
                    "set".into(),
                    "-m".into(),
                    mode.as_str().ok_or("Invalid palette mode")?.into(),
                ]
            } else {
                vec![
                    "wallpaper".into(),
                    "-f".into(),
                    poster.clone(),
                    "--no-smart".into(),
                ]
            };
            let mut command = vec![self
                .paths
                .share
                .join("shell/bin/nacre_shell")
                .to_string_lossy()
                .into_owned()];
            command.extend(words.clone());
            self.execute_cli(cli, words, command)
        })();
        if let Err(error) = outcome {
            let rollback: serde_json::Map<_, _> = changes
                .keys()
                .map(|key| (key.clone(), previous[key].clone()))
                .collect();
            self.preference(&json!(rollback))?;
            return Err(error);
        }
        Ok(result)
    }
    pub fn select(&self, cli: &mut crate::palette_cli::Cli, path: &Path) -> Result<Value> {
        if !self.selection_generation_current()? {
            return Err("Wallpaper selection superseded".into());
        }
        let previous = self.settings()?;
        let outcome = self.select_inner(cli, path);
        if outcome.is_err()
            && self.selection_generation_current()?
            && json::truthy(&previous["paletteAutoMode"])
        {
            self.preference(&json!({"paletteMode":previous["paletteMode"]}))?;
        }
        outcome
    }
    fn select_inner(&self, cli: &mut crate::palette_cli::Cli, path: &Path) -> Result<Value> {
        let mut item = self.describe(path)?;
        let poster = PathBuf::from(item["poster"].as_str().ok_or("Missing wallpaper poster")?);
        crate::daemon::active_wallpaper::publishable_still(&poster)?;
        let automatic = json::truthy(&self.settings()?["paletteAutoMode"]);
        if automatic {
            if !self.selection_generation_current()? {
                return Err("Wallpaper selection superseded".into());
            }
            self.preference(&json!({"paletteMode":Self::wallpaper_mode(&poster)?}))?;
        }
        let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
        let settings = self.settings()?;
        let marker = self.palette_marker(
            &poster,
            scheme["flavour"].as_str().unwrap_or("default"),
            None,
            item["path"].as_str().map(Path::new),
            if automatic {
                settings["paletteMode"].as_str()
            } else {
                None
            },
            None,
        )?;
        let media_path = self.wallpaper_state().join("media.json");
        let early_media = item["dynamic"] == true;
        let previous_bytes = if early_media {
            match fs::read(&media_path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            None
        };
        if early_media {
            if !self.selection_generation_current()? {
                return Err("Wallpaper selection superseded".into());
            }
            item["appliedAtMs"] = json!(self
                .now_ms
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()));
            self.atomic_selection_value(&media_path, &item)?;
        }
        let outcome = (|| -> Result<()> {
            let mut prepared = false;
            if marker.exists() {
                let result = (|| -> Result<bool> {
                    if !self.selection_generation_current()? {
                        return Err("Wallpaper selection superseded".into());
                    }
                    let data = state::read(&marker, json!({}))?;
                    let digest = format!("{:x}", Sha256::digest(fs::read(&poster)?));
                    let thumbnail = self
                        .paths
                        .cache
                        .join("wallpapers")
                        .join(digest)
                        .join("thumbnail.jpg");
                    if !thumbnail.exists() {
                        fs::create_dir_all(thumbnail.parent().ok_or("Missing wallpaper cache")?)?;
                        let image = image::DynamicImage::ImageRgba8(orient_decoder::load_rgba(
                            Path::new(item["preview"].as_str().ok_or("Missing preview")?),
                        )?)
                        .to_rgb8();
                        fs::write(&thumbnail, crate::image_paint::encode_jpeg(&image, 85)?)?;
                    }
                    cli.publisher.commit_prepared(
                        &poster,
                        &data,
                        &thumbnail,
                        cli.publish,
                        automatic,
                    )
                })();
                match result {
                    Ok(value) => prepared = value,
                    Err(error) => eprintln!("Prepared wallpaper selection: {error}"),
                }
            }
            if !prepared {
                if !self.selection_generation_current()? {
                    return Err("Wallpaper selection superseded".into());
                }
                let mut words = vec![
                    "wallpaper".into(),
                    "--file".into(),
                    poster.to_string_lossy().into_owned(),
                ];
                if automatic {
                    words.extend([
                        "--mode".into(),
                        settings["paletteMode"]
                            .as_str()
                            .ok_or("Invalid palette mode")?
                            .into(),
                    ]);
                }
                let legacy = self.paths.home.join(".local/bin/nacre-shell");
                let bridge = self.paths.share.join("shell/bin/nacre_shell");
                let mut command = if legacy.is_file() && !automatic {
                    vec![
                        legacy.to_string_lossy().into_owned(),
                        "wallpaper-image".into(),
                        poster.to_string_lossy().into_owned(),
                    ]
                } else {
                    let path = if bridge.is_file() {
                        bridge
                    } else {
                        self.assets.join("cli-bridge.sh")
                    };
                    let mut command = vec![path.to_string_lossy().into_owned()];
                    command.extend(words.clone());
                    command
                };
                if legacy.is_file() && automatic && command.len() == 3 {
                    command.extend([
                        "--mode".into(),
                        settings["paletteMode"].as_str().unwrap().into(),
                    ]);
                }
                self.execute_cli(cli, words, command)?;
            }
            Ok(())
        })();
        if let Err(error) = outcome {
            if early_media {
                if !self.selection_generation_current()? {
                    return Err(error);
                }
                let rollback = match previous_bytes {
                    Some(bytes) => (|| -> Result<()> {
                        let _publication = crate::classic_state::publication_lock(&self.paths)?;
                        if !self.selection_generation_current()? {
                            return Err("Wallpaper selection superseded".into());
                        }
                        crate::files::atomic(&media_path, &bytes)?;
                        fs::File::open(media_path.parent().ok_or("Invalid wallpaper media path")?)?
                            .sync_all()?;
                        Ok(())
                    })(),
                    None => (|| -> Result<()> {
                        let _publication = crate::classic_state::publication_lock(&self.paths)?;
                        if !self.selection_generation_current()? {
                            return Err("Wallpaper selection superseded".into());
                        }
                        match fs::remove_file(&media_path) {
                            Ok(()) => (),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                            Err(error) => return Err(error.into()),
                        }
                        fs::File::open(media_path.parent().ok_or("Invalid wallpaper media path")?)?
                            .sync_all()?;
                        Ok(())
                    })(),
                };
                if let Err(rollback_error) = rollback {
                    return Err(format!(
                        "Wallpaper selection failed ({error}); previous media record restore failed ({rollback_error})"
                    )
                    .into());
                }
            }
            return Err(error);
        }
        if !early_media {
            if !self.selection_generation_current()? {
                return Err("Wallpaper selection superseded".into());
            }
            item["appliedAtMs"] = json!(self
                .now_ms
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()));
            self.atomic_selection_value(&media_path, &item)?;
        }
        Ok(item)
    }
    fn prepare_login(&self, poster: &Path) -> Result<()> {
        crate::login_appearance::prepare(&self.paths, poster, None)?;
        Ok(())
    }
    fn query_palette(
        &self,
        cli: &mut crate::palette_cli::Cli,
        words: Vec<String>,
    ) -> Result<Value> {
        let text = if let Some(operation) = &self.palette_command {
            let mut command = vec![self
                .paths
                .share
                .join("shell/bin/nacre_shell")
                .to_string_lossy()
                .into_owned()];
            command.extend(words.clone());
            operation(&command)?.ok_or("Palette query returned no data")?
        } else {
            let args = crate::palette_cli::parse(&words)?;
            cli.execute(&args)?
                .ok_or("Palette query returned no data")?
        };
        Ok(serde_json::from_str(&text)?)
    }
    fn prepare_thumbnail(&self, scene: &Value, candidate: &Value) -> Result<()> {
        let Some(digest) = candidate["source"]["digest"].as_str().filter(|v| {
            v.len() == 64
                && v.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) else {
            return Ok(());
        };
        let path = self
            .paths
            .cache
            .join("wallpapers")
            .join(digest)
            .join("thumbnail.jpg");
        if !path.exists() {
            fs::create_dir_all(path.parent().ok_or("Missing wallpaper thumbnail folder")?)?;
            let image = Path::new(
                scene["preview"]
                    .as_str()
                    .or_else(|| scene["poster"].as_str())
                    .ok_or("Missing scene preview")?,
            );
            let image =
                image::DynamicImage::ImageRgba8(orient_decoder::load_rgba(image)?).to_rgb8();
            crate::files::atomic(&path, &crate::image_paint::encode_jpeg(&image, 85)?)?;
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
        }
        Ok(())
    }

    /// Prepare current-setting palette markers for one bounded catalogue page.
    pub fn prewarm_catalogue(
        &self,
        cli: &mut crate::palette_cli::Cli,
        ids: &[String],
    ) -> Result<Value> {
        if ids.len() > PALETTE_PREWARM_COUNT {
            return Err("Too many wallpapers requested for palette prewarming".into());
        }
        if ids.is_empty() {
            return Ok(json!({"prepared":0,"computed":0}));
        }
        let catalogue = self.catalog_with_ids(Some(ids))?;
        let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
        let settings = self.settings()?;
        let automatic = json::truthy(&settings["paletteAutoMode"]);
        let mut prepared = 0;
        let mut computed = 0;
        for item in catalogue["entries"]
            .as_array()
            .ok_or("Invalid wallpaper catalog")?
        {
            let (Some(source), Some(poster)) = (item["path"].as_str(), item["poster"].as_str())
            else {
                continue;
            };
            if !ids.iter().any(|requested| requested.as_str() == source) {
                continue;
            }
            let poster_path = Path::new(poster);
            if !poster_path.is_file() {
                continue;
            }
            let mode = automatic
                .then(|| Self::wallpaper_mode(poster_path))
                .transpose()?;
            let marker = self.palette_marker(
                poster_path,
                scheme["flavour"].as_str().unwrap_or("default"),
                None,
                Some(Path::new(source)),
                mode,
                None,
            )?;
            let data = if marker.is_file() {
                state::read(&marker, json!({}))?
            } else {
                let mut words = vec![
                    "wallpaper".into(),
                    "-p".into(),
                    poster.into(),
                    "--source".into(),
                    source.into(),
                ];
                if let Some(mode) = mode {
                    words.extend(["--mode".into(), mode.into()]);
                }
                // A clip the decoder cannot sample (a truncated download) must not cost the rest of the batch.
                let data = match self.query_palette(cli, words) {
                    Ok(data) => data,
                    Err(error) => {
                        eprintln!("Wallpaper palette prewarm {source}: {error}");
                        continue;
                    }
                };
                atomic(&marker, &data)?;
                computed += 1;
                data
            };
            if let Err(error) = self.prepare_thumbnail(item, &data) {
                eprintln!("Wallpaper palette prewarm thumbnail: {error}");
            }
            prepared += 1;
        }
        trim_palette_cache(&self.cache(), PALETTE_CACHE_COUNT)?;
        Ok(json!({"prepared":prepared,"computed":computed}))
    }

    pub fn warm(&self, cli: &mut crate::palette_cli::Cli, include_demo: bool) -> Result<Value> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let cache = self.cache();
        fs::create_dir_all(&cache)?;
        let path = cache.join("warm.lock");
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        let _guard =
            match nix::fcntl::Flock::lock(lock, nix::fcntl::FlockArg::LockExclusiveNonblock) {
                Ok(guard) => guard,
                Err((_, nix::errno::Errno::EAGAIN)) => return Ok(json!({"busy":true})),
                Err((_, error)) => return Err(error.into()),
            };
        let available = self.paths.share.join("shell/bin/nacre_shell").exists();
        let current = self.media_state()?;
        let mut scenes = if json::truthy(&current["poster"]) {
            vec![current]
        } else {
            Vec::new()
        };
        if include_demo && self.assets.join("demo-wallpapers").is_dir() {
            for scene in self
                .demo_scenes()?
                .as_array()
                .ok_or("Invalid demo scenes")?
            {
                scenes.push(self.describe(Path::new(
                    scene["path"].as_str().ok_or("Missing demo path")?,
                ))?);
            }
        }
        let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
        let flavour = scheme["flavour"].as_str().unwrap_or("default");
        for scene in scenes {
            let Some(poster) = scene["poster"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(Path::new)
            else {
                continue;
            };
            if !available || !poster.is_file() {
                continue;
            }
            self.prepare_login(poster)?;
            for mode in ["dark", "light"] {
                for personality in [
                    "natural", "pigment", "harmony", "pop", "mist", "vivid", "pearl", "tide",
                ] {
                    let source = scene["path"]
                        .as_str()
                        .unwrap_or_else(|| poster.to_str().unwrap_or(""));
                    let marker = self.palette_marker(
                        poster,
                        flavour,
                        Some(personality == "harmony"),
                        Some(Path::new(source)),
                        Some(mode),
                        Some(personality),
                    )?;
                    if marker.exists() {
                        let repair = (|| -> Result<()> {
                            let value = state::read(&marker, json!({}))?;
                            crate::branding::prepare(
                                value["colours"]
                                    .as_object()
                                    .ok_or("Missing cached branding colors")?,
                                &self.paths,
                                &self.assets,
                            )
                        })();
                        match repair {
                            Ok(()) => continue,
                            Err(error) => eprintln!("Warm branding cache repair: {error}"),
                        }
                    }
                    let result = (|| -> Result<()> {
                        let candidate = self.query_palette(
                            cli,
                            vec![
                                "wallpaper".into(),
                                "-p".into(),
                                poster.to_string_lossy().into_owned(),
                                "--source".into(),
                                source.into(),
                                "--mode".into(),
                                mode.into(),
                                "--personality".into(),
                                personality.into(),
                            ],
                        )?;
                        atomic(&marker, &candidate)?;
                        crate::branding::prepare(
                            candidate["colours"]
                                .as_object()
                                .ok_or("Missing generated branding colors")?,
                            &self.paths,
                            &self.assets,
                        )?;
                        self.prepare_thumbnail(&scene, &candidate)
                    })();
                    if let Err(error) = result {
                        eprintln!("Wallpaper treatment preparation: {error}");
                    }
                }
            }
        }
        let mut prepared = 0;
        let mut computed = 0;
        let scheme = state::read(&self.paths.state.join("scheme.json"), json!({}))?;
        let flavour = scheme["flavour"].as_str().unwrap_or("default");
        let catalogue = self.catalog()?;
        for item in catalogue["entries"]
            .as_array()
            .ok_or("Invalid wallpaper catalog")?
        {
            let result = (|| -> Result<()> {
                let poster = Path::new(item["poster"].as_str().ok_or("Missing catalog poster")?);
                let source = Path::new(item["path"].as_str().ok_or("Missing catalog source")?);
                let marker =
                    self.palette_marker(poster, flavour, None, Some(source), None, None)?;
                if available && !marker.exists() {
                    let value = self.query_palette(
                        cli,
                        vec![
                            "wallpaper".into(),
                            "-p".into(),
                            poster.to_string_lossy().into_owned(),
                            "--source".into(),
                            source.to_string_lossy().into_owned(),
                        ],
                    )?;
                    atomic(&marker, &value)?;
                    computed += 1;
                }
                self.prepare_login(poster)?;
                prepared += 1;
                Ok(())
            })();
            if let Err(error) = result {
                eprintln!("Wallpaper catalog preparation: {error}");
            }
        }
        trim_palette_cache(&self.cache(), PALETTE_CACHE_COUNT)?;
        Ok(json!({"prepared":prepared,"computed":computed}))
    }
    pub fn demo_scenes(&self) -> Result<Value> {
        let preferences = state::read(&self.paths.config.join("welcome.json"), json!({}))?;
        if let Some(values) = preferences["demoWallpapers"]
            .as_array()
            .filter(|values| values.len() == 4 && values.iter().all(Value::is_string))
        {
            let unique = values
                .iter()
                .filter_map(Value::as_str)
                .collect::<std::collections::BTreeSet<_>>();
            if unique.len() == 4 {
                let result = values
                    .iter()
                    .map(|value| -> Result<Value> {
                        let mut item = self.describe(Path::new(value.as_str().unwrap()))?;
                        for key in ["license", "artist", "source", "licenseUrl"] {
                            item[key] = json!("");
                        }
                        Ok(item)
                    })
                    .collect::<Result<Vec<_>>>();
                match result {
                    Ok(values) => return Ok(json!(values)),
                    Err(error) => eprintln!("Private demo scenes: {error}"),
                }
            }
        }
        crate::demo_wallpapers::ensure(&self.paths, &self.assets.join("demo-wallpapers"), true)
    }
    pub fn demo_start(&self) -> Result<Value> {
        self.demo_start_with_token(&uuid::Uuid::new_v4().simple().to_string())
    }
    pub fn demo_start_with_token(&self, token: &str) -> Result<Value> {
        self.demo_start_with_scenes(token, || self.demo_scenes())
    }
    /// The caller supplies only the asset provider; snapshot/publication rules stay here.
    pub fn demo_start_with_scenes<F>(&self, token: &str, load: F) -> Result<Value>
    where
        F: FnOnce() -> Result<Value>,
    {
        let folder = self.paths.state.join("welcome/demo");
        fs::create_dir_all(&folder)?;
        let scenes;
        {
            let _guard = crate::classic_state::publication_lock(&self.paths)?;
            let mut scheme = state::read(&self.paths.state.join("scheme.json"), Value::Null)?;
            if scheme.is_null() {
                scheme = state::read(&self.assets.join("reference-style.json"), json!({}))?;
            }
            crate::classic_state::validated_colors(&scheme, &self.assets)?;
            let mut original = self.media_state()?;
            let mut poster = original["poster"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .unwrap_or_default();
            if poster.is_empty() {
                match fs::read_to_string(self.wallpaper_state().join("last.txt")) {
                    Ok(value) => poster = value.trim().into(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error.into()),
                }
            }
            if poster.is_empty() {
                let color = scheme["colours"]["background"]
                    .as_str()
                    .ok_or("Missing background color")?;
                let blank = self
                    .paths
                    .cache
                    .join("demo-wallpapers")
                    .join(format!("starting-{color}.png"));
                fs::create_dir_all(blank.parent().ok_or("Missing demo cache")?)?;
                if !blank.exists() {
                    let value = orient_core::colour::rgb(&format!("#{color}"))?
                        .map(|v| (v * 255.0).round() as u8);
                    let image = image::RgbImage::from_pixel(16, 16, image::Rgb(value));
                    fs::write(&blank, orient_decoder::encode_rgb_png(&image, 6)?)?;
                }
                poster = blank.to_string_lossy().into_owned();
            }
            if !Path::new(&poster).is_file() {
                return Err(tr("helper.wallpaper-media.your-starting-wallpaper-is-unavailable-restore-its-file-before-tr","Your starting wallpaper is unavailable. Restore its file before trying the demo.").into());
            }
            if !json::truthy(&original) {
                original = self.describe(Path::new(&poster))?;
            }
            let preferences = state::read(&self.preferences_path(), json!({}))?;
            let selected: serde_json::Map<_, _> = crate::classic_state::DEMO_PREFERENCES
                .iter()
                .filter_map(|key| {
                    preferences
                        .get(*key)
                        .map(|value| ((*key).into(), value.clone()))
                })
                .collect();
            let snapshot = json!({"version":1,"scheme":scheme,"poster":poster,"media":original,"preferences":selected});
            atomic(&folder.join(format!("{token}.json")), &snapshot)?;
            let mut entries = fs::read_dir(&folder)?
                .map(|entry| -> Result<_> {
                    let path = entry?.path();
                    let modified = fs::metadata(&path)?.modified()?;
                    Ok((modified, path))
                })
                .collect::<Result<Vec<_>>>()?;
            entries.retain(|(_, path)| path.extension().is_some_and(|ext| ext == "json"));
            entries.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
            for (_, old) in entries.into_iter().skip(10) {
                fs::remove_file(old)?;
            }
            scenes = load()?;
        }
        let entries = scenes
            .as_array()
            .ok_or("Invalid demo scenes")?
            .iter()
            .map(|scene| -> Result<Value> {
                let mut entry = self.describe(Path::new(
                    scene["path"].as_str().ok_or("Missing demo path")?,
                ))?;
                entry["name"] = scene["name"].clone();
                entry["license"] = scene["license"].clone();
                for key in ["artist", "source", "licenseUrl"] {
                    entry[key] = scene.get(key).cloned().unwrap_or(json!(""));
                }
                Ok(entry)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({"demoEntries":entries,"snapshot":token}))
    }
    pub fn demo_restore(
        &self,
        cli: &mut crate::palette_cli::Cli,
        token: Option<&str>,
    ) -> Result<Value> {
        let snapshot = self.demo_snapshot(token)?;
        let item = cli.publisher.restore_demo(&snapshot, true)?;
        Ok(json!({"media":item,"preferences":self.settings()?}))
    }
    pub fn demo_snapshot(&self, token: Option<&str>) -> Result<Value> {
        let token = token
            .filter(|token| {
                token.len() == 32
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            .ok_or_else(|| {
                tr(
                    "helper.wallpaper-media.reopen-welcome-to-capture-a-starting-point",
                    "Reopen Welcome to capture a starting point.",
                )
                .to_string()
            })?;
        let snapshot = state::read(
            &self
                .paths
                .state
                .join("welcome/demo")
                .join(format!("{token}.json")),
            json!({}),
        )?;
        if snapshot["version"] != 1 {
            return Err(tr("helper.wallpaper-media.the-demo-starting-point-expired-reopen-welcome-to-try-again","The demo starting point expired. Reopen Welcome to try again.").into());
        }
        Ok(snapshot)
    }
    pub fn pick(&self) -> Result<Value> {
        let mut command = std::process::Command::new("zenity");
        command.args(["--file-selection","--multiple","--separator=\n","--title=Add wallpapers","--file-filter=Wallpapers | *.png *.jpg *.jpeg *.webp *.gif *.mp4 *.webm *.mkv *.mov *.m4v"]);
        crate::process::restore_child_signals(&mut command);
        let output = command.output().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Box::<dyn std::error::Error + Send + Sync>::from(
                    "[Errno 2] No such file or directory: 'zenity'",
                )
            } else {
                error.into()
            }
        })?;
        if !output.status.success() {
            return Ok(json!({"cancelled":true}));
        }
        let paths = String::from_utf8(output.stdout)?
            .trim()
            .lines()
            .map(|value| json!(value))
            .collect::<Vec<_>>();
        Ok(json!({"imported":self.import_files(&json!(paths))?}))
    }
    pub fn import_files(&self, values: &Value) -> Result<Value> {
        use std::os::unix::fs::PermissionsExt;
        let values = match values {
            Value::Array(values) => values.clone(),
            Value::Object(values) => values.keys().map(|key| json!(key)).collect(),
            Value::String(values) => values
                .chars()
                .map(|value| json!(value.to_string()))
                .collect(),
            _ => {
                return Err(format!(
                    "'{}' object is not iterable",
                    match values {
                        Value::Null => "NoneType",
                        Value::Bool(_) => "bool",
                        Value::Number(number) if number.is_f64() => "float",
                        _ => "int",
                    }
                )
                .into())
            }
        };
        let library = crate::paths::weak_canonical(&self.library)?;
        let mut copied = Vec::new();
        for value in values {
            let value = value
                .as_str()
                .ok_or("expected str, bytes or os.PathLike object")?;
            let decoded = if let Some(tail) = value.strip_prefix("file:") {
                let path = if let Some(authority) = tail.strip_prefix("//") {
                    authority
                        .find('/')
                        .map(|index| &authority[index..])
                        .unwrap_or("")
                } else {
                    tail
                };
                crate::paths::unquote(path.split(['?', '#']).next().unwrap_or(""))
            } else {
                value.to_owned()
            };
            let source = crate::paths::weak_canonical(&crate::paths::expand(Path::new(&decoded))?)?;
            let item = self.describe(&source)?;
            if source.starts_with(&library) {
                copied.push(json!(source));
                continue;
            }
            let folder = self.library.join(if item["dynamic"] == true {
                "Dynamic"
            } else {
                "Static"
            });
            fs::create_dir_all(&folder)?;
            let mut target = folder.join(source.file_name().ok_or("Missing source filename")?);
            let mut index = 1;
            while target.exists() {
                let suffix = source
                    .extension()
                    .map(|v| format!(".{}", v.to_string_lossy()))
                    .unwrap_or_default();
                target = folder.join(format!(
                    "{}-{index}{suffix}",
                    source.file_stem().unwrap_or_default().to_string_lossy()
                ));
                index += 1;
            }
            let temporary = target.with_file_name(format!(
                "{}.importing",
                target.file_name().unwrap().to_string_lossy()
            ));
            let outcome = (|| -> Result<()> {
                fs::copy(&source, &temporary)?;
                let metadata = fs::metadata(&source)?;
                fs::File::options()
                    .write(true)
                    .open(&temporary)?
                    .set_times(
                        fs::FileTimes::new()
                            .set_accessed(metadata.accessed()?)
                            .set_modified(metadata.modified()?),
                    )?;
                fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
                fs::rename(&temporary, &target)?;
                Ok(())
            })();
            if temporary.exists() {
                fs::remove_file(&temporary)?;
            }
            outcome?;
            copied.push(json!(target));
        }
        Ok(json!(copied))
    }
    /// What every palette marker shares. A catalogue reads it once: each owned-settings read is a
    /// daemon round trip, and per-row reads made a 257-file list call take 5 s.
    fn marker_inputs(&self) -> Result<MarkerInputs> {
        let runtime = self.paths.share.join("palette-runtime");
        let cli = runtime.join("venv/bin/nacre_shell");
        let marker = runtime.join("orient-build.json");
        let legacy = if marker.exists() {
            fs::read_to_string(marker)?
        } else if cli.exists() {
            nanos(&fs::metadata(cli)?).to_string()
        } else {
            "uninstalled".into()
        };
        Ok(MarkerInputs {
            active: self.media_state()?,
            engine: format!("{}:{legacy}", palette_code_identity()),
            scheme: state::read(&self.paths.state.join("scheme.json"), json!({}))?,
            config: state::read(&self.paths.config.join("cli.json"), json!({}))?,
            settings: self.settings()?,
            saved: crate::owned_settings::read(
                &self.paths.config.join("colors.json"),
                "colors",
                json!({}),
            )?,
        })
    }
    pub fn palette_marker(
        &self,
        poster: &Path,
        flavour: &str,
        harmony: Option<bool>,
        source: Option<&Path>,
        mode: Option<&str>,
        personality: Option<&str>,
    ) -> Result<PathBuf> {
        self.palette_marker_with(
            &self.marker_inputs()?,
            poster,
            flavour,
            harmony,
            source,
            mode,
            personality,
        )
    }
    #[allow(clippy::too_many_arguments)] // The shared inputs plus palette_marker's own.
    fn palette_marker_with(
        &self,
        inputs: &MarkerInputs,
        poster: &Path,
        flavour: &str,
        harmony: Option<bool>,
        source: Option<&Path>,
        mode: Option<&str>,
        personality: Option<&str>,
    ) -> Result<PathBuf> {
        use chrono::Timelike;
        let MarkerInputs {
            active,
            engine,
            scheme,
            config,
            settings,
            saved,
        } = inputs;
        let meta = fs::metadata(poster)?;
        let selected = source
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or_else(|| {
                if active["poster"].as_str() == poster.to_str() {
                    active["path"].as_str().map(PathBuf::from)
                } else {
                    Some(poster.to_owned())
                }
            });
        let original = selected
            .as_deref()
            .filter(|path| path.is_file())
            .unwrap_or(poster);
        let original_meta = fs::metadata(original)?;
        let absolute = crate::paths::weak_canonical(poster)?;
        let choice = saved["wallpapers"]
            .get(absolute.to_string_lossy().as_ref())
            .cloned()
            .unwrap_or(json!({}));
        let generation = json!({"original":[original,original_meta.len(),nanos(&original_meta),i128::from(original_meta.ctime())*1_000_000_000+i128::from(original_meta.ctime_nsec())],"mode":mode.filter(|value|!value.is_empty()).map(|v|json!(v)).unwrap_or_else(||scheme.get("mode").cloned().unwrap_or(json!("dark"))),"variant":scheme.get("variant").cloned().unwrap_or(json!("tonalspot")),"orient":config.get("orient").cloned().unwrap_or(json!({})),"harmony":harmony.map(|v|json!(v)).unwrap_or_else(||settings.get("paletteHarmony").cloned().unwrap_or(json!(false))),"personality":personality.filter(|v|!v.is_empty()).map(|v|json!(v)).unwrap_or_else(||if let Some(harmony)=harmony {json!(if harmony{"harmony"}else{"natural"})}else{settings.get("palettePersonality").cloned().unwrap_or(json!("natural"))}),"backgroundFromWallpaper":settings.get("paletteBackgroundFromWallpaper").cloned().unwrap_or(json!(false)),"clockHour":if json::truthy(&choice["tideAutomatic"]){json!(self.hour.unwrap_or_else(||chrono::Local::now().hour()))}else{Value::Null},"choices":choice});
        let text = format!(
            "{}{}{}{}{}{}{}{}palette-warm-native-v4",
            poster.display(),
            meta.len(),
            nanos(&meta),
            i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec()),
            meta.ino(),
            flavour,
            engine,
            json::dumps(&generation, true)?
        );
        Ok(self.cache().join(format!(
            "{:x}.palette.json",
            Sha256::digest(text.as_bytes())
        )))
    }
}

const ACTIONS: [&str; 11] = [
    "catalog",
    "demo-start",
    "demo-restore",
    "select",
    "preferences",
    "theme",
    "import",
    "pick",
    "session",
    "warm",
    "serve",
];
const INTERNAL_ACTIONS: [&str; 1] = ["prewarm"];
const USAGE: &str = "usage: wallpaper-media.py [-h] [--stream-presentation]\n                          {catalog,demo-start,demo-restore,select,preferences,theme,import,pick,session,warm,serve}\n                          [path]\n";
fn argument_error(message: &str) -> i32 {
    eprintln!("{USAGE}wallpaper-media.py: error: {message}");
    2
}
fn error_text(error: &crate::Error) -> String {
    error.to_string().chars().take(240).collect()
}
fn serve(media: &Media, cli: &mut crate::palette_cli::Cli) -> Result<i32> {
    use std::io::{BufRead, Write};
    std::env::set_var("NACRE_PRESENTATION_STREAM", "1");
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "{}", json::dumps(&json!({"ready":true}), false)?)?;
    output.flush()?;
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(0);
        }
        let mut rendered = false;
        let result = (|| -> Result<Value> {
            if line.chars().count() > 65536 {
                return Err(tr(
                    "helper.wallpaper-media.palette-request-is-too-large",
                    "Palette request is too large",
                )
                .into());
            }
            let request = json::parse_legacy_value(&line)?;
            let data = request.as_object().ok_or_else(|| {
                match request {
                    Value::Null => "'NoneType' object is not subscriptable",
                    Value::Array(_) => "list indices must be integers or slices, not str",
                    Value::String(_) => "string indices must be integers, not 'str'",
                    Value::Bool(_) => "'bool' object is not subscriptable",
                    _ => "'int' object is not subscriptable",
                }
                .to_string()
            })?;
            let action = data.get("action").ok_or("'action'")?;
            let value = data.get("value").ok_or("'value'")?;
            match (action.as_str(), value) {
                (Some("select"), Value::String(path)) => {
                    rendered = true;
                    media.select(cli, Path::new(path))
                }
                (Some("theme"), Value::Object(_)) => {
                    rendered = true;
                    media.theme(cli, value)
                }
                (Some("preferences"), Value::Object(_)) => media.preference(value),
                _ => Err(tr(
                    "helper.wallpaper-media.invalid-palette-request",
                    "Invalid palette request",
                )
                .into()),
            }
        })();
        let response = match result {
            Ok(value) => json!({"done":true,"code":0,"result":value}),
            Err(error) => json!({"done":true,"code":1,"result":{"error":error_text(&error)}}),
        };
        writeln!(output, "{}", json::dumps(&response, false)?)?;
        output.flush()?;
        drop(response);
        if rendered {
            // Release raster and response/serialization allocations after all
            // request temporaries are dropped, before blocking for another
            // request. Trimming before response construction misses its pages.
            #[cfg(target_env = "gnu")]
            #[allow(unsafe_code)]
            // SAFETY: malloc_trim takes no pointers and is thread-safe. A zero
            // return means no pages were available, not an operation failure.
            unsafe {
                nix::libc::malloc_trim(0);
            }
        }
    }
}
pub fn run(args: &[String]) -> Result<i32> {
    let mut values = Vec::new();
    let mut stream = false;
    let mut catalogue_ids = None;
    let mut reading_catalogue_ids = false;
    for arg in args {
        if arg == "--help" || arg == "-h" {
            print!("{USAGE}\npositional arguments:\n  {{catalog,demo-start,demo-restore,select,preferences,theme,import,pick,session,warm,serve}}\n  path\n\noptions:\n  -h, --help            show this help message and exit\n  --stream-presentation\n");
            return Ok(0);
        }
        if arg == "--catalogue-ids" {
            if catalogue_ids.is_some() {
                return Ok(argument_error("--catalogue-ids may only be specified once"));
            }
            catalogue_ids = Some(Vec::new());
            reading_catalogue_ids = true;
        } else if reading_catalogue_ids {
            catalogue_ids
                .as_mut()
                .expect("ids initialized")
                .push(arg.clone());
        } else if arg == "--stream-presentation" {
            stream = true;
        } else {
            values.push(arg.clone());
        }
    }
    let Some(action) = values.first() else {
        return Ok(argument_error(
            "the following arguments are required: action",
        ));
    };
    if !ACTIONS.contains(&action.as_str()) && !INTERNAL_ACTIONS.contains(&action.as_str()) {
        return Ok(argument_error(&format!(
            "argument action: invalid choice: {} (choose from {})",
            json::python_repr(&json!(action)),
            ACTIONS
                .iter()
                .map(|v| format!("'{v}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    if values.len() > 2 {
        return Ok(argument_error(&format!(
            "unrecognized arguments: {}",
            values[2..].join(" ")
        )));
    }
    if catalogue_ids.as_ref().is_some_and(|ids| {
        ids.len()
            > if action == "prewarm" {
                PALETTE_PREWARM_COUNT
            } else {
                128
            }
    }) || (catalogue_ids.is_some()
        && (!matches!(action.as_str(), "catalog" | "prewarm") || values.len() != 1))
    {
        return Ok(argument_error("invalid --catalogue-ids arguments"));
    }
    if stream {
        std::env::set_var("NACRE_PRESENTATION_STREAM", "1");
    }
    if action == "serve" {
        let paths = Paths::environment()?;
        let media = Media::new(paths.clone(), paths.assets())?;
        let mut cli = crate::palette_cli::Cli::environment(true)?;
        return serve(&media, &mut cli);
    }
    let result = (|| -> Result<Value> {
        let paths = Paths::environment()?;
        let media = Media::new(paths.clone(), paths.assets())?;
        let mut cli = crate::palette_cli::Cli::environment(true)?;
        match action.as_str() {
            "catalog" => {
                media.catalog_within(catalogue_ids.as_deref(), Some(CATALOGUE_WORK_BUDGET))
            }
            "prewarm" => media.prewarm_catalogue(
                &mut cli,
                catalogue_ids.as_deref().ok_or("Missing catalogue ids")?,
            ),
            "pick" => media.pick(),
            "warm" => media.warm(&mut cli, true),
            "preferences" | "theme" | "import" => {
                use std::io::BufRead;
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line)?;
                let value = json::parse_legacy_value(&line)?;
                match action.as_str() {
                    "preferences" => media.preference(&value),
                    "theme" => media.theme(&mut cli, &value),
                    _ => Ok(json!({"imported":media.import_files(&value)?})),
                }
            }
            "select" => media.select(
                &mut cli,
                Path::new(
                    values
                        .get(1)
                        .ok_or("expected str, bytes or os.PathLike object, not NoneType")?,
                ),
            ),
            "session" => Media::session(),
            "demo-start" => media.demo_start(),
            "demo-restore" => media.demo_restore(&mut cli, values.get(1).map(String::as_str)),
            _ => Err("Wallpaper action is not yet implemented".into()),
        }
    })();
    let (value, code) = match result {
        Ok(value) => (value, 0),
        Err(error) => (json!({"error":error.to_string()}), 1),
    };
    println!("{}", json::dumps(&value, false)?);
    Ok(code)
}

#[cfg(test)]
mod thumbnail_cache_tests {
    use super::*;

    #[test]
    fn selection_generation_fence_rejects_superseded_and_malformed_tokens() {
        assert!(selection_generation_matches("8", "8\n").unwrap());
        assert!(!selection_generation_matches("8", "9").unwrap());
        assert!(selection_generation_matches("bad", "9").is_err());
    }

    #[test]
    fn empty_ids_full_catalogue_includes_bounded_cached_palettes() -> Result<()> {
        let (_home, media) = media_fixture()?;
        for index in 0..17 {
            let image = media.library.join(format!("wall-{index:02}.png"));
            image::DynamicImage::new_rgb8(4, 4).save(&image)?;
            let poster = image.canonicalize()?;
            let marker =
                media.palette_marker(&poster, "default", None, Some(&poster), None, None)?;
            let data = json!({
                "mode":"dark",
                "input":{"harmony":false},
                "source":{"digest":"0".repeat(64)},
                "colours":{"background":"#101820","onSurface":"#f0f4f8","primary":"#22aa88"}
            });
            crate::files::atomic(&marker, &serde_json::to_vec(&data)?)?;
        }

        let catalogue = media.catalog_with_ids(Some(&[]))?;
        let entries = catalogue["entries"].as_array().ok_or("missing entries")?;
        assert_eq!(entries.len(), 17);
        assert_eq!(
            entries
                .iter()
                .filter(|entry| !entry["palette"].is_null())
                .count(),
            17
        );
        Ok(())
    }

    #[test]
    fn a_cut_short_or_empty_cache_jpeg_is_rebuilt_not_served() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let whole = crate::image_paint::encode_jpeg(&image::RgbImage::new(16, 16), 80)?;
        let path = directory.path().join("cached.jpg");
        fs::write(&path, &whole)?;
        assert!(cached_thumbnail(&path) && cached_preview(&path));
        // What a crash can leave behind now that these are written without fsync.
        for cut in [0, 1, whole.len() / 2] {
            fs::write(&path, &whole[..cut])?;
            assert!(!cached_thumbnail(&path), "{cut} bytes");
            assert!(!cached_preview(&path), "{cut} bytes");
        }
        Ok(())
    }

    #[test]
    fn thumbnail_cache_keeps_current_and_caps_entries_and_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let jpeg = |len: usize| [vec![0_u8; len - 2], vec![0xFF, 0xD9]].concat();
        for index in 0..(THUMBNAIL_CACHE_COUNT + 8) {
            let key = format!("{index:064x}");
            fs::write(
                directory.path().join(format!("{key}-thumbnail.jpg")),
                jpeg(256),
            )?;
            fs::write(
                directory.path().join(format!("{key}-preview.jpg")),
                jpeg(512),
            )?;
        }
        let current = format!("{:064x}", THUMBNAIL_CACHE_COUNT + 7);
        trim_thumbnail_cache(
            directory.path(),
            &std::collections::HashSet::from([current.clone()]),
            THUMBNAIL_CACHE_COUNT,
        )?;
        let thumbnails = fs::read_dir(directory.path())?
            .filter_map(std::result::Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with("-thumbnail.jpg")
            })
            .collect::<Vec<_>>();
        assert_eq!(thumbnails.len(), THUMBNAIL_CACHE_COUNT);
        assert!(cached_thumbnail(
            &directory.path().join(format!("{current}-thumbnail.jpg"))
        ));
        assert!(thumbnails
            .iter()
            .all(|entry| entry.metadata().unwrap().len() <= THUMBNAIL_LIMIT_BYTES));
        Ok(())
    }

    /// CATALOGUE-WARM: a library larger than the cache count keeps every thumbnail, so a repeat call
    /// creates none (red: each call trimmed to 128 and regenerated the rest).
    #[test]
    fn a_library_beyond_the_thumbnail_count_stays_warm() -> Result<()> {
        let (home, media) = media_fixture()?;
        let count = THUMBNAIL_CACHE_COUNT + 12;
        for index in 0..count {
            image::DynamicImage::new_rgba8(8, 8)
                .save(media.library.join(format!("wall-{index:03}.png")))?;
        }
        let thumbnails = |media: &Media| -> Result<Vec<(PathBuf, std::time::SystemTime)>> {
            let mut found = fs::read_dir(media.cache())?
                .filter_map(std::result::Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .ends_with("-thumbnail.jpg")
                })
                .map(|entry| Ok((entry.path(), entry.metadata()?.modified()?)))
                .collect::<Result<Vec<_>>>()?;
            found.sort();
            Ok(found)
        };
        media.catalog()?;
        let first = thumbnails(&media)?;
        assert_eq!(first.len(), count, "every library thumbnail stays cached");
        std::thread::sleep(Duration::from_millis(20));
        let again = media.catalog()?;
        assert_eq!(
            thumbnails(&media)?,
            first,
            "a repeat call creates no thumbnail"
        );
        assert!(again["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["thumbnail"] != ""));
        // A preview outside the library keeps the library's thumbnails.
        let outside = home.path().join("outside.png");
        image::DynamicImage::new_rgba8(8, 8).save(&outside)?;
        media.previews(&outside)?;
        assert_eq!(thumbnails(&media)?.len(), count + 1);
        // The listing evicts entries outside the library once it fills the cache count.
        media.catalog_with_ids(Some(&[]))?;
        assert_eq!(thumbnails(&media)?, first);
        Ok(())
    }

    #[test]
    fn a_budgeted_catalogue_returns_every_requested_row_and_attempts_one() -> Result<()> {
        let (_home, media) = media_fixture()?;
        let ids = (0..3)
            .map(|index| {
                let path = media.library.join(format!("wall-{index}.png"));
                image::DynamicImage::new_rgba8(8, 8).save(&path)?;
                Ok(path.to_string_lossy().into_owned())
            })
            .collect::<Result<Vec<_>>>()?;
        let made = |catalogue: &Value| {
            let rows = catalogue["entries"].as_array().unwrap();
            assert!(ids
                .iter()
                .all(|id| rows.iter().any(|row| row["path"] == id.as_str())));
            rows.iter().filter(|row| row["thumbnail"] != "").count()
        };
        assert_eq!(
            made(&media.catalog_within(Some(&ids), Some(Duration::ZERO))?),
            1
        );
        // Later calls reach the rest: the shell retries missing thumbnails.
        assert_eq!(made(&media.catalog_within(Some(&ids), None)?), 3);
        Ok(())
    }

    #[test]
    fn an_unreadable_subfolder_or_a_read_only_library_still_lists() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let (_home, media) = media_fixture()?;
        image::DynamicImage::new_rgb8(4, 4).save(media.library.join("wall.png"))?;
        let locked = media.library.join("lost+found");
        fs::create_dir(&locked)?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
        fs::set_permissions(&media.library, fs::Permissions::from_mode(0o555))?;
        let catalogue = media.catalog_with_ids(Some(&[]));
        fs::set_permissions(&media.library, fs::Permissions::from_mode(0o755))?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
        assert_eq!(catalogue?["entries"].as_array().map(Vec::len), Some(1));
        fs::set_permissions(&media.library, fs::Permissions::from_mode(0o000))?;
        let unreadable = media.catalog_with_ids(Some(&[]));
        fs::set_permissions(&media.library, fs::Permissions::from_mode(0o755))?;
        // Root reads any folder.
        assert!(unreadable.is_err() || nix::unistd::getuid().is_root());
        Ok(())
    }

    #[test]
    fn posters_no_library_entry_or_current_wallpaper_uses_are_evicted() -> Result<()> {
        let (_home, media) = media_fixture()?;
        let video = media.library.join("clip.mp4");
        fs::write(&video, b"fixture video source")?;
        let cache = media.cache();
        fs::create_dir_all(&cache)?;
        let poster = |key: String, age: u64| -> Result<PathBuf> {
            let path = cache.join(format!("{key}.png"));
            image::DynamicImage::new_rgb8(16, 16).save(&path)?;
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(age))?;
            Ok(path)
        };
        let library = poster(video_poster_key(&video)?, 7200)?;
        let current = poster("a".repeat(64), 7200)?;
        let orphan = poster("b".repeat(64), 7200)?;
        let fresh = poster("c".repeat(64), 0)?;
        atomic(
            &media.wallpaper_state().join("media.json"),
            &json!({"path":"/videos/gone.mp4","poster":current,"dynamic":true,"animated":false,"appliedAtMs":1}),
        )?;
        media.catalog_with_ids(Some(&[]))?;
        assert!(library.is_file() && current.is_file() && fresh.is_file());
        assert!(!orphan.exists());
        Ok(())
    }

    fn media_fixture() -> Result<(tempfile::TempDir, Media)> {
        let home = tempfile::tempdir()?;
        let paths = Paths::new(home.path());
        fs::create_dir_all(&paths.config)?;
        let library = home.path().join("Pictures/Wallpapers");
        fs::create_dir_all(&library)?;
        fs::write(
            paths.config.join("cli.json"),
            serde_json::to_vec(&json!({"wallpaper":{"directory":library}}))?,
        )?;
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nacre/shell-tools");
        Ok((home, Media::new(paths, assets)?))
    }

    fn test_palette_cli(media: &Media) -> Result<crate::palette_cli::Cli> {
        let paths = media.paths.clone();
        let publisher = crate::classic_state::Publisher {
            paths: paths.clone(),
            assets: media.assets.clone(),
            backend: crate::compositor::backend::Backend::new(
                paths.clone(),
                std::collections::BTreeMap::new(),
            )?,
            system_icons: paths.home.join("icons"),
            monitors: None,
            now_ms: None,
        };
        Ok(crate::palette_cli::Cli {
            paths,
            publisher,
            publish: false,
        })
    }

    #[test]
    fn a_still_the_daemon_would_refuse_changes_nothing() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let (_home, mut media) = media_fixture()?;
        let image = media.library.join("still.png");
        image::DynamicImage::new_rgb8(16, 16).save(&image)?;
        media.palette_command = Some(Box::new(|_| Err("published".into())));
        media.preference(&json!({"paletteAutoMode":true}))?;
        let preferences = fs::read(&media.prefs_path)?;
        let mut cli = test_palette_cli(&media)?;
        let select =
            |media: &Media, cli: &mut _| media.select(cli, &image).unwrap_err().to_string();

        fs::set_permissions(&image, fs::Permissions::from_mode(0o664))?;
        assert!(select(&media, &mut cli).starts_with("Another account"));
        assert_eq!(fs::read(&media.prefs_path)?, preferences);
        assert!(!media.wallpaper_state().join("media.json").exists());
        // Also for an entry past the thumbnail budget.
        let catalog = media.catalog_within(None, Some(Duration::ZERO))?;
        let refused = catalog["entries"][0]["refused"].clone();
        assert!(refused
            .as_str()
            .is_some_and(|reason| reason.starts_with("Another account")));

        fs::set_permissions(&image, fs::Permissions::from_mode(0o644))?;
        assert!(media.catalog()?["entries"][0].get("refused").is_none());
        assert!(
            !select(&media, &mut cli).starts_with("Another account"),
            "it goes on to publish"
        );
        Ok(())
    }

    #[test]
    fn video_media_is_visible_to_publisher_and_restored_after_failure() -> Result<()> {
        let (_home, mut media) = media_fixture()?;
        let video = media.library.join("clip.mp4");
        fs::write(&video, b"fixture video source")?;
        let poster = media
            .cache()
            .join(format!("{}.png", video_poster_key(&video)?));
        fs::create_dir_all(poster.parent().ok_or("missing poster cache")?)?;
        image::DynamicImage::new_rgb8(16, 16).save(&poster)?;

        let media_path = media.wallpaper_state().join("media.json");
        let previous = json!({
            "path":"/pictures/old.mp4",
            "poster":"/cache/old.png",
            "dynamic":true,
            "animated":false,
            "appliedAtMs":17
        });
        atomic(&media_path, &previous)?;
        let previous_bytes = fs::read(&media_path)?;
        let expected_source = video.canonicalize()?.to_string_lossy().into_owned();
        let expected_poster = poster.canonicalize()?.to_string_lossy().into_owned();
        let observed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed_by_publisher = observed.clone();
        let record_path = media_path.clone();
        let applied_at = 1_700_000_000_123_i64;
        media.now_ms = Some(applied_at);
        media.palette_command = Some(Box::new(move |_| {
            let visible = state::read(&record_path, json!({}))?;
            observed_by_publisher.store(
                visible["path"] == expected_source
                    && visible["poster"] == expected_poster
                    && visible["dynamic"] == true
                    && visible["animated"] == false
                    && visible["appliedAtMs"] == applied_at,
                std::sync::atomic::Ordering::SeqCst,
            );
            Err(std::io::Error::other("fixture publication failure").into())
        }));

        let mut cli = test_palette_cli(&media)?;
        assert!(media.select(&mut cli, &video).is_err());
        assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(fs::read(&media_path)?, previous_bytes);
        assert_eq!(state::read(&media_path, json!({}))?, previous);
        Ok(())
    }

    #[test]
    fn catalogue_metadata_is_cheap_and_batch_hydration_preserves_only_requested_previews(
    ) -> Result<()> {
        let (_home, media) = media_fixture()?;
        for index in 0..130 {
            let path = media.library.join(format!("wall-{index:03}.png"));
            image::DynamicImage::new_rgba8(8, 8).save(path)?;
        }
        let video = media.library.join("unreadable.mp4");
        fs::write(&video, b"metadata request must not decode video")?;
        let gif = media.library.join("animated.gif");
        {
            let output = fs::File::create(&gif)?;
            let mut encoder = gif::Encoder::new(output, 1, 1, &[0, 0, 0, 255, 255, 255])?;
            encoder.write_frame(&gif::Frame::from_indexed_pixels(1, 1, vec![0], None))?;
            encoder.write_frame(&gif::Frame::from_indexed_pixels(1, 1, vec![1], None))?;
        }

        let metadata = media.catalog_with_ids(Some(&[]))?;
        let entries = metadata["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 132);
        assert!(entries
            .iter()
            .all(|row| row["thumbnail"] == "" && row["preview"] == ""));
        let video_row = entries
            .iter()
            .find(|row| row["path"] == video.to_string_lossy().as_ref())
            .unwrap();
        assert_eq!(video_row["dynamic"], true);
        assert_eq!(video_row["animated"], false);
        assert_eq!(video_row["poster"], video.to_string_lossy().as_ref());
        let gif_row = entries
            .iter()
            .find(|row| row["path"] == gif.to_string_lossy().as_ref())
            .unwrap();
        assert_eq!(gif_row["dynamic"], true);
        assert_eq!(gif_row["animated"], true);
        assert!(!media.cache().exists());

        let selected_ids = (0..THUMBNAIL_CACHE_COUNT)
            .map(|index| {
                media
                    .library
                    .join(format!("wall-{index:03}.png"))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        let hydrated = media.catalog_with_ids(Some(&selected_ids))?;
        let entries = hydrated["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 132);
        let thumbnails = entries
            .iter()
            .filter_map(|row| row["thumbnail"].as_str())
            .filter(|path| !path.is_empty())
            .collect::<Vec<_>>();
        assert_eq!(thumbnails.len(), THUMBNAIL_CACHE_COUNT);
        assert!(thumbnails.iter().all(|path| Path::new(path).is_file()));
        assert_eq!(
            entries.iter().filter(|row| row["preview"] != "").count(),
            THUMBNAIL_CACHE_COUNT
        );
        let cached_thumbnails = fs::read_dir(media.cache())?
            .filter_map(std::result::Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with("-thumbnail.jpg")
            })
            .count();
        assert_eq!(cached_thumbnails, THUMBNAIL_CACHE_COUNT);
        Ok(())
    }

    #[test]
    fn legacy_catalogue_call_still_materializes_thumbnails() -> Result<()> {
        let (_home, media) = media_fixture()?;
        let path = media.library.join("single.png");
        fs::create_dir_all(&media.library)?;
        image::DynamicImage::new_rgba8(8, 8).save(&path)?;
        let catalogue = media.catalog()?;
        let entry = &catalogue["entries"][0];
        assert!(entry["thumbnail"]
            .as_str()
            .is_some_and(|path| !path.is_empty()));
        assert!(entry["preview"]
            .as_str()
            .is_some_and(|path| !path.is_empty()));
        Ok(())
    }

    #[test]
    fn palette_cache_trim_keeps_only_the_newest_bounded_markers() -> Result<()> {
        let folder = tempfile::tempdir()?;
        for index in 0..70 {
            let key = format!("{index:064x}");
            fs::write(folder.path().join(format!("{key}.palette.json")), b"{}")?;
        }
        let unrelated = folder.path().join("unrelated.json");
        fs::write(&unrelated, b"keep")?;

        trim_palette_cache(folder.path(), 64)?;

        let markers = fs::read_dir(folder.path())?
            .filter_map(std::result::Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".palette.json")
            })
            .count();
        assert_eq!(markers, 64);
        assert_eq!(fs::read(unrelated)?, b"keep");
        Ok(())
    }

    #[test]
    fn the_palette_cache_keeps_a_whole_library_in_both_modes() -> Result<()> {
        let folder = tempfile::tempdir()?;
        for index in 0..300 {
            let key = format!("{index:064x}");
            fs::write(folder.path().join(format!("{key}.palette.json")), b"{}")?;
        }
        trim_palette_cache(folder.path(), PALETTE_CACHE_COUNT)?;
        assert_eq!(fs::read_dir(folder.path())?.count(), 300, "nothing evicted");
        Ok(())
    }

    /// The scheme a packaged install starts with: named "default", the fixed palette.
    fn packaged_scheme(media: &Media, mode: &str) -> Result<Value> {
        media.preference(&json!({"paletteMode":mode}))?;
        let mut scheme = orient_core::engine::default_palette(&json!({"mode":mode}))?;
        scheme["engine"] = json!(crate::orient::engine_id());
        fs::create_dir_all(&media.paths.state)?;
        fs::write(
            media.paths.state.join("scheme.json"),
            serde_json::to_vec(&scheme)?,
        )?;
        Ok(scheme)
    }
    fn plain_image(media: &Media, name: &str, rgb: [u8; 3]) -> Result<PathBuf> {
        let image = media.library.join(name);
        image::RgbImage::from_pixel(64, 64, image::Rgb(rgb)).save(&image)?;
        Ok(image)
    }
    fn scheme_after(
        media: &Media,
        cli: &mut crate::palette_cli::Cli,
        path: &Path,
    ) -> Result<Value> {
        media.select(cli, path)?;
        state::read(&media.paths.state.join("scheme.json"), Value::Null)
    }

    #[test]
    fn the_first_presentation_takes_the_pictures_palette() -> Result<()> {
        for mode in ["dark", "light"] {
            let (_home, media) = media_fixture()?;
            let seeded = packaged_scheme(&media, mode)?;
            let mut cli = test_palette_cli(&media)?;
            let image = plain_image(&media, "first.png", [200, 40, 40])?;
            let scheme = scheme_after(&media, &mut cli, &image)?;
            assert_eq!(scheme["name"], "dynamic", "{mode}");
            assert_eq!(scheme["mode"], mode);
            assert_ne!(
                scheme["colours"]["primary"], seeded["colours"]["primary"],
                "{mode}"
            );
            assert!(scheme["colours"]["raised"].is_string());
            assert!(media.wallpaper_state().join("media.json").exists());
        }
        Ok(())
    }

    #[test]
    fn a_pick_on_a_presented_packaged_scheme_takes_the_pictures_palette() -> Result<()> {
        for mode in ["dark", "light"] {
            let (_home, mut media) = media_fixture()?;
            let seeded = packaged_scheme(&media, mode)?;
            let mut cli = test_palette_cli(&media)?;
            let images = [
                plain_image(&media, "red.png", [200, 40, 40])?,
                plain_image(&media, "blue.png", [40, 60, 200])?,
                plain_image(&media, "green.png", [40, 160, 60])?,
            ];
            // An install from before this, whose first wallpaper was presented long ago.
            media.atomic_selection_value(
                &media.wallpaper_state().join("media.json"),
                &json!({"path":images[2],"poster":images[2]}),
            )?;
            let red = scheme_after(&media, &mut cli, &images[0])?;
            let blue = scheme_after(&media, &mut cli, &images[1])?;
            for scheme in [&red, &blue] {
                assert_eq!(scheme["name"], "dynamic", "{mode}");
                assert_eq!(scheme["mode"], mode);
                assert_ne!(scheme["colours"]["primary"], seeded["colours"]["primary"]);
                assert!(scheme["colours"]["raised"].is_string());
            }
            assert_ne!(red["colours"]["primary"], blue["colours"]["primary"]);

            // The scheme is now one the prepared path accepts: no palette command runs.
            let id = images[2].canonicalize()?.to_string_lossy().into_owned();
            assert_eq!(media.prewarm_catalogue(&mut cli, &[id])?["computed"], 1);
            media.palette_command = Some(Box::new(|_| Err("not prepared".into())));
            let green = scheme_after(&media, &mut cli, &images[2])?;
            assert_eq!(green["mode"], mode);
            assert_ne!(green["colours"]["primary"], blue["colours"]["primary"]);
        }
        Ok(())
    }

    #[test]
    fn a_fixed_palette_still_wins_over_the_picked_picture() -> Result<()> {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nacre/shell-tools");
        let read = |name: &str| -> Result<Value> {
            Ok(serde_json::from_slice(&fs::read(assets.join(name))?)?)
        };
        let presets = read("palette-presets.json")?;
        let bundles = read("theme-bundles/catalog.json")?;
        for (id, list) in [
            ("ocean", &presets),
            ("bundle:rose-pine", &bundles["bundles"]),
        ] {
            for mode in ["dark", "light"] {
                let (_home, media) = media_fixture()?;
                packaged_scheme(&media, mode)?;
                media.preference(&json!({"palettePreset":id}))?;
                let mut cli = test_palette_cli(&media)?;
                let image = plain_image(&media, "red.png", [200, 40, 40])?;
                media.atomic_selection_value(
                    &media.wallpaper_state().join("media.json"),
                    &json!({"path":image,"poster":image}),
                )?;
                media.select(&mut cli, &image)?;
                cli.publisher.apply_palette(Some(&image), false)?;
                let fixed = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|item| item["id"] == id)
                    .ok_or("Missing palette")?;
                let shown = state::read(&media.paths.state.join("presentation.json"), json!({}))?;
                assert_eq!(shown["mode"], mode, "{id}");
                for (role, value) in fixed["modes"][mode].as_object().ok_or("Missing roles")? {
                    assert_eq!(&shown["colours"][role], value, "{id} {mode}: {role}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn a_wallpaper_the_palette_engine_cannot_sample_skips_only_itself() -> Result<()> {
        let (_home, mut media) = media_fixture()?;
        let broken = media.library.join("a-truncated.png");
        let good = media.library.join("b-good.png");
        image::DynamicImage::new_rgb8(16, 16).save(&broken)?;
        image::DynamicImage::new_rgb8(16, 16).save(&good)?;
        let ids = [broken.canonicalize()?, good.canonicalize()?]
            .map(|path| path.to_string_lossy().into_owned());
        let mut palette: Value =
            serde_json::from_slice(&fs::read(media.assets.join("reference-style.json"))?)?;
        palette["name"] = json!("dynamic");
        palette["input"] = json!({});
        let palette_text = serde_json::to_string(&palette)?;
        media.palette_command = Some(Box::new(move |command| {
            if command.iter().any(|word| word.contains("a-truncated")) {
                return Err("Video decoder produced no sample".into());
            }
            Ok(Some(palette_text.clone()))
        }));
        let mut cli = test_palette_cli(&media)?;
        let batch = media.prewarm_catalogue(&mut cli, &ids)?;
        assert_eq!(
            batch["prepared"], 1,
            "the good wallpaper after it still gets its palette"
        );
        assert_eq!(batch["computed"], 1);
        Ok(())
    }

    #[test]
    fn catalogue_prewarm_extracts_once_then_reuses_the_keyed_marker() -> Result<()> {
        let (_home, mut media) = media_fixture()?;
        let image = media.library.join("prewarm.png");
        let unrequested = media.library.join("unrequested.png");
        image::DynamicImage::new_rgb8(16, 16).save(&image)?;
        image::DynamicImage::new_rgb8(16, 16).save(&unrequested)?;
        let id = image.canonicalize()?.to_string_lossy().into_owned();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_for_query = calls.clone();
        let mut palette: Value =
            serde_json::from_slice(&fs::read(media.assets.join("reference-style.json"))?)?;
        palette["name"] = json!("dynamic");
        palette["source"] = json!({"digest":format!("{:x}",Sha256::digest(fs::read(&image)?))});
        palette["input"] = json!({});
        let palette_text = serde_json::to_string(&palette)?;
        fs::create_dir_all(&media.paths.state)?;
        fs::write(
            media.paths.state.join("scheme.json"),
            serde_json::to_vec(&palette)?,
        )?;
        media.palette_command = Some(Box::new(move |_| {
            calls_for_query.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Some(palette_text.clone()))
        }));

        let mut cli = test_palette_cli(&media)?;
        let first = media.prewarm_catalogue(&mut cli, std::slice::from_ref(&id))?;
        assert_eq!(first["prepared"], 1);
        assert_eq!(first["computed"], 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let second = media.prewarm_catalogue(&mut cli, std::slice::from_ref(&id))?;
        media.select(&mut cli, &image)?;
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        image::DynamicImage::new_rgb8(32, 24).save(&image)?;
        let changed_file = media.prewarm_catalogue(&mut cli, std::slice::from_ref(&id))?;
        media.preference(&json!({"palettePersonality":"vivid"}))?;
        let changed_settings = media.prewarm_catalogue(&mut cli, std::slice::from_ref(&id))?;

        assert_eq!(second["computed"], 0);
        assert_eq!(changed_file["computed"], 1);
        assert_eq!(changed_settings["computed"], 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
        Ok(())
    }
}
