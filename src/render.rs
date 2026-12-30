//! World rendering: tiles, structures, enemies, placement ghost and the
//! flow-field debug overlay. All tile<->pixel math goes through `View`.

use macroquad::prelude::*;
use oxidation_sim::{EnemyKind, Grid, IVec2, Side, StructureKind, Terrain, Vec2 as SVec2};

use crate::{App, Cam, PaletteEntry, TouchVerb};

// --- palette ---------------------------------------------------------------

const METAL: Color = Color::new(0.30, 0.33, 0.37, 1.0);
const RUST: Color = Color::new(0.72, 0.25, 0.05, 1.0);
const ROCK: Color = Color::new(0.15, 0.16, 0.20, 1.0);
const ROCK_RUST: Color = Color::new(0.35, 0.18, 0.10, 1.0);
const GRID_LINE: Color = Color::new(0.0, 0.0, 0.0, 0.18);
const SPAWN_TINT: Color = Color::new(0.9, 0.15, 0.10, 0.16);
/// Brighter edge highlight in attacker mode — these are the deploy zones.
const SPAWN_TINT_ATTACKER: Color = Color::new(0.9, 0.15, 0.10, 0.40);
const CORE_TINT: Color = Color::new(1.0, 0.85, 0.30, 0.12);
const FLOW: Color = Color::new(0.9, 0.9, 0.95, 0.45);
pub(crate) const INK: Color = Color::new(0.06, 0.06, 0.09, 1.0);

pub(crate) fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub(crate) fn structure_color(kind: StructureKind) -> Color {
    match kind {
        StructureKind::Wall => Color::new(0.45, 0.55, 0.72, 1.0), // gray-blue
        StructureKind::Turret => Color::new(0.62, 0.66, 0.72, 1.0), // steel
        StructureKind::Scrubber => Color::new(0.20, 0.80, 0.85, 1.0), // cyan
        StructureKind::Extractor => Color::new(0.66, 0.85, 0.25, 1.0), // yellow-green
        StructureKind::Galvanizer => Color::new(0.30, 0.45, 0.95, 1.0), // blue
        StructureKind::Anode => Color::new(0.70, 0.42, 0.90, 1.0), // purple
        StructureKind::Electrolysis => Color::new(0.95, 0.90, 0.45, 1.0), // electric yellow
        StructureKind::Core => Color::new(0.95, 0.80, 0.25, 1.0), // gold
    }
}

fn kind_letter(kind: StructureKind) -> &'static str {
    match kind {
        StructureKind::Wall => "W",
        StructureKind::Turret => "T",
        StructureKind::Scrubber => "S",
        StructureKind::Extractor => "E",
        StructureKind::Galvanizer => "G",
        StructureKind::Anode => "A",
        StructureKind::Electrolysis => "L",
        StructureKind::Core => "C",
    }
}

pub(crate) fn enemy_color(kind: EnemyKind) -> Color {
    match kind {
        EnemyKind::Mite => Color::new(0.72, 0.36, 0.12, 1.0), // orange-brown
        EnemyKind::Sludge => Color::new(0.45, 0.18, 0.07, 1.0), // dark rust
        EnemyKind::Bloom => Color::new(0.90, 0.45, 0.60, 1.0), // pinkish
        EnemyKind::Cloud => Color::new(0.60, 0.60, 0.65, 0.6), // translucent gray
        EnemyKind::IronEater => Color::new(0.14, 0.11, 0.11, 1.0), // near-black
    }
}

// --- view transform ----------------------------------------------------------

/// Screen-space layout for the map. Rebuilt every frame from the current
/// window size. Landscape: map fills the left ~75%, sidebar takes the rest.
/// Portrait: map fills the full width, a bottom panel takes `panel_h`.
/// `cam` (pinch zoom + drag pan) is applied on top of the fit-to-region
/// layout and normalized back so it can't drift off the map.
#[derive(Clone, Copy)]
pub struct View {
    pub tile_px: f32,
    /// Pixel position of tile-space (0, 0).
    pub origin: Vec2,
    /// Map size in pixels.
    pub map_px: Vec2,
    /// Right edge of the map region; clicks past this are UI, not world
    /// (== screen width in portrait — there is no right sidebar).
    pub sidebar_x: f32,
    /// Bottom edge of the map region; clicks past this are UI, not world
    /// (== screen height in landscape — there is no bottom panel).
    pub panel_y: f32,
    /// True in portrait layout (bottom panel instead of a sidebar).
    pub portrait: bool,
    /// Fit-to-region tile size / origin, before the camera. Gesture math
    /// needs the un-zoomed base.
    pub fit_tile: f32,
    pub fit_origin: Vec2,
}

