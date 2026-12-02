//! Lacquer and inlay colour recipe: a pure post-step on Orient's role map (ported from the
//! design prototype's `themeVars`/`reach`, Final.dc.html). Surfaces take the wallpaper's main hue
//! at the locked MEDIUM tint (about 10 % lightness in dark, 95 % in light), ink is pearl or plum,
//! and every text accent keeps its OKLCH hue and chroma while its tone moves until it reads on all
//! nine surfaces; the vivid roles take the key colour, or the wallpaper's salient cluster for it, at the
//! tone nearest to it that the graphic floors allow. With a wallpaper, the text accents start from the same
//! sources (accent option D, owner 2026-12-04).
use crate::Result;
use orient_core::{
    accessibility::{audit, BACKGROUNDS, TEXT_ROLES},
    colour::{
        clean, color as oklch, contrast, foreground, hue_distance, lch, luminance, readable, vivid,
    },
    palette::VIVID_ROLES,
};
use serde_json::{json, Map, Value};

const PEARL: &str = "f2edf0";
const PLUM: &str = "2a1f2b";
const WHITE: &str = "ffffff";
const SIGNAL: &str = "ff8a80";
const SIGNAL_LIGHT: &str = "e0485b";
/// Constant inlay colours exposed to Luau (same in both themes).
const ORIENT: [(&str, &str); 5] = [
    ("orientChampagne", "f0e2bb"),
    ("orientRose", "f3c7d7"),
    ("orientLilac", "d4c6f3"),
    ("orientIce", "b9d5f3"),
    ("orientMint", "bfe9d9"),
];
const ROLES: [&str; 3] = ["primary", "secondary", "tertiary"];
const TEXT_RATIO: f64 = 4.6;
const ICON_RATIO: f64 = 3.6;

fn channels(hex: &str) -> [f64; 3] {
    std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0) as f64)
}

/// `a` moved `t` of the way to `b`, rounded per channel like the prototype.
pub fn mix(a: &str, b: &str, t: f64) -> String {
    let (a, b) = (channels(a), channels(b));
    (0..3)
        .map(|i| format!("{:02x}", (a[i] + (b[i] - a[i]) * t).round() as u8))
        .collect()
}

fn to_hls(hex: &str) -> [f64; 3] {
    let [r, g, b] = channels(hex).map(|v| v / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return [0.0, l, 0.0];
    }
    let d = mx - mn;
    let s = if l <= 0.5 {
        d / (mx + mn)
    } else {
        d / (2.0 - mx - mn)
    };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, l, s]
}

fn from_hls([h, l, s]: [f64; 3]) -> String {
    let channel = |m1: f64, m2: f64, h: f64| {
        let h = h.rem_euclid(1.0);
        if h < 1.0 / 6.0 {
            m1 + (m2 - m1) * h * 6.0
        } else if h < 0.5 {
            m2
        } else if h < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - h) * 6.0
        } else {
            m1
        }
    };
    let rgb = if s == 0.0 {
        [l; 3]
    } else {
        let m2 = if l <= 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let m1 = 2.0 * l - m2;
        [h + 1.0 / 3.0, h, h - 1.0 / 3.0].map(|h| channel(m1, m2, h))
    };
    rgb.iter()
        .map(|v| format!("{:02x}", (v.clamp(0.0, 1.0) * 255.0).round() as u8))
        .collect()
}

fn reads(color: &str, backgrounds: &[&str], ratio: f64) -> bool {
    backgrounds
        .iter()
        .all(|bg| contrast(color, bg).is_ok_and(|c| c >= ratio))
}

/// Moves a colour's lightness toward the ink side (`down` darkens, for light themes), keeping
/// its hue, until it reaches `ratio` on every background (the prototype's `reach`).
pub fn reach(color: &str, backgrounds: &[&str], down: bool, ratio: f64) -> String {
    let [h, mut l, s] = to_hls(color);
    let s = if down { (s * 1.15).min(1.0) } else { s };
    let mut out = color.to_owned();
    for _ in 0..60 {
        if reads(&out, backgrounds, ratio) {
            break;
        }
        l = if down {
            (l - 0.02).max(0.0)
        } else {
            (l + 0.02).min(1.0)
        };
        out = from_hls([h, l, s]);
    }
    out
}

/// The accent's hue and chroma at a fixed CIE L* (40 dark, 82 light), found by bisecting OKLab L.
fn mid_ground(accent: &str, light: bool) -> String {
    let [_, chroma, hue] = lch(accent).unwrap_or([0.5, 0.0, 0.0]);
    let (l_star, chroma) = (if light { 82.0 } else { 40.0_f64 }, chroma.max(0.06));
    let target = ((l_star + 16.0) / 116.0).powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if luminance(&oklch(mid, chroma, hue)).is_ok_and(|y| y < target) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    oklch(lo, chroma, hue)
}

/// The MEDIUM tint (Final's `tinted`): the first of `hues` with real saturation sets the hue;
/// returns (surface, frame) at fixed lightness, saturation scaled by the wallpaper's own.
fn tint(hues: &[String], light: bool) -> (String, String) {
    let hue = hues.iter().map(|hex| to_hls(hex)).find(|q| q[2] >= 0.12);
    let Some([h, _, s]) = hue else {
        let grey = if light {
            ("f8f5f6", "efeaed")
        } else {
            ("141215", "100e11")
        };
        return (grey.0.into(), grey.1.into());
    };
    let (l, sat, drop) = if light {
        (0.952, 0.42, 0.035)
    } else {
        (0.105, 0.34, 0.02)
    };
    let sat = sat * (s / 0.35).min(1.0);
    (from_hls([h, l, sat]), from_hls([h, l - drop, sat * 0.9]))
}

