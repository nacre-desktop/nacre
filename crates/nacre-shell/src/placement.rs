// SPDX-License-Identifier: GPL-3.0-only
//! Nacre's drawers/layout.js, e0a81ce7. Keep application policy out of bead-wayland.
use bead::{
    core::Edge,
    render::{Rect, Scene},
    wayland::PanelPositioner,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Attachment {
    Attached(Edge),
    /// Luau owns the attached edge; the argument is the cold-scene default.
    SceneEdge(Edge),
    /// Compact Nacre control panel: joins the top frame at the usable top-right.
    ControlCenter,
    Popout,
    /// B0048: detached from every edge, a free-floating body with its own border.
    Pearl,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub rounding: f32,
    /// `screenBorder`: true draws today's frame, false the no-border bar (islands on a thread).
    pub bordered: bool,
}
impl Frame {
    /// NacreFrame defaults: 40px header + 10px frame, 25px contour rounding.
    pub const DEFAULT: Frame = Frame {
        left: 10.,
        right: 10.,
        top: 50.,
        bottom: 10.,
        rounding: 25.,
        bordered: true,
    };
    /// The frame the settings currently describe. Positioners and the static tiles read
    /// it when they run, so a settings change needs no restart (B0047).
    pub fn current() -> Frame {
        *LIVE.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Publish a new live frame; true when it differs from the previous one.
    pub fn set_current(frame: Frame) -> bool {
        let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut *live, frame) != frame
    }
    /// `NacreFrame.qml`: the header is the 40 px bar (when enabled) plus the top frame
    /// edge; each side is the frame width unless its toggle is off.
    pub fn from_settings(s: &FrameSettings) -> Frame {
        if !s.border {
            return Frame {
                left: 0.,
                right: 0.,
                bottom: 0.,
                top: if s.bar { ISLAND_BAR_HEIGHT } else { 0. },
                rounding: 0.,
                bordered: false,
            };
        }
        let width = s.width.max(0.);
        let edge = |on: bool| if on { width } else { 0. };
        Frame {
            left: edge(s.left),
            right: edge(s.right),
            bottom: edge(s.bottom),
            top: if s.bar { BAR_HEIGHT } else { 0. } + edge(s.top),
            rounding: s.rounding.max(0.),
            bordered: true,
        }
    }
}
/// The presentation palette the frame art follows (surface, primary, secondary); `None` until
/// the wallpaper palette arrives, when each chrome keeps the colours it was built with.
static FRAME_LIPS: std::sync::Mutex<Vec<crate::frame_config::LipConfig>> =
    std::sync::Mutex::new(Vec::new());
pub(crate) fn set_frame_lips(lips: &[crate::frame_config::LipConfig]) {
    *FRAME_LIPS.lock().unwrap_or_else(|p| p.into_inner()) = lips.to_vec();
}

static LIVE_COLORS: std::sync::Mutex<Option<[[u8; 4]; 3]>> = std::sync::Mutex::new(None);
/// The live `[surface, primary, secondary]`, once a live palette has been published.
pub(crate) fn live_colors() -> Option<[[u8; 4]; 3]> {
    *LIVE_COLORS.lock().unwrap_or_else(|p| p.into_inner())
}
/// Publish the live presentation palette; true when the frame art colours changed.
pub fn set_live_palette(palette: &std::collections::BTreeMap<String, [u8; 4]>) -> bool {
    let (Some(fill), Some(primary), Some(secondary)) = (
        palette.get("surface"),
        palette
            .get("primaryVivid")
            .or_else(|| palette.get("primary")),
        palette
            .get("secondaryVivid")
            .or_else(|| palette.get("secondary")),
    ) else {
        return false;
    };
    let next = Some([*fill, *primary, *secondary]);
    let mut live = LIVE_COLORS.lock().unwrap_or_else(|p| p.into_inner());
    let colors_changed = std::mem::replace(&mut *live, next) != next;
    let ink = crate::pearls::Ink::new(&bead::render::Palette(Arc::new(
        palette.clone().into_iter().collect(),
    )))
    .ok();
    let mut live_ink = LIVE_INK.lock().unwrap_or_else(|p| p.into_inner());
    colors_changed | (std::mem::replace(&mut *live_ink, ink) != ink)
}
/// The live card ink (no-border sheets and pearls): body, rim and shadow follow every palette.
static LIVE_INK: std::sync::Mutex<Option<crate::pearls::Ink>> = std::sync::Mutex::new(None);
pub(crate) fn live_ink() -> Option<crate::pearls::Ink> {
    *LIVE_INK.lock().unwrap_or_else(|p| p.into_inner())
}
/// Tests that publish a live palette (or render against the QML palette) hold this, then clear it.
#[cfg(test)]
pub(crate) static LIVE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
pub(crate) fn clear_live_palette() {
    *LIVE_INK.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *LIVE_COLORS.lock().unwrap_or_else(|p| p.into_inner()) = None;
}
/// B0056: a panel another process draws (the AI sidebar app), described by the host (edge attachment and body size).
/// S3: the sidebar draws its own join with the frame (`grow`), so the frame tiles no longer merge it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct External {
    pub attachment: Attachment,
    pub size: (f32, f32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct ExternalState {
    geometry: Option<External>,
    visible: bool,
}
#[derive(Default)]
struct ExternalPanels(Vec<(String, ExternalState)>);
impl ExternalPanels {
    fn set_geometry(&mut self, name: &str, geometry: Option<External>) -> bool {
        let before = self.0.iter().position(|(n, _)| n == name);
        match (before, geometry) {
            (Some(i), Some(p)) if self.0[i].1.geometry == Some(p) => false,
            (Some(i), Some(p)) => {
                self.0[i].1.geometry = Some(p);
                true
            }
            (Some(i), None) => {
                self.0.remove(i);
                true
            }
            (None, Some(p)) => {
                self.0.push((
                    name.to_owned(),
                    ExternalState {
                        geometry: Some(p),
                        visible: true,
                    },
                ));
                true
            }
            (None, None) => false,
        }
    }

    fn set_visible(&mut self, name: &str, visible: bool) -> bool {
        if let Some((_, state)) = self.0.iter_mut().find(|(n, _)| n == name) {
            if state.visible == visible {
                return false;
            }
            state.visible = visible;
        } else {
            self.0.push((
                name.to_owned(),
                ExternalState {
                    geometry: None,
                    visible,
                },
            ));
        }
        true
    }

    fn is_open(&self, name: &str) -> bool {
        self.0.iter().any(|(n, state)| n == name && state.visible)
    }

    #[cfg(test)]
    fn has_geometry(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|(n, state)| n == name && state.geometry.is_some())
    }

    #[cfg(test)]
    fn visible_geometry(&self) -> Vec<External> {
        self.0
            .iter()
            .filter_map(|(_, state)| if state.visible { state.geometry } else { None })
            .collect()
    }
}
static EXTERNAL: std::sync::Mutex<ExternalPanels> =
    std::sync::Mutex::new(ExternalPanels(Vec::new()));
static EXTERNAL_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
type Notify = Box<dyn Fn() + Send + Sync>;
static EXTERNAL_NOTIFY: std::sync::Mutex<Option<Notify>> = std::sync::Mutex::new(None);
/// Describe (Some) or drop (None) an external panel; the frame tiles rebuild.
pub fn set_external(name: &str, panel: Option<External>) {
    // A child's docked tabs go with its process (exit or crash), or the shell's pill never returns.
    let tabs = panel.is_none() && {
        let mut tabs = TAB_DOCKED.lock().unwrap_or_else(|p| p.into_inner());
        let had = !tabs.is_empty();
        tabs.clear();
        had
    };
    let changed = {
        let mut all = EXTERNAL.lock().unwrap_or_else(|p| p.into_inner());
        all.set_geometry(name, panel)
    };
    if changed || tabs {
        external_changed();
    }
}
/// Update an external panel's live visibility while retaining its last geometry for a warm reopen.
pub fn set_external_visible(name: &str, visible: bool) {
    let changed = {
        let mut all = EXTERNAL.lock().unwrap_or_else(|p| p.into_inner());
        all.set_visible(name, visible)
    };
    if changed {
        external_changed();
    }
}
/// Lips (id, output) whose tab a child app has docked on its own panel (B0309): the shell's free
/// lip stays at rest, without its pill, until the child reports that tab gone.
static TAB_DOCKED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
pub fn set_tab_docked(lip: &str, output: &str, docked: bool) {
    let changed = {
        let mut tabs = TAB_DOCKED.lock().unwrap_or_else(|p| p.into_inner());
        let at = tabs.iter().position(|(l, o)| l == lip && o == output);
        match (docked, at) {
            (true, None) => {
                tabs.push((lip.to_owned(), output.to_owned()));
                true
            }
            (false, Some(at)) => {
                tabs.remove(at);
                true
            }
            _ => false,
        }
    };
    if changed {
        external_changed();
    }
}
pub fn tab_docked(lip: &str, output: &str) -> bool {
    TAB_DOCKED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .any(|(l, o)| l == lip && o == output)
}
fn external_changed() {
    EXTERNAL_REV.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(notify) = &*EXTERNAL_NOTIFY.lock().unwrap_or_else(|p| p.into_inner()) {
        notify();
    }
}
pub fn external_open(name: &str) -> bool {
    EXTERNAL
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .is_open(name)
}
pub fn external_rev() -> u64 {
    EXTERNAL_REV.load(std::sync::atomic::Ordering::SeqCst)
}
/// The shell registers how its decoration variant is bumped and its watchers run.
pub fn on_external_change(notify: Notify) {
    *EXTERNAL_NOTIFY.lock().unwrap_or_else(|p| p.into_inner()) = Some(notify);
}
static LIVE: std::sync::Mutex<Frame> = std::sync::Mutex::new(Frame::DEFAULT);

type PanelWatcher = Arc<dyn Fn(bool) + Send + Sync>;
/// How many panels are open, and the bars to tell when that goes between none and some (the
/// no-border bar's thread steps back while any panel is open).
static PANELS: std::sync::Mutex<PanelsOpen> = std::sync::Mutex::new(PanelsOpen(0, 0, Vec::new()));
struct PanelsOpen(usize, u64, Vec<(u64, PanelWatcher)>);
/// A panel runtime reports its visibility; `shown` is its own last report.
pub fn panel_visible(shown: &mut bool, now: bool) {
    if std::mem::replace(shown, now) == now {
        return;
    }
    let (any, watchers) = {
        let mut panels = PANELS.lock().unwrap_or_else(|p| p.into_inner());
        panels.0 = if now {
            panels.0 + 1
        } else {
            panels.0.saturating_sub(1)
        };
        let any = panels.0 > 0;
        (
            any,
            if now && panels.0 == 1 || !now && !any {
                panels.2.clone()
            } else {
                Vec::new()
            },
        )
    };
    for (_, watcher) in watchers {
        watcher(any);
    }
}
/// Unregisters on drop.
pub struct PanelWatch(u64);
pub fn watch_panels(changed: PanelWatcher) -> PanelWatch {
    let mut panels = PANELS.lock().unwrap_or_else(|p| p.into_inner());
    panels.1 += 1;
    let id = panels.1;
    panels.2.push((id, changed));
    PanelWatch(id)
}
impl Drop for PanelWatch {
    fn drop(&mut self) {
        PANELS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .2
            .retain(|(id, _)| *id != self.0);
    }
}
/// The Nacre bar's own height inside the header (the rest is the top frame edge).
pub const BAR_HEIGHT: f32 = 40.;
/// The no-border bar's zone: 34 px islands, 6 px from the top, 4 px below.
pub const ISLAND_BAR_HEIGHT: f32 = 44.;
/// No-border cards (interim panels): 8 px under the bar, 13 px from the screen sides and bottom.
const CARD_GAP: f32 = 8.;
const CARD_INSET: f32 = 13.;
const CARD_RADIUS: f32 = 24.;
/// Decoded frame settings (`frameWidth`, `frameRounding`, the four side toggles, bar on).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSettings {
    pub width: f32,
    pub rounding: f32,
    pub left: bool,
    pub right: bool,
    pub bottom: bool,
    pub top: bool,
    pub bar: bool,
    pub border: bool,
}
impl Default for Frame {
    fn default() -> Self {
        Self::DEFAULT
    }
}