impl View {
    /// Base layout without the camera: (fit tile size, fit origin, region
    /// right edge, region bottom edge, portrait). `panel_h` is the height
    /// of the portrait bottom panel (ignored in landscape).
    fn fit(g: &Grid, panel_h: f32) -> (f32, Vec2, f32, f32, bool) {
        let sw = screen_width();
        let sh = screen_height();
        let portrait = sh > sw;
        let (rw, rh) = if portrait {
            // The map gets the whole width; keep at least 45% of the height
            // on very short screens.
            (sw, (sh - panel_h).max(sh * 0.45))
        } else {
            // On narrow landscape windows the sidebar needs a bigger share
            // or its text doesn't fit; wide screens keep the 75/25 split.
            (sw * if sw < 700.0 { 0.55 } else { 0.75 }, sh)
        };
        let tile_px = (rw / g.width as f32).min(rh / g.height as f32);
        let map_px = vec2(g.width as f32 * tile_px, g.height as f32 * tile_px);
        let origin = vec2((rw - map_px.x) * 0.5, (rh - map_px.y) * 0.5);
        (tile_px, origin, rw, rh, portrait)
    }

    pub fn new(g: &Grid, cam: &mut Cam, panel_h: f32) -> View {
        let (fit_tile, fit_origin, sidebar_x, panel_y, portrait) = Self::fit(g, panel_h);
        let zoom = cam.zoom.clamp(1.0, 6.0);
        let tile_px = fit_tile * zoom;
        let map_px = vec2(g.width as f32 * tile_px, g.height as f32 * tile_px);
        // Keep the map covering its region (or centered when it is smaller
        // than the region on an axis, e.g. height at zoom 1 in portrait).
        let clamp_axis = |o: f32, map: f32, region: f32| {
            if map <= region {
                (region - map) * 0.5
            } else {
                o.clamp(region - map, 0.0)
            }
        };
        let origin = vec2(
            clamp_axis(fit_origin.x + cam.pan.x, map_px.x, sidebar_x),
            clamp_axis(fit_origin.y + cam.pan.y, map_px.y, panel_y),
        );
        // Write the normalized camera back so gesture math never drifts.
        cam.zoom = zoom;
        cam.pan = origin - fit_origin;
        View {
            tile_px,
            origin,
            map_px,
            sidebar_x,
            panel_y,
            portrait,
            fit_tile,
            fit_origin,
        }
    }

    /// True for pixels over the sidebar / bottom panel rather than the map.
    pub fn in_ui(&self, p: Vec2) -> bool {
        p.x >= self.sidebar_x || p.y >= self.panel_y
    }

    /// Tile-space world coords -> pixel position.
    pub fn world_to_px(&self, w: SVec2) -> Vec2 {
        self.origin + vec2(w.x, w.y) * self.tile_px
    }

    /// Pixel position -> tile-space world coords (the inverse of
    /// `world_to_px`), for pinch-zoom anchoring.
    pub fn px_to_world(&self, p: Vec2) -> Vec2 {
        (p - self.origin) / self.tile_px
    }

    pub fn tile_center(&self, t: IVec2) -> Vec2 {
        self.world_to_px(t.center())
    }

    /// Pixel position -> tile (may be out of bounds; check `Grid::contains`).
    pub fn px_to_tile(&self, p: Vec2) -> IVec2 {
        let l = self.px_to_world(p);
        IVec2::new(l.x.floor() as i32, l.y.floor() as i32)
    }

    fn tile_origin(&self, t: IVec2) -> Vec2 {
        self.origin + vec2(t.x as f32, t.y as f32) * self.tile_px
    }
}