/// The wallpaper's shadow and highlight tones: Orient's dominant colours of the darkest and the
/// lightest quarter of the image.
pub fn tones(source: &Value) -> Option<(String, String)> {
    let tone = |name: &str| clean(source["body"][name]["hex"].as_str()?).ok();
    Some((tone("dark")?, tone("light")?))
}

fn put(colours: &mut Map<String, Value>, name: &str, value: &str) {
    colours.insert(name.into(), json!(value));
}

fn role(colours: &Map<String, Value>, name: &str) -> Option<String> {
    colours.get(name)?.as_str().map(str::to_owned)
}

/// The roles Nacre adds to Orient's map, from the palette's own roles.
fn inlay(colours: &Map<String, Value>, light: bool) -> Vec<(&'static str, String)> {
    let own = |name: &str| role(colours, name).unwrap_or_default();
    let (surface, ink) = (own("surface"), own("onSurface"));
    let raised = own(if light {
        "surfaceContainerLow"
    } else {
        "surfaceContainer"
    });
    let lift = |name: &str, white: f64, ratio: f64| {
        let base = role(colours, name).unwrap_or_else(|| ink.clone());
        let base = if light {
            base
        } else {
            mix(&base, WHITE, white)
        };
        reach(&base, &[&surface], light, ratio)
    };
    let mut roles = vec![
        ("ink", ink.clone()),
        ("ink2", own("onSurfaceVariant")),
        (
            "ink3",
            reach(&own("outline"), &[&surface, &raised], light, TEXT_RATIO),
        ),
        ("signal", own("error")),
        ("raised", raised.clone()),
        ("icon", lift("secondary", 0.3, ICON_RATIO)),
        ("clock", lift("tertiary", 0.2, TEXT_RATIO)),
    ];
    roles.extend(ORIENT.map(|(name, value)| (name, value.to_owned())));
    roles
}

/// Gives a palette that was not made from a wallpaper here (a preset, a bundle, the packaged or an older one) the
/// vivid and lacquer roles it lacks; a role it has is never touched.
pub fn fill(colours: &mut Map<String, Value>, light: bool) {
    let vivid = VIVID_ROLES
        .iter()
        .filter_map(|(name, base)| Some((*name, role(colours, base)?)))
        .collect::<Vec<_>>();
    for (name, value) in vivid.into_iter().chain(inlay(colours, light)) {
        colours.entry(name).or_insert_with(|| json!(value));
    }
}

/// Rewrites the surface, ink and accent roles of `colours` in place.
pub fn recolour(colours: &mut Map<String, Value>, light: bool, highlight: &str, neutral: bool) {
    recolour_from(colours, light, highlight, neutral, &Default::default());
    letters(colours, light);
}