// Opt-in Luau panels own their edge; keep positioning and joined chrome in sync
// with the motion token, including a user moving a panel to the opposite edge.
fn scene_attachment(fallback: Attachment, scene: &Scene) -> Attachment {
    match (fallback, scene.motion.as_ref()) {
        (Attachment::SceneEdge(edge), motion) => {
            Attachment::Attached(motion.map_or(edge, |motion| motion.edge))
        }
        _ => fallback,
    }
}

pub fn attached(edge: Edge, viewport: (f32, f32), size: (f32, f32), offset: f32) -> (f32, f32) {
    let centered_x = ((viewport.0 - size.0) / 2.).max(0.);
    let centered_y = ((viewport.1 - size.1) / 2.).max(0.);
    match edge {
        Edge::Left => (0., centered_y),
        Edge::Right => ((viewport.0 - size.0 - offset).max(0.), centered_y),
        Edge::Bottom => (centered_x, (viewport.1 - size.1).max(0.)),
        Edge::Top => (centered_x, 0.),
    }
}

pub fn popout(
    viewport_x: f32,
    viewport_width: f32,
    center: f32,
    width: f32,
    target_width: f32,
    corner: f32,
) -> (f32, bool) {
    let relative_center = center - viewport_x;
    let safe_corner = corner.min(viewport_width / 2.).max(0.);
    let dock_right = relative_center + target_width / 2. >= viewport_width - safe_corner;
    let right_limit = (viewport_width - width).max(0.);
    let centered = relative_center - width / 2.;
    (
        if dock_right {
            right_limit
        } else {
            right_limit.min(safe_corner.max(centered))
        },
        dock_right,
    )
}

pub fn body(scene: &Scene) -> Rect {
    if let Some(art) = scene.motion.as_ref().and_then(|m| m.art.as_ref()) {
        return art.body;
    }
    // A named or grown body (`grow`): its joined box reaches behind its edge.
    if let Some(body) = scene.motion.as_ref().and_then(|m| m.body) {
        return body;
    }
    scene
        .primitives
        .iter()
        .find_map(|p| match p {
            bead::render::Primitive::Rounded { rect, .. } if rect.w > 0. && rect.h > 0. => {
                Some(*rect)
            }
            bead::render::Primitive::Image { rect, path, .. }
                if path.to_string_lossy().starts_with("@joined-frame-") =>
            {
                let top = if path.to_string_lossy().starts_with("@joined-frame-32-") {
                    32.
                } else {
                    2.
                };
                Some(Rect::new(
                    rect.x + 32.,
                    rect.y + top,
                    rect.w - 64.,
                    rect.h - 32. - top,
                ))
            }
            _ => None,
        })
        .unwrap_or(Rect::new(
            0.,
            0.,
            scene.width,
            (scene.bounds.h - 64.).max(0.),
        ))
}

/// The frame sides a panel body (`r`, on the output) meets.
fn contacts(frame: Frame, (w, h): (f32, f32), r: Rect) -> Vec<Edge> {
    [
        (Edge::Top, r.y <= frame.top + 0.5),
        (Edge::Bottom, r.y + r.h >= h - frame.bottom - 0.5),
        (Edge::Left, r.x <= frame.left + 0.5),
        (Edge::Right, r.x + r.w >= w - frame.right - 0.5),
    ]
    .into_iter()
    .filter_map(|(side, meets)| meets.then_some(side))
    .collect()
}
/// A panel that draws its own join with the frame (`grow`); the frame tiles leave it out.
fn grows(motion: &bead::render::Motion) -> bool {
    motion.reveal && crate::popouts::PANEL_MOTION_IDS.contains(&motion.id.as_str())
}
/// S3 (Bead B0499): the panel grows out of the frame as one shape with it, with no frame art or tile join. Its body
/// box reaches `radius` behind its edge, clipped there, so its corners at the frame are square, and two concave
/// fillets of the frame's rounding stand outside them in the frame's fill. Bead poses all three with the reveal. Where
/// the body at rest also meets the frame on other sides (`also`: the full-height control centre, a popout docked at
/// the right edge) its corners there are square too, and those sides' fillets join it there (Bead B0506 poses them at
/// its leading corners). R1: the panel (its clip and `fillets`), not the frame, covers the frame's rim where it meets it.
/// U1: it slides out of its edge like every panel (`slide_out`).
fn grow(
    scene: &mut Scene,
    fill: [u8; 4],
    radius: f32,
    also: &[Edge],
) -> Result<(), Box<dyn std::error::Error>> {
    use bead::render::Primitive;
    let Some(motion) = scene.motion.as_ref().filter(|m| m.body.is_none()) else {
        return Ok(());
    };
    let edge = motion.edge;
    let body = body(scene);
    // The frame casts no shadow (as with its joined art): the panel's own is left out.
    if let Some(shadow) = scene
        .primitives
        .iter_mut()
        .find(|p| matches!(p, Primitive::Shadow { .. }))
    {
        *shadow = Primitive::rounded(Rect::new(0., 0., 0., 0.), 0., [0; 4]);
    }
    let index = scene
        .primitives
        .iter()
        .position(|p| matches!(p, Primitive::Rounded { rect, .. } if *rect == body))
        .ok_or("Panel root background missing")?;
    let joined = || std::iter::once(edge).chain(also.iter().copied());
    scene.primitives[index] = Primitive::Rounded {
        radial: None,
        rect: joined().fold(body, |r, side| behind(r, side, radius)),
        radius,
        fill,
        border: None,
    };
    // Clipped 1 px behind the sides it joins: as posed, the body covers the frame's rim along them (a 1 px stroke on the
    // edge); its fillets cover the rest (`fillets`).
    let clip = scene.clips.get(&index).map_or(body, |c| c.intersect(body));
    scene
        .clips
        .insert(index, joined().fold(clip, |c, side| behind(c, side, 1.)));
    // Right after the body, in its layer: Bead slides the content above the body's parts as one layer. The fillets of
    // every side it joins are parts: on each axis Bead keeps a part at its offset from the side it sits at, so those at
    // the leading corners (the full-height control centre's left ones) ride the growing edge (B0506).
    let rounding: Vec<_> = joined()
        .flat_map(|side| fillets(body, side, radius, fill))
        .collect();
    let count = rounding.len();
    scene.primitives.splice(index + 1..index + 1, rounding);
    let shift = |i: usize| if i > index { i + count } else { i };
    scene.clips = std::mem::take(&mut scene.clips)
        .into_iter()
        .map(|(i, clip)| (shift(i), clip))
        .collect();
    for layer in &mut scene.layers {
        layer.own = shift(layer.own.start)..shift(layer.own.end);
        layer.subtree_end = shift(layer.subtree_end);
    }
    let parts: Vec<_> = (index..=index + count)
        .map(|i| (i, scene.primitives[i].clone()))
        .collect();
    let motion = scene.motion.as_mut().ok_or("motion")?;
    motion.parts = parts;
    slide_out(motion, body);
    scene.prepared.clear();
    Ok(())
}
/// U1 (owner: "slide in with their full height, not gain like height and width both"; C: cards too): the one opening
/// of every panel (`popouts::PANEL_MOTION_IDS`), grown out of the frame or a card. It slides out of its edge
/// (`motion.edge`) at its full span there: a reveal with no trigger, so only its depth grows, and its content slides the
/// whole depth, its far side riding the growing edge.
fn slide_out(motion: &mut bead::render::Motion, body: Rect) {
    let depth = if motion.edge.inward().0 == 0. {
        body.h
    } else {
        body.w
    };
    (motion.reveal, motion.fade, motion.origin) = (true, false, None);
    (motion.body, motion.slide_distance) = (Some(body), Some(depth));
}
/// A cold fallback grows like its view, so content-ready continues the same reveal.
/// shortcut: takes the frame at spec time; a later border toggle keeps it until the shell restarts.
pub fn grow_fallback(scene: &mut Scene) {
    let frame = Frame::current();
    let fill = scene.primitives.iter().find_map(|p| match p {
        bead::render::Primitive::Rounded { fill, .. } => Some(*fill),
        _ => None,
    });
    if let Some(fill) = fill.filter(|_| frame.bordered && scene.motion.as_ref().is_some_and(grows))
    {
        let _ = grow(scene, fill, frame.rounding, &[]);
    }
}
/// `r` reaching `d` behind `side`, into the frame.
fn behind(r: Rect, side: Edge, d: f32) -> Rect {
    let (ix, iy) = side.inward();
    Rect::new(
        r.x - d * ix.max(0.),
        r.y - d * iy.max(0.),
        r.w + d * ix.abs(),
        r.h + d * iy.abs(),
    )
}
/// bead-ui's joined-box fillets (B0499a) for a scene built here: outside the corners of `r` at `edge`, each a square of
/// side `f` less a quarter circle, so the box's side runs into the edge as one shape. R1: each also covers the frame's
/// rim along it (a 1 px stroke centred on the edge), from 1 px behind the edge (whole device pixels) to the stroke's
/// inner edge and 1 px past its end; Bead B0504 keeps it 1 px behind the posed edge.
fn fillets(r: Rect, edge: Edge, f: f32, fill: [u8; 4]) -> [bead::render::Primitive; 2] {
    let b = edge.inward();
    let l = (b.1.abs(), b.0.abs());
    let start = (
        r.x + if b.0 < 0. { r.w } else { 0. },
        r.y + if b.1 < 0. { r.h } else { 0. },
    );
    // `u` along the edge away from the body (0..n) and `v` across it into the opening (-1..f): an n-px square.
    let n = f + 1.;
    [0., 1.].map(|k| {
        let a = (l.0 * (2. * k - 1.), l.1 * (2. * k - 1.));
        let c = (start.0 + k * l.0 * r.w, start.1 + k * l.1 * r.h);
        let low = |c: f32, a: f32, b: f32| c + (n * a).min(0.) + (-b).min(f * b);
        let rect = Rect::new(low(c.0, a.0, b.0), low(c.1, a.1, b.1), n, n);
        let at = |u: f32, v: f32| {
            [
                (c.0 + u * a.0 + v * b.0 - rect.x) / n,
                (c.1 + u * a.1 + v * b.1 - rect.y) / n,
            ]
        };
        // The quarter circle from where it leaves the rim's inner edge (v = .5) to the body's side.
        let t0 = (1. - 0.5 / f).max(-1.).acos();
        let arc = (0..=8).map(|i| {
            let t = t0 + (std::f32::consts::FRAC_PI_2 - t0) * i as f32 / 8.;
            at(f * (1. - t.sin()), f * (1. - t.cos()))
        });
        bead::render::Primitive::Polyline {
            rect,
            points: [at(0., -1.), at(n, -1.), at(n, 0.5)]
                .into_iter()
                .chain(arc)
                .collect(),
            closed: true,
            stroke_width: 0.,
            color: [0; 4],
            round_caps: false,
            fill: Some(fill),
        }
    })
}

static SHEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// `frameSheen` (B0036): the 1 px gradient rim along the frame. Off draws no rim.
pub fn set_sheen(on: bool) {
    SHEEN.store(on, std::sync::atomic::Ordering::SeqCst);
}
fn sheen() -> bool {
    SHEEN.load(std::sync::atomic::Ordering::SeqCst)
}

/// Worker-owned and transient. No module, raster or generated asset survives the
/// existing panel worker's close/idle retirement. Renderer caches remain capped.
#[derive(Clone)]
pub struct Chrome {
    pub center: Option<f32>,
    pub output: (u32, u32),
    attachment: Attachment,
    engaged: bool,
    fill: [u8; 4],
    primary: [u8; 4],
    secondary: [u8; 4],
    ink: Option<crate::pearls::Ink>,
}

#[derive(Clone, Copy)]
struct RevealContourInput {
    output: (f32, f32),
    panel: Rect,
    body: Rect,
    top_inset: f32,
    engaged: bool,
    edge: Edge,
}

impl Chrome {
    pub fn set_engaged(&mut self, engaged: bool) {
        self.engaged = engaged;
    }
    pub fn engaged(&self) -> bool {
        self.engaged
    }
    pub fn new(
        attachment: Attachment,
        colors: &bead::render::Palette,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            center: None,
            output: (1920, 1200),
            attachment,
            engaged: matches!(
                attachment,
                Attachment::Popout
                    | Attachment::ControlCenter
                    | Attachment::Attached(Edge::Left | Edge::Right)
            ),
            fill: colors.get("surface")?,
            primary: colors.get("primaryVivid")?,
            secondary: colors.get("secondaryVivid")?,
            ink: crate::pearls::Ink::new(colors).ok(),
        })
    }
    fn svg(
        &self,
        frame: Frame,
        output: (f32, f32),
        rectangles: &[Rect],
        crop: Rect,
        engaged: bool,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let [fill, primary, secondary] = LIVE_COLORS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .unwrap_or([self.fill, self.primary, self.secondary]);
        let radius = frame.radius(output) as f64;
        let contour =
            crate::contour::geometry(output.0 as f64, output.1 as f64, rectangles, radius)?;
        let rgb = |c: [u8; 4]| format!("rgb({},{},{})", c[0], c[1], c[2]);
        let highlight = std::array::from_fn::<_, 4, _>(|i| {
            if i == 3 {
                255
            } else {
                (primary[i] as f32 * 0.78 + [255., 249., 241.][i] * 0.22).round() as u8
            }
        });
        let rim = if sheen() {
            format!(
                r#"<path d="{}" fill="none" stroke="url(#rim)" stroke-width="1" stroke-opacity="{}" stroke-linecap="butt"/>"#,
                contour.rim,
                if engaged { 0.25 } else { 0.16 }
            )
        } else {
            String::new()
        };
        let holes = if crate::app::configured() {
            bead::wayland::EdgeChrome {
                lips: FRAME_LIPS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .filter_map(|l| crate::shell_control::configured_lip(l, frame))
                    .collect(),
                ..Default::default()
            }
            .input_regions((output.0 as i32, output.1 as i32))
        } else {
            Vec::new()
        };
        let cutouts = crate::contour::geometry(output.0 as f64, output.1 as f64, &holes, 0.)?.body;
        Ok(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {} {}"><defs><linearGradient id="rim" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="{}" y2="{}"><stop stop-color="{}"/><stop offset=".38" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs><path d="{}{cutouts}" fill="{}" fill-rule="evenodd"/>{}</svg>"#,
            crop.w,
            crop.h,
            crop.x,
            crop.y,
            crop.w,
            crop.h,
            output.0,
            output.1,
            rgb(highlight),
            rgb(primary),
            rgb(secondary),
            contour.body,
            rgb(fill),
            rim
        ))
    }
    /// Exact compositor-side description of the same compound silhouette drawn by `svg`.
    /// The SVG remains installed as the frame-renderer fallback; this immutable descriptor
    /// lets a reveal advertise its changing contour without rebuilding SVG on each frame.
    fn reveal_contour(
        &self,
        frame: Frame,
        input: RevealContourInput,
    ) -> bead::render::layer_motion::RevealContour {
        use bead::render::layer_motion::{RevealContour, RevealCornerMode, RevealMode, RevealRim};

        let RevealContourInput {
            output,
            panel,
            body,
            top_inset,
            engaged,
            edge,
        } = input;

        // RevealArt coordinates live in the panel's scene space. Translate output-space
        // frame geometry using the same transform used by `Chrome::svg`'s reveal callback.
        let local = |rect: Rect| {
            Rect::new(
                body.x + rect.x - panel.x,
                body.y + rect.y - panel.y,
                rect.w,
                rect.h,
            )
        };
        let output_bounds = local(Rect::new(0., 0., output.0, output.1));
        let crop = local(Rect::new(
            panel.x - 32.,
            panel.y - top_inset,
            body.w + 64.,
            body.h + 32. + top_inset,
        ));
        let animated_to = local(panel);
        let animated_from = match edge {
            Edge::Top => Rect::new(animated_to.x, animated_to.y, animated_to.w, 0.),
            Edge::Bottom => Rect::new(
                animated_to.x,
                animated_to.y + animated_to.h,
                animated_to.w,
                0.,
            ),
            Edge::Left => Rect::new(animated_to.x, animated_to.y, 0., animated_to.h),
            Edge::Right => Rect::new(
                animated_to.x + animated_to.w,
                animated_to.y,
                0.,
                animated_to.h,
            ),
        };
        const REVEAL_MARGIN: f32 = 4096.;
        let (content_clip_from, content_clip_to) = match edge {
            Edge::Top => (
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y - REVEAL_MARGIN,
                    body.w + 2. * REVEAL_MARGIN,
                    REVEAL_MARGIN,
                ),
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y - REVEAL_MARGIN,
                    body.w + 2. * REVEAL_MARGIN,
                    REVEAL_MARGIN + body.h,
                ),
            ),
            Edge::Bottom => (
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y + body.h,
                    body.w + 2. * REVEAL_MARGIN,
                    REVEAL_MARGIN,
                ),
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y,
                    body.w + 2. * REVEAL_MARGIN,
                    body.h + REVEAL_MARGIN,
                ),
            ),
            Edge::Left => (
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y - REVEAL_MARGIN,
                    REVEAL_MARGIN,
                    body.h + 2. * REVEAL_MARGIN,
                ),
                Rect::new(
                    body.x - REVEAL_MARGIN,
                    body.y - REVEAL_MARGIN,
                    body.w + REVEAL_MARGIN,
                    body.h + 2. * REVEAL_MARGIN,
                ),
            ),
            Edge::Right => (
                Rect::new(
                    body.x + body.w,
                    body.y - REVEAL_MARGIN,
                    REVEAL_MARGIN,
                    body.h + 2. * REVEAL_MARGIN,
                ),
                Rect::new(
                    body.x,
                    body.y - REVEAL_MARGIN,
                    body.w + REVEAL_MARGIN,
                    body.h + 2. * REVEAL_MARGIN,
                ),
            ),
        };

        let [fill, primary, secondary] = LIVE_COLORS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .unwrap_or([self.fill, self.primary, self.secondary]);
        let highlight = std::array::from_fn::<_, 4, _>(|i| {
            if i == 3 {
                255
            } else {
                (primary[i] as f32 * 0.78 + [255., 249., 241.][i] * 0.22).round() as u8
            }
        });
        let colors = [
            highlight,
            [primary[0], primary[1], primary[2], 255],
            [secondary[0], secondary[1], secondary[2], 255],
        ];
        let gradient_start = (output_bounds.x, output_bounds.y);
        let gradient_end = (
            output_bounds.x + output_bounds.w,
            output_bounds.y + output_bounds.h,
        );
        let rim = sheen().then_some(RevealRim {
            colors,
            stops: [0., 0.38, 1.],
            start: gradient_start,
            end: gradient_end,
            width: 1.,
            opacity: if engaged { 0.25 } else { 0.16 },
        });

        let holes = if crate::app::configured() {
            bead::wayland::EdgeChrome {
                lips: FRAME_LIPS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .filter_map(|lip| crate::shell_control::configured_lip(lip, frame))
                    .collect(),
                ..Default::default()
            }
            .input_regions((output.0 as i32, output.1 as i32))
            .into_iter()
            .map(local)
            .collect()
        } else {
            Vec::new()
        };

        RevealContour {
            output_bounds,
            crop,
            static_rects: frame.material(output).into_iter().map(local).collect(),
            holes,
            animated_from,
            animated_to,
            content_clip_from,
            content_clip_to,
            radii_from: [frame.radius(output); 4],
            radii_to: [frame.radius(output); 4],
            corner_mode: RevealCornerMode::QuadraticCut,
            square_edges: 0b1111,
            fill: [fill[0], fill[1], fill[2], 255],
            rim,
            mode: RevealMode::Visible,
            // `decorate_with` removes the body shadow from joined-frame reveals; any
            // separate compositor decoration remains owned by the compositor.
            shadow: None,
            opacity_plane: 0,
        }
    }
    /// The static frame tiles. The factory reads [`Frame::current`] on every call, so a
    /// settings change (and a decoration variant bump) redraws them with the new frame.
    pub fn decorations(self) -> bead::wayland::DecorationFactory {
        Arc::new(move |(w, h), engaged, panel| self.tiles(Frame::current(), (w, h), engaged, panel))
    }
    /// Tiles for an explicit frame: only the strips that carry material are made, each
    /// including the rim's half pixel on both sides (disjoint crops, even coordinates).
    pub fn tiles(
        &self,
        frame: Frame,
        (w, h): (u32, u32),
        engaged: bool,
        panel: Option<bead::wayland::DecorationPanel<'_>>,
    ) -> Result<Vec<bead::wayland::Decoration>, String> {
        if !frame.bordered {
            return Ok(Vec::new());
        }
        let (w, h) = (w as f32, h as f32);
        let radius = frame.radius((w, h));
        let mut material = frame.material((w, h));
        let Frame {
            left,
            right,
            top,
            bottom,
            ..
        } = frame;
        let mut joined = None;
        // S3/R1: a panel that grows out of the frame draws its own join and covers the frame's rim where it meets it
        // (`grow`), so the frame keeps its shape and rim at every pose: the tiles cut nothing ahead of the panel.
        if let Some(panel) = panel.filter(|p| !p.scene.motion.as_ref().is_some_and(grows)) {
            let rect = body(panel.scene).translated(
                panel.origin.0 as f32 - panel.scene.bounds.x,
                panel.origin.1 as f32 - panel.scene.bounds.y,
            );
            // A panel over the whole opening (Strand) lies on the frame; it does not reshape it.
            let covers = rect.x <= left + 0.5
                && rect.y <= top + 0.5
                && rect.x + rect.w >= w - right - 0.5
                && rect.y + rect.h >= h - bottom - 0.5;
            // The open panel's joins belong to the frame (owner 2026-11-26). Leaving out a revealing panel
            // left the frame's straight rim across every open panel's top or bottom; Bead hands the frame the
            // panel at its final place from the first frame, which is Bead's to fix for the pre-slide slivers.
            if !covers {
                material.push(rect);
                joined = Some(rect);
            }
        }
        let side_top = if top > 0. { top + 2. } else { 0. };
        let side_bottom = if bottom > 0. { h - bottom - 2. } else { h };
        let corner = (radius - 1.).max(0.);
        let mut crops = Vec::new();
        if left > 0. {
            crops.push(Rect::new(0., side_top, left + 2., side_bottom - side_top));
        }
        if right > 0. {
            crops.push(Rect::new(
                w - right - 2.,
                side_top,
                right + 2.,
                side_bottom - side_top,
            ));
        }
        if bottom > 0. {
            crops.push(Rect::new(0., h - bottom - 2., w, bottom + 2.));
        }
        if top > 0. {
            crops.push(Rect::new(0., top - 2., w, 4.));
        }
        // A concave corner exists where two frame edges meet; a screen edge has none.
        let tl = left > 0. && top > 0.;
        let tr = right > 0. && top > 0.;
        let bl = left > 0. && bottom > 0.;
        let br = right > 0. && bottom > 0.;
        for (on, x, y) in [
            (tl, left + 2., top + 2.),
            (tr, w - right - 1. - radius, top + 2.),
            (bl, left + 2., h - bottom - 1. - radius),
            (br, w - right - 1. - radius, h - bottom - 1. - radius),
        ] {
            if on {
                crops.push(Rect::new(x, y, corner, corner));
            }
        }
        crops
            .into_iter()
            .filter(|r| r.w > 0. && r.h > 0.)
            .map(|rect| {
                // A crop inside the joined panel's final rect (a concave corner it covers) is the
                // panel's art at every pose; drawing it from the final join showed a straight
                // block while the revealed body was narrower than the fillet. Frame only there.
                let inside = joined.is_some_and(|p: Rect| {
                    p.x <= rect.x
                        && p.y <= rect.y
                        && p.x + p.w >= rect.x + rect.w
                        && p.y + p.h >= rect.y + rect.h
                });
                let svg = self
                    .svg(
                        frame,
                        (w, h),
                        &material[..material.len() - usize::from(inside)],
                        rect,
                        engaged,
                    )
                    .map_err(|e| e.to_string())?;
                Ok(bead::wayland::Decoration {
                    rect,
                    svg: Arc::from(svg.into_bytes()),
                })
            })
            .collect()
    }
    /// A pearl keeps its shadow; the panel's root background takes the pearl's colour and
    /// corners, and the border is drawn above everything as small pieces (see
    /// `pearls::border_svgs`). Decorating a decorated scene again replaces the pieces.
    fn decorate_pearl(
        &self,
        scene: &mut Scene,
        radius: f32,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use bead::render::Primitive;
        use std::hash::{Hash, Hasher};
        let live = *LIVE_INK.lock().unwrap_or_else(|p| p.into_inner());
        let ink = live.or(self.ink).ok_or("pearl chrome without ink")?;
        let is_piece = |path: &std::path::Path| path.to_string_lossy().starts_with("@pearl-edge-");
        while matches!(scene.primitives.last(), Some(Primitive::Image { path, .. }) if is_piece(path))
        {
            scene.primitives.pop();
        }
        scene.asset_data.retain(|path, _| !is_piece(path));
        let body = body(scene);
        let root = scene
            .primitives
            .iter_mut()
            .find(|p| matches!(p, Primitive::Rounded { rect, .. } if *rect == body))
            .ok_or("Panel root background missing")?;
        *root = Primitive::Rounded {
            radial: None,
            rect: body,
            radius,
            fill: ink.body,
            border: None,
        };
        for (piece, svg) in crate::pearls::border_svgs(body.w, body.h, radius, &ink, self.engaged) {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            svg.hash(&mut hash);
            let path = std::path::PathBuf::from(format!("@pearl-edge-{:x}.svg", hash.finish()));
            scene
                .asset_data
                .insert(path.clone(), Arc::from(svg.into_bytes()));
            scene.primitives.push(Primitive::image(
                Rect::new(body.x + piece.x, body.y + piece.y, piece.w, piece.h),
                path,
            ));
        }
        // C: a panel as a card (a pearl, detached, or with no frame) slides out of its edge like every panel, with no
        // fillets. Bead (B0506) poses its border pieces as the body's parts: the joined side's stay, the far side's
        // ride the growing edge.
        if let Some(motion) = scene
            .motion
            .as_mut()
            .filter(|m| crate::popouts::PANEL_MOTION_IDS.contains(&m.id.as_str()))
        {
            slide_out(motion, body);
        }
        scene.prepared.clear();
        Ok(())
    }
    pub fn decorate(&self, scene: &mut Scene) -> Result<(), Box<dyn std::error::Error>> {
        self.decorate_with(Frame::current(), scene)
    }
    /// As [`Chrome::decorate`] for an explicit frame.
    pub fn decorate_with(
        &self,
        frame: Frame,
        scene: &mut Scene,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use bead::render::Primitive;
        use std::hash::{Hash, Hasher};
        if matches!(self.attachment, Attachment::Pearl) {
            return self.decorate_pearl(scene, crate::pearls::RADIUS);
        }
        // No border: every panel is a card with the pearl's own border and shadow.
        if !frame.bordered {
            return self.decorate_pearl(scene, CARD_RADIUS);
        }
        if scene.motion.as_ref().is_some_and(grows) {
            let [fill, ..] = LIVE_COLORS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .unwrap_or([self.fill, self.primary, self.secondary]);
            let output = (self.output.0 as f32, self.output.1 as f32);
            let (edge, body) = (
                scene.motion.as_ref().map_or(Edge::Top, |m| m.edge),
                body(scene),
            );
            let at = frame.panel(
                scene_attachment(self.attachment, scene),
                output,
                (body.w, body.h),
                self.center,
            );
            let also: Vec<_> = contacts(frame, output, at)
                .into_iter()
                .filter(|side| *side != edge)
                .collect();
            return grow(
                scene,
                [fill[0], fill[1], fill[2], 255],
                frame.radius(output),
                &also,
            );
        }
        let attachment = scene_attachment(self.attachment, scene);
        let engaged = self.engaged
            || (matches!(self.attachment, Attachment::SceneEdge(_))
                && matches!(attachment, Attachment::Attached(Edge::Left | Edge::Right)));
        let body = body(scene);
        let output = (self.output.0 as f32, self.output.1 as f32);
        let panel = frame.panel(attachment, output, (body.w, body.h), self.center);
        let top_inset = if matches!(
            attachment,
            Attachment::Popout | Attachment::ControlCenter | Attachment::Attached(Edge::Top)
        ) || (matches!(attachment, Attachment::Attached(_))
            && panel.y <= frame.top)
        {
            2.
        } else {
            32.
        };
        let mut rectangles = frame.material(output);
        rectangles.push(panel);
        let svg = self.svg(
            frame,
            output,
            &rectangles,
            Rect::new(
                panel.x - 32.,
                panel.y - top_inset,
                body.w + 64.,
                body.h + 32. + top_inset,
            ),
            engaged,
        )?;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        svg.hash(&mut hash);
        let path =
            std::path::PathBuf::from(format!("@joined-frame-{top_inset}-{:x}.svg", hash.finish()));
        scene
            .asset_data
            .retain(|path, _| !path.to_string_lossy().starts_with("@joined-frame-"));
        scene
            .asset_data
            .insert(path.clone(), Arc::from(svg.into_bytes()));
        let mut replaced = false;
        for primitive in &mut scene.primitives {
            if !replaced && matches!(primitive, Primitive::Shadow { .. }) {
                *primitive = Primitive::Rounded {
                    radial: None,
                    rect: Rect::new(0., 0., 0., 0.),
                    radius: 0.,
                    fill: [0; 4],
                    border: None,
                };
                continue;
            }
            let is_root = match primitive {
                Primitive::Rounded { rect, .. } => {
                    rect.w == body.w && rect.h == body.h && rect.x == body.x && rect.y == body.y
                }
                Primitive::Image { path, .. } => {
                    path.to_string_lossy().starts_with("@joined-frame-")
                }
                _ => false,
            };
            if !replaced && is_root {
                *primitive = Primitive::image(
                    Rect::new(
                        body.x - 32.,
                        body.y - top_inset,
                        body.w + 64.,
                        body.h + 32. + top_inset,
                    ),
                    path.clone(),
                );
                replaced = true;
            }
        }
        if !replaced {
            return Err("Panel root background missing".into());
        }
        let index = scene
            .primitives
            .iter()
            .position(|p| matches!(p, Primitive::Image { path: p, .. } if *p == path))
            .ok_or("Missing frame artwork")?;
        // B0430: the art leaves the frame strips' rows to the strips (both draw the same translucent
        // rim there, on two surfaces: two coats made a seam at the art's edge). In scene space, as
        // `reveal_contour`'s; a side without a frame edge stays unbounded.
        let edge = |inset: f32, at: f32, open: f32| if inset > 0. { at } else { open };
        let (x0, y0) = (
            edge(frame.left, frame.left + 2., -1e6),
            edge(frame.top, frame.top + 2., -1e6),
        );
        let (x1, y1) = (
            edge(frame.right, output.0 - frame.right - 2., 1e6),
            edge(frame.bottom, output.1 - frame.bottom - 2., 1e6),
        );
        let opening = Rect::new(
            body.x + x0 - panel.x,
            body.y + y0 - panel.y,
            x1 - x0,
            y1 - y0,
        );
        let clip = scene
            .clips
            .get(&index)
            .map_or(opening, |own| own.intersect(opening));
        scene.clips.insert(index, clip);
        if scene.motion.as_ref().is_some_and(|m| m.reveal) {
            let chrome = self.clone();
            let original = scene.asset_data[&path].clone();
            let crop = Rect::new(
                panel.x - 32.,
                panel.y - top_inset,
                body.w + 64.,
                body.h + 32. + top_inset,
            );
            let motion = scene.motion.as_mut().unwrap();
            motion.parts = vec![(index, scene.primitives[index].clone())];
            let edge = motion.edge;
            let contour = self.reveal_contour(
                frame,
                RevealContourInput {
                    output,
                    panel,
                    body,
                    top_inset,
                    engaged,
                    edge,
                },
            );
            motion.art = Some(bead::render::RevealArt {
                body,
                index,
                contour: Some(contour),
                draw: Arc::new(move |revealed, exact| {
                    let mut rectangles = frame.material(output);
                    rectangles.push(Rect::new(
                        panel.x + revealed.x - body.x,
                        panel.y + revealed.y - body.y,
                        revealed.w,
                        revealed.h,
                    ));
                    // Trim transparent rows/columns before SVG rasterization. A 120 px
                    // logical grid keeps crop offsets integral in scale120 physical pixels.
                    let visible = Rect::new(
                        panel.x + revealed.x - body.x - 32.,
                        panel.y + revealed.y - body.y - top_inset,
                        revealed.w + 64.,
                        revealed.h + 32. + top_inset,
                    );
                    let x = crop.x + ((visible.x - crop.x) / 120.).floor() * 120.;
                    let y = crop.y + ((visible.y - crop.y) / 120.).floor() * 120.;
                    let right = (crop.x + ((visible.x + visible.w - crop.x) / 120.).ceil() * 120.)
                        .min(crop.x + crop.w);
                    let bottom = (crop.y + ((visible.y + visible.h - crop.y) / 120.).ceil() * 120.)
                        .min(crop.y + crop.h);
                    let trimmed = exact.map_or(Rect::new(x, y, right - x, bottom - y), |c| {
                        Rect::new(panel.x + c.x - body.x, panel.y + c.y - body.y, c.w, c.h)
                    });
                    let local = |r: Rect| {
                        Rect::new(body.x + r.x - panel.x, body.y + r.y - panel.y, r.w, r.h)
                    };
                    match chrome.svg(frame, output, &rectangles, trimmed, engaged) {
                        Ok(svg) => (local(trimmed), Arc::from(svg.into_bytes())),
                        Err(error) => {
                            eprintln!("FRAME_REVEAL_FAILED {error}");
                            (local(crop), original.clone())
                        }
                    }
                }),
            });
        }
        scene.prepared.clear();
        Ok(())
    }
}