// --- pieces ------------------------------------------------------------------

fn draw_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    let r = r.min(w * 0.5).min(h * 0.5);
    draw_rectangle(x + r, y, w - 2.0 * r, h, c);
    draw_rectangle(x, y + r, w, h - 2.0 * r, c);
    for (cx, cy) in [
        (x + r, y + r),
        (x + w - r, y + r),
        (x + r, y + h - r),
        (x + w - r, y + h - r),
    ] {
        draw_circle(cx, cy, r, c);
    }
}

fn draw_tiles(g: &Grid, v: &View, attacker: bool) {
    let tp = v.tile_px;
    let spawn_tint = if attacker {
        SPAWN_TINT_ATTACKER
    } else {
        SPAWN_TINT
    };
    for y in 0..g.height {
        for x in 0..g.width {
            let i = g.idx(IVec2::new(x, y));
            let c = match g.terrain[i] {
                Terrain::Floor => lerp_color(METAL, RUST, g.corrosion[i]),
                Terrain::Rock => lerp_color(ROCK, ROCK_RUST, g.corrosion[i]),
            };
            let p = v.tile_origin(IVec2::new(x, y));
            draw_rectangle(p.x, p.y, tp, tp, c);
        }
    }
    for &t in &g.spawn_tiles {
        let p = v.tile_origin(t);
        draw_rectangle(p.x, p.y, tp, tp, spawn_tint);
    }
    let cp = v.tile_origin(g.core_tile);
    draw_rectangle(cp.x, cp.y, tp, tp, CORE_TINT);
    draw_rectangle_lines(
        cp.x,
        cp.y,
        tp,
        tp,
        2.0,
        structure_color(StructureKind::Core),
    );
    // Faint grid lines (two strokes, not per-tile rects).
    let w = g.width as f32 * tp;
    let h = g.height as f32 * tp;
    for x in 0..=g.width {
        let px = v.origin.x + x as f32 * tp;
        draw_line(px, v.origin.y, px, v.origin.y + h, 1.0, GRID_LINE);
    }
    for y in 0..=g.height {
        let py = v.origin.y + y as f32 * tp;
        draw_line(v.origin.x, py, v.origin.x + w, py, 1.0, GRID_LINE);
    }
}

fn draw_structures(g: &Grid, v: &View) {
    let tp = v.tile_px;
    let pad = tp * 0.1;
    for y in 0..g.height {
        for x in 0..g.width {
            let i = g.idx(IVec2::new(x, y));
            let Some(s) = &g.structures[i] else { continue };
            let p = v.tile_origin(IVec2::new(x, y));
            let c = lerp_color(structure_color(s.kind), RUST, g.corrosion[i] * 0.5);
            draw_rounded_rect(
                p.x + pad,
                p.y + pad,
                tp - 2.0 * pad,
                tp - 2.0 * pad,
                tp * 0.18,
                c,
            );
            // Kind initial.
            let letter = kind_letter(s.kind);
            let fs = (tp * 0.55).max(8.0);
            let d = measure_text(letter, None, fs as u16, 1.0);
            draw_text(
                letter,
                p.x + tp * 0.5 - d.width * 0.5,
                p.y + tp * 0.5 + d.height * 0.5,
                fs,
                INK,
            );
            // Upgrade level pips along the top edge.
            if s.level > 1 {
                let n = (s.level - 1) as f32;
                for lvl in 0..(s.level - 1) {
                    let dx = (lvl as f32 - (n - 1.0) * 0.5) * tp * 0.16;
                    draw_circle(
                        p.x + tp * 0.5 + dx,
                        p.y + pad * 1.8,
                        (tp * 0.05).max(1.5),
                        Color::new(1.0, 0.8, 0.2, 1.0),
                    );
                }
            }
            // Thin hp bar at the tile's foot when damaged.
            if s.hp < s.max_hp {
                let w = tp - 2.0 * pad;
                let r = (s.hp / s.max_hp).clamp(0.0, 1.0);
                let by = p.y + tp - pad * 0.75;
                draw_rectangle(p.x + pad, by, w, 2.5, INK);
                draw_rectangle(p.x + pad, by, w * r, 2.5, lerp_color(RED, GREEN, r));
            }
            // Critically damaged structures pulse red — at phone tile
            // sizes the hp bar alone is invisible until it's too late.
            if s.hp < s.max_hp * 0.35 && s.hp > 0.0 {
                let pulse = 0.45 + 0.4 * (get_time() * 5.0).sin() as f32;
                draw_rectangle_lines(
                    p.x,
                    p.y,
                    tp,
                    tp,
                    (tp * 0.12).max(1.5),
                    Color::new(1.0, 0.15, 0.1, pulse),
                );
            }
        }
    }
}

