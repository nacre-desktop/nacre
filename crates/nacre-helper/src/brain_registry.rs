//! Canonical, self-growing Brain worlds and areas.
//!
//! Callers hold `brain_git::VaultLock` for the duration of this function.
use crate::{brain_git, Result};
use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Categories {
    pub worlds: Vec<String>,
    pub areas: Vec<String>,
    pub topics: Vec<String>,
    pub review: Vec<String>,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    patterns: Vec<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    created: String,
    #[serde(default)]
    updated: String,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    title_only: bool,
    #[serde(default)]
    uses: Vec<String>,
    #[serde(default)]
    merged_into: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Registry {
    #[serde(default)]
    version: u32,
    worlds: Vec<Entry>,
    areas: Vec<Entry>,
}

fn remember_alias(entry: &mut Entry, raw: &str, today: &str, changes: &mut Vec<String>) -> bool {
    let raw_key = key(raw);
    if key(&entry.name) == raw_key || entry.aliases.iter().any(|alias| key(alias) == raw_key) {
        return false;
    }
    entry.aliases.push(raw.trim().to_owned());
    entry.updated = today.into();
    changes.push(format!("alias {} → {}", raw.trim(), entry.name));
    true
}
fn promote(entry: &mut Entry, today: &str, changes: &mut Vec<String>) -> bool {
    if entry.status != "proposed" {
        return false;
    }
    entry.status = "auto".into();
    entry.updated = today.into();
    changes.push(format!("promoted area {}", entry.name));
    true
}

fn seed() -> Result<Registry> {
    serde_json::from_slice(include_bytes!("../../../brain/registry-seed.json"))
        .map_err(|e| format!("invalid embedded Brain registry seed: {e}").into())
}

/// Seed the native registry under the caller-held vault lock.
pub fn ensure_seeded_locked(root: &Path) -> Result<bool> {
    let path = safe_registry_path(root)?;
    if path.exists() {
        return Ok(false);
    }
    save(root, &path, &seed()?)?;
    Ok(true)
}
fn key(s: &str) -> String {
    s.nfkc()
        .case_fold()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn slug(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}
fn edit_distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, ac) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, bc) in b.chars().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(prev + usize::from(ac != bc));
            prev = old;
        }
    }
    row[b.chars().count()]
}
fn tokens(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|p| p.len() > 1)
        .map(str::to_lowercase)
        .collect()
}
fn similarity(a: &str, b: &str) -> bool {
    let (ta, tb) = (tokens(a), tokens(b));
    let (a, b) = (key(a), key(b));
    if a == b || slug(&a) == slug(&b) {
        return true;
    }
    if a.chars().count() >= 6 && edit_distance(&a, &b) <= 2 {
        return true;
    }
    !ta.is_empty() && !tb.is_empty() && (ta.is_subset(&tb) || tb.is_subset(&ta))
}
static RESERVED_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(topics|worlds|areas|project|review|source|recorded|unsorted|low[- ]confidence|needs[- ]grouping):?$").unwrap()
});
static DATE_OR_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\b\d{4}[-/]\d{1,2}[-/]\d{1,2}\b|\bv?\d+\.\d+(?:\.\d+)?\b|[0-9a-f]{16,})")
        .unwrap()
});
static HASH_OR_VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:[0-9a-f]{7,}|v?\d+(?:\.\d+){0,2})$").unwrap());
static YEAR_OR_RELEASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:(?:19|20)\d{2}|[vr] *\d+|(?:version|release) +\d+)\b").unwrap()
});
static MONTH_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:\d{1,2}(?:st|nd|rd|th)?[ -]+)?(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|jun(?:e)?|jul(?:y)?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)(?:[ -]+\d{1,4}(?:st|nd|rd|th)?){0,2}$").unwrap()
});
pub fn valid_name(name: &str) -> bool {
    let s = name.trim();
    let words: Vec<_> = s.split_whitespace().collect();
    if !s.chars().any(char::is_alphanumeric)
        || s.chars().count() > 40
        || words.is_empty()
        || words.len() > 4
        || s.ends_with(':')
        || s.contains('/')
        || s.contains('\\')
        || s.contains("://")
        || s.contains('#')
    {
        return false;
    }
    if RESERVED_LABEL.is_match(s) || DATE_OR_VERSION.is_match(s) || HASH_OR_VERSION.is_match(s) {
        return false;
    }
    if s.chars()
        .all(|c| c.is_ascii_digit() || c == '-' || c == ' ')
        || YEAR_OR_RELEASE.is_match(s)
        || MONTH_NAME.is_match(s)
    {
        return false;
    }
    if s.chars()
        .any(|c| !(c.is_alphanumeric() || c == ' ' || c == '&' || c == '-'))
    {
        return false;
    }
    let first = words[0].to_ascii_lowercase();
    if [
        "this", "these", "those", "there", "when", "because", "how", "why", "what", "we", "i",
        "you", "it", "and", "or",
    ]
    .contains(&first.as_str())
    {
        return false;
    }
    if words.len() >= 3
        && words.iter().any(|w| {
            [
                "is", "are", "was", "were", "has", "have", "will", "can", "should", "would",
            ]
            .contains(&w.to_ascii_lowercase().as_str())
        })
    {
        return false;
    }
    canonical_new(s, &[]).chars().count() <= 40
}
/// Spellings a new name keeps (row 82): the product's own, plus every word of the vault's
/// existing world and area names, so a vault's own casing (for example `GPU`) survives.
fn spellings(r: &Registry) -> Vec<String> {
    let names = r.worlds.iter().chain(&r.areas).map(|e| e.name.as_str());
    let words = names.flat_map(str::split_whitespace).map(str::to_owned);
    std::iter::once("nacre-niri".to_owned())
        .chain(words)
        .collect()
}
/// Title-cases a new name, keeping `spellings` (matched without case) as written.
fn canonical_new(s: &str, spellings: &[String]) -> String {
    s.split_whitespace()
        .map(|w| {
            if let Some(kept) = spellings.iter().find(|f| f.eq_ignore_ascii_case(w)) {
                return kept.clone();
            }
            w.split('-')
                .map(|part| {
                    let normalized = part.to_lowercase();
                    let mut c = normalized.chars();
                    c.next()
                        .map(|h| h.to_uppercase().collect::<String>() + c.as_str())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn resolve<'a>(r: &'a Registry, label: &str) -> Option<(bool, &'a str, Option<&'a str>)> {
    // Known aliases can contain version identifiers (for example Red v1).
    // They resolve to canonical names, but cannot become new names or aliases.
    if label
        .trim()
        .chars()
        .any(|c| !(c.is_alphanumeric() || c == ' ' || c == '&' || c == '-'))
    {
        return None;
    }
    let exact = |a: &str, b: &str| key(a) == key(b) || slug(a) == slug(b);
    for w in &r.worlds {
        if std::iter::once(&w.name)
            .chain(w.aliases.iter())
            .any(|x| exact(x, label))
        {
            return Some((true, &w.name, None));
        }
    }
    for a in &r.areas {
        if std::iter::once(&a.name)
            .chain(a.aliases.iter())
            .any(|x| exact(x, label))
        {
            return live(r, a).and_then(|a| {
                a.parent
                    .as_deref()
                    .map(|w| (false, w, Some(a.name.as_str())))
            });
        }
    }
    if !valid_name(label) {
        return None;
    }
    // Prefer close spelling over broad token containment, across both levels.
    for token_match in [false, true] {
        let matches = |name: &str| {
            if token_match {
                similarity(name, label)
            } else {
                let (a, b) = (key(name), key(label));
                a.chars().count() >= 6 && edit_distance(&a, &b) <= 2
            }
        };
        for w in &r.worlds {
            if std::iter::once(&w.name)
                .chain(w.aliases.iter())
                .any(|x| matches(x))
            {
                return Some((true, &w.name, None));
            }
        }
        for a in &r.areas {
            if std::iter::once(&a.name)
                .chain(a.aliases.iter())
                .any(|x| matches(x))
            {
                return live(r, a).and_then(|a| {
                    a.parent
                        .as_deref()
                        .map(|w| (false, w, Some(a.name.as_str())))
                });
            }
        }
    }
    None
}
/// An area merged into another resolves to the end of its `merged_into` chain;
/// a broken chain resolves to nothing (as in the viewer and search).
fn live<'a>(r: &'a Registry, mut area: &'a Entry) -> Option<&'a Entry> {
    for _ in 0..=r.areas.len() {
        let Some(target) = area.merged_into.as_deref().filter(|t| !t.is_empty()) else {
            return Some(area);
        };
        area = r.areas.iter().find(|a| a.name == target)?;
    }
    None
}
fn score(patterns: &[String], title: &str, body: &str) -> (i32, bool) {
    static CACHE: std::sync::LazyLock<std::sync::Mutex<BTreeMap<String, Arc<FancyRegex>>>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(BTreeMap::new()));
    let mut n = 0;
    let mut title_hit = false;
    for p in patterns {
        let pattern = p.replace("\\\\", "\\");
        let expr = format!("(?i){pattern}");
        let rx = {
            let mut cache = CACHE.lock().expect("Brain classifier regex cache");
            if let Some(rx) = cache.get(&expr) {
                Some(Arc::clone(rx))
            } else {
                let rx = FancyRegex::new(&expr).ok().map(Arc::new);
                if let Some(value) = &rx {
                    if cache.len() > 2048 {
                        cache.clear();
                    }
                    cache.insert(expr, Arc::clone(value));
                }
                rx
            }
        };
        if let Some(rx) = rx {
            if rx.is_match(title).unwrap_or(false) {
                n += 3;
                title_hit = true
            } else if rx.is_match(body).unwrap_or(false) {
                n += 1
            }
        }
    }
    (n, title_hit)
}
fn evidence(entry: &Entry, title: &str, body: &str) -> (i32, bool) {
    static CACHE: std::sync::LazyLock<std::sync::Mutex<BTreeMap<String, Arc<Regex>>>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(BTreeMap::new()));
    let (mut n, mut title_hit) = score(&entry.patterns, title, body);
    let mut seen = BTreeSet::new();
    for label in std::iter::once(&entry.name).chain(entry.aliases.iter()) {
        if !seen.insert(key(label)) {
            continue;
        }
        let escaped = regex::escape(label);
        let flags = if label.chars().count() <= 3 {
            ""
        } else {
            "(?i)"
        };
        let expr = format!("{flags}(?:^|[^[:alnum:]]){escaped}(?:$|[^[:alnum:]])");
        let rx = {
            let mut cache = CACHE.lock().expect("Brain classifier alias cache");
            if let Some(rx) = cache.get(&expr) {
                Some(Arc::clone(rx))
            } else {
                let rx = Regex::new(&expr).ok().map(Arc::new);
                if let Some(value) = &rx {
                    if cache.len() > 4096 {
                        cache.clear();
                    }
                    cache.insert(expr, Arc::clone(value));
                }
                rx
            }
        };
        let Some(rx) = rx else {
            continue;
        };
        if rx.is_match(title) {
            n += 3;
            title_hit = true
        } else if rx.is_match(body) {
            n += 1
        }
    }
    (n, title_hit)
}
/// Whether `text` writes the name of a category added later exactly as it is spelled.
fn named_in(entry: &Entry, text: &str) -> bool {
    if entry.status != "auto" || !entry.patterns.is_empty() || entry.title_only {
        return false;
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(entry.name.as_str()).any(|(at, name)| {
        !word(text[..at].chars().next_back()) && !word(text[at + name.len()..].chars().next())
    })
}
fn safe_registry_path(root: &Path) -> Result<PathBuf> {
    let path = root.join("registry.json");
    if fs::symlink_metadata(&path)
        .is_ok_and(|m| m.file_type().is_symlink() || !m.is_file() || m.nlink() != 1)
    {
        return Err("Unsafe Brain registry file".into());
    }
    Ok(path)
}
use std::os::unix::fs::MetadataExt;
fn save(root: &Path, path: &Path, r: &Registry) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(r)?;
    let tmp = root.join(format!(".registry-{}.tmp", uuid::Uuid::new_v4()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(&tmp)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

/// Resolve categories and persist taxonomy changes. The caller must hold the vault lock.
pub fn resolve_locked(
    root: &Path,
    title: &str,
    body: &str,
    worlds: &[String],
    areas: &[String],
    topics: &[String],
) -> Result<Categories> {
    resolve_locked_at(
        root,
        title,
        body,
        worlds,
        areas,
        topics,
        &chrono::Local::now().date_naive().to_string(),
    )
}
/// Deterministic-clock form used by writer tests and promotion.
pub fn resolve_locked_at(
    root: &Path,
    title: &str,
    body: &str,
    worlds: &[String],
    areas: &[String],
    topics: &[String],
    today: &str,
) -> Result<Categories> {
    resolve_inner(
        root,
        title,
        body,
        worlds,
        areas,
        topics,
        ResolveOptions {
            today,
            persist: true,
            allow_new: true,
            registry_bytes: None,
        },
    )
}

/// Classify using a planned registry snapshot without opening or modifying the
/// vault. This is used by migration after it has assembled proposed areas.
pub fn classify_migration_registry_at(
    registry_bytes: &[u8],
    title: &str,
    body: &str,
    worlds: &[String],
    areas: &[String],
    topics: &[String],
    today: &str,
) -> Result<Categories> {
    resolve_inner(
        Path::new("."),
        title,
        body,
        worlds,
        areas,
        topics,
        ResolveOptions {
            today,
            persist: false,
            allow_new: false,
            registry_bytes: Some(registry_bytes),
        },
    )
}

struct ResolveOptions<'a> {
    today: &'a str,
    persist: bool,
    allow_new: bool,
    registry_bytes: Option<&'a [u8]>,
}

/// Normalize a migration subject with the shared registry name rules.
pub fn migration_subject(raw: &str, spellings: &[String]) -> Option<(String, String)> {
    let normalized = raw.replace(['_', '-'], " ");
    valid_name(&normalized).then(|| {
        let name = canonical_new(&normalized, spellings);
        (key(&name), name)
    })
}

/// Add qualifying migration review clusters as proposed areas. Existing seed
/// names remain untouched; near matches become aliases using the shared resolver.
pub fn propose_migration_clusters(
    registry_bytes: &[u8],
    candidates: &[(String, String, String)],
    today: &str,
) -> Result<Vec<u8>> {
    let mut registry: Registry =
        serde_json::from_slice(registry_bytes).map_err(|_| "Corrupt Brain registry JSON")?;
    let mut groups = BTreeMap::<(String, String), (String, Vec<String>)>::new();
    let kept = spellings(&registry);
    for (subject, world, date) in candidates {
        let Some((subject_key, name)) = migration_subject(subject, &kept) else {
            continue;
        };
        let subject = name.as_str();
        if !registry.worlds.iter().any(|w| w.name == *world) {
            continue;
        }
        let resolved =
            resolve(&registry, subject).map(|(_, w, a)| (w.to_owned(), a.map(str::to_owned)));
        if let Some((_, area_name)) = resolved {
            if let Some(name) = area_name {
                if let Some(area) = registry.areas.iter_mut().find(|a| a.name == name) {
                    let mut ignored = Vec::new();
                    remember_alias(area, subject, today, &mut ignored);
                }
            }
            continue;
        }
        let near = registry.areas.iter().position(|area| {
            std::iter::once(&area.name)
                .chain(area.aliases.iter())
                .any(|name| similarity(name, subject))
        });
        if let Some(index) = near {
            let area = &mut registry.areas[index];
            let mut ignored = Vec::new();
            remember_alias(area, subject, today, &mut ignored);
            continue;
        }
        groups
            .entry((world.clone(), subject_key))
            .or_insert_with(|| (name, Vec::new()))
            .1
            .push(date.clone());
    }
    for ((world, _), (name, dates)) in groups {
        if dates.len() < 3 {
            continue;
        }
        let unique: BTreeSet<_> = dates.into_iter().filter(|d| !d.is_empty()).collect();
        if unique.len() < 2 {
            continue;
        }
        if registry
            .areas
            .iter()
            .any(|a| key(&a.name) == key(&name) || a.aliases.iter().any(|x| key(x) == key(&name)))
        {
            continue;
        }
        let mut uses: Vec<String> = unique.into_iter().collect();
        uses.sort();
        registry.areas.push(Entry {
            name: name.clone(),
            aliases: Vec::new(),
            patterns: Vec::new(),
            status: "proposed".into(),
            created: today.into(),
            updated: today.into(),
            parent: Some(world),
            title_only: false,
            uses,
            merged_into: None,
        });
    }
    Ok(serde_json::to_vec_pretty(&registry)?)
}

fn resolve_inner(
    root: &Path,
    title: &str,
    body: &str,
    worlds: &[String],
    areas: &[String],
    topics: &[String],
    options: ResolveOptions<'_>,
) -> Result<Categories> {
    let ResolveOptions {
        today,
        persist,
        allow_new,
        registry_bytes,
    } = options;
    let classifier_body = body.chars().take(4000).collect::<String>();
    let body = classifier_body.as_str();
    let path = if registry_bytes.is_some() {
        None
    } else {
        Some(safe_registry_path(root)?)
    };
    let (mut r, mut changed) = if let Some(bytes) = registry_bytes {
        (
            serde_json::from_slice(bytes).map_err(|_| "Corrupt Brain registry JSON")?,
            false,
        )
    } else if path.as_ref().is_some_and(|p| p.exists()) {
        let path = path.as_ref().expect("registry path exists");
        (
            serde_json::from_slice(&fs::read(path)?).map_err(|_| "Corrupt Brain registry JSON")?,
            false,
        )
    } else {
        (seed()?, true)
    };
    let mut out = Categories::default();
    let mut explicit_worlds = Vec::new();
    let mut explicit_areas = Vec::new();
    for raw in worlds {
        if let Some((is_world, w, a)) =
            resolve(&r, raw).map(|(kind, w, a)| (kind, w.to_owned(), a.map(str::to_owned)))
        {
            if !explicit_worlds.contains(&w) {
                explicit_worlds.push(w.clone())
            }
            if is_world {
                if let Some(entry) = r.worlds.iter_mut().find(|e| e.name == w) {
                    changed |= remember_alias(entry, raw, today, &mut out.changes);
                }
            } else if let Some(a) = a {
                explicit_areas.push(a.clone());
                if let Some(entry) = r.areas.iter_mut().find(|e| e.name == a) {
                    changed |= remember_alias(entry, raw, today, &mut out.changes);
                    changed |= promote(entry, today, &mut out.changes);
                }
            }
        } else if allow_new && valid_name(raw) {
            let n = canonical_new(raw, &spellings(&r));
            r.worlds.push(Entry {
                name: n.clone(),
                aliases: vec![],
                patterns: vec![],
                status: "auto".into(),
                created: today.into(),
                updated: today.into(),
                parent: None,
                title_only: false,
                uses: vec![],
                merged_into: None,
            });
            explicit_worlds.push(n.clone());
            out.changes.push(format!("new world {n}"));
            changed = true;
        } else {
            out.review.push("unknown-world".into());
        }
    }
    for raw in areas {
        if let Some((_, w, a)) =
            resolve(&r, raw).map(|(kind, w, a)| (kind, w.to_owned(), a.map(str::to_owned)))
        {
            if !explicit_worlds.contains(&w) {
                explicit_worlds.push(w)
            }
            if let Some(a) = a {
                explicit_areas.push(a.clone());
                if let Some(entry) = r.areas.iter_mut().find(|e| e.name == a) {
                    changed |= remember_alias(entry, raw, today, &mut out.changes);
                    changed |= promote(entry, today, &mut out.changes);
                }
            }
        } else if allow_new && valid_name(raw) {
            let n = canonical_new(raw, &spellings(&r));
            let parent = explicit_worlds
                .first()
                .cloned()
                .or_else(|| best_world(&r, title, body));
            if let Some(parent) = parent {
                r.areas.push(Entry {
                    name: n.clone(),
                    aliases: vec![],
                    patterns: vec![],
                    status: "auto".into(),
                    created: today.into(),
                    updated: today.into(),
                    parent: Some(parent.clone()),
                    title_only: false,
                    uses: vec![today.into()],
                    merged_into: None,
                });
                explicit_areas.push(n.clone());
                explicit_worlds.push(parent);
                out.changes.push(format!("new area {n}"));
                changed = true;
            } else {
                out.review.push("unsorted".into());
            }
        } else {
            out.review.push("unknown-area".into());
        }
    }
    // Each registry entry was previously scored separately in world ranking,
    // per-world area ranking, and best-world fallback. Keep the same inputs and
    // title-only rules, but calculate every entry once per note.
    let mut world_own: BTreeMap<String, i32> = r
        .worlds
        .iter()
        .map(|world| (world.name.clone(), evidence(world, title, body).0))
        .collect();
    let mut area_score: BTreeMap<String, (i32, bool)> = r
        .areas
        .iter()
        .filter(|area| area.status != "merged-into")
        .map(|area| (area.name.clone(), evidence(area, title, body)))
        .collect();
    // A category added later has no patterns, only its name, so naming it in the body has to be
    // enough to file a note the caller gave no category. An area's name is often an everyday word
    // and counts only next to its world's.
    if explicit_worlds.is_empty() {
        for world in r.worlds.iter().filter(|world| named_in(world, body)) {
            let own = world_own.entry(world.name.clone()).or_default();
            *own = (*own).max(2);
            for area in r
                .areas
                .iter()
                .filter(|area| area.parent.as_deref() == Some(&world.name) && named_in(area, body))
            {
                if let Some((score, _)) = area_score.get_mut(&area.name) {
                    *score = (*score).max(3);
                }
            }
        }
    }
    let mut wscore = BTreeMap::<String, i32>::new();
    for world in &r.worlds {
        let mut best = 0;
        for area in r.areas.iter().filter(|area| {
            area.status != "merged-into" && area.parent.as_deref() == Some(&world.name)
        }) {
            let (score, title_hit) = area_score[&area.name];
            if title_hit || !area.title_only {
                best = best.max(score);
            }
        }
        wscore.insert(world.name.clone(), world_own[&world.name] + best);
    }
    let best = wscore.values().copied().max().unwrap_or(0);
    let mut ranked: Vec<_> = wscore.iter().map(|(w, s)| (w.clone(), *s)).collect();
    ranked.sort_by_key(|(w, s)| (std::cmp::Reverse(*s), w.clone()));
    for (w, s) in ranked {
        let own = world_own.get(&w).copied().unwrap_or_default();
        if explicit_worlds.len() >= 3 {
            break;
        }
        if !explicit_worlds.contains(&w)
            && s >= 4
            && s * 2 >= best
            && (explicit_worlds.is_empty() || own >= 2)
        {
            explicit_worlds.push(w);
        }
    }
    let mut seen = BTreeSet::new();
    explicit_worlds.retain(|w| seen.insert(w.clone()));
    if explicit_worlds.is_empty() {
        if let Some(w) = best_world_from_scores(&r, &world_own, &area_score) {
            explicit_worlds.push(w);
            out.review.push("low-confidence".into())
        } else {
            out.review.push("unsorted".into())
        }
    }
    for w in &explicit_worlds {
        let mut candidates: Vec<_> = r
            .areas
            .iter()
            .filter(|a| {
                a.status != "merged-into"
                    && a.parent.as_deref() == Some(w.as_str())
                    && (!a.title_only || area_score[&a.name].1)
            })
            .map(|a| (a.name.clone(), area_score[&a.name].0, area_score[&a.name].1))
            .collect();
        candidates.sort_by_key(|(n, s, _)| (std::cmp::Reverse(*s), n.clone()));
        let top = candidates.first().map(|x| x.1).unwrap_or(0);
        let secondary = !explicit_areas.is_empty();
        let threshold = if secondary { 6 } else { 3 };
        for (a, _, _) in candidates
            .into_iter()
            .filter(|(_, s, th)| *s >= threshold && *s * 2 >= top && (!secondary || *th))
            .take(1)
        {
            if !explicit_areas.contains(&a) {
                explicit_areas.push(a)
            }
        }
    }
    for t in topics {
        let topic = normalize_topic(t);
        if let Some((_, w, a)) = resolve(&r, t).or_else(|| resolve(&r, &topic)) {
            let exact_category = topic == slug(w) || a.is_some_and(|area| topic == slug(area));
            if exact_category
                && (explicit_worlds.is_empty() || explicit_worlds.contains(&w.to_owned()))
            {
                if !explicit_worlds.contains(&w.to_owned()) {
                    explicit_worlds.push(w.to_owned());
                }
                if let Some(a) = a {
                    if !explicit_areas.contains(&a.to_owned()) {
                        explicit_areas.push(a.to_owned())
                    }
                }
                continue;
            }
        }
        if !topic.is_empty() && !out.topics.contains(&topic) {
            out.topics.push(topic);
        }
    }
    // Unmatched classifier subjects are proposals. Only title subjects are considered; body labels
    // and sentence-like text cannot create taxonomy entries.
    if allow_new {
        if let Some((subject, _)) = title.split_once(':') {
            let candidate = subject.trim();
            if valid_name(candidate) && !resolve(&r, candidate).is_some_and(|(world, _, _)| world) {
                let existing = resolve(&r, candidate)
                    .and_then(|(_, _, a)| a)
                    .and_then(|name| r.areas.iter().position(|a| a.name == name));
                if let Some(i) = existing {
                    let a = &mut r.areas[i];
                    changed |= remember_alias(a, candidate, today, &mut out.changes);
                    if let Some(parent) = &a.parent {
                        if !out.areas.contains(&a.name) {
                            out.areas.push(a.name.clone());
                        }
                        if !out.worlds.contains(parent) {
                            out.worlds.push(parent.clone());
                        }
                    }
                } else if let Some(parent) = explicit_worlds.first().cloned() {
                    let n = canonical_new(candidate, &spellings(&r));
                    r.areas.push(Entry {
                        name: n.clone(),
                        aliases: vec![],
                        patterns: vec![],
                        status: "proposed".into(),
                        created: today.into(),
                        updated: today.into(),
                        parent: Some(parent.clone()),
                        title_only: false,
                        uses: vec![],
                        merged_into: None,
                    });
                    out.areas.push(n.clone());
                    out.changes.push(format!("proposed area {n}"));
                    changed = true;
                }
            }
        }
    }
    for a in out.areas.drain(..) {
        if !explicit_areas.contains(&a) {
            explicit_areas.push(a)
        }
    }
    let mut seen = BTreeSet::new();
    explicit_areas.retain(|a| seen.insert(a.clone()));
    for name in &explicit_areas {
        if let Some(parent) = r
            .areas
            .iter()
            .find(|a| &a.name == name)
            .and_then(|a| a.parent.as_ref())
        {
            if !explicit_worlds.contains(parent) {
                explicit_worlds.push(parent.clone());
            }
        }
    }
    if explicit_worlds.len() > 3 {
        explicit_worlds.truncate(3);
        out.review.push("too-many-worlds".into());
    }
    if explicit_areas.len() > 4 {
        explicit_areas.truncate(4);
        out.review.push("too-many-areas".into());
    }
    explicit_areas.retain(|name| {
        r.areas
            .iter()
            .find(|a| &a.name == name)
            .and_then(|a| a.parent.as_ref())
            .is_some_and(|w| explicit_worlds.contains(w))
    });
    if !explicit_worlds.is_empty() {
        out.review.retain(|flag| flag != "unsorted");
    }
    out.worlds = explicit_worlds;
    out.areas = explicit_areas;
    // Every selected proposed area counts once per saved capture, whether selected
    // through a title subject, an existing alias, patterns or a topic.
    for area in &mut r.areas {
        if area.status == "proposed" && out.areas.contains(&area.name) {
            area.uses.push(today.into());
            area.updated = today.into();
            changed = true;
            let days: BTreeSet<_> = area.uses.iter().collect();
            if days.len() >= 2 && area.uses.len() >= 3 {
                promote(area, today, &mut out.changes);
            } else {
                let message = format!("proposed area {}", area.name);
                if !out.changes.contains(&message) {
                    out.changes.push(message);
                }
                out.review.push("low-confidence".into());
            }
        }
    }
    out.review.sort();
    out.review.dedup();
    if changed && persist {
        let path = path
            .as_deref()
            .ok_or("Cannot persist an in-memory registry")?;
        save(root, path, &r)?;
        brain_git::enqueue_locked(root, path, "taxonomy")?;
    }
    Ok(out)
}
/// Resolve a world or area name or alias to (world, area) without changing the
/// registry; used by `nacre-brain pack`.
pub fn resolve_label(
    registry_bytes: &[u8],
    label: &str,
) -> Result<Option<(String, Option<String>)>> {
    let r: Registry =
        serde_json::from_slice(registry_bytes).map_err(|_| "Corrupt Brain registry JSON")?;
    Ok(resolve(&r, label).map(|(_, w, a)| (w.to_owned(), a.map(str::to_owned))))
}

/// One evidence note as the consolidation pass sees it; categories as written.
pub struct Usage<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub labels: Vec<String>,
    pub date: String,
}

/// Result of the deterministic taxonomy upkeep (DESIGN §16, N0145).
pub struct Upkeep {
    pub registry: Vec<u8>,
    pub changes: Vec<String>,
    pub flags: Vec<serde_json::Value>,
}

const RETIRE_DAYS: i64 = 30;
const FOLD_DAYS: i64 = 90;
const FOLD_NOTES: usize = 5;
const LARGE_AREA: usize = 150;
const MIXED_AREA: usize = 30;

fn day(value: &str) -> Option<chrono::NaiveDate> {
    value
        .get(..10)
        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
}

/// Promote, merge, retire and fold `auto`/`proposed` entries, and flag areas
/// that outgrow one page. Seed entries are never modified. The registry bytes
/// are returned unchanged when nothing changes.
pub fn upkeep(registry_bytes: &[u8], notes: &[Usage], today: chrono::NaiveDate) -> Result<Upkeep> {
    let mut r: Registry =
        serde_json::from_slice(registry_bytes).map_err(|_| "Corrupt Brain registry JSON")?;
    let stamp = today.to_string();
    let mut changes = Vec::new();
    let mut flags = Vec::new();
    // Per area: (note indices, dates); per world: note indices; cross-world notes per area.
    let mut areas = BTreeMap::<String, (BTreeSet<usize>, BTreeSet<String>)>::new();
    let mut worlds = BTreeMap::<String, BTreeSet<usize>>::new();
    let mut note_worlds = Vec::new();
    for (i, note) in notes.iter().enumerate() {
        let mut own = BTreeSet::new();
        for label in &note.labels {
            if let Some((_, world, area)) = resolve(&r, label) {
                own.insert(world.to_owned());
                worlds.entry(world.to_owned()).or_default().insert(i);
                if let Some(area) = area {
                    let entry = areas.entry(area.to_owned()).or_default();
                    entry.0.insert(i);
                    if !note.date.is_empty() {
                        entry.1.insert(note.date.clone());
                    }
                }
            }
        }
        note_worlds.push(own);
    }
    let count = |name: &str| areas.get(name).map_or(0, |(n, _)| n.len());
    for area in r.areas.iter_mut().filter(|a| a.status == "proposed") {
        let (n, days) = areas.get(&area.name).cloned().unwrap_or_default();
        if n.len() >= 3 && days.len() >= 2 {
            promote(area, &stamp, &mut changes);
        }
    }
    let mut order: Vec<usize> = (0..r.areas.len())
        .filter(|&i| matches!(r.areas[i].status.as_str(), "auto" | "proposed"))
        .collect();
    order.sort_by(|&a, &b| {
        (&r.areas[a].created, &r.areas[a].name).cmp(&(&r.areas[b].created, &r.areas[b].name))
    });
    for i in order {
        let me = r.areas[i].clone();
        let target = r
            .areas
            .iter()
            .filter(|b| {
                b.name != me.name
                    && b.status != "merged-into"
                    && b.merged_into.is_none()
                    && b.parent == me.parent
                    && (b.status == "seed" || (&b.created, &b.name) < (&me.created, &me.name))
                    && std::iter::once(&b.name)
                        .chain(b.aliases.iter())
                        .any(|x| similarity(x, &me.name))
            })
            .min_by(|a, b| {
                (a.status != "seed", &a.created, &a.name).cmp(&(
                    b.status != "seed",
                    &b.created,
                    &b.name,
                ))
            })
            .map(|b| b.name.clone());
        if let Some(target) = target {
            let area = &mut r.areas[i];
            area.status = "merged-into".into();
            area.merged_into = Some(target.clone());
            area.updated = stamp.clone();
            changes.push(format!("merged area {} into {target} (alias)", me.name));
        }
    }
    r.areas.retain(|a| {
        let last = std::iter::once(&a.created)
            .chain(a.uses.iter())
            .filter_map(|d| day(d))
            .max();
        let retire = a.status == "proposed"
            && count(&a.name) == 0
            && last.is_some_and(|d| (today - d).num_days() >= RETIRE_DAYS);
        if retire {
            changes.push(format!("retired proposed area {}", a.name));
        }
        !retire
    });
    let tiny: Vec<Entry> = r
        .worlds
        .iter()
        .filter(|w| {
            w.status == "auto"
                && worlds.get(&w.name).map_or(0, BTreeSet::len) < FOLD_NOTES
                && day(&w.created).is_some_and(|d| (today - d).num_days() >= FOLD_DAYS)
        })
        .cloned()
        .collect();
    for world in tiny {
        let mut without = r.clone();
        without.worlds.retain(|w| w.name != world.name);
        without
            .areas
            .retain(|a| a.parent.as_deref() != Some(world.name.as_str()));
        let bytes = serde_json::to_vec(&without)?;
        let mut votes = BTreeMap::<String, usize>::new();
        for &i in worlds.get(&world.name).into_iter().flatten() {
            let note = &notes[i];
            let cats = classify_migration_registry_at(
                &bytes,
                note.title,
                note.body,
                &[],
                &[],
                &[],
                &stamp,
            )?;
            if let Some(w) = cats.worlds.first() {
                *votes.entry(w.clone()).or_default() += 1;
            }
        }
        let best = votes
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(w, _)| w);
        let collides = r.areas.iter().any(|a| key(&a.name) == key(&world.name));
        let Some(best) = best.filter(|_| !collides) else {
            flags.push(serde_json::json!({"kind":"tiny-world","world":world.name,"notes":worlds.get(&world.name).map_or(0, BTreeSet::len),"reason":if collides {"name-collision"} else {"no-fitting-world"}}));
            continue;
        };
        r.worlds.retain(|w| w.name != world.name);
        for area in r
            .areas
            .iter_mut()
            .filter(|a| a.parent.as_deref() == Some(world.name.as_str()))
        {
            area.parent = Some(best.clone());
            area.updated = stamp.clone();
            changes.push(format!(
                "moved area {} from {} to {best}",
                area.name, world.name
            ));
        }
        r.areas.push(Entry {
            status: "auto".into(),
            updated: stamp.clone(),
            parent: Some(best.clone()),
            title_only: false,
            uses: Vec::new(),
            merged_into: None,
            ..world.clone()
        });
        changes.push(format!(
            "folded world {} into {best} as area {} (alias kept)",
            world.name, world.name
        ));
    }
    for area in r.areas.iter().filter(|a| a.status == "auto") {
        let Some((members, _)) = areas.get(&area.name) else {
            continue;
        };
        let parent = area.parent.clone().unwrap_or_default();
        let crossing = members
            .iter()
            .filter(|&&i| note_worlds[i].iter().any(|w| *w != parent))
            .count();
        let reason = if members.len() >= LARGE_AREA {
            "large"
        } else if members.len() >= MIXED_AREA && crossing * 5 >= members.len() * 2 {
            "mixed"
        } else {
            continue;
        };
        flags.push(serde_json::json!({"kind":"taxonomy-split","area":area.name,"world":parent,"notes":members.len(),"otherWorldNotes":crossing,"reason":reason}));
    }
    let registry = if changes.is_empty() {
        registry_bytes.to_vec()
    } else {
        serde_json::to_vec_pretty(&r)?
    };
    Ok(Upkeep {
        registry,
        changes,
        flags,
    })
}
fn best_world(r: &Registry, title: &str, body: &str) -> Option<String> {
    r.worlds
        .iter()
        .map(|w| {
            let own = evidence(w, title, body).0;
            let area = r
                .areas
                .iter()
                .filter(|a| a.status != "merged-into" && a.parent.as_deref() == Some(&w.name))
                .map(|a| evidence(a, title, body).0)
                .max()
                .unwrap_or(0);
            (w.name.clone(), own.max(area))
        })
        .max_by_key(|(n, s)| (*s, std::cmp::Reverse(n.clone())))
        .filter(|(_, s)| *s >= 2)
        .map(|(n, _)| n)
}
fn best_world_from_scores(
    registry: &Registry,
    world_own: &BTreeMap<String, i32>,
    area_score: &BTreeMap<String, (i32, bool)>,
) -> Option<String> {
    registry
        .worlds
        .iter()
        .map(|world| {
            let area = registry
                .areas
                .iter()
                .filter(|area| {
                    area.status != "merged-into" && area.parent.as_deref() == Some(&world.name)
                })
                .filter_map(|area| area_score.get(&area.name).map(|(score, _)| *score))
                .max()
                .unwrap_or(0);
            (
                world.name.clone(),
                world_own.get(&world.name).copied().unwrap_or(0).max(area),
            )
        })
        .max_by_key(|(name, score)| (*score, std::cmp::Reverse(name.clone())))
        .filter(|(_, score)| *score >= 2)
        .map(|(name, _)| name)
}
fn normalize_topic(s: &str) -> String {
    let raw = s.trim();
    if raw.contains(':')
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains('#')
        || key(raw) == "topics"
    {
        return String::new();
    }
    let mut out = String::new();
    let mut dash = false;
    for c in raw.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            if out.len() < 40 {
                out.push(c)
            }
            dash = false;
        } else if !out.is_empty() && !dash && out.len() < 40 {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_subject_validates_full_unicode_names() {
        assert_eq!(
            migration_subject("Ångström_Garden", &[]).unwrap().1,
            "Ångström Garden"
        );
        assert!(migration_subject(&"x".repeat(41), &[]).is_none());
        assert_eq!(
            migration_subject("Photon_Garden", &[]),
            migration_subject("PHOTON GARDEN", &[])
        );
    }

    const LEGACY: &[u8] = include_bytes!("../tests/fixtures/brain-registry.json");
    #[test]
    fn seed_aliases_and_area_world_resolution() {
        let legacy: Registry = serde_json::from_slice(LEGACY).unwrap();
        for r in [seed().unwrap(), legacy.clone()] {
            for w in &r.worlds {
                for alias in std::iter::once(&w.name).chain(w.aliases.iter()) {
                    assert!(resolve(&r, alias).is_some(), "world alias {alias}");
                }
            }
            for a in &r.areas {
                for alias in std::iter::once(&a.name).chain(a.aliases.iter()) {
                    assert_eq!(
                        resolve(&r, alias).unwrap().2,
                        Some(a.name.as_str()),
                        "area alias {alias}"
                    );
                }
            }
        }
        let r = legacy;
        assert_eq!(resolve(&r, "dev-1").unwrap().1, "Infrastructure");
        assert_eq!(resolve(&r, "desktop").unwrap().2, Some("Desktop"));
        assert_eq!(resolve(&r, "Bead green").unwrap().2, Some("Bead"));
        assert_eq!(
            resolve(&r, "Nacre compositrs").unwrap().2,
            Some("Compositors")
        );
        assert_eq!(resolve(&r, "Helpr").unwrap().2, Some("Helper"));
        assert_eq!(resolve(&r, "Red v1").unwrap().2, Some("Guns"));
        assert!(resolve(&r, "/Nacre").is_none());
    }
    #[test]
    fn reject_junk_and_accept_fixed_names() {
        for bad in [
            "Topics:",
            "Unsorted",
            "Needs grouping",
            "---",
            "&",
            "/home/user/project",
            "https://example.test",
            "2026-11-05",
            "2026-11",
            "05-11-2026",
            "Nov 5",
            "November 2026",
            "5th Nov",
            "Nov--11",
            "Aurora v 2",
            "Aurora v2",
            "Aurora release 3",
            "v1.2",
            "abcdef0123456789",
            "abcdef0",
            "42",
            "v2",
            "this is a sentence",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
        for good in [
            "dev-1",
            "prod",
            "nacre-niri",
            "HK416",
            "Home server",
            "Side projects",
        ] {
            assert!(valid_name(good), "{good}");
        }
        assert!(similarity("Bead", "Bead green"));
        assert_eq!(canonical_new("new field", &[]), "New Field");
        assert_eq!(
            canonical_new("aurora-sensor NODE", &[]),
            "Aurora-Sensor Node"
        );
        // Kept spellings: the product's, and words of the vault's own names (row 82).
        let none: Registry = serde_json::from_str(r#"{"worlds":[],"areas":[]}"#).unwrap();
        let ours: Registry =
            serde_json::from_str(r#"{"worlds":[],"areas":[{"name":"HK416"}]}"#).unwrap();
        assert_eq!(canonical_new("nacre-niri", &spellings(&none)), "nacre-niri");
        assert_eq!(canonical_new("hk416 cm4", &spellings(&none)), "Hk416 Cm4");
        assert_eq!(canonical_new("hk416 cm4", &spellings(&ours)), "HK416 Cm4");
        assert!(!valid_name(&"ß".repeat(40)));
    }
    #[test]
    fn generic_desktop_body_does_not_add_a_secondary_area() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _lock = brain_git::acquire_vault_lock(root).unwrap();
        fs::write(root.join("registry.json"), LEGACY).unwrap();
        let categories = resolve_locked_at(
            root,
            "Renderer evidence",
            "Launcher sidebar wallpaper palette dropdown notifications control center lock screen",
            &["Nacre".into()],
            &["Bead".into()],
            &[],
            "2026-11-06",
        )
        .unwrap();
        assert_eq!(categories.areas, ["Bead"]);
    }

    #[test]
    fn near_duplicate_is_an_alias_and_seed_status_is_protected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _lock = brain_git::acquire_vault_lock(root).unwrap();
        fs::write(root.join("registry.json"), LEGACY).unwrap();
        let initial_count = serde_json::from_slice::<Registry>(LEGACY)
            .unwrap()
            .areas
            .len();
        let categories = resolve_locked_at(
            root,
            "Evidence",
            "Details",
            &["Nacre".into()],
            &["Compositrs".into()],
            &[],
            "2026-11-06",
        )
        .unwrap();
        assert_eq!(categories.areas, ["Compositors"]);
        resolve_locked_at(
            root,
            "Composiors: finding",
            "Details",
            &["Nacre".into()],
            &[],
            &[],
            "2026-11-06",
        )
        .unwrap();
        let registry: Registry =
            serde_json::from_slice(&fs::read(root.join("registry.json")).unwrap()).unwrap();
        assert_eq!(registry.areas.len(), initial_count);
        let area = registry
            .areas
            .iter()
            .find(|a| a.name == "Compositors")
            .unwrap();
        assert!(area.aliases.iter().any(|a| a == "Compositrs"));
        assert!(area.aliases.iter().any(|a| a == "Composiors"));
        assert_eq!(area.status, "seed");
        assert_eq!(area.updated, "2026-11-06");
    }

    #[test]
    fn a_new_worlds_name_in_the_body_files_later_notes_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _lock = brain_git::acquire_vault_lock(root).unwrap();
        let file = |title: &str, body: &str, worlds: &[String], areas: &[String]| {
            resolve_locked_at(root, title, body, worlds, areas, &[], "2026-12-30").unwrap()
        };
        file(
            "First board",
            "Details",
            &["Acme Robotics".into()],
            &["Firmware".into()],
        );
        let both = file(
            "Boot takes nine seconds",
            "The Acme Robotics board: the Firmware waits for a sensor.",
            &[],
            &[],
        );
        assert_eq!(both.worlds, ["Acme Robotics"]);
        assert_eq!(both.areas, ["Firmware"]);
        assert!(both.review.is_empty());
        let world = file("Meeting on Friday", "With Acme Robotics.", &[], &[]);
        assert_eq!(world.worlds, ["Acme Robotics"]);
        assert_eq!(world.review, ["low-confidence"]);
        // An area's name alone, part of a longer word, or a note filed elsewhere on purpose.
        for body in ["Firmware is a word.", "Acme Roboticsville."] {
            let other = file("Something else", body, &[], &[]);
            assert_eq!(other.review, ["unsorted"], "{body}");
        }
        let named = file(
            "Notes",
            "Like Acme Robotics Firmware.",
            &["Nacre".into()],
            &[],
        );
        assert_eq!(named.worlds, ["Nacre"]);
    }
    #[test]
    fn explicit_area_mapping_promotes_a_proposal_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _lock = brain_git::acquire_vault_lock(root).unwrap();
        let proposed = resolve_locked_at(
            root,
            "Photon Garden: finding",
            "Details",
            &["Nacre".into()],
            &[],
            &[],
            "2026-11-06",
        )
        .unwrap();
        assert!(proposed.review.iter().any(|flag| flag == "low-confidence"));
        assert!(proposed
            .changes
            .iter()
            .any(|change| change == "proposed area Photon Garden"));
        let explicit = resolve_locked_at(
            root,
            "Followup",
            "Details",
            &["Photon Garden".into()],
            &[],
            &[],
            "2026-11-06",
        )
        .unwrap();
        assert_eq!(explicit.worlds, ["Nacre"]);
        assert_eq!(explicit.areas, ["Photon Garden"]);
        let registry: Registry =
            serde_json::from_slice(&fs::read(root.join("registry.json")).unwrap()).unwrap();
        assert_eq!(
            registry
                .areas
                .iter()
                .find(|area| area.name == "Photon Garden")
                .unwrap()
                .status,
            "auto"
        );
    }

    #[test]
    fn explicit_growth_and_proposal_promotion() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let _lock = brain_git::acquire_vault_lock(root).unwrap();
        let w = vec!["New Domain".to_owned()];
        let first =
            resolve_locked_at(root, "First note", "details", &w, &[], &[], "2026-11-01").unwrap();
        assert_eq!(first.worlds, ["New Domain"]);
        assert!(first.changes.iter().any(|x| x.contains("new world")));
        let a = vec!["New Area".to_owned()];
        let explicit =
            resolve_locked_at(root, "Note", "details", &w, &a, &[], "2026-11-01").unwrap();
        assert_eq!(explicit.areas, ["New Area"]);
        let empty: Vec<String> = vec![];
        for (title, day) in [
            ("Novel Field: finding", "2026-11-01"),
            ("Novel Field followup", "2026-11-01"),
            ("Novel Field review", "2026-11-02"),
        ] {
            resolve_locked_at(root, title, "details", &w, &empty, &empty, day).unwrap();
        }
        let registry: Registry =
            serde_json::from_slice(&fs::read(root.join("registry.json")).unwrap()).unwrap();
        assert_eq!(
            registry
                .areas
                .iter()
                .find(|e| e.name == "Novel Field")
                .unwrap()
                .status,
            "auto"
        );
    }

    #[test]
    fn migration_proposes_three_notes_over_two_days_without_changing_seed_worlds() {
        let seed_bytes = LEGACY;
        let before: Registry = serde_json::from_slice(seed_bytes).unwrap();
        let candidates = vec![
            (
                "New Fixture Area".into(),
                "Nacre".into(),
                "2026-10-01".into(),
            ),
            (
                "New Fixture Area".into(),
                "Nacre".into(),
                "2026-10-01".into(),
            ),
            (
                "New Fixture Area".into(),
                "Nacre".into(),
                "2026-10-02".into(),
            ),
        ];
        let bytes = propose_migration_clusters(seed_bytes, &candidates, "2026-11-05").unwrap();
        let after: Registry = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            after.worlds.iter().map(|w| &w.name).collect::<Vec<_>>(),
            before.worlds.iter().map(|w| &w.name).collect::<Vec<_>>()
        );
        let area = after
            .areas
            .iter()
            .find(|a| a.name == "New Fixture Area")
            .unwrap();
        assert_eq!(area.parent.as_deref(), Some("Nacre"));
        assert_eq!(area.status, "proposed");
        assert_eq!(
            area.uses,
            BTreeSet::from(["2026-10-01".to_owned(), "2026-10-02".to_owned()])
                .into_iter()
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn migration_rejects_junk_and_deduplicates_near_matches() {
        let seed_bytes = include_bytes!("../../../brain/registry-seed.json");
        let candidates = vec![
            (
                "/home/owner/Nacre. this is a sentence".into(),
                "Nacre".into(),
                "2026-10-01".into(),
            ),
            (
                "A new area that should never be a sentence".into(),
                "Nacre".into(),
                "2026-10-02".into(),
            ),
            ("Bead green".into(), "Nacre".into(), "2026-10-02".into()),
        ];
        let after: Registry = serde_json::from_slice(
            &propose_migration_clusters(seed_bytes, &candidates, "2026-11-05").unwrap(),
        )
        .unwrap();
        assert!(!after
            .areas
            .iter()
            .any(|a| a.name.contains("Fixture") || a.name.contains("Sentence")));
        assert!(!after.worlds.iter().any(|w| w.name.contains("Bead")));
    }

    #[test]
    fn migration_classifier_does_not_persist_or_create_unknown_worlds() {
        let unknown = vec!["Unreviewed Made Up World".to_owned()];
        let out = classify_migration_registry_at(
            include_bytes!("../../../brain/registry-seed.json"),
            "Generic note",
            "generic body",
            &unknown,
            &[],
            &[],
            "2026-11-05",
        )
        .unwrap();
        assert!(out.worlds.iter().all(|w| w != "Unreviewed Made Up World"));
        assert!(!out.review.is_empty());
    }

    #[test]
    fn migration_classifier_uses_proposed_registry_snapshot_in_memory() {
        let seed_bytes = LEGACY;
        let candidates = vec![
            (
                "Novel Review Cluster".into(),
                "Nacre".into(),
                "2026-10-01".into(),
            ),
            (
                "Novel Review Cluster".into(),
                "Nacre".into(),
                "2026-10-01".into(),
            ),
            (
                "Novel Review Cluster".into(),
                "Nacre".into(),
                "2026-10-02".into(),
            ),
        ];
        let planned = propose_migration_clusters(seed_bytes, &candidates, "2026-11-05").unwrap();
        let worlds = vec!["Nacre".to_owned()];
        let topics = vec!["Novel Review Cluster".to_owned()];
        let categories = classify_migration_registry_at(
            &planned,
            "An unrelated note",
            "ordinary note body",
            &worlds,
            &[],
            &topics,
            "2026-11-05",
        )
        .unwrap();
        assert!(categories
            .areas
            .contains(&"Novel Review Cluster".to_owned()));
        assert!(!categories
            .topics
            .contains(&"Novel Review Cluster".to_owned()));
    }
}
