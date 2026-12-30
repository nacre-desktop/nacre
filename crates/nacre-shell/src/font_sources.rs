// SPDX-License-Identifier: GPL-3.0-only
//! Native desktop font selection stays in the application, not Bead's dependency graph.
use bead::render::{Primitive, Result, Scene};
use skrifa::MetadataProvider;
use std::{
    collections::BTreeSet,
    ffi::{CString, OsString},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
    time::Instant,
};
/// The instanced Commissioner faces (FLAR/VOLM pinned, wght variable), shipped in the binary and
/// provisioned at a stable per-user path so the lock screen loads the same files.
struct Face {
    family: &'static str,
    file: &'static str,
    bytes: &'static [u8],
    path: std::sync::OnceLock<std::result::Result<PathBuf, String>>,
}
static COMMISSIONER: Face = Face::new(
    "Commissioner",
    "Commissioner.ttf",
    include_bytes!("../assets/fonts/Commissioner.ttf"),
);
static COMMISSIONER_DISPLAY: Face = Face::new(
    "Commissioner Display",
    "Commissioner-Display.ttf",
    include_bytes!("../assets/fonts/Commissioner-Display.ttf"),
);
fn bundled(family: &str) -> Option<&'static Face> {
    [&COMMISSIONER, &COMMISSIONER_DISPLAY]
        .into_iter()
        .find(|face| face.family.eq_ignore_ascii_case(family))
}

#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcConfigGetCurrent() -> *mut std::ffi::c_void;
    fn FcConfigAppFontAddFile(config: *mut std::ffi::c_void, file: *const u8) -> i32;
}
/// Every view session selects fonts on its own worker thread, and adding the bundled font changes
/// the process-wide current config under a concurrent match (SIGSEGV on 2026-11-15).
static FONTCONFIG: Mutex<()> = Mutex::new(());

/// `$XDG_CACHE_HOME/nacre/fonts`: copies of the embedded faces, rewritten when missing, so
/// uninstall removes them with Nacre's cache instead of leaving them in the user's data.
fn installed_dir(cache_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = cache_home
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("nacre/fonts"))
}

/// Writes `bytes` as `dir/file` unless they are already there. The bytes are compared, not the size: a changed
/// metric leaves a font's size as it was.
fn provision(dir: &Path, file: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file);
    if std::fs::read(&path).is_ok_and(|held| held == bytes) {
        return Ok(path);
    }
    let temporary = dir.join(format!(".{file}.{}", std::process::id()));
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, &path)?;
    Ok(path)
}

impl Face {
    const fn new(family: &'static str, file: &'static str, bytes: &'static [u8]) -> Self {
        Self {
            family,
            file,
            bytes,
            path: std::sync::OnceLock::new(),
        }
    }

    /// The installed file, written from the embedded copy when absent.
    fn path(&self) -> Result<PathBuf> {
        self.path
            .get_or_init(|| {
                let dir =
                    installed_dir(std::env::var_os("XDG_CACHE_HOME"), std::env::var_os("HOME"))
                        .unwrap_or_else(|| std::env::temp_dir().join("bead/fonts"));
                let path = provision(&dir, self.file, self.bytes).map_err(|e| e.to_string())?;
                let filename = CString::new(path.to_string_lossy().as_bytes())
                    .map_err(|error| error.to_string())?;
                // Register this bundled family only in the shell process; never install a
                // system font or alter the host Fontconfig configuration.
                let config = unsafe { FcConfigGetCurrent() };
                if config.is_null()
                    || unsafe { FcConfigAppFontAddFile(config, filename.as_ptr().cast()) } == 0
                {
                    return Err(format!("Fontconfig rejected bundled {}", self.family));
                }
                Ok(path)
            })
            .clone()
            .map_err(Into::into)
    }
}
/// Writes every bundled face at startup: the lock screen loads them from the installed path even
/// when no shell scene has used a face yet (Commissioner Display).
pub fn provision_installed() {
    let _fontconfig = FONTCONFIG.lock().unwrap_or_else(|p| p.into_inner());
    for face in [&COMMISSIONER, &COMMISSIONER_DISPLAY] {
        if face.path().is_err() {
            eprintln!("UI_ERROR font provision family={}", face.family);
        }
    }
}
type Selection = (BTreeSet<(String, u16)>, BTreeSet<char>);
#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcWeightFromOpenType(weight: std::ffi::c_int) -> std::ffi::c_int;
}
type Selections = bead::core::cache::Lru<Selection, Vec<PathBuf>>;
/// One cache for the process: panels rebuild their session on every open, and each fresh
/// runtime and text meter would otherwise rerun Fontconfig for the same font set.
// shortcut: fonts installed while the shell runs show up only after a hot reload clears this.
static SELECTIONS: LazyLock<Mutex<Selections>> =
    LazyLock::new(|| Mutex::new(Selections::new("font-selector", 512 * 1024)));