/// `recolour` with the text accents (and the bar's icon and clock, which follow them) started from `text` where it
/// names a source; the surfaces and the signal keep Orient's accents.
fn recolour_from(
    colours: &mut Map<String, Value>,
    light: bool,
    highlight: &str,
    neutral: bool,
    text: &[Option<String>; 3],
) {
    let accent = |name| role(colours, name);
    let mut hues: Vec<String> = ["primary", "secondary"]
        .iter()
        .filter_map(|n| accent(n))
        .collect();
    hues.extend(accent("tertiary"));
    if light {
        hues.insert(0, highlight.into());
    }
    if neutral {
        hues.clear(); // backgroundFromWallpaper off: grey ground, no wallpaper hue
    }
    let (surface, frame) = tint(&hues, light);
    let raise = mix(&surface, WHITE, if light { 0.5 } else { 0.10 });
    let ink = if light { PLUM } else { PEARL };
    let ink2 = mix(&surface, ink, 0.76);
    let ink3 = mix(&surface, ink, if light { 0.66 } else { 0.70 });
    let toward_ink = |t: f64| mix(&surface, ink, t);
    let signal = if light {
        reach(SIGNAL_LIGHT, &[&surface], true, TEXT_RATIO)
    } else {
        mix(
            SIGNAL,
            &role(colours, "tertiary").unwrap_or_else(|| SIGNAL.into()),
            0.15,
        )
    };
    for (name, source) in ROLES.into_iter().zip(text) {
        if let Some(source) = source {
            put(colours, name, source);
        }
    }
    let ladder: [(&str, String); 9] = if light {
        [
            ("surfaceContainerLowest", mix(&surface, WHITE, 0.7)),
            ("surfaceContainerLow", raise.clone()),
            ("surfaceContainer", surface.clone()),
            ("surfaceContainerHigh", toward_ink(0.04)),
            ("surfaceContainerHighest", toward_ink(0.08)),
            ("surfaceDim", toward_ink(0.08)),
            ("surfaceBright", mix(&surface, WHITE, 0.7)),
            ("surface", surface.clone()),
            ("frame", frame),
        ]
    } else {
        [
            ("surfaceContainerLowest", frame.clone()),
            ("surfaceContainerLow", surface.clone()),
            ("surfaceContainer", raise.clone()),
            ("surfaceContainerHigh", mix(&surface, WHITE, 0.14)),
            ("surfaceContainerHighest", mix(&surface, WHITE, 0.18)),
            ("surfaceDim", surface.clone()),
            ("surfaceBright", mix(&surface, WHITE, 0.22)),
            ("surface", surface.clone()),
            ("frame", frame),
        ]
    };
    for (name, value) in &ladder {
        put(colours, name, value);
    }
    for (name, value) in [
        ("background", &surface),
        ("surfaceVariant", &ladder[4].1),
        ("onSurface", &ink.to_owned()),
        ("onBackground", &ink.to_owned()),
        ("onSurfaceVariant", &ink2),
        ("outline", &ink3),
        (
            "outlineVariant",
            &toward_ink(if light { 0.2 } else { 0.22 }),
        ),
        ("error", &signal),
    ] {
        put(colours, name, value);
    }
    for (name, value) in inlay(colours, light) {
        put(colours, name, &value);
    }
    for (name, from) in [
        ("base", "surface"),
        ("mantle", "surfaceContainerLowest"),
        ("crust", "surfaceContainerLowest"),
        ("surface0", "surfaceContainer"),
        ("surface1", "surfaceContainerHigh"),
        ("surface2", "surfaceContainerHighest"),
        ("text", "onSurface"),
        ("subtext1", "onSurfaceVariant"),
        ("subtext0", "onSurfaceVariant"),
        ("overlay2", "outline"),
        ("overlay1", "outline"),
        ("overlay0", "outlineVariant"),
    ] {
        let value = role(colours, from).unwrap_or_default();
        put(colours, name, &value);
    }
    // Accents: same OKLCH hue and chroma, tone moved until they read on every surface.
    let surfaces: Vec<String> = BACKGROUNDS
        .iter()
        .filter_map(|n| role(colours, n))
        .collect();
    for name in TEXT_ROLES.iter().filter(|n| **n != "onSurface") {
        if let Some(value) = role(colours, name) {
            let fitted = readable(&value, &surfaces, TEXT_RATIO).unwrap_or(value);
            put(colours, name, &fitted);
        }
    }
    for accent in ["primary", "secondary", "tertiary", "error", "success"] {
        if let Some(value) = role(colours, accent) {
            let on = format!("on{}{}", accent[..1].to_uppercase(), &accent[1..]);
            let fg = foreground(&value).unwrap_or_else(|_| ink.into());
            // A mid-tone ground in the accent's hue (L* 40 dark, 82 light): past the raised
            // surfaces, yet the mode's ink still reads on it (switch track, chat bubble, buttons).
            let ground = mid_ground(&value, light);
            put(colours, &format!("{accent}Container"), &ground);
            put(
                colours,
                &format!("{on}Container"),
                &reach(ink, &[&ground], light, TEXT_RATIO),
            );
            put(colours, &on, &fg);
        }
    }
    vivids(colours, ink, &[None, None, None]);
}

/// Graphics: each accent's source (its key colour unless `sources` names another) at the tone nearest to
/// it that holds the floors on every ground it sits on (icons and ON chips also sit on the high
/// containers: 2.6:1 there on most dark wallpapers before 2026-12-02).
fn vivids(colours: &mut Map<String, Value>, ink: &str, sources: &[Option<String>; 3]) {
    let ground =
        |names: &[&str]| -> Vec<String> { names.iter().filter_map(|n| role(colours, n)).collect() };
    let (base, raised) = (
        ground(&["frame", "surface"]),
        ground(&[
            "surfaceContainerLow",
            "surfaceContainer",
            "surfaceContainerHigh",
            "surfaceContainerHighest",
        ]),
    );
    for (name, pick) in ["primary", "secondary", "tertiary"]
        .into_iter()
        .zip(sources)
    {
        let Some(text) = role(colours, name) else {
            continue;
        };
        let source = pick
            .clone()
            .or_else(|| role(colours, &format!("{name}PaletteKeyColor")))
            .unwrap_or(text);
        if let Ok(value) = vivid(&source, &base, &raised) {
            if name == "primary" {
                let label = foreground(&value).unwrap_or_else(|_| ink.into());
                put(colours, "onPrimaryVivid", &label);
            }
            put(colours, &format!("{name}Vivid"), &value);
        }
    }
}

/// Launcher letters and selected chips draw `primary` on a 12 % primaryVivid tint of these grounds: a text accent in
/// the vivid's own hue fell to 4.37:1 there in light (2026-12-03 colour options, D). Runs on the final vivid.
fn letters(colours: &mut Map<String, Value>, light: bool) {
    let (Some(text), Some(over)) = (role(colours, "primary"), role(colours, "primaryVivid")) else {
        return;
    };
    let mut grounds: Vec<String> = BACKGROUNDS
        .iter()
        .filter_map(|n| role(colours, n))
        .collect();
    for name in ["surface", "surfaceContainerLow", "surfaceContainer"] {
        grounds.extend(role(colours, name).map(|ground| mix(&ground, &over, 0.12)));
    }
    if let Some(fitted) = readable(&text, &grounds, TEXT_RATIO)
        .ok()
        .filter(|f| *f != text)
    {
        let ink = if light { PLUM } else { PEARL };
        put(
            colours,
            "onPrimary",
            &foreground(&fitted).unwrap_or_else(|_| ink.into()),
        );
        put(colours, "primary", &fitted);
    }
}