impl Frame {
    /// Contour rounding, bounded by the room left between the frame edges
    /// (`NacreChrome`: `min(rounding, width / 2, height / 2)` of the opening).
    pub fn radius(self, output: (f32, f32)) -> f32 {
        self.rounding
            .min(((output.0 - self.left - self.right).max(0.)) / 2.)
            .min(((output.1 - self.top - self.bottom).max(0.)) / 2.)
    }
    /// The frame's own material rectangles (header and the enabled sides).
    pub fn material(self, (w, h): (f32, f32)) -> Vec<Rect> {
        let mut rects = Vec::new();
        if self.top > 0. {
            rects.push(Rect::new(0., 0., w, self.top));
        }
        if self.left > 0. {
            rects.push(Rect::new(0., 0., self.left, h));
        }
        if self.right > 0. {
            rects.push(Rect::new(w - self.right, 0., self.right, h));
        }
        if self.bottom > 0. {
            rects.push(Rect::new(0., h - self.bottom, w, self.bottom));
        }
        rects
    }
    /// The height panels lose to the chrome: the frame's top and bottom edges, or a card's insets.
    pub fn vertical_inset(self) -> f32 {
        if self.bordered {
            self.top + self.bottom
        } else {
            self.top + CARD_GAP + CARD_INSET
        }
    }
    /// Width of a docked side panel (the control centre; the chat later): it meets the 984 px dashboard
    /// edge to edge inside the frame, within 380..=520 (design.md C.1).
    pub fn side_width(self, output_width: f32) -> f32 {
        // The same side insets `panel` uses: the no-border card floats `CARD_INSET` off each side.
        let (left, right) = if self.bordered {
            (self.left, self.right)
        } else {
            (CARD_INSET, CARD_INSET)
        };
        ((output_width - left - right - 984.) / 2.).clamp(380., 520.)
    }
    pub fn panel(
        self,
        attachment: Attachment,
        output: (f32, f32),
        size: (f32, f32),
        center: Option<f32>,
    ) -> Rect {
        let (left, right, top, bottom) = if self.bordered {
            (self.left, self.right, self.top, self.bottom)
        } else {
            (CARD_INSET, CARD_INSET, self.top + CARD_GAP, CARD_INSET)
        };
        let viewport = (
            (output.0 - left - right).max(0.),
            (output.1 - top - bottom).max(0.),
        );
        let (x, y) = match attachment {
            Attachment::Attached(edge) | Attachment::SceneEdge(edge) => {
                attached(edge, viewport, size, 0.)
            }
            Attachment::ControlCenter => {
                let (x, _) = attached(Edge::Right, viewport, size, 0.);
                (x, 0.)
            }
            Attachment::Pearl => (0., 0.),
            Attachment::Popout => (
                popout(
                    left,
                    viewport.0,
                    center.unwrap_or(output.0 / 2.),
                    size.0,
                    size.0,
                    self.rounding,
                )
                .0,
                0.,
            ),
        };
        Rect::new(left + x, top + y, size.0, size.1)
    }