fn draw_enemies(app: &App, v: &View, alpha: f32) {
    let e = app.sim.enemies();
    for i in 0..e.len() {
        let pos = e.prev_pos[i] + (e.pos[i] - e.prev_pos[i]) * alpha;
        let c = v.world_to_px(pos);
        let kind = e.kind[i];
        let def = app.sim.content().enemy(kind);
        let r = (def.size * v.tile_px * 0.5).max(2.0);
        let body = enemy_color(kind);
        match kind {
            EnemyKind::Sludge => {
                draw_circle(c.x, c.y, r, body);
                draw_circle(c.x, c.y, r * 0.55, Color::new(0.55, 0.24, 0.09, 1.0));
            }
            EnemyKind::Bloom => {
                draw_circle(c.x, c.y, r, body);
                draw_circle(c.x, c.y, r * 0.45, Color::new(0.98, 0.70, 0.78, 1.0));
            }
            EnemyKind::IronEater => {
                draw_circle(c.x, c.y, r, body);
                draw_circle_lines(c.x, c.y, r, 2.5, RUST);
            }
            _ => draw_circle(c.x, c.y, r, body),
        }
        // Facing tick.
        let d = e.dir[i];
        if d.length() > 1e-3 {
            draw_line(
                c.x,
                c.y,
                c.x + d.x * r * 0.9,
                c.y + d.y * r * 0.9,
                1.5,
                Color::new(0.0, 0.0, 0.0, 0.5),
            );
        }
        // hp bar on bigger enemies.
        if e.hp[i] < e.max_hp[i] && def.size >= 0.5 {
            let frac = (e.hp[i] / e.max_hp[i]).clamp(0.0, 1.0);
            let w = r * 2.0;
            let y = c.y - r - 6.0;
            draw_rectangle(c.x - w * 0.5, y, w, 3.0, INK);
            draw_rectangle(
                c.x - w * 0.5,
                y,
                w * frac,
                3.0,
                lerp_color(RED, GREEN, frac),
            );
        }
    }
}

fn draw_flow(g: &Grid, v: &View) {
    let tp = v.tile_px;
    for y in 0..g.height {
        for x in 0..g.width {
            let t = IVec2::new(x, y);
            let d = g.flow[g.idx(t)];
            if d == IVec2::ZERO {
                continue;
            }
            let c = v.tile_center(t);
            let dv = vec2(d.x as f32, d.y as f32);
            let tip = c + dv * tp * 0.32;
            draw_line(
                c.x - dv.x * tp * 0.15,
                c.y - dv.y * tp * 0.15,
                tip.x,
                tip.y,
                1.5,
                FLOW,
            );
            draw_circle(tip.x, tip.y, 1.8, FLOW);
        }
    }
}

/// Defender ghost: green/red tile by `can_place`, structure preview and a
/// ring for range / cleaning radius.
fn draw_build_ghost(app: &App, v: &View, kind: StructureKind, tile: IVec2) {
    let ok = app.sim.can_place(kind, tile).is_ok();
    let tint = if ok {
        Color::new(0.2, 0.9, 0.3, 0.28)
    } else {
        Color::new(0.95, 0.2, 0.15, 0.28)
    };
    let p = v.tile_origin(tile);
    let tp = v.tile_px;
    draw_rectangle(p.x, p.y, tp, tp, tint);
    let mut sc = structure_color(kind);
    sc.a = 0.55;
    draw_rounded_rect(
        p.x + tp * 0.1,
        p.y + tp * 0.1,
        tp * 0.8,
        tp * 0.8,
        tp * 0.18,
        sc,
    );
    // Range / cleaning-radius ring.
    let def = app.sim.content().structure(kind);
    let radius = def.range.max(def.clean_radius);
    if radius > 0.0 {
        let c = v.tile_center(tile);
        draw_circle_lines(c.x, c.y, radius * tp, 1.5, Color::new(1.0, 1.0, 1.0, 0.35));
    }
}