/// Salience, hex and OKLCH of one shade cluster.
type Cluster = (f64, String, [f64; 3]);

/// The wallpaper's salient clusters, best first. Salience is chroma x lightness x a little area, over clusters
/// of at least 0.05 % of the image.
fn salient_pool(palette: &Value) -> Vec<Cluster> {
    let mut pool: Vec<Cluster> = palette["source"]["clusters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|cluster| {
            let area = cluster["coverage"].as_f64()?;
            let hex = clean(cluster["hex"].as_str()?).ok()?;
            let [light, chroma, hue] = lch(&hex).ok()?;
            (area >= 0.0005 && chroma >= 0.05 && (0.40..=0.96).contains(&light))
                .then(|| (chroma * light * area.powf(0.25), hex, [light, chroma, hue]))
        })
        .collect();
    pool.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    pool
}

/// Smallest hue distance between the three accents; a near-grey one counts as no hue of its own.
fn spread(accents: &[Cluster]) -> f64 {
    if accents.iter().any(|c| c.2[1] < 0.03) {
        return 0.0;
    }
    [(0, 1), (0, 2), (1, 2)]
        .iter()
        .map(|&(i, j)| hue_distance(accents[i].2[2], accents[j].2[2]))
        .fold(180.0, f64::min)
}

/// The accents' sources (owner 2026-12-04, option D "Bold"): the primary as in `salient`; the secondary and then the
/// tertiary take the cluster (or their own observed key) furthest in hue from the accents already chosen: weight
/// min(distance, 60 degrees) x cbrt(salience), first among those 30 degrees or more away, then 20. `salient` stands
/// unless that sets the three 5 degrees further apart and at least 20 in all.
fn varied(palette: &Value, pool: &[Cluster]) -> [Option<String>; 3] {
    let mut picks = salient(palette, pool);
    let key =
        |name: &str| clean(palette["colours"][format!("{name}PaletteKeyColor")].as_str()?).ok();
    let mut b: Vec<Cluster> = Vec::new();
    for (name, pick) in ROLES.into_iter().zip(&picks) {
        let Some(hex) = pick.clone().or_else(|| key(name)) else {
            return picks;
        };
        let Ok(c) = lch(&hex) else {
            return picks;
        };
        let area = palette["roleSources"][name]["coverage"].as_f64();
        let salience = c[1] * c[0] * area.unwrap_or(0.0).powf(0.25);
        let known = pool.iter().find(|cluster| cluster.1 == hex);
        b.push(known.cloned().unwrap_or((salience, hex, c)));
    }
    let mut chosen = vec![b[0].clone()];
    for (i, name) in ROLES.into_iter().enumerate().skip(1) {
        let kind = palette["roleSources"][name]["type"].as_str();
        let observed = kind == Some("observed");
        let distance = |c: &Cluster| {
            chosen
                .iter()
                .map(|s| hue_distance(c.2[2], s.2[2]))
                .fold(180.0, f64::min)
        };
        let weight = |c: &Cluster| distance(c).min(60.0) * c.0.cbrt();
        let candidates: Vec<&Cluster> = pool
            .iter()
            .filter(|c| c.2[1] >= 0.07)
            .chain(observed.then_some(&b[i]).filter(|c| c.2[1] >= 0.03))
            .collect();
        let pick = [30.0, 20.0].into_iter().find_map(|gate| {
            candidates
                .iter()
                .filter(|c| distance(c) >= gate)
                .max_by(|x, y| weight(x).total_cmp(&weight(y)).then(x.1.cmp(&y.1)))
                .map(|c| (*c).clone())
        });
        // Picked and signature accents keep theirs.
        let free = observed || kind == Some("derived");
        let pick = pick.filter(|_| free).unwrap_or_else(|| b[i].clone());
        chosen.push(pick);
    }
    if spread(&chosen) >= (spread(&b) + 5.0).max(20.0) {
        for (i, name) in ROLES.into_iter().enumerate() {
            picks[i] = Some(chosen[i].1.clone()).filter(|hex| key(name).as_ref() != Some(hex));
        }
    }
    picks
}

/// Sources for the graphic accents from the wallpaper's salient shade clusters (owner 2026-12-02: "the
/// super neon green taken as well"): Orient's keys are pigment-weighted means, so a family's highlights
/// and small vivid hues never reach them. An observed key takes the most salient cluster within 20° of
/// its hue that is more chromatic than it; a derived key (a greyer copy of the seed) takes the most
/// salient cluster 9° or more from every source already chosen; picked and signature accents keep theirs.
fn salient(palette: &Value, pool: &[Cluster]) -> [Option<String>; 3] {
    let mut picks: [Option<String>; 3] = Default::default();
    let mut chosen: Vec<(String, f64)> = Vec::new();
    for (name, slot) in ["primary", "secondary", "tertiary"]
        .into_iter()
        .zip(&mut picks)
    {
        let key = palette["colours"][format!("{name}PaletteKeyColor")].as_str();
        let Some((key, [_, chroma, hue])) =
            key.and_then(|key| Some((clean(key).ok()?, lch(key).ok()?)))
        else {
            continue;
        };
        let pick = match palette["roleSources"][name]["type"].as_str() {
            Some("observed") => pool.iter().find(|(_, hex, c)| {
                hue_distance(c[2], hue) <= 20.0
                    && c[1] > chroma
                    && chosen.iter().all(|s| &s.0 != hex)
            }),
            Some("derived") => pool
                .iter()
                .find(|(_, _, c)| chosen.iter().all(|s| hue_distance(c[2], s.1) >= 9.0)),
            _ => None,
        };
        *slot = pick.map(|(_, hex, _)| hex.clone());
        chosen.push(pick.map_or((key, hue), |(_, hex, c)| (hex.clone(), c[2])));
    }
    picks
}

