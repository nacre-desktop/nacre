//! Publish the existing approved vector/raster art and refresh registered terminals.
use crate::{classic_state::luminance, i18n::tr, paths::Paths, process, Result};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
pub const APPLICATIONS: [&str; 9] = [
    "ai",
    "brain",
    "settings",
    "colors",
    "notifications",
    "widgets",
    "dashboard",
    "control",
    "chat",
];
pub const VIEWBOX: &str = "0 0 64 64";
/// The terminal text uses the shell without the free edge around it.
const TEXT_VIEWBOX: &str = "1 1 62 62";
pub const TEXT_COLUMNS: u32 = 36;
pub const TEXT_ROWS: u32 = 18;
pub fn master(assets: &Path) -> Result<PathBuf> {
    let path = assets.join("branding/nacre-master.svg");
    if path.is_file() {
        Ok(path)
    } else {
        Err("Nacre branding master is unavailable".into())
    }
}
pub fn asset_names() -> Vec<(String, String)> {
    let mut result = Vec::new();
    for app in std::iter::once("").chain(APPLICATIONS) {
        let stem = if app.is_empty() {
            "nacre".into()
        } else {
            format!("nacre-{app}")
        };
        let prefix = if app.is_empty() {
            String::new()
        } else {
            format!("{app}-")
        };
        for variant in ["full", "compact", "symbolic"] {
            result.push((
                format!("{prefix}{variant}"),
                format!(
                    "{stem}{}.svg",
                    if variant == "full" {
                        String::new()
                    } else {
                        format!("-{variant}")
                    }
                ),
            ));
        }
    }
    result
}
/// The artwork in one colour: faces turned away from the light are half as strong, so the folds stay readable.
fn symbolic(artwork: &str) -> Result<String> {
    let document = roxmltree::Document::parse(artwork)?;
    let mut output = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{VIEWBOX}\">");
    for node in document.root_element().children() {
        let attribute = |name: &str| {
            node.attribute(name)
                .ok_or_else(|| format!("Branding artwork lacks {name}"))
        };
        match node.tag_name().name() {
            "circle" => output.push_str(&format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"currentColor\"/>",
                attribute("cx")?,
                attribute("cy")?,
                attribute("r")?
            )),
            "path" => output.push_str(&format!(
                "<path d=\"{}\" fill=\"currentColor\"{} fill-rule=\"evenodd\"/>",
                attribute("d")?,
                if attribute("class")? == "shaded" {
                    " fill-opacity=\".5\""
                } else {
                    ""
                }
            )),
            _ => (),
        }
    }
    output.push_str("</svg>");
    Ok(output)
}
/// The artwork with its palette tokens. An app icon is the shell with a shorter last chamber and the app's symbol
/// under the lip; `compact` has the plainer symbol that survives 16 px.
pub fn templates(assets: &Path) -> Result<Map<String, Value>> {
    let read = |path: PathBuf| -> Result<String> { Ok(fs::read_to_string(path)?.trim().into()) };
    let shell = read(master(assets)?)?;
    let base = read(assets.join("branding/nacre-app.svg"))?;
    let mut values = Map::new();
    values.insert("full".into(), json!(shell));
    values.insert("compact".into(), json!(shell));
    values.insert("symbolic".into(), json!(symbolic(&shell)?));
    for app in APPLICATIONS {
        let with = |size: &str| -> Result<String> {
            let symbol = read(assets.join(format!("branding/{app}-{size}.svg.in")))?;
            Ok(base.replace("</svg>", &format!("{symbol}</svg>")))
        };
        let small = with("small")?;
        values.insert(format!("{app}-full"), json!(with("big")?));
        values.insert(format!("{app}-symbolic"), json!(symbolic(&small)?));
        values.insert(format!("{app}-compact"), json!(small));
    }
    Ok(values)
}
fn clean(value: &str) -> Result<String> {
    let value = value.trim_start_matches('#');
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(tr("helper.branding.invalid-logo-color", "Invalid logo color").into());
    }
    Ok(format!("#{value}"))
}
type Rgb = [u8; 3];
fn rgb(value: &str) -> Result<Rgb> {
    let value = u32::from_str_radix(clean(value)?.trim_start_matches('#'), 16)?;
    Ok([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}
fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}
fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t).round() as u8
    })
}
/// Darker in its own hue, never grey.
fn deepen(color: Rgb, amount: f64) -> Rgb {
    color.map(|v| (255.0 * (f64::from(v) / 255.0).powf(1.0 + 2.1 * amount)).round() as u8)
}
fn brightness(color: Rgb) -> Result<f64> {
    luminance(&hex(color)[1..])
}
/// One face of a folded sheet, the same rule as `@fold@` in Bead's themed images: `light` above 0 turns it toward
/// white, below 0 deepens it and pulls it toward `shade`; a luminance ceiling keeps the two sides of a fold apart.
fn fold(face: Rgb, light: f64, shade: Rgb, on_light: bool, open: bool) -> Result<Rgb> {
    let color = if light < 0.0 {
        mix(
            deepen(face, -light),
            mix(shade, [12, 10, 16], 0.72),
            -light * 0.62,
        )
    } else {
        mix(face, [255; 3], if on_light { light / 2.0 } else { light })
    };
    let ceiling = match (light < 0.0, on_light) {
        (true, true) => 0.11,
        (true, false) => 0.21,
        (false, true) => 0.38,
        (false, false) => 1.0,
    };
    if open || brightness(color)? <= ceiling {
        return Ok(color);
    }
    let deep = deepen(color, 1.0);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if brightness(mix(color, deep, middle))? <= ceiling {
            high = middle;
        } else {
            low = middle;
        }
    }
    Ok(mix(color, deep, high))
}
/// The palette roles the artwork names, plus `mark`, the accent of the one-colour icons.
pub fn role_colors(colors: &Map<String, Value>) -> Result<Map<String, Value>> {
    let color = |keys: &[&str], default: &str| {
        clean(
            keys.iter()
                .find_map(|key| colors.get(*key).and_then(Value::as_str))
                .unwrap_or(default),
        )
    };
    let surface = color(&["frame", "surface"], "101014")?;
    let background = brightness(rgb(&surface)?)?;
    let foreground = color(
        &["onSurface"],
        if background < 0.5 { "ffffff" } else { "101014" },
    )?;
    let primary = color(&["primary"], "47a99a")?;
    let secondary = color(&["secondary", "primary"], &primary)?;
    let tertiary = color(&["tertiary"], &secondary)?;
    let ratio = |value: Rgb| -> Result<f64> {
        let value = brightness(value)?;
        Ok((value.max(background) + 0.05) / (value.min(background) + 0.05))
    };
    let accent = rgb(&primary)?;
    let target = if ratio(rgb(&foreground)?)? >= 3.4 {
        rgb(&foreground)?
    } else if ratio([255; 3])? >= ratio([0; 3])? {
        [255; 3]
    } else {
        [0; 3]
    };
    let mut mark = target;
    for step in 0..=20 {
        let mixed = mix(accent, target, f64::from(step) / 20.0);
        if ratio(mixed)? >= 3.4 {
            mark = mixed;
            break;
        }
    }
    Ok([
        (
            "primaryVivid",
            color(&["primaryVivid", "primary"], &primary)?,
        ),
        (
            "primaryFixed",
            color(&["primaryFixed"], &hex(mix(accent, [255; 3], 0.5)))?,
        ),
        ("primary", primary),
        ("secondary", secondary),
        ("tertiary", tertiary),
        ("onSurface", foreground),
        ("surface", surface),
        ("mark", hex(mark)),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), json!(value)))
    .collect())
}
/// Fill `@role@`, `@a|b|amount@` and `@fold|a|b|t|light|shade[|open]@`, the grammar of Bead's themed images.
pub fn paint_svg(text: &str, roles: &Map<String, Value>) -> Result<String> {
    let role = |name: &str| -> Result<Rgb> {
        rgb(roles
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Unknown branding role {name}"))?)
    };
    let on_light = brightness(role("surface")?)? > 0.5;
    let mut output = String::with_capacity(text.len());
    for (index, part) in text.split('@').enumerate() {
        if index % 2 == 0 {
            output.push_str(part);
            continue;
        }
        let parts: Vec<_> = part.split('|').collect();
        output.push_str(&hex(match parts.as_slice() {
            [name] => role(name)?,
            [a, b, amount] => mix(role(a)?, role(b)?, amount.parse()?),
            ["fold", a, b, t, light, shade, open @ ..] => fold(
                mix(role(a)?, role(b)?, t.parse()?),
                light.parse()?,
                role(shade)?,
                on_light,
                open == ["open"],
            )?,
            _ => return Err(format!("Unknown branding token {part}").into()),
        }));
    }
    Ok(output.replace("currentColor", &hex(role("mark")?)))
}
fn renderer() -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|p| p.join("rsvg-convert"))
        .find(|p| fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
        .ok_or_else(|| {
            tr(
                "helper.branding.nacre-logo-rasterization-needs-rsvg-convert-from-librsvg",
                "Nacre logo rasterization needs rsvg-convert from librsvg",
            )
            .into()
        })
}
pub fn raster(text: &str, size: u32) -> Result<image::RgbaImage> {
    let binary = renderer()?;
    let output = process::run_bytes(
        binary.to_str().ok_or("Invalid SVG renderer path")?,
        &[
            "--format=png".into(),
            format!("--width={size}"),
            format!("--height={size}"),
        ],
        Some(text.as_bytes()),
        Duration::from_secs(10),
    )?;
    if !output.status.success() {
        return Err(format!(
            "SVG rasterization failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(image::load_from_memory(&output.stdout)?.to_rgba8())
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Invalid branding output")?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(data)?;
    temporary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))?;
    temporary.persist(path)?;
    Ok(())
}
pub fn cached_png(text: &str, paths: &Paths, size: u32) -> Result<Vec<u8>> {
    let metadata = fs::metadata(renderer()?)?;
    let nanos = i128::from(metadata.mtime()) * 1_000_000_000 + i128::from(metadata.mtime_nsec());
    let key = format!(
        "{:x}",
        Sha256::digest(format!("{text}{size}{}{nanos}", metadata.len()).as_bytes())
    );
    let folder = paths.cache.join("branding");
    let path = folder.join(format!("{key}.png"));
    match fs::read(&path) {
        Ok(raw) => match image::load_from_memory(&raw) {
            Ok(image)
                if image.width() == size
                    && image.height() == size
                    && image.color() == image::ColorType::Rgba8 =>
            {
                return Ok(raw)
            }
            Ok(_) => eprintln!(
                "{}",
                tr(
                    "helper.branding.invalid-branding-cache",
                    "Invalid branding cache"
                )
            ),
            Err(error) => eprintln!("Branding cache validation: {error}"),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let raw = orient_decoder::encode_rgba_png(&raster(text, size)?, 6)?;
    atomic(&path, &raw)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let mut entries = fs::read_dir(&folder)?
        .map(|entry| -> Result<_> {
            let path = entry?.path();
            let metadata = fs::metadata(&path)?;
            Ok((metadata.modified()?, path))
        })
        .collect::<Result<Vec<_>>>()?;
    entries.retain(|(_, path)| path.extension().is_some_and(|v| v == "png"));
    entries.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in entries.into_iter().skip(1024) {
        fs::remove_file(path)?;
    }
    Ok(raw)
}
/// Every shape in a flat number instead of its colour, without soft edges, to ask which one fills a spot.
fn shape_map(template: &str) -> Result<(String, Vec<String>)> {
    let document = roxmltree::Document::parse(template)?;
    let mut output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{TEXT_VIEWBOX}\" shape-rendering=\"crispEdges\">"
    );
    let mut classes = Vec::new();
    for node in document.root_element().children() {
        let Some(class) = node.attribute("class") else {
            continue;
        };
        classes.push(class.to_owned());
        let fill = classes.len();
        match node.tag_name().name() {
            "circle" => output.push_str(&format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#{fill:06x}\"/>",
                node.attribute("cx").ok_or("Missing cx")?,
                node.attribute("cy").ok_or("Missing cy")?,
                node.attribute("r").ok_or("Missing r")?
            )),
            _ => output.push_str(&format!(
                "<path d=\"{}\" fill=\"#{fill:06x}\" fill-rule=\"evenodd\"/>",
                node.attribute("d").ok_or("Missing path")?
            )),
        }
    }
    output.push_str("</svg>");
    Ok((output, classes))
}
fn cached(text: &str, paths: Option<&Paths>, size: u32) -> Result<image::RgbaImage> {
    match paths {
        Some(paths) => Ok(image::load_from_memory(&cached_png(text, paths, size)?)?.to_rgba8()),
        None => raster(text, size),
    }
}
/// A terminal cell of the text logo: which of its four quarters take `front`; the others show `back`, or nothing.
#[derive(Clone, Copy, Default)]
struct Cell {
    quarters: u8,
    front: Option<Rgb>,
    back: Option<Rgb>,
}
const QUARTERS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];
/// Side of one quarter in the shape map, in pixels (half a cell wide, and a cell is twice as high as wide).
const QUARTER: u32 = 8;
/// The shape (its number, 0 for none) that fills most of each quarter, where a shape in `keep` covers half of it.
fn quarters(map: &image::RgbaImage, keep: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let (width, height) = (TEXT_COLUMNS * 2, TEXT_ROWS * 2);
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| {
                    let mut counts = std::collections::BTreeMap::<usize, u32>::new();
                    for dy in 0..QUARTER * 2 {
                        for dx in 0..QUARTER {
                            let pixel = map[(x * QUARTER + dx, y * QUARTER * 2 + dy)];
                            let shape = usize::from(pixel[2]);
                            if pixel[3] > 127 && shape > 0 && keep(shape) {
                                *counts.entry(shape).or_default() += 1;
                            }
                        }
                    }
                    if counts.values().sum::<u32>() * 2 < QUARTER * QUARTER * 2 {
                        return 0;
                    }
                    // The first of equals, as in a plain count.
                    counts
                        .into_iter()
                        .rev()
                        .max_by_key(|(_, count)| *count)
                        .map_or(0, |(shape, _)| shape)
                })
                .collect()
        })
        .collect()
}
fn median(mut values: Vec<Rgb>) -> [f64; 3] {
    std::array::from_fn(|i| {
        values.sort_by_key(|value| value[i]);
        let half = values.len() / 2;
        if values.len() % 2 == 1 {
            f64::from(values[half][i])
        } else {
            (f64::from(values[half - 1][i]) + f64::from(values[half][i])) / 2.0
        }
    })
}
fn whole(color: [f64; 3]) -> Rgb {
    color.map(|v| v.round_ties_even() as u8)
}
/// The best two colours for four filled quarters, and which quarters take the first.
fn two_tone(colors: [Rgb; 4]) -> Cell {
    let error = |group: &[Rgb], centre: [f64; 3]| -> f64 {
        group
            .iter()
            .flat_map(|color| (0..3).map(move |i| (f64::from(color[i]) - centre[i]).powi(2)))
            .sum()
    };
    let mut best: Option<(f64, Cell)> = None;
    for bits in 0..8u8 {
        let pick = |on: bool| -> Vec<Rgb> {
            (0..4)
                .filter(|k| (bits >> k & 1 == 1) == on)
                .map(|k| colors[k])
                .collect()
        };
        let (front, back) = (pick(true), pick(false));
        let behind = median(back.clone());
        let ahead = (!front.is_empty()).then(|| median(front.clone()));
        let total = error(&back, behind) + ahead.map_or(0.0, |centre| error(&front, centre));
        if best.is_none_or(|(least, _)| total < least - 1.0) {
            best = Some((
                total,
                Cell {
                    quarters: bits,
                    front: ahead.map(whole),
                    back: Some(whole(behind)),
                },
            ));
        }
    }
    let cell = best.map(|(_, cell)| cell).unwrap_or_default();
    if cell.quarters == 0 {
        // One colour all over is a full block, so it shows without a background too.
        return Cell {
            quarters: 15,
            front: cell.back,
            back: None,
        };
    }
    cell
}
/// The shell as quarter blocks in its own colours, for a terminal that shows no pictures.
fn blocks(
    assets: &Path,
    roles: &Map<String, Value>,
    paths: Option<&Paths>,
) -> Result<Vec<Vec<Cell>>> {
    let templates = templates(assets)?;
    let template = templates["full"].as_str().ok_or("Missing branding")?;
    let (map, classes) = shape_map(template)?;
    let map = cached(&map, paths, TEXT_COLUMNS * 2 * QUARTER)?;
    let painted = paint_svg(template, roles)?;
    let picture = cached(&painted, paths, 512)?;
    let document = roxmltree::Document::parse(&painted)?;
    let fills: Vec<Option<Rgb>> = document
        .root_element()
        .children()
        .filter(|node| node.attribute("class").is_some())
        .map(|node| node.attribute("fill").and_then(|fill| rgb(fill).ok()))
        .collect();
    let pearl = |shape: usize| classes[shape - 1] == "pearl";
    let mut shapes = quarters(&map, |_| true);
    // No lonely points at the edge.
    for _ in 0..2 {
        let before = shapes.clone();
        let filled = |y: usize, x: usize| {
            before
                .get(y)
                .and_then(|row| row.get(x))
                .is_some_and(|shape| *shape > 0)
        };
        for (y, row) in shapes.iter_mut().enumerate() {
            for (x, shape) in row.iter_mut().enumerate() {
                let near = [
                    filled(y.wrapping_sub(1), x),
                    filled(y + 1, x),
                    filled(y, x.wrapping_sub(1)),
                    filled(y, x + 1),
                ];
                if near.into_iter().filter(|on| *on).count() < 2 {
                    *shape = 0;
                }
            }
        }
    }
    // The pearl is shaded, so its colour comes from the finished picture.
    let scale = 512.0 / 64.0 * 62.0 / f64::from(TEXT_COLUMNS * 2);
    let color = |y: usize, x: usize| -> Rgb {
        let shape = shapes[y][x];
        if !pearl(shape) {
            return fills[shape - 1].unwrap_or_default();
        }
        let at = |v: f64| ((v * scale + 8.0) as u32).min(511);
        let mut seen = Vec::new();
        for py in at(y as f64 * 2.0)..at(y as f64 * 2.0 + 2.0) {
            for px in at(x as f64)..at(x as f64 + 1.0) {
                let pixel = picture[(px, py)];
                if pixel[3] > 127 {
                    seen.push([pixel[0], pixel[1], pixel[2]]);
                }
            }
        }
        if seen.is_empty() {
            fills[shape - 1].unwrap_or_default()
        } else {
            whole(median(seen))
        }
    };
    Ok((0..TEXT_ROWS as usize)
        .map(|row| {
            (0..TEXT_COLUMNS as usize)
                .map(|column| {
                    let spots: [(usize, usize); 4] =
                        std::array::from_fn(|k| (row * 2 + k / 2, column * 2 + k % 2));
                    let on: Vec<usize> = (0..4)
                        .filter(|k| shapes[spots[*k].0][spots[*k].1] > 0)
                        .collect();
                    if on.len() == 4 {
                        return two_tone(spots.map(|(y, x)| color(y, x)));
                    }
                    // An edge cell takes one colour and nothing behind it: the shape with the most quarters.
                    let mut groups: Vec<(usize, Vec<Rgb>)> = Vec::new();
                    for k in &on {
                        let (y, x) = spots[*k];
                        let shape = if pearl(shapes[y][x]) { 0 } else { shapes[y][x] };
                        match groups.iter_mut().find(|(known, _)| *known == shape) {
                            Some((_, colors)) => colors.push(color(y, x)),
                            None => groups.push((shape, vec![color(y, x)])),
                        }
                    }
                    let Some((_, colors)) = groups
                        .into_iter()
                        .rev()
                        .max_by_key(|(_, colors)| colors.len())
                    else {
                        return Cell::default();
                    };
                    Cell {
                        quarters: on.iter().map(|k| 1u8 << k).sum(),
                        front: Some(whole(median(colors))),
                        back: None,
                    }
                })
                .collect()
        })
        .collect())
}
/// The text logo with the cells' own colours (truecolour SGR).
pub fn text_logo(
    assets: &Path,
    roles: &Map<String, Value>,
    paths: Option<&Paths>,
) -> Result<String> {
    let mut output = String::new();
    for row in blocks(assets, roles, paths)? {
        let mut current = (None, None);
        for cell in row {
            if (cell.front, cell.back) != current {
                output.push_str("\x1b[0m");
                if let Some([r, g, b]) = cell.front {
                    output.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
                }
                if let Some([r, g, b]) = cell.back {
                    output.push_str(&format!("\x1b[48;2;{r};{g};{b}m"));
                }
                current = (cell.front, cell.back);
            }
            output.push(QUARTERS[usize::from(cell.quarters)]);
        }
        output.push_str("\x1b[0m\n");
    }
    Ok(output)
}
/// The text logo without colours: only the faces in the light and the pearl, so the folds still show.
pub fn plain_logo(assets: &Path, paths: Option<&Paths>) -> Result<String> {
    let templates = templates(assets)?;
    let (map, classes) = shape_map(templates["full"].as_str().ok_or("Missing branding")?)?;
    let map = cached(&map, paths, TEXT_COLUMNS * 2 * QUARTER)?;
    let shapes = quarters(&map, |shape| classes[shape - 1] != "shaded");
    let mut output = String::new();
    for rows in shapes.chunks(2) {
        for column in 0..TEXT_COLUMNS as usize {
            let bits: usize = (0..4)
                .filter(|k| rows[k / 2][column * 2 + k % 2] > 0)
                .map(|k| 1 << k)
                .sum();
            output.push(QUARTERS[bits]);
        }
        output.push('\n');
    }
    Ok(output)
}
/// The small mark beside the text menus, in braille: as in `plain_logo`, only what is in the light.
pub fn small_logo(assets: &Path, paths: Option<&Paths>) -> Result<String> {
    const COLUMNS: u32 = 12;
    const ROWS: u32 = 3;
    let templates = templates(assets)?;
    let (map, classes) = shape_map(templates["full"].as_str().ok_or("Missing branding")?)?;
    let side = ROWS * 4;
    let scale = 24;
    let map = cached(&map, paths, side * scale)?;
    let left = (COLUMNS * 2 - side) / 2;
    let lit = |x: u32, y: u32| {
        x >= left
            && x < left + side
            && (0..scale * scale)
                .filter(|i| {
                    let pixel = map[((x - left) * scale + i % scale, y * scale + i / scale)];
                    pixel[3] > 127 && pixel[2] > 0 && classes[usize::from(pixel[2]) - 1] != "shaded"
                })
                .count()
                * 5
                >= (scale * scale * 2) as usize
    };
    let mut output = String::new();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let bits: u32 = [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 1),
                (1, 2),
                (0, 3),
                (1, 3),
            ]
            .into_iter()
            .enumerate()
            .filter(|(_, (dx, dy))| lit(column * 2 + dx, row * 4 + dy))
            .map(|(bit, _)| 1 << bit)
            .sum();
            output.push(char::from_u32(0x2800 + bits).ok_or("Invalid braille logo")?);
        }
        output.push('\n');
    }
    Ok(output)
}
pub fn publish(colors: &Map<String, Value>, paths: &Paths, assets: &Path) -> Result<()> {
    let folder = paths.share.join("branding");
    let patterns = templates(assets)?;
    let roles = role_colors(colors)?;
    let render = |variant: &str| {
        paint_svg(
            patterns[variant]
                .as_str()
                .ok_or("Missing branding variant")?,
            &roles,
        )
    };
    let raw = cached_png(&render("full")?, paths, 512)?;
    atomic(&folder.join("nacre-lock.png"), &raw)?;
    atomic(&folder.join("nacre.png"), &raw)?;
    for app in APPLICATIONS {
        atomic(
            &folder.join(format!("nacre-{app}.png")),
            &cached_png(&render(&format!("{app}-full"))?, paths, 512)?,
        )?;
    }
    for (variant, name) in asset_names() {
        atomic(&folder.join(name), render(&variant)?.as_bytes())?;
    }
    atomic(
        &folder.join("nacre-text.txt"),
        plain_logo(assets, Some(paths))?.as_bytes(),
    )?;
    atomic(
        &folder.join("nacre-text.ans"),
        text_logo(assets, &roles, Some(paths))?.as_bytes(),
    )?;
    atomic(
        &folder.join("nacre-ai-text.txt"),
        small_logo(assets, Some(paths))?.as_bytes(),
    )?;
    for app in std::iter::once("").chain(APPLICATIONS) {
        let name = if app.is_empty() {
            "nacre".into()
        } else {
            format!("nacre-{app}")
        };
        // App icons are shown from 16 px up, so they use the plainer symbols.
        let variant = if app.is_empty() {
            "compact".into()
        } else {
            format!("{app}-compact")
        };
        atomic(
            &paths
                .home
                .join(".local/share/icons/hicolor/scalable/apps")
                .join(format!("{name}.svg")),
            render(&variant)?.as_bytes(),
        )?;
    }
    for (old, current) in [
        ("sh.png", "nacre.png"),
        ("sh-lock.png", "nacre-lock.png"),
        ("sh.svg", "nacre.svg"),
    ] {
        atomic(&folder.join(old), &fs::read(folder.join(current))?)?;
    }
    refresh_terminal_menus(paths, Path::new("/proc"))?;
    crate::terminal_branding::refresh(paths, Path::new("/proc"))
}
pub fn refresh_terminal_menus(paths: &Paths, proc: &Path) -> Result<()> {
    let command = paths.home.join(".local/bin/nacre-ai");
    let resolved = command.canonicalize().unwrap_or_else(|_| command.clone());
    for entry in fs::read_dir(proc)? {
        let entry = entry?;
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .and_then(rustix::process::Pid::from_raw)
        else {
            continue;
        };
        let root = entry.path();
        let inspect = || -> Result<()> {
            if fs::metadata(&root)?.uid() != nix::unistd::getuid().as_raw() {
                return Ok(());
            }
            let raw = fs::read(root.join("cmdline"))?;
            let args = raw
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(std::str::from_utf8)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if args.len() < 2
                || !Path::new(args[0])
                    .file_name()
                    .is_some_and(|v| v.to_string_lossy().starts_with("python"))
                || (Path::new(args[1]) != command && Path::new(args[1]) != resolved)
                || (args.len() > 2 && !["dashboard", "settings"].contains(&args[2]))
            {
                return Ok(());
            }
            let environment = fs::read(root.join("environ"))?;
            let home = format!("HOME={}", paths.home.display());
            if !environment
                .split(|byte| *byte == 0)
                .any(|value| value == home.as_bytes())
            {
                return Ok(());
            }
            let descriptor =
                rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())?;
            if fs::read(root.join("cmdline"))? == raw {
                rustix::process::pidfd_send_signal(&descriptor, rustix::process::Signal::WINCH)?;
            }
            Ok(())
        };
        if let Err(error) = inspect() {
            if !error.downcast_ref::<std::io::Error>().is_some_and(|e| {
                matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                )
            }) {
                eprintln!("Terminal menu refresh: {error}");
            }
        }
    }
    Ok(())
}