/// Attacker ghost: squad-body preview + ring, only over spawn (edge) tiles.
fn draw_squad_ghost(app: &App, v: &View, kind: EnemyKind, tile: IVec2) {
    if !app.sim.grid().spawn_tiles.contains(&tile) {
        return;
    }
    let c = v.tile_center(tile);
    let def = app.sim.content().enemy(kind);
    let r = (def.size * v.tile_px * 0.5).max(2.0);
    let mut body = enemy_color(kind);
    body.a = 0.55;
    draw_circle(c.x, c.y, r.max(v.tile_px * 0.3), body);
    let ring = if app.sim.can_spawn(kind) {
        Color::new(0.9, 0.35, 0.10, 0.9)
    } else {
        Color::new(0.95, 0.1, 0.1, 0.9)
    };
    draw_circle_lines(c.x, c.y, v.tile_px * 0.45, 2.0, ring);
}

/// Demolish/repair/upgrade aim: tint the tile by whether the verb would
/// actually do anything there — the same green/red honesty the build
/// ghost has.
fn draw_verb_ghost(app: &App, v: &View, tile: IVec2, verb: TouchVerb) {
    let s = app.sim.grid().structure(tile);
    let (ok, edge) = match verb {
        TouchVerb::Demolish => (s.is_some(), Color::new(0.95, 0.25, 0.15, 1.0)),
        TouchVerb::Repair => (
            s.is_some_and(|s| s.hp < s.max_hp),
            Color::new(0.3, 0.85, 0.9, 1.0),
        ),
        TouchVerb::Upgrade => (
            app.sim
                .upgrade_cost(tile)
                .is_some_and(|c| c <= app.sim.scrap()),
            Color::new(0.9, 0.75, 0.3, 1.0),
        ),
        TouchVerb::Place => return,
    };
    let p = v.tile_origin(tile);
    let tp = v.tile_px;
    let mut fill = edge;
    fill.a = if ok { 0.30 } else { 0.08 };
    draw_rectangle(p.x, p.y, tp, tp, fill);
    let mut line = edge;
    line.a = if ok { 0.9 } else { 0.3 };
    draw_rectangle_lines(p.x, p.y, tp, tp, (tp * 0.12).max(1.5), line);
}

fn draw_ghost(app: &App, v: &View) {
    // A held finger aims the armed verb; on desktop the ghost tracks the
    // mouse cursor instead (skipped in touch UI, where the cursor is a
    // stale position).
    let p = app.aim.or_else(|| {
        if app.touch_ui {
            None
        } else {
            let (mx, my) = mouse_position();
            Some(vec2(mx, my))
        }
    });
    let Some(p) = p else { return };
    if v.in_ui(p) {
        return;
    }
    let tile = v.px_to_tile(p);
    if !app.sim.grid().contains(tile) {
        return;
    }
    match app.sim.side() {
        Side::Attacker => {
            if let Some(PaletteEntry::Squad(kind)) = app.selected {
                draw_squad_ghost(app, v, kind, tile);
            }
        }
        Side::Defender => match app.verb {
            TouchVerb::Place => {
                if let Some(PaletteEntry::Build(kind)) = app.selected {
                    draw_build_ghost(app, v, kind, tile);
                }
            }
            verb => draw_verb_ghost(app, v, tile, verb),
        },
    }
}

pub fn draw(app: &App, v: &View, alpha: f32) {
    let g = app.sim.grid();
    draw_tiles(g, v, app.sim.side() == Side::Attacker);
    draw_structures(g, v);
    if app.show_flow {
        draw_flow(g, v);
    }
    draw_enemies(app, v, alpha);
    draw_ghost(app, v);
}