/// The post-step on a whole Orient palette document (`mode`, `source`, `roleSources`, `colours`).
pub fn apply(palette: &mut Value, neutral: bool) -> Result<()> {
    let Some((_, highlight)) = tones(&palette["source"]) else {
        return Ok(());
    };
    let light = palette["mode"] == "light";
    // The text accents (and the bar's icon and clock) start from the same sources as the graphic ones.
    let picks = varied(palette, &salient_pool(palette));
    let colours = palette["colours"]
        .as_object_mut()
        .ok_or("Invalid palette colors")?;
    recolour_from(colours, light, &highlight, neutral, &picks);
    if picks.iter().any(Option::is_some) {
        vivids(colours, if light { PLUM } else { PEARL }, &picks);
    }
    letters(colours, light);
    palette["accessibility"] = audit(colours)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orient_core::colour::{VIVID_BASE_RATIO, VIVID_RAISED_RATIO};

    /// The 16 wallpapers the designer checked: accent 1-3, shadow tone, highlight tone.
    const DESIGNER: [[&str; 5]; 16] = [
        ["9ED37A", "CDB8E6", "E9B7CB", "3A3448", "EEE8F2"],
        ["67BAFB", "9CC3F0", "E6C9A5", "1F3F5A", "E6D9C4"],
        ["F07A86", "F3B3C0", "E7A0B6", "2A1420", "F3D3D8"],
        ["9DBFEA", "7FA9DA", "C9DCF3", "0A1B3A", "DCE8F7"],
        ["EBC2D6", "B9A6D0", "9FCFB3", "1E2C25", "F5E4EC"],
        ["E3C4B4", "A9B2CA", "D7C29C", "5D5E6E", "F2EAE2"],
        ["E5C9DF", "C99AE0", "E8B48A", "242535", "F0E4EE"],
        ["E3B48F", "A9C6DC", "8FB0C4", "346383", "EEF1F4"],
        ["8FAEE0", "B2C4EA", "C8D4EE", "13304D", "DDE5F5"],
        ["B6C79A", "A8B9CF", "D2BE94", "505C52", "E5E7ED"],
        ["F0A774", "E6B9A2", "C9B3BA", "503026", "E6DCD8"],
        ["F0BBA6", "C9A0E0", "D8A4C8", "231639", "EDE3FA"],
        ["F0A58F", "BACBDE", "E9C8A0", "302C37", "F2E6E8"],
        ["7FD4C8", "A8D2CC", "E8CFA0", "0B1921", "DDF0EC"],
        ["8FB4E8", "A9BEDC", "E8C9A0", "121B2D", "DCE6F5"],
        ["E8B98A", "C9B6A0", "E8A0A0", "1D2125", "EEE4D8"],
    ];

    /// A role map with the roles the recipe reads, all starting at mid-grey so the fit has work.
    fn roles(accents: &[&str]) -> Map<String, Value> {
        let mut colours: Map<String, Value> = TEXT_ROLES
            .iter()
            .chain(&["success", "onPrimary"])
            .map(|name| (name.to_string(), json!("808080")))
            .collect();
        for (name, value) in ["primary", "secondary", "tertiary"].iter().zip(accents) {
            colours.insert(name.to_string(), json!(value.to_lowercase()));
        }
        colours
    }

    fn get(colours: &Map<String, Value>, name: &str) -> String {
        colours[name].as_str().unwrap().to_owned()
    }

    fn ratio(colours: &Map<String, Value>, a: &str, b: &str) -> f64 {
        contrast(&get(colours, a), &get(colours, b)).unwrap()
    }

    #[test]
    fn contrast_guarantees_hold_for_the_designer_palettes_in_both_themes() {
        for p in DESIGNER {
            for light in [false, true] {
                let mut c = roles(&p[..3]);
                recolour(&mut c, light, &p[4].to_lowercase(), false);
                let tag = format!("{p:?} light={light}");
                for bg in BACKGROUNDS {
                    for fg in TEXT_ROLES {
                        assert!(ratio(&c, fg, bg) >= 4.5, "{fg} on {bg}: {tag}");
                    }
                }
                for fg in ["primary", "secondary", "tertiary", "clock"] {
                    assert!(ratio(&c, fg, "surface") >= 4.6, "{fg}: {tag}");
                }
                assert!(ratio(&c, "icon", "surface") >= 3.6, "icon: {tag}");
                // the designer's 4.8 / 4.78 are two-decimal roundings
                let (floor, on) = if light {
                    (4.795, "surface")
                } else {
                    (4.775, "surfaceContainer")
                };
                assert!(ratio(&c, "ink3", on) >= floor, "ink3: {tag}");
                assert!(ratio(&c, "onPrimary", "primary") >= 4.5, "onPrimary: {tag}");
                for a in ["primary", "secondary", "tertiary", "error", "success"] {
                    let (cont, on) = (
                        format!("{a}Container"),
                        format!("on{}{}Container", a[..1].to_uppercase(), &a[1..]),
                    );
                    assert!(ratio(&c, &on, &cont) >= 4.6, "{on}: {tag}");
                    assert!(ratio(&c, "onSurface", &cont) >= 4.5, "ink on {cont}: {tag}");
                    assert!(
                        ratio(&c, &cont, "surface") >= 1.3,
                        "{cont} on surface: {tag}"
                    );
                    // lighter than the highest surface in dark, darker in light
                    let lum = |n: &str| luminance(&get(&c, n)).unwrap();
                    assert_eq!(
                        lum(&cont) > lum("surfaceContainerHighest"),
                        !light,
                        "{cont} order: {tag}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_neutral_ground_ignores_the_wallpaper_hue_but_keeps_the_contrast() {
        for light in [false, true] {
            let (mut tinted, mut grey) = (roles(&DESIGNER[1][..3]), roles(&DESIGNER[1][..3]));
            recolour(&mut tinted, light, "e6d9c4", false);
            recolour(&mut grey, light, "e6d9c4", true);
            assert_ne!(get(&tinted, "surface"), get(&grey, "surface"));
            assert_eq!(
                get(&grey, "surface"),
                if light { "f8f5f6" } else { "141215" }
            );
            assert!(ratio(&grey, "primary", "surface") >= 4.6, "light={light}");
        }
    }

    #[test]
    fn accents_keep_their_oklch_hue_and_output_is_deterministic() {
        let mut a = roles(&["67BAFB", "9CC3F0", "E6C9A5"]);
        recolour(&mut a, true, "e6d9c4", false);
        let mut b = roles(&["67BAFB", "9CC3F0", "E6C9A5"]);
        recolour(&mut b, true, "e6d9c4", false);
        assert_eq!(a, b);
        let hue = |hex: &str| lch(hex).unwrap()[2];
        assert!(hue_distance(hue(&get(&a, "primary")), hue("67bafb")) <= 1.0);
        assert_eq!(get(&a, "orientChampagne"), "f0e2bb");
    }

    /// The owner's five wallpaper seeds, which the HLS fit used to drag 6 degrees off hue.
    const SEEDS: [&str; 5] = ["ec114d", "99122d", "9e2b29", "471211", "6e393c"];

    #[test]
    fn text_accents_keep_oklch_hue() {
        for light in [false, true] {
            let mut c = roles(&["f15569", "f15569", "f15569"]);
            recolour(&mut c, light, "e6d9c4", true);
            let (want, got) = (lch("f15569").unwrap(), lch(&get(&c, "primary")).unwrap());
            assert!(
                hue_distance(want[2], got[2]) <= 1.0,
                "light={light}: {got:?}"
            );
            // the HLS fit cut dark-mode chroma to 0.104; the gamut at this tone allows 0.125
            assert!(got[1] >= 0.115, "light={light}: {got:?}");
        }
    }

    #[test]
    fn vivid_roles_meet_floors() {
        let mut cases: Vec<([&str; 3], &str)> = DESIGNER
            .iter()
            .map(|p| ([p[0], p[1], p[2]], p[4]))
            .collect();
        cases.extend(SEEDS.map(|seed| ([seed; 3], "e6d9c4")));
        for (accents, highlight) in cases {
            for (light, neutral) in [(false, false), (false, true), (true, false), (true, true)] {
                let mut c = roles(&accents);
                recolour(&mut c, light, &highlight.to_lowercase(), neutral);
                vivid_floors_hold(&c, &format!("{accents:?} light={light} neutral={neutral}"));
            }
        }
    }

    fn vivid_floors_hold(c: &Map<String, Value>, tag: &str) {
        for role in ["primaryVivid", "secondaryVivid", "tertiaryVivid"] {
            for bg in ["frame", "surface"] {
                assert!(
                    ratio(c, role, bg) >= VIVID_BASE_RATIO,
                    "{role} on {bg}: {tag}"
                );
            }
            for bg in [
                "surfaceContainerLow",
                "surfaceContainer",
                "surfaceContainerHigh",
                "surfaceContainerHighest",
            ] {
                assert!(
                    ratio(c, role, bg) >= VIVID_RAISED_RATIO,
                    "{role} on {bg}: {tag}"
                );
            }
        }
        assert!(
            ratio(c, "onPrimaryVivid", "primaryVivid") >= 4.5,
            "label: {tag}"
        );
    }

    #[test]
    fn vivid_roles_take_salient_clusters_over_dull_keys() {
        // The dark green wallpaper of 2026-12-02: one dull mean as the key, greyer derived copies of it,
        // and a small neon green and lantern yellow that the mean hides (a 0.01 % red speck stays out).
        let clusters: Vec<Value> = [
            ("3a402c", 0.58),
            ("b0c465", 0.0008),
            ("949549", 0.0008),
            ("ff0000", 0.0001),
        ]
        .map(|(hex, coverage)| json!({"hex": hex, "coverage": coverage}))
        .into();
        for light in [false, true] {
            let mode = if light { "light" } else { "dark" };
            // Orient's own roles for that key: no companion, so secondary and tertiary are derived copies.
            let colours = orient_core::palette::generate("3a402c", &json!({"mode": mode})).unwrap();
            let mut palette = json!({
                "mode": mode,
                "source": {"body": {"dark": {"hex": "1d2016"}, "light": {"hex": "e6e8d8"}}, "clusters": clusters},
                "roleSources": {"primary": {"type": "observed"}, "secondary": {"type": "derived"}, "tertiary": {"type": "picked"}},
                "colours": colours,
            });
            apply(&mut palette, false).unwrap();
            let c = palette["colours"].as_object().unwrap();
            let mut keys = colours.clone();
            recolour(&mut keys, light, "e6e8d8", false);
            for (role, want) in [("primaryVivid", "b0c465"), ("secondaryVivid", "949549")] {
                let (got, want) = (lch(&get(c, role)).unwrap(), lch(want).unwrap());
                assert!(
                    hue_distance(got[2], want[2]) <= 2.0 && got[1] > 0.08,
                    "{role} {got:?} light={light}"
                );
            }
            // A picked accent keeps its key.
            assert_eq!(get(c, "tertiaryVivid"), get(&keys, "tertiaryVivid"));
            vivid_floors_hold(c, &format!("salient light={light}"));
        }
    }

    /// A red wallpaper with a big orange and small yellow and blue spots (option D's palette document).
    fn spotted(light: bool) -> Value {
        let mode = if light { "light" } else { "dark" };
        let clusters: Vec<Value> = [
            ("e03030", 0.3),
            ("e07020", 0.2),
            ("e0c020", 0.001),
            ("3060e0", 0.001),
        ]
        .map(|(hex, coverage)| json!({"hex": hex, "coverage": coverage}))
        .into();
        json!({
            "mode": mode,
            "source": {"body": {"dark": {"hex": "201414"}, "light": {"hex": "f2e6e6"}}, "clusters": clusters},
            "roleSources": {"primary": {"type": "observed"}, "secondary": {"type": "derived"}, "tertiary": {"type": "derived"}},
            "colours": orient_core::palette::generate("a04040", &json!({"mode": mode})).unwrap(),
        })
    }

    #[test]
    fn varied_sets_the_accents_apart_in_hue_where_the_wallpaper_has_the_hues() {
        let hue = |hex: &str| lch(hex).unwrap()[2];
        let near = |got: &str, want: &str| hue_distance(hue(got), hue(want)) <= 10.0;
        let palette = spotted(false);
        let pool = salient_pool(&palette);
        // The most salient pick puts the orange beside the red; option D reaches for the yellow and the blue.
        let b = salient(&palette, &pool);
        assert!(near(b[1].as_deref().unwrap(), "e07020"), "{b:?}");
        let d = varied(&palette, &pool);
        assert!(near(d[0].as_deref().unwrap(), "e03030"), "{d:?}");
        assert!(near(d[1].as_deref().unwrap(), "e0c020"), "{d:?}");
        assert!(near(d[2].as_deref().unwrap(), "3060e0"), "{d:?}");
        for light in [false, true] {
            let mut palette = spotted(light);
            apply(&mut palette, false).unwrap();
            let c = palette["colours"].as_object().unwrap();
            for (role, want) in [("secondaryVivid", "e0c020"), ("tertiaryVivid", "3060e0")] {
                assert!(near(&get(c, role), want), "{role} light={light}");
            }
            vivid_floors_hold(c, &format!("varied light={light}"));
        }
    }

    #[test]
    fn text_accents_and_the_bar_follow_the_accent_sources_and_nothing_else_moves() {
        let hue = |c: &Map<String, Value>, role: &str| lch(&get(c, role)).unwrap()[2];
        for light in [false, true] {
            let mut palette = spotted(light);
            let mut plain = palette["colours"].as_object().unwrap().clone();
            recolour(&mut plain, light, "f2e6e6", false);
            apply(&mut palette, false).unwrap();
            let c = palette["colours"].as_object().unwrap();
            // Each text accent takes its vivid's hue; the bar's icon and clock (a white mix or an HLS reach of the
            // secondary and tertiary) come near theirs, nearer than they were.
            for (text, vivid, within) in [
                ("primary", "primaryVivid", 6.0),
                ("secondary", "secondaryVivid", 6.0),
                ("tertiary", "tertiaryVivid", 6.0),
                ("icon", "secondaryVivid", 20.0),
                ("clock", "tertiaryVivid", 20.0),
            ] {
                let gap = hue_distance(hue(c, text), hue(c, vivid));
                let before = hue_distance(hue(&plain, text), hue(c, vivid));
                assert!(
                    gap <= within && (text.ends_with("ary") || gap < before),
                    "{text} {gap:.1} (was {before:.1}) from {vivid}, light={light}"
                );
            }
            for role in BACKGROUNDS.iter().chain(&[
                "onSurface",
                "onSurfaceVariant",
                "error",
                "signal",
                "ink",
                "ink2",
                "ink3",
            ]) {
                assert_eq!(get(c, role), get(&plain, role), "{role} light={light}");
            }
        }
    }

    #[test]
    fn launcher_letters_read_on_their_tinted_tile() {
        let tiles = ["surface", "surfaceContainerLow", "surfaceContainer"];
        for (light, vivid, seed) in [(true, "1a3cff", "3050ff"), (false, "ffe066", "d8b030")] {
            let mut c = roles(&["9DBFEA", "7FA9DA", "C9DCF3"]);
            recolour(&mut c, light, "dce8f7", false);
            // A text accent in the vivid's own hue, just readable on the tiles' plain grounds.
            let plain: Vec<String> = tiles.iter().map(|n| get(&c, n)).collect();
            put(&mut c, "primaryVivid", vivid);
            put(
                &mut c,
                "primary",
                &readable(seed, &plain, TEXT_RATIO).unwrap(),
            );
            let on = |c: &Map<String, Value>, ground: &str| {
                contrast(&get(c, "primary"), &mix(&get(c, ground), vivid, 0.12)).unwrap()
            };
            if light {
                assert!(
                    on(&c, "surface") < TEXT_RATIO,
                    "the fixture starts below the floor"
                );
            }
            letters(&mut c, light);
            for ground in tiles {
                assert!(on(&c, ground) >= TEXT_RATIO, "{ground} light={light}");
            }
            for ground in BACKGROUNDS {
                assert!(
                    ratio(&c, "primary", ground) >= TEXT_RATIO,
                    "{ground} light={light}"
                );
            }
            assert!(ratio(&c, "onPrimary", "primary") >= 4.5, "light={light}");
        }
    }

    #[test]
    fn medium_tint_lands_near_ten_percent_dark_and_ninety_five_light() {
        for p in DESIGNER {
            for (light, want) in [(false, 0.105), (true, 0.952)] {
                let mut c = roles(&p[..3]);
                recolour(&mut c, light, &p[4].to_lowercase(), false);
                let l = to_hls(&get(&c, "surface"))[1];
                assert!(
                    (l - want).abs() < 0.01,
                    "{p:?} light={light}: surface L {l}"
                );
                assert!(
                    (to_hls(&get(&c, "frame"))[1] - (want - if light { 0.035 } else { 0.02 }))
                        .abs()
                        < 0.01
                );
            }
        }
        // the surface carries the wallpaper's hue: blue accents tint blue
        let mut c = roles(&["67BAFB", "9CC3F0", "E6C9A5"]);
        recolour(&mut c, false, "e6d9c4", false);
        assert!((to_hls(&get(&c, "surface"))[0] - to_hls("67bafb")[0]).abs() < 0.02);
    }

    #[test]
    fn export_carries_the_v6_tokens_in_both_modes() {
        const TOKENS: [&str; 17] = [
            "surface",
            "raised",
            "ink",
            "ink2",
            "ink3",
            "orientChampagne",
            "orientRose",
            "orientLilac",
            "orientIce",
            "orientMint",
            "primary",
            "secondary",
            "tertiary",
            "icon",
            "clock",
            "signal",
            "frame",
        ];
        // apply() runs Orient's audit, which reads every text pair.
        let mut colours = roles(&["9ED37A", "CDB8E6", "E9B7CB"]);
        for (fg, bg) in orient_core::accessibility::text_pairs() {
            for name in [fg, bg] {
                colours.entry(name).or_insert_with(|| json!("808080"));
            }
        }
        for light in [false, true] {
            let mut palette = json!({
                "mode": if light { "light" } else { "dark" },
                "source": {"body": {"dark": {"hex": "3a3448"}, "light": {"hex": "eee8f2"}}},
                "colours": colours.clone(),
            });
            apply(&mut palette, false).unwrap();
            for name in TOKENS {
                let hex = palette["colours"][name].as_str().unwrap_or_default();
                assert!(
                    u32::from_str_radix(hex, 16).is_ok() && hex.len() == 6,
                    "{name} light={light}: {hex:?}"
                );
            }
            let c = palette["colours"].as_object().unwrap();
            let raised = if light {
                "surfaceContainerLow"
            } else {
                "surfaceContainer"
            };
            assert_eq!(get(c, "raised"), get(c, raised));
        }
    }

    /// Presets, bundles and the packaged palette reach the recipe's floors with the roles they lack, and keep theirs.
    #[test]
    fn filled_roles_meet_the_floors_on_every_shipped_palette() {
        let assets =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nacre/shell-tools");
        let mut misses = Vec::new();
        for (name, data) in crate::classic_state::tests::shipped_palettes().unwrap() {
            let c = crate::classic_state::validated_colors(&data, &assets).unwrap();
            for (fg, floor) in [
                ("ink", TEXT_RATIO),
                ("ink2", TEXT_RATIO),
                ("ink3", TEXT_RATIO),
                ("signal", TEXT_RATIO),
                ("clock", TEXT_RATIO),
                ("icon", ICON_RATIO),
            ] {
                for bg in ["surface", "raised"] {
                    let got = ratio(&c, fg, bg);
                    if got < floor {
                        misses.push(format!("{name}: {fg} on {bg} {got:.2} < {floor}"));
                    }
                }
            }
        }
        assert!(
            misses.is_empty(),
            "{}:\n{}",
            misses.len(),
            misses.join("\n")
        );
    }

    #[test]
    fn tones_come_from_the_darkest_and_lightest_body_colours() {
        let source = json!({"body": {"dark": {"hex": "#3A3448"}, "light": {"hex": "eee8f2"}}});
        assert_eq!(tones(&source), Some(("3a3448".into(), "eee8f2".into())));
        assert_eq!(tones(&json!({})), None);
    }
}