pub fn run(arguments: &[String]) -> Result<i32> {
    use std::io::Read;
    let paths = Paths::environment()?;
    let assets = paths.assets();
    if arguments == ["--publish"] {
        let mut text = String::new();
        std::io::stdin()
            .take(16 * 1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        if text.len() > 16 * 1024 * 1024 {
            return Err("Branding request is too large".into());
        }
        let request: Value = serde_json::from_str(&text)?;
        let requested = request["home"]
            .as_str()
            .map(Path::new)
            .map(Paths::for_home)
            .transpose()?
            .unwrap_or(paths);
        publish(
            request["colors"]
                .as_object()
                .ok_or("Invalid branding colors")?,
            &requested,
            &assets,
        )?;
    } else if arguments.is_empty() {
        let data = crate::state::read_strict(&paths.state.join("scheme.json"), json!({}))?;
        publish(
            data["colours"].as_object().ok_or("Missing scheme colors")?,
            &paths,
            &assets,
        )?;
    } else {
        return Err("Unsupported branding command".into());
    }
    Ok(0)
}

pub fn prepare(colors: &Map<String, Value>, paths: &Paths, assets: &Path) -> Result<()> {
    let patterns = templates(assets)?;
    let roles = role_colors(colors)?;
    for variant in
        std::iter::once("full".to_owned()).chain(APPLICATIONS.map(|app| format!("{app}-full")))
    {
        cached_png(
            &paint_svg(
                patterns[&variant]
                    .as_str()
                    .ok_or("Missing branding template")?,
                &roles,
            )?,
            paths,
            512,
        )?;
    }
    text_logo(assets, &roles, Some(paths))?;
    small_logo(assets, Some(paths))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same values as Bead's `fold_lights_shades_and_validates`: the shell and the published icons agree.
    #[test]
    fn faces_are_painted_like_beads_themed_images() -> Result<()> {
        let colors: Map<String, Value> = serde_json::from_value(json!({
            "surface": "141215", "onSurface": "f2edf0", "primary": "ff9e7b", "primaryVivid": "ec6631",
            "secondary": "b0b4d8", "tertiary": "ceb9c7", "primaryFixed": "f7c9b7"
        }))?;
        let roles = role_colors(&colors)?;
        for (token, expected) in [
            ("@fold|primary|primaryVivid|0|0|primaryVivid@", "#ff9e7b"),
            (
                "@fold|primary|primaryVivid|0.5|0.42|primaryVivid@",
                "#fab79d",
            ),
            (
                "@fold|primary|primaryVivid|0.5|-0.22|primaryVivid@",
                "#d8532e",
            ),
            ("@primary|onSurface|0.8@", "#f5ddd9"),
        ] {
            assert_eq!(paint_svg(token, &roles)?, expected, "{token}");
        }
        assert!(paint_svg("@nope@", &roles).is_err());
        assert!(paint_svg("@fold|primary|primary|0@", &roles).is_err());
        Ok(())
    }
    #[test]
    fn a_cell_of_one_colour_is_a_full_block_without_a_background() {
        let cell = two_tone([[10, 20, 30]; 4]);
        assert_eq!(
            (cell.quarters, cell.front, cell.back),
            (15, Some([10, 20, 30]), None)
        );
        let cell = two_tone([[0, 0, 0], [200, 0, 0], [0, 0, 0], [200, 0, 0]]);
        assert_eq!(cell.quarters.count_ones(), 2);
        assert!(cell.front.is_some() && cell.back.is_some());
    }
}