fn selections() -> MutexGuard<'static, Selections> {
    SELECTIONS.lock().unwrap_or_else(|p| p.into_inner())
}
#[derive(Default)]
pub struct Selector {
    ascii: bool,
    reloaded: bool,
}
impl Selector {
    /// Select for printable ASCII as well, so the first typed query reuses the opening
    /// selection instead of running Fontconfig again on the input path.
    pub fn with_ascii(mut self) -> Self {
        self.ascii = true;
        self
    }
    /// A runtime's Reload. The first one (every panel start, prewarm prepares included) keeps the
    /// selections other views made; only a later, hot reload drops them.
    pub fn reload(&mut self) {
        if std::mem::replace(&mut self.reloaded, true) {
            selections().clear();
        }
    }
    pub fn select(&mut self, scene: &Scene) -> Result<Vec<PathBuf>> {
        let _profile = bead::core::profile::Span::new("font_select");
        let mut families = BTreeSet::new();
        let mut chars = BTreeSet::new();
        for p in &scene.primitives {
            if let Primitive::Text {
                family,
                text,
                weight,
                ..
            } = p
            {
                families.insert((family.clone(), *weight));
                chars.extend(text.chars().filter(|c| !c.is_control()));
            }
        }
        if self.ascii {
            chars.extend(' '..='~');
        }
        let entries = selections();
        if let Some(paths) = entries
            .keys()
            .find(|(f, c)| *f == families && c.is_superset(&chars))
            .and_then(|key| entries.get(key))
        {
            return Ok(paths.clone());
        }
        drop(entries);
        let paths = select_chars(scene, self.ascii)?;
        if families.len() <= 32 && chars.len() <= 4096 {
            let bytes = families
                .iter()
                .map(|(f, _)| f.capacity() + 64)
                .sum::<usize>()
                + chars.len() * 40
                + paths
                    .iter()
                    .map(|p| p.as_os_str().len() + 32)
                    .sum::<usize>()
                + 128;
            let mut entries = selections();
            // Admission failure merely disables this optional acceleration.
            let _ = entries.insert((families, chars), paths.clone(), bytes);
            if entries.len() > 32 {
                entries.pop_lru();
            }
        }
        Ok(paths)
    }
}
pub fn select(scene: &Scene) -> Result<Vec<PathBuf>> {
    Selector::default().select(scene)
}
fn select_chars(scene: &Scene, ascii: bool) -> Result<Vec<PathBuf>> {
    let start = Instant::now();
    let mut families = BTreeSet::new();
    let mut needed = BTreeSet::new();
    for p in &scene.primitives {
        if let Primitive::Text {
            family,
            text,
            weight,
            ..
        } = p
        {
            families.insert((family.as_str(), *weight));
            needed.extend(text.chars().filter(|c| !c.is_control()));
        }
    }
    if families.is_empty() {
        return Ok(Vec::new());
    }
    if ascii {
        needed.extend(' '..='~');
    }
    let _fontconfig = FONTCONFIG.lock().unwrap_or_else(|p| p.into_inner());
    let fc = fontconfig::Fontconfig::new().ok_or("native fontconfig unavailable")?;
    let mut paths = BTreeSet::new();
    let mut db = fontdb::Database::new();
    for (family, weight) in &families {
        if let Some(face) = bundled(family) {
            load(&mut db, &mut paths, face.path()?, &mut needed)?;
            continue;
        }
        let mut pattern = fontconfig::Pattern::new(&fc)?;
        pattern.add_string(fontconfig::FC_FAMILY, &CString::new(*family)?)?;
        pattern.add_integer(c"weight", unsafe { FcWeightFromOpenType((*weight).into()) })?;
        let matched = pattern.font_match()?;
        load(
            &mut db,
            &mut paths,
            PathBuf::from(matched.filename()?),
            &mut needed,
        )?;
    }
    while let Some(ch) = needed.pop_first() {
        let mut pattern = fontconfig::Pattern::new(&fc)?;
        let fallback_family = families
            .iter()
            .map(|family| family.0)
            .find(|family| bundled(family).is_none())
            .unwrap_or("sans-serif");
        pattern.add_string(fontconfig::FC_FAMILY, &CString::new(fallback_family)?)?;
        let mut charset = fontconfig::CharSet::new(&fc)?;
        charset.add_char(ch)?;
        pattern.add_charset(charset)?;
        let matched = pattern.font_match()?;
        load(
            &mut db,
            &mut paths,
            PathBuf::from(matched.filename()?),
            &mut needed,
        )?;
    }
    if bead::core::profile::enabled() {
        println!(
            "PROFILE stage=font_select ms={:.3} files={} faces={}",
            start.elapsed().as_secs_f64() * 1000.,
            paths.len(),
            db.len()
        );
    }
    Ok(paths.into_iter().collect())
}
fn load(
    db: &mut fontdb::Database,
    paths: &mut BTreeSet<PathBuf>,
    path: PathBuf,
    needed: &mut BTreeSet<char>,
) -> Result<()> {
    if paths.insert(path.clone()) {
        db.load_font_file(path)?;
        for face in db.faces() {
            db.with_face_data(face.id, |bytes, index| {
                if let Ok(font) = skrifa::FontRef::from_index(bytes, index) {
                    let map = font.charmap();
                    needed.retain(|ch| map.map(*ch).is_none());
                }
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bead::render::{
        CpuRenderer, Damage, PixelFormat, Primitive, Rect, Renderer, Scene, ShmTarget, TextAlign,
    };

    fn render(text: &str, family: &str, weight: u16) -> Vec<u8> {
        let mut scene = Scene {
            resource_revision: 1,
            primitives: vec![Primitive::Text {
                features: Vec::new(),
                rect: Rect::new(0., 0., 240., 180.),
                text: text.into(),
                family: family.into(),
                size: 120.,
                color: [238, 246, 243, 255],
                weight,
                align: Some(TextAlign::Center),
                shadow: None,
            }],
            ..Scene::empty(240., 180.)
        };
        scene.font_files = Selector::default().select(&scene).unwrap();
        let mut renderer = CpuRenderer::default();
        renderer.prepare(&scene, 1.).unwrap();
        let mut pixels = vec![0; 240 * 180 * 4];
        renderer
            .render(
                &scene,
                ShmTarget {
                    bytes: &mut pixels,
                    width: 240,
                    height: 180,
                    scale: 1.,
                    format: PixelFormat::Rgba,
                },
                Damage::full(240, 180),
            )
            .unwrap();
        pixels
    }

    /// Ink columns of a rendering: the text width as painted.
    fn ink(pixels: &[u8]) -> usize {
        let mut cols = (0..240).filter(|x| (0..180).any(|y| pixels[(y * 240 + x) * 4 + 3] > 127));
        let first = cols.next().unwrap_or(0);
        cols.next_back().unwrap_or(first) - first
    }

    #[test]
    fn bundled_commissioner_resolves_and_weight_is_continuous() {
        let a = render("Nacre", "Commissioner", 450);
        let b = render("Nacre", "Commissioner", 600);
        let c = render("Nacre", "Commissioner", 300);
        // A continuous wght moves ink and advance; a static-instance pick would repeat a render.
        assert!(
            a != b && a != c && ink(&a) != ink(&b),
            "weight is not applied as wght"
        );
        // A fallback face would make every weight look alike; Commissioner is not the system sans.
        assert_ne!(ink(&a), ink(&render("Nacre", "sans-serif", 450)));
    }

    #[test]
    fn display_face_resolves_by_its_own_family_with_flare_and_volume() {
        let display = render("Nacre", "Commissioner Display", 300);
        let plain = render("Nacre", "Commissioner", 300);
        assert!(display != plain, "Commissioner Display falls back to plain");
        assert_ne!(ink(&display), ink(&render("Nacre", "sans-serif", 300)));
    }

    #[test]
    fn faces_install_in_nacre_s_cache_and_embedded_bytes_restore_it() {
        let dir = installed_dir(Some("/cache".into()), Some("/home/u".into())).unwrap();
        assert_eq!(dir, Path::new("/cache/nacre/fonts"));
        let dir = installed_dir(Some("".into()), Some("/home/u".into())).unwrap();
        assert_eq!(dir, Path::new("/home/u/.cache/nacre/fonts"));
        let temp = std::env::temp_dir().join(format!("nacre-fonts-{}", std::process::id()));
        for face in [&COMMISSIONER, &COMMISSIONER_DISPLAY] {
            let path = provision(&temp, face.file, face.bytes).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), face.bytes);
            // A shorter leftover, and an earlier version of the same length.
            for stale in [b"stale".to_vec(), vec![0; face.bytes.len()]] {
                std::fs::write(&path, stale).unwrap();
                provision(&temp, face.file, face.bytes).unwrap();
                assert_eq!(std::fs::read(&path).unwrap(), face.bytes);
            }
        }
        std::fs::remove_dir_all(&temp).unwrap();
    }

    #[test]
    fn bundled_commissioner_thin_digit_has_solid_ink_inside_the_stem() {
        let pixels = render("1", "Commissioner", 200);
        let mut best = None;
        for (y, row) in pixels.as_chunks::<960>().0.iter().enumerate() {
            let mut start = None;
            for x in 0..=240 {
                let ink = row.get(x * 4 + 3).is_some_and(|alpha| *alpha > 220);
                if ink && start.is_none() {
                    start = Some(x);
                } else if !ink && let Some(begin) = start.take() {
                    let length = x - begin;
                    if best.is_none_or(|(_, _, largest)| length > largest) {
                        best = Some((begin, y, length));
                    }
                }
            }
        }
        let (begin, y, run) =
            best.expect("the Commissioner digit must contain fully covered pixels");
        assert!(
            run >= 2,
            "digit has no solid interior scanline, longest run {run}"
        );
        let x = begin + run / 2;
        let center = &pixels[(y * 240 + x) * 4..][..4];
        assert!(
            center[3] > 220,
            "digit center pixel ({x},{y}) alpha {}",
            center[3]
        );
        assert!(
            center[0] > 210 && center[1] > 220 && center[2] > 215,
            "digit center pixel ({x},{y}) is not Commissioner text color: {center:?}"
        );
    }

    #[test]
    fn fresh_selectors_and_text_meters_reuse_one_font_selection() {
        let family = "Nacre Font Cache Probe".to_owned();
        let probe = vec![PathBuf::from("/nacre-font-cache-probe.ttf")];
        let key = (
            BTreeSet::from([(family.clone(), 400)]),
            ('a'..='z').collect(),
        );
        selections().insert(key, probe.clone(), 64).unwrap();
        let scene = Scene {
            resource_revision: 1,
            primitives: vec![Primitive::Text {
                features: Vec::new(),
                rect: Rect::new(0., 0., 100., 20.),
                text: "cache".into(),
                family,
                size: 16.,
                color: [0; 4],
                weight: 400,
                align: None,
                shadow: None,
            }],
            ..Scene::empty(100., 20.)
        };
        // A panel reopened with a new runtime, and the session's text-meter picker, hit the
        // shared entry instead of asking Fontconfig (which knows no such family).
        assert_eq!(Selector::default().select(&scene).unwrap(), probe);
        assert_eq!(select(&scene).unwrap(), probe);
    }

    /// A prewarm prepare starts a fresh runtime, and its first Reload wiped every other view's
    /// selections, so the next dashboard open ran Fontconfig again (0.7 ms). Only a hot reload drops them.
    #[test]
    fn a_fresh_runtimes_first_reload_keeps_other_views_font_selections() {
        let key = (
            BTreeSet::from([("Nacre First Reload Probe".to_owned(), 400)]),
            BTreeSet::from(['a']),
        );
        let probe = vec![PathBuf::from("/nacre-first-reload-probe.ttf")];
        selections().insert(key.clone(), probe, 64).unwrap();
        let mut prepared = Selector::default().with_ascii();
        prepared.reload();
        assert!(
            selections().get(&key).is_some(),
            "a first Reload keeps them"
        );
        prepared.reload();
        assert!(selections().get(&key).is_none(), "a hot reload drops them");
    }
}