    /// Panel origin for the live frame (settings change it without a restart).
    pub fn positioner(self, attachment: Attachment) -> PanelPositioner {
        let _ = self;
        Arc::new(move |scene, center, output| {
            let body = body(scene);
            let panel = Frame::current().panel(
                scene_attachment(attachment, scene),
                (output.0 as f32, output.1 as f32),
                (body.w, body.h),
                center,
            );
            // Surface pixels include the scene's shadow/contour inset. Align the
            // visible body, never that padded surface rectangle.
            (
                (panel.x - body.x + scene.bounds.x).round() as i32,
                (panel.y - body.y + scene.bounds.y).round() as i32,
            )
        })
    }
}

#[cfg(test)]
#[path = "placement_pixels_tests.rs"]
mod pixels;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_width_meets_the_dashboard_edge_to_edge_within_380_and_520() {
        for (output, side) in [(1920., 458.), (2560., 520.), (1366., 380.)] {
            assert_eq!(Frame::DEFAULT.side_width(output), side, "{output}");
        }
        // No border: the card floats CARD_INSET off each side, like `Frame::panel`.
        let card = Frame {
            bordered: false,
            ..Frame::DEFAULT
        };
        assert_eq!(card.side_width(1920.), 455.);
        for frame in [Frame::DEFAULT, card] {
            let side = (frame.side_width(1920.), 500.);
            let at =
                |edge, size| frame.panel(Attachment::Attached(edge), (1920., 1200.), size, None);
            let (left, right) = (at(Edge::Left, side), at(Edge::Right, side));
            let dashboard = at(Edge::Top, (984., 650.));
            assert_eq!(left.x + side.0, dashboard.x, "{frame:?}");
            assert_eq!(dashboard.x + 984., right.x, "{frame:?}");
        }
    }
    #[test]
    fn a_child_docked_tab_holds_until_reported_gone_or_its_process_ends() {
        set_tab_docked("assistant", "TEST-1", true);
        assert!(tab_docked("assistant", "TEST-1") && !tab_docked("assistant", "TEST-2"));
        set_tab_docked("assistant", "TEST-1", false);
        assert!(!tab_docked("assistant", "TEST-1"));
        // The child exits (or crashes) while its tab is docked: the shell's pill comes back.
        set_tab_docked("assistant", "TEST-1", true);
        set_external("tab-test-child", None);
        assert!(!tab_docked("assistant", "TEST-1"));
    }
    #[test]
    fn warm_external_visibility_retains_geometry_without_reopening_the_frame() {
        let mut panels = ExternalPanels::default();
        let geometry = External {
            attachment: Attachment::Attached(Edge::Left),
            size: (320., 640.),
        };
        panels.set_geometry("visibility-test", Some(geometry));
        panels.set_visible("visibility-test", false);
        assert!(!panels.is_open("visibility-test"));
        assert!(panels.has_geometry("visibility-test"));
        assert!(!panels.visible_geometry().contains(&geometry));

        // A close can arrive before the first geometry description; that later description
        // must preserve the closed state.
        panels.set_visible("visibility-before-geometry-test", false);
        panels.set_geometry("visibility-before-geometry-test", Some(geometry));
        assert!(!panels.is_open("visibility-before-geometry-test"));
        assert!(panels.has_geometry("visibility-before-geometry-test"));

        panels.set_visible("visibility-test", true);
        assert!(panels.is_open("visibility-test"));
        assert!(panels.visible_geometry().contains(&geometry));
    }
    fn colors() -> bead::render::Palette {
        bead::render::Palette::read(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell/palette.json"),
        )
        .unwrap()
    }
    /// The no-border card (sheets, pearls) wears the live palette, not the one the chrome was built with.
    #[test]
    fn card_ink_follows_every_live_palette() {
        let _live = LIVE_TEST.lock().unwrap_or_else(|p| p.into_inner());
        let colors = colors();
        let chrome = Chrome::new(Attachment::ControlCenter, &colors).unwrap();
        let frame = Frame {
            bordered: false,
            ..Frame::DEFAULT
        };
        let mut seen = Vec::new();
        for surface in [[10, 40, 40, 255], [60, 50, 10, 255]] {
            let mut map: std::collections::BTreeMap<_, _> =
                colors.0.iter().map(|(k, v)| (k.clone(), *v)).collect();
            map.insert("surface".into(), surface);
            assert!(set_live_palette(&map));
            let mut scene = crate::sound::fallback(colors.get("surface").unwrap());
            chrome.decorate_with(frame, &mut scene).unwrap();
            let body = body(&scene);
            seen.push(scene.primitives.iter().find_map(|p| match p {
                bead::render::Primitive::Rounded { rect, fill, .. } if *rect == body => Some(*fill),
                _ => None,
            }));
            assert_eq!(seen.last().unwrap(), &Some(surface));
        }
        clear_live_palette();
    }
    #[test]
    fn attached_position_and_chrome_follow_the_luau_edge() {
        let colors = colors();
        let mut scene = crate::sound::fallback(colors.get("surface").unwrap());
        scene.motion.as_mut().unwrap().edge = Edge::Bottom;
        let frame = Frame::default();
        let bottom = frame.positioner(Attachment::Attached(Edge::Bottom));
        let token = frame.positioner(Attachment::SceneEdge(Edge::Top));
        assert_eq!(
            bottom(&scene, None, (1920, 1200)),
            token(&scene, None, (1920, 1200))
        );
        let chrome = Chrome::new(Attachment::SceneEdge(Edge::Top), &colors).unwrap();
        chrome.decorate(&mut scene).unwrap();
        assert!(
            scene
                .asset_data
                .keys()
                .any(|p| p.to_string_lossy().starts_with("@joined-frame-32-"))
        );
        scene.motion.as_mut().unwrap().edge = Edge::Top;
        let top_origin = token(&scene, None, (1920, 1200));
        scene.motion.as_mut().unwrap().edge = Edge::Bottom;
        assert_ne!(top_origin, token(&scene, None, (1920, 1200)));
        for edge in [Edge::Left, Edge::Top] {
            let mut token_scene = crate::sound::fallback(colors.get("surface").unwrap());
            token_scene.motion.as_mut().unwrap().edge = edge;
            let mut fixed_scene = token_scene.clone();
            Chrome::new(Attachment::SceneEdge(Edge::Bottom), &colors)
                .unwrap()
                .decorate(&mut token_scene)
                .unwrap();
            Chrome::new(Attachment::Attached(edge), &colors)
                .unwrap()
                .decorate(&mut fixed_scene)
                .unwrap();
            assert_eq!(token_scene.asset_data, fixed_scene.asset_data);
        }
    }
    #[test]
    fn fullscreen_bottom_chrome_only_overlaps_the_frame_header_by_two_pixels() {
        use bead::render::Primitive;

        let colors = colors();
        let mut scene = crate::sound::fallback(colors.get("surface").unwrap());
        let body = Rect::new(0., 0., 1900., 1140.);
        scene.width = body.w;
        scene.bounds = Rect::new(-32., -32., body.w + 64., body.h + 64.);
        if let Some(Primitive::Rounded { rect, .. }) = scene
            .primitives
            .iter_mut()
            .find(|primitive| matches!(primitive, Primitive::Rounded { rect, .. } if rect.w > 0.))
        {
            *rect = body;
        }

        Chrome::new(Attachment::Attached(Edge::Bottom), &colors)
            .unwrap()
            .decorate_with(Frame::DEFAULT, &mut scene)
            .unwrap();

        let artwork = scene
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                Primitive::Image { rect, path, .. }
                    if path.to_string_lossy().starts_with("@joined-frame-") =>
                {
                    Some((*rect, path))
                }
                _ => None,
            });
        let (rect, path) = artwork.expect("joined chrome artwork");
        assert!(path.to_string_lossy().starts_with("@joined-frame-2-"));
        assert_eq!(rect.y, body.y - 2.);
        let panel = Frame::DEFAULT.panel(
            Attachment::Attached(Edge::Bottom),
            (1920., 1200.),
            (body.w, body.h),
            None,
        );
        assert_eq!(panel.y + rect.y, Frame::DEFAULT.top - 2.);
    }
    #[test]
    fn revealing_joined_art_rebakes_the_growing_contour_without_moving_content() {
        let colors = colors();
        let chrome = Chrome::new(Attachment::Attached(Edge::Top), &colors).unwrap();
        let mut scene = crate::sound::fallback(colors.get("surface").unwrap());
        let motion = scene.motion.as_mut().unwrap();
        // A panel that keeps the frame's joined art (the launcher's; the others grow out of the frame, S3).
        motion.id = "joined-art".into();
        motion.reveal = true;
        motion.edge = Edge::Top;
        chrome.decorate(&mut scene).unwrap();
        let full_body = body(&scene);
        let art = scene.motion.as_ref().unwrap().art.as_ref().unwrap();
        let contour = art.contour.as_ref().expect("exact compositor contour");
        assert!(contour.valid());
        assert_eq!(
            contour.static_rects.len(),
            Frame::DEFAULT.material((1920., 1200.)).len()
        );
        assert_eq!(contour.animated_from.w, contour.animated_to.w);
        assert_eq!(contour.animated_from.h, 0.);
        assert_eq!(contour.animated_to.w, full_body.w);
        assert_eq!(contour.animated_to.h, full_body.h);
        assert_eq!(contour.content_clip_from.h, 4096.);
        assert_eq!(contour.content_clip_to.h, 4096. + full_body.h);
        assert_eq!(contour.square_edges, 0b1111);
        assert!(contour.rim.is_some());
        assert!(contour.shadow.is_none());
        // The compositor samples geometry from the same shared eased progress used by
        // `Scene::reveal`; checking intermediate sizes catches endpoint/origin mistakes.
        for progress in [0., 0.25, 0.5, 0.75, 1.] {
            let height = contour.animated_from.h
                + (contour.animated_to.h - contour.animated_from.h) * progress;
            assert_eq!(height, full_body.h * progress);
            let clip_height = contour.content_clip_from.h
                + (contour.content_clip_to.h - contour.content_clip_from.h) * progress;
            assert_eq!(clip_height, 4096. + full_body.h * progress);
        }
        let index = art.index;
        let (full_rect, full_svg) = match &scene.primitives[index] {
            bead::render::Primitive::Image { rect, path, .. } => {
                (*rect, scene.asset_data[path].clone())
            }
            _ => panic!("frame artwork must be an image"),
        };
        let mut cache = bead::render::tree::TreeCache::default();
        cache.prepare(&scene, 1.).unwrap();
        scene
            .prepared
            .insert(1_f32.to_bits(), cache.frame.clone().unwrap());
        let origin = Frame::default().positioner(Attachment::Attached(Edge::Top));
        let before = origin(&scene, None, (1920, 1200));
        for progress in [0.5, 0.25, 0.75] {
            scene.reveal(progress);
            cache.prepare(&scene, 1.).unwrap();
            let frame = cache.frame.as_ref().unwrap();
            let item = &frame.items[index];
            // B0117: the growing edge is a pre-rasterised band slid over the open-state art (the art is
            // clipped above it); compose the frame the way the presenter does and look at its pixels.
            let canvas_rect = bead::render::tree::rect(&item.primitive);
            let (canvas_w, canvas_h) = (canvas_rect.w as u32, canvas_rect.h as u32);
            let mut canvas = vec![0u8; (canvas_w * canvas_h * 4) as usize];
            bead::render::tree::paint(
                frame,
                (-canvas_rect.x, -canvas_rect.y),
                bead::render::ShmTarget {
                    bytes: &mut canvas,
                    width: canvas_w,
                    height: canvas_h,
                    scale: 1.,
                    format: bead::render::PixelFormat::Rgba,
                },
                bead::render::Damage::full(canvas_w, canvas_h),
            )
            .unwrap();
            let alpha = |x: u32, y: u32| canvas[((y * canvas_w + x) * 4 + 3) as usize];
            let bottom = (2. + full_body.h * progress).round() as u32;
            assert!(alpha((32. + full_body.w / 2.) as u32, bottom - 2) > 0);
            assert_eq!(alpha(33, bottom - 2), 0, "growing corner stays rounded");
            assert_eq!(alpha((32. + full_body.w / 2.) as u32, bottom + 2), 0);
            if progress == 0.25 && item.clip.is_none() {
                // Reference is the same contour in the former full-height SVG
                // viewport. Cropping must preserve every rasterized pixel at 1.5.
                let mut reference = scene.clone();
                let bead::render::Primitive::Image { rect, path, .. } =
                    &mut reference.primitives[index]
                else {
                    panic!("image")
                };
                *rect = full_rect;
                let prefix = std::str::from_utf8(&full_svg)
                    .unwrap()
                    .split_once('>')
                    .unwrap()
                    .0;
                let dynamic = std::str::from_utf8(&scene.asset_data[path])
                    .unwrap()
                    .split_once('>')
                    .unwrap()
                    .1;
                reference.asset_data.insert(
                    path.clone(),
                    Arc::from(format!("{prefix}>{dynamic}").into_bytes()),
                );
                let mut full_cache = bead::render::tree::TreeCache::default();
                let mut cropped_cache = bead::render::tree::TreeCache::default();
                full_cache.prepare(&reference, 1.5).unwrap();
                cropped_cache.prepare(&scene, 1.5).unwrap();
                let full = &full_cache.frame.as_ref().unwrap().items[index]
                    .raster
                    .as_ref()
                    .unwrap()
                    .pixels;
                let cropped = &cropped_cache.frame.as_ref().unwrap().items[index]
                    .raster
                    .as_ref()
                    .unwrap()
                    .pixels;
                assert!(cropped.height() < full.height());
                assert_eq!(cropped.width(), full.width());
                assert_eq!(cropped.data(), &full.data()[..cropped.data().len()]);
                assert!(
                    full.data()[cropped.data().len()..]
                        .iter()
                        .all(|byte| *byte == 0)
                );
            }
            assert_eq!(body(&scene), full_body);
            assert_eq!(origin(&scene, None, (1920, 1200)), before);
            assert_eq!(
                scene.asset_data.len(),
                2,
                "only open art and the current reveal asset survive"
            );
        }
        scene.reveal(1.);
        assert_eq!(
            scene.asset_data.len(),
            1,
            "settled art drops the transient payload"
        );
        cache.prepare(&scene, 1.).unwrap();
        assert_eq!(
            cache.frame.as_ref().unwrap().key,
            scene.prepared[&1_f32.to_bits()].key
        );
    }
    #[test]
    fn frame_tiles_stay_small_and_panel_redecoration_keeps_one_asset() {
        let colors = colors();
        let chrome = Chrome::new(Attachment::Popout, &colors).unwrap();
        let mut scene = crate::sound::fallback(colors.get("surface").unwrap());
        chrome.decorate(&mut scene).unwrap();
        let first = body(&scene);
        for _ in 0..20 {
            chrome.decorate(&mut scene).unwrap();
        }
        assert_eq!((body(&scene).w, body(&scene).h), (first.w, first.h));
        assert_eq!(
            scene.asset_data.len(),
            1,
            "No historical contour payloads retained"
        );
        let mut cache = bead::render::tree::TreeCache::default();
        cache.prepare(&scene, 1.5).unwrap();
        let builds = cache.builds;
        let position = Frame::default().positioner(Attachment::Popout);
        let origin = position(&scene, None, (1920, 1200));
        let factory = Chrome::new(Attachment::Popout, &colors)
            .unwrap()
            .decorations();
        let static_tiles = factory(
            (1920, 1200),
            true,
            Some(bead::wayland::DecorationPanel {
                scene: &scene,
                origin,
            }),
        )
        .unwrap();
        for offset in [1., 4., 8., 16.] {
            let mut moving = scene.clone();
            moving.offset.1 += offset;
            moving.opacity = 0.75;
            cache.prepare(&moving, 1.5).unwrap();
            assert_eq!(
                cache.builds, builds,
                "Transform/opacity must reuse the baked contour"
            );
            assert_eq!(
                position(&moving, None, (1920, 1200)),
                origin,
                "Animation must not move the layer's attachment"
            );
            let tiles = factory(
                (1920, 1200),
                true,
                Some(bead::wayland::DecorationPanel {
                    scene: &moving,
                    origin,
                }),
            )
            .unwrap();
            assert!(
                tiles.iter().zip(&static_tiles).all(|(a, b)| a.svg == b.svg),
                "Transform/opacity must not invalidate static frame geometry"
            );
        }
        let factory = Chrome::new(Attachment::Attached(Edge::Top), &colors)
            .unwrap()
            .decorations();
        let tiles = factory((1920, 1200), false, None).unwrap();
        assert_eq!(tiles.len(), 8);
        let bytes: usize = tiles
            .iter()
            .map(|t| (t.rect.w * 1.5).ceil() as usize * (t.rect.h * 1.5).ceil() as usize * 4)
            .sum();
        assert_eq!(bytes, 542592);
        assert!(
            bytes < 600 * 1024,
            "Never allocate an output-sized frame raster"
        );
        assert!(tiles.iter().all(|t| t.svg.len() < 16384));
        assert!(
            tiles
                .iter()
                .all(|t| String::from_utf8_lossy(&t.svg).contains("stroke-opacity=\"0.16\""))
        );
        let active = factory((1920, 1200), true, None).unwrap();
        assert!(
            active
                .iter()
                .all(|t| String::from_utf8_lossy(&t.svg).contains("stroke-opacity=\"0.25\""))
        );
    }
    fn settings() -> FrameSettings {
        FrameSettings {
            width: 10.,
            rounding: 25.,
            left: true,
            right: true,
            bottom: true,
            top: true,
            bar: true,
            border: true,
        }
    }
    fn rects(frame: Frame, size: (u32, u32)) -> Vec<(f32, f32, f32, f32)> {
        let chrome = Chrome::new(Attachment::Attached(Edge::Top), &colors()).unwrap();
        chrome
            .tiles(frame, size, false, None)
            .unwrap()
            .iter()
            .map(|t| (t.rect.x, t.rect.y, t.rect.w, t.rect.h))
            .collect()
    }

    #[test]
    fn settings_build_the_nacre_frame() {
        assert_eq!(Frame::from_settings(&settings()), Frame::DEFAULT);
        let wide = FrameSettings {
            width: 14.,
            rounding: 30.,
            left: false,
            bottom: false,
            ..settings()
        };
        let frame = Frame::from_settings(&wide);
        assert_eq!(
            (
                frame.left,
                frame.right,
                frame.bottom,
                frame.top,
                frame.rounding
            ),
            (0., 14., 0., 54., 30.)
        );
        // No bar: the header is only the top edge; no top edge either: nothing.
        let bar_off = FrameSettings {
            bar: false,
            ..settings()
        };
        assert_eq!(Frame::from_settings(&bar_off).top, 10.);
        let bare = FrameSettings {
            bar: false,
            top: false,
            ..settings()
        };
        assert_eq!(Frame::from_settings(&bare).top, 0.);
        // Nonsense widths never go negative.
        let negative = FrameSettings {
            width: -5.,
            rounding: -1.,
            ..settings()
        };
        let frame = Frame::from_settings(&negative);
        assert_eq!((frame.left, frame.top, frame.rounding), (0., 40., 0.));
    }

    #[test]
    fn tiles_follow_the_frame_the_way_the_default_crops_do() {
        // Default crops, exactly as before the frame became configurable.
        assert_eq!(
            rects(Frame::DEFAULT, (1920, 1200)),
            [
                (0., 52., 12., 1136.),
                (1908., 52., 12., 1136.),
                (0., 1188., 1920., 12.),
                (0., 48., 1920., 4.),
                (12., 52., 24., 24.),
                (1884., 52., 24., 24.),
                (12., 1164., 24., 24.),
                (1884., 1164., 24., 24.),
            ]
        );
        // A wider frame moves every crop with it.
        let wide = Frame {
            left: 14.,
            right: 14.,
            bottom: 14.,
            top: 54.,
            rounding: 25.,
            bordered: true,
        };
        let tiles = rects(wide, (1920, 1200));
        assert_eq!(tiles[0], (0., 56., 16., 1200. - 56. - 16.));
        assert_eq!(tiles[3], (0., 52., 1920., 4.));
        assert_eq!(tiles[4], (16., 56., 24., 24.));
        // A side that is off has neither its strip nor the corners that join it.
        let no_left = Frame {
            left: 0.,
            ..Frame::DEFAULT
        };
        let tiles = rects(no_left, (1920, 1200));
        assert_eq!(tiles.len(), 5, "{tiles:?}");
        assert!(tiles.iter().all(|t| t.0 != 0. || t.2 == 1920.));
        // Only the header: one band, no corners.
        let top_only = Frame {
            left: 0.,
            right: 0.,
            bottom: 0.,
            ..Frame::DEFAULT
        };
        assert_eq!(rects(top_only, (1920, 1200)), [(0., 48., 1920., 4.)]);
        // No frame at all: nothing to draw.
        let none = Frame {
            left: 0.,
            right: 0.,
            bottom: 0.,
            top: 0.,
            rounding: 25.,
            bordered: true,
        };
        assert!(rects(none, (1920, 1200)).is_empty());
    }

    #[test]
    fn rounding_is_bounded_by_the_opening_and_zero_makes_square_joins() {
        let frame = Frame::DEFAULT;
        assert_eq!(frame.radius((1920., 1200.)), 25.);
        // A 50 px opening can only round by 25; a 30 px one by 15.
        assert_eq!(frame.radius((70., 1200.)), 25.);
        assert_eq!(frame.radius((50., 1200.)), 15.);
        assert_eq!(frame.radius((1920., 90.)), 15.);
        assert_eq!(frame.radius((10., 10.)), 0.);
        let square = Frame {
            rounding: 0.,
            ..Frame::DEFAULT
        };
        assert_eq!(rects(square, (1920, 1200)).len(), 4, "no corner tiles at 0");
    }

    #[test]
    fn frame_tiles_stay_inside_the_memory_budget_for_any_width() {
        let chrome = Chrome::new(Attachment::Attached(Edge::Top), &colors()).unwrap();
        for width in [0., 1., 10., 24., 30.] {
            let frame = Frame::from_settings(&FrameSettings {
                width,
                ..settings()
            });
            let tiles = chrome.tiles(frame, (2560, 1440), true, None).unwrap();
            let bytes: usize = tiles
                .iter()
                .map(|t| (t.rect.w * 1.5).ceil() as usize * (t.rect.h * 1.5).ceil() as usize * 4)
                .sum();
            assert!(bytes < 2 * 1024 * 1024, "{width}: {bytes}");
            assert!(tiles.len() <= 8);
        }
    }

    #[test]
    fn a_panel_over_the_whole_opening_leaves_the_frame_tiles_as_they_are() {
        let chrome = Chrome::new(Attachment::SceneEdge(Edge::Bottom), &colors()).unwrap();
        let frame = Frame::DEFAULT;
        let (w, h) = (1920u32, 1200u32);
        let mut scene = crate::sound::fallback([0; 4]);
        scene.primitives = vec![bead::render::Primitive::Rounded {
            radial: None,
            rect: Rect::new(0., 0., w as f32 - 20., h as f32 - 60.),
            radius: 0.,
            fill: [0; 4],
            border: Some(([0; 4], 1.)),
        }];
        scene.bounds = Rect::new(0., 0., w as f32 - 20., h as f32 - 60.);
        let svgs = |panel| {
            chrome
                .tiles(frame, (w, h), false, panel)
                .unwrap()
                .into_iter()
                .map(|tile| tile.svg)
                .collect::<Vec<_>>()
        };
        let over = bead::wayland::DecorationPanel {
            scene: &scene,
            origin: (10, 50),
        };
        assert_eq!(
            svgs(Some(over)),
            svgs(None),
            "Strand keeps the frame's corners"
        );
    }

    #[test]
    fn nacre_attachment_and_corner_threshold_match_the_published_rules() {
        assert_eq!(
            attached(Edge::Top, (1900., 1140.), (1100., 590.), 0.),
            (400., 0.)
        );
        assert_eq!(
            attached(Edge::Right, (1900., 1140.), (400., 286.), 120.),
            (1380., 427.)
        );
        assert_eq!(
            attached(Edge::Bottom, (1900., 1140.), (1100., 590.), 0.),
            (400., 550.)
        );
        assert_eq!(
            attached(Edge::Left, (200., 100.), (400., 286.), 0.),
            (0., 0.)
        );
        assert_eq!(popout(10., 1900., 960., 310., 310., 25.), (795., false));
        assert_eq!(popout(10., 1900., 1729., 310., 310., 25.), (1564., false));
        // Already docked at the rounding threshold, before ordinary clamping.
        assert_eq!(popout(10., 1900., 1730., 310., 310., 25.), (1590., true));
        assert_eq!(popout(10., 1900., 0., 310., 310., 25.), (25., false));
    }
    #[test]
    fn visible_body_is_flush_even_with_a_thirty_two_pixel_surface_inset() {
        let scene = crate::sound::fallback([20, 20, 20, 255]);
        let position = Frame::default().positioner(Attachment::Attached(Edge::Right));
        assert_eq!(position(&scene, None, (1920, 1200)), (1478, 445));
        let mut scene = scene;
        scene.primitives = vec![bead::render::Primitive::Rounded {
            radial: None,
            rect: Rect::new(0., 0., 310., 222.),
            radius: 16.,
            fill: [0; 4],
            border: None,
        }];
        let position = Frame::default().positioner(Attachment::Popout);
        assert_eq!(position(&scene, Some(1890.), (1920, 1200)), (1568, 18));
        // Body is y=18+32=50, touching the header rather than floating at102.
    }

    #[test]
    fn control_center_body_joins_top_frame_at_right_inset() {
        let frame = Frame::default();
        assert_eq!(
            frame.panel(
                Attachment::ControlCenter,
                (1920., 1200.),
                (400., 286.),
                None,
            ),
            Rect::new(1510., 50., 400., 286.)
        );
        let scene = crate::sound::fallback([20, 20, 20, 255]);
        let position = frame.positioner(Attachment::ControlCenter);
        assert_eq!(position(&scene, None, (1920, 1200)), (1478, 18));
    }
    #[test]
    fn panel_film_keeps_lip_art_visible_without_cutting_the_body() {
        use bead::render::{PixelFormat, ShmTarget, svg_into};
        let cuts = crate::contour::geometry(
            20.,
            20.,
            &[Rect::new(0., 5., 4., 10.), Rect::new(0., 7., 4., 4.)],
            0.,
        )
        .unwrap()
        .body;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><path d="M0 0H20V20H0Z{cuts}" fill="red" fill-rule="evenodd"/></svg>"#
        );
        let mut pixels = vec![0; 20 * 20 * 4];
        svg_into(
            svg.as_bytes(),
            ShmTarget {
                bytes: &mut pixels,
                width: 20,
                height: 20,
                scale: 1.,
                format: PixelFormat::Rgba,
            },
        )
        .unwrap();
        assert_eq!(pixels[(10 * 20 + 1) * 4 + 3], 0);
        assert_eq!(pixels[(10 * 20 + 10) * 4 + 3], 255);
        assert_eq!(pixels[(2 * 20 + 1) * 4 + 3], 255);
    }
}
