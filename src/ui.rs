//! HUD: right-hand sidebar (resources + palette), bottom phase banner,
//! end-of-run overlays, and the mode-select title screen.

use macroquad::prelude::*;
use oxidation_sim::{Phase, Side};

use crate::render::{enemy_color, lerp_color, structure_color, View, INK};
use crate::{App, PaletteEntry, TouchVerb};

const SIDEBAR_BG: Color = Color::new(0.08, 0.09, 0.11, 1.0);
const EDGE: Color = Color::new(0.25, 0.27, 0.32, 1.0);
const DIM: Color = Color::new(0.45, 0.47, 0.52, 1.0);
const SELECT_BG: Color = Color::new(0.9, 0.75, 0.3, 0.16);
const RUST_ORANGE: Color = Color::new(0.85, 0.4, 0.15, 1.0);

/// Palette row pitch - taller on touch so fingers hit reliably.
fn row_h(app: &App) -> f32 {
    if app.touch_ui {
        42.0
    } else {
        30.0
    }
}

fn bar(x: f32, y: f32, w: f32, h: f32, frac: f32, c: Color) {
    draw_rectangle(x, y, w, h, Color::new(0.02, 0.02, 0.03, 0.9));
    draw_rectangle(x, y, w * frac.clamp(0.0, 1.0), h, c);
    draw_rectangle_lines(x, y, w, h, 1.0, EDGE);
}

/// One palette row: color swatch, "[n] label" left, cost right-aligned.
/// `enabled` grays the row out (unaffordable / can't spawn).
fn palette_row(
    sw: f32,
    pad: f32,
    x: f32,
    w: f32,
    y: f32,
    fs: f32,
    selected: bool,
    enabled: bool,
    swatch: Color,
    label: &str,
    cost: u32,
) {
    if selected {
        draw_rectangle(x - 6.0, y - fs * 0.8, w + 12.0, fs + 6.0, SELECT_BG);
        draw_rectangle_lines(x - 6.0, y - fs * 0.8, w + 12.0, fs + 6.0, 1.0, GOLD);
    }
    draw_rectangle(x, y - 11.0, 12.0, 12.0, swatch);
    let fg = if enabled { WHITE } else { DIM };
    draw_text(label, x + 20.0, y, fs * 0.9, fg);
    let cost_s = format!("{cost}");
    let d = measure_text(&cost_s, None, fs as u16, 1.0);
    draw_text(&cost_s, sw - pad - d.width, y, fs * 0.9, fg);
}

fn draw_sidebar(app: &App, v: &View) {
    let sw = screen_width();
    let sh = screen_height();
    draw_rectangle(v.sidebar_x, 0.0, sw - v.sidebar_x, sh, SIDEBAR_BG);
    draw_line(v.sidebar_x, 0.0, v.sidebar_x, sh, 2.0, EDGE);

    let pad = 18.0;
    let x = v.sidebar_x + pad;
    let w = sw - v.sidebar_x - pad * 2.0;
    let fs = 20.0;
    let mut y = 44.0;

    draw_text("OXIDATION", x, y, 32.0, GOLD);
    y += 26.0;
    if app.sim.side() == Side::Attacker {
        draw_text("BE THE RUST", x, y, fs * 0.75, RUST_ORANGE);
        y += 12.0;
    }
    y += 24.0;

    // Resources differ per side.
    match app.sim.side() {
        Side::Defender => {
            draw_text(&format!("SCRAP    {}", app.sim.scrap()), x, y, fs, WHITE);
            y += 26.0;
            draw_text(&format!("WAVE     {}", app.sim.wave()), x, y, fs, WHITE);
            y += 26.0;
            draw_text(
                &format!("ENEMIES  {}", app.sim.enemies_remaining()),
                x,
                y,
                fs,
                WHITE,
            );
            y += 30.0;
        }
        Side::Attacker => {
            draw_text(&format!("CP       {}", app.sim.cp()), x, y, fs, GOLD);
            y += 26.0;
            draw_text(
                &format!("CORROSION {:.0}%", app.sim.corrosion_coverage() * 100.0),
                x,
                y,
                fs,
                WHITE,
            );
            y += 26.0;
            draw_text(
                &format!("ARMY     {}", app.sim.enemies_remaining()),
                x,
                y,
                fs,
                WHITE,
            );
            y += 30.0;
        }
    }

    // Core hp bar (defender protects it, attacker eats it).
    let (hp, max) = app.sim.core_hp();
    let frac = if max > 0.0 { hp / max } else { 0.0 };
    draw_text(
        &format!("CORE     {hp:.0}/{max:.0}"),
        x,
        y,
        fs * 0.85,
        WHITE,
    );
    y += 8.0;
    bar(x, y, w, 14.0, frac, lerp_color(RED, GOLD, frac));
    y += 34.0;

    draw_line(x, y, sw - pad, y, 1.0, EDGE);
    y += 26.0;

    // Palette: build menu on defense, squad roster on attack.
    match app.sim.side() {
        Side::Defender => {
            draw_text("BUILD", x, y, fs * 0.9, DIM);
            y += 26.0;
            let scrap = app.sim.scrap();
            for (i, &kind) in app.build_kinds.iter().enumerate() {
                let def = app.sim.content().structure(kind);
                palette_row(
                    sw,
                    pad,
                    x,
                    w,
                    y,
                    fs,
                    app.selected == Some(PaletteEntry::Build(kind)),
                    scrap >= def.cost,
                    structure_color(kind),
                    &format!("{}  {}", i + 1, def.name),
                    def.cost,
                );
                y += row_h(app);
            }
        }
        Side::Attacker => {
            draw_text("DEPLOY", x, y, fs * 0.9, DIM);
            y += 26.0;
            for (i, &kind) in app.squad_kinds.iter().enumerate() {
                let def = app.sim.content().enemy(kind);
                palette_row(
                    sw,
                    pad,
                    x,
                    w,
                    y,
                    fs,
                    app.selected == Some(PaletteEntry::Squad(kind)),
                    app.sim.can_spawn(kind),
                    enemy_color(kind),
                    &format!("{}  {}  x{}", i + 1, def.name, def.squad_count),
                    def.spawn_cost,
                );
                y += row_h(app);
            }
        }
    }

    // Next-wave preview (defender only), under the palette.
    if app.sim.side() == Side::Defender {
        y += 12.0;
        draw_text("NEXT WAVE", x, y, fs * 0.9, DIM);
        y += 24.0;
        let waves = &app.sim.content().waves;
        let upcoming = waves.get(app.sim.wave() as usize).or_else(|| waves.last());
        if let Some(w) = upcoming {
            for g in &w.groups {
                let name = &app.sim.content().enemy(g.kind).name;
                draw_text(&format!("{}× {}", g.count, name), x, y, fs * 0.8, DIM);
                y += 22.0;
            }
            if app.sim.wave() as usize >= waves.len() {
                draw_text("(endless, scaled)", x, y, fs * 0.7, DIM);
            }
        }
    }

    // Controls cheatsheet pinned near the bottom.
    let hints: &[&str] = if app.touch_ui {
        match app.sim.side() {
            Side::Defender => &[
                "tap a row to select, tap map to act",
                "verb bar: build / demol / repair / upgr",
                "WAVE starts the next wave",
            ],
            Side::Attacker => &[
                "tap a squad, tap a glowing edge tile",
                "verb bar: pause / speed / menu",
            ],
        }
    } else {
        match app.sim.side() {
            Side::Defender => &[
                "1-7 or click select   LMB place",
                "X demolish  R repair  E upgrade",
                "SPACE wave  P pause  G speed",
                "F flow  K swarm  Q menu",
            ],
            Side::Attacker => &[
                "1-5 or click select   LMB send squad",
                "deploy on glowing edge tiles",
                "P pause  G speed  F flow  K swarm",
                "ESC deselect  Q menu",
            ],
        }
    };
    let mut hy = sh - 20.0 - hints.len() as f32 * 22.0;
    for h in hints {
        draw_text(h, x, hy, 15.0, DIM);
        hy += 22.0;
    }
}

/// Y of the first palette row's text baseline. Mirrors draw_sidebar's
/// cursor math - keep in sync if the sidebar layout changes.
fn palette_origin(app: &App) -> f32 {
    let mut y = 44.0 + 26.0;
    if app.sim.side() == Side::Attacker {
        y += 12.0;
    }
    y += 24.0 + 26.0 + 26.0 + 30.0 + 8.0 + 34.0 + 26.0 + 26.0;
    y
}

// --- portrait bottom panel ---------------------------------------------------

/// Portrait panel layout: everything hangs off `v.panel_y` and these
/// offsets are shared by the draw code, the button grid, the palette grid
/// and `panel_height` - the one layout description for the panel.
const PANEL_STATS: f32 = 80.0; // stats line + next-wave + core bar
const BTN_PITCH: f32 = 54.0; // verb-button row height (46) + gap
const CARD_PITCH: f32 = 62.0; // palette-card row height (54) + gap
const PANEL_COLS: usize = 4;

/// The verb/transport buttons a portrait panel makes room for - mirrors
/// `touch_buttons`' list. Defenders get 4 verbs + (WAVE in build phase) +
/// pause/speed/menu; attackers only the transports.
fn panel_button_count(app: &App) -> usize {
    let mut n = 3; // pause, speed, menu
    if app.sim.side() == Side::Defender {
        n += 5; // build verbs + FIX ALL
        if app.sim.phase() == Phase::Build {
            n += 1; // WAVE
        }
    }
    n
}

fn panel_button_rows(app: &App) -> usize {
    panel_button_count(app).div_ceil(PANEL_COLS)
}

/// Palette entries in the current side's order.
fn palette_entries(app: &App) -> Vec<PaletteEntry> {
    match app.sim.side() {
        Side::Defender => app
            .build_kinds
            .iter()
            .map(|&k| PaletteEntry::Build(k))
            .collect(),
        Side::Attacker => app
            .squad_kinds
            .iter()
            .map(|&k| PaletteEntry::Squad(k))
            .collect(),
    }
}

/// Height of the portrait bottom panel for the app's current state -
/// passed to `View::new` so the map region knows where to stop. Portrait
/// maps are always width-bound, so this costs no map size.
pub fn panel_height(app: &App) -> f32 {
    let card_rows = palette_entries(app).len().div_ceil(PANEL_COLS) as f32;
    PANEL_STATS + panel_button_rows(app) as f32 * BTN_PITCH + card_rows * CARD_PITCH + 14.0
}

/// Palette entries shown as a centered grid of tappable cards in the
/// portrait panel. Shared between drawing and hit-testing so the visible
/// card IS the tap target.
fn palette_cards(app: &App, v: &View) -> Vec<(Rect, PaletteEntry)> {
    let entries = palette_entries(app);
    let sw = screen_width();
    let gap = 8.0;
    let card_w = (sw - 20.0 - gap * (PANEL_COLS as f32 - 1.0)) / PANEL_COLS as f32;
    let card_h = 54.0;
    let top = v.panel_y + PANEL_STATS + panel_button_rows(app) as f32 * BTN_PITCH;
    entries
        .iter()
        .enumerate()
        .map(|(i, &e)| {
            let (row, col) = (i / PANEL_COLS, i % PANEL_COLS);
            // Center a short last row under the full one.
            let row_n = (entries.len() - row * PANEL_COLS).min(PANEL_COLS) as f32;
            let row_w = row_n * card_w + (row_n - 1.0).max(0.0) * gap;
            let x = (sw - row_w) * 0.5 + col as f32 * (card_w + gap);
            (
                Rect::new(x, top + row as f32 * CARD_PITCH, card_w, card_h),
                e,
            )
        })
        .collect()
}

fn draw_palette_card(r: Rect, selected: bool, enabled: bool, swatch: Color, name: &str, cost: u32) {
    if selected {
        draw_rectangle(r.x, r.y, r.w, r.h, SELECT_BG);
    }
    draw_rectangle_lines(
        r.x,
        r.y,
        r.w,
        r.h,
        1.5,
        if selected { GOLD } else { EDGE },
    );
    draw_rectangle(r.x, r.y, 5.0, r.h, swatch);
    let fg = if enabled { WHITE } else { DIM };
    // Shrink the label until it fits beside the swatch strip.
    let mut fs = 14.0;
    let mut d = measure_text(name, None, fs as u16, 1.0);
    while d.width > r.w - 18.0 && fs > 9.0 {
        fs -= 1.0;
        d = measure_text(name, None, fs as u16, 1.0);
    }
    draw_text(name, r.x + 12.0, r.y + 22.0, fs, fg);
    draw_text(
        &format!("{cost}"),
        r.x + 12.0,
        r.y + r.h - 12.0,
        13.0,
        if enabled { GOLD } else { DIM },
    );
}

/// Portrait HUD: the sidebar's contents compressed into a bottom panel -
/// one stats line, a core-hp bar, and palette cards in a centered grid.
fn draw_panel(app: &App, v: &View) {
    let sw = screen_width();
    let sh = screen_height();
    draw_rectangle(0.0, v.panel_y, sw, sh - v.panel_y, SIDEBAR_BG);
    draw_line(0.0, v.panel_y, sw, v.panel_y, 2.0, EDGE);

    let pad = 10.0;
    let x = pad;
    let w = sw - pad * 2.0;
    let mut y = v.panel_y + 24.0;

    let stats = match app.sim.side() {
        Side::Defender => format!(
            "SCRAP {}   WAVE {}   LEFT {}",
            app.sim.scrap(),
            app.sim.wave(),
            app.sim.enemies_remaining()
        ),
        Side::Attacker => format!(
            "CP {}   CORR {:.0}%   ARMY {}",
            app.sim.cp(),
            app.sim.corrosion_coverage() * 100.0,
            app.sim.enemies_remaining()
        ),
    };
    draw_text(&stats, x, y, 17.0, WHITE);
    // Damaged-structure count in red after the stats — the cue to hit
    // FIX ALL before corrosion eats through.
    let damaged = count_damaged(app);
    if damaged > 0 {
        let d = measure_text(&stats, None, 17, 1.0);
        draw_text(
            &format!("   DMG {damaged}"),
            x + d.width,
            y,
            17.0,
            Color::new(1.0, 0.3, 0.2, 1.0),
        );
    }
    y += 20.0;

    // Next-wave preview on its own line so it can't collide with the stats.
    if app.sim.side() == Side::Defender {
        let waves = &app.sim.content().waves;
        if let Some(wv) = waves.get(app.sim.wave() as usize).or_else(|| waves.last()) {
            let mut label = String::from("NEXT  ");
            for (i, g) in wv.groups.iter().enumerate() {
                if i > 0 {
                    label.push_str(" · ");
                }
                label.push_str(&format!(
                    "{}× {}",
                    g.count,
                    app.sim.content().enemy(g.kind).name
                ));
            }
            let mut fs = 14.0;
            let mut d = measure_text(&label, None, fs as u16, 1.0);
            while d.width > w && fs > 9.0 {
                fs -= 1.0;
                d = measure_text(&label, None, fs as u16, 1.0);
            }
            draw_text(&label, x, y, fs, DIM);
        }
    }
    y += 6.0;

    // Core hp bar with the numbers printed inside it.
    let (hp, max) = app.sim.core_hp();
    let frac = if max > 0.0 { hp / max } else { 0.0 };
    draw_text("CORE", x, y + 15.0, 14.0, DIM);
    bar(x + 52.0, y, w - 52.0, 20.0, frac, lerp_color(RED, GOLD, frac));
    let s = format!("{hp:.0}/{max:.0}");
    let d = measure_text(&s, None, 13, 1.0);
    draw_text(&s, x + 52.0 + (w - 52.0 - d.width) * 0.5, y + 14.5, 13.0, INK);

    for (r, entry) in palette_cards(app, v) {
        let (selected, enabled, swatch, name, cost) = match entry {
            PaletteEntry::Build(kind) => {
                let def = app.sim.content().structure(kind);
                (
                    app.selected == Some(entry),
                    app.sim.scrap() >= def.cost,
                    structure_color(kind),
                    def.name.as_str(),
                    def.cost,
                )
            }
            PaletteEntry::Squad(kind) => {
                let def = app.sim.content().enemy(kind);
                (
                    app.selected == Some(entry),
                    app.sim.can_spawn(kind),
                    enemy_color(kind),
                    def.name.as_str(),
                    def.spawn_cost,
                )
            }
        };
        draw_palette_card(r, selected, enabled, swatch, name, cost);
    }
}

/// Palette entry under a sidebar click or panel-card tap, for
/// click-to-select.
pub fn palette_entry_at(app: &App, v: &View, p: Vec2) -> Option<PaletteEntry> {
    if v.portrait {
        return palette_cards(app, v)
            .into_iter()
            .find(|(r, _)| r.contains(p))
            .map(|(_, e)| e);
    }
    if p.x < v.sidebar_x {
        return None;
    }
    let x = v.sidebar_x + 18.0;
    let w = screen_width() - v.sidebar_x - 36.0;
    if p.x < x - 6.0 || p.x > x + w + 6.0 {
        return None;
    }
    let pitch = row_h(app);
    let off = p.y - (palette_origin(app) - 16.0);
    let i = (off / pitch).floor();
    if i < 0.0 || off - i * pitch > pitch - 4.0 {
        return None;
    }
    match app.sim.side() {
        Side::Defender => app
            .build_kinds
            .get(i as usize)
            .map(|&k| PaletteEntry::Build(k)),
        Side::Attacker => app
            .squad_kinds
            .get(i as usize)
            .map(|&k| PaletteEntry::Squad(k)),
    }
}

fn draw_phase_banner(app: &App, v: &View) {
    if matches!(app.sim.phase(), Phase::Lost | Phase::Won) {
        return;
    }
    if app.paused {
        draw_centered_banner(
            v,
            if app.touch_ui {
                "PAUSED - tap > to resume"
            } else {
                "PAUSED - P to resume"
            },
        );
        return;
    }
    let mut msg = match app.sim.side() {
        Side::Defender => match app.sim.phase() {
            Phase::Build if app.touch_ui => "BUILD PHASE - drag to aim, tap WAVE".to_string(),
            Phase::Build => "BUILD PHASE - SPACE to start wave".to_string(),
            Phase::Combat => format!("WAVE {} IN PROGRESS", app.sim.wave()),
            _ => return,
        },
        Side::Attacker => match app.selected {
            Some(PaletteEntry::Squad(kind)) => {
                let def = app.sim.content().enemy(kind);
                if app.sim.can_spawn(kind) {
                    format!("SEND {} - {} CP", def.name.to_uppercase(), def.spawn_cost)
                } else {
                    format!("NEED {} CP - corroded tiles grow income", def.spawn_cost)
                }
            }
            _ if app.touch_ui => "ASSAULT - pick a squad, tap a glowing edge tile".to_string(),
            _ => "ASSAULT - pick a squad, click a glowing edge tile".to_string(),
        },
    };
    if app.speed > 1.0 {
        msg.push_str(&format!("  [{}x]", app.speed as u32));
    }
    draw_centered_banner(v, &msg);
}

fn draw_centered_banner(v: &View, msg: &str) {
    let h = 40.0;
    // Anchored to the bottom of the map region - the panel top in portrait.
    let y = v.panel_y - h;
    draw_rectangle(0.0, y, v.sidebar_x, h, Color::new(0.0, 0.0, 0.0, 0.55));
    let mut fs = 22.0;
    let mut d = measure_text(msg, None, fs as u16, 1.0);
    while d.width > v.sidebar_x - 16.0 && fs > 11.0 {
        fs -= 1.0;
        d = measure_text(msg, None, fs as u16, 1.0);
    }
    draw_text(
        msg,
        (v.sidebar_x - d.width) * 0.5,
        y + h * 0.5 + d.height * 0.5 - 2.0,
        fs,
        ORANGE,
    );
}

fn draw_end_overlay(app: &App) {
    let (sw, sh) = (screen_width(), screen_height());
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.12, 0.02, 0.0, 0.65));
    let lines = match app.sim.phase() {
        Phase::Won => vec![
            (
                "THE CORE IS CONSUMED".to_string(),
                60.0,
                Color::new(0.95, 0.55, 0.15, 1.0),
            ),
            (
                "every metal falls to rust".to_string(),
                30.0,
                Color::new(0.9, 0.9, 0.9, 1.0),
            ),
            (
                if app.touch_ui {
                    "tap anywhere to begin anew".to_string()
                } else {
                    "ENTER to begin anew".to_string()
                },
                26.0,
                Color::new(0.8, 0.75, 0.5, 1.0),
            ),
        ],
        _ => vec![
            (
                "RUSTED OUT".to_string(),
                72.0,
                Color::new(0.95, 0.3, 0.1, 1.0),
            ),
            (
                format!(
                    "survived {} waves   ·   best: {}",
                    app.sim.wave().saturating_sub(1),
                    app.best_wave
                ),
                30.0,
                Color::new(0.9, 0.9, 0.9, 1.0),
            ),
            (
                if app.touch_ui {
                    "tap anywhere to restart".to_string()
                } else {
                    "ENTER to restart".to_string()
                },
                26.0,
                Color::new(0.8, 0.75, 0.5, 1.0),
            ),
        ],
    };
    let mut y = sh * 0.42;
    for (text, fs, c) in &lines {
        let d = measure_text(text, None, *fs as u16, 1.0);
        draw_text(text, sw * 0.5 - d.width * 0.5, y, *fs, *c);
        y += *fs * 1.3;
    }
}

/// Title / side-select screen shown when there's no save to resume.
pub fn draw_mode_select(best_wave: u32) {
    let (sw, sh) = (screen_width(), screen_height());
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.05, 0.06, 0.08, 1.0));
    // Faint rust wash rising from the bottom edge.
    for i in 0..12 {
        let t = i as f32 / 12.0;
        draw_rectangle(
            0.0,
            sh * (1.0 - t * 0.5),
            sw,
            sh * 0.5 / 12.0 + 1.0,
            Color::new(0.45, 0.18, 0.05, 0.06),
        );
    }

    // Scale the title to the window - 96px overflows a phone.
    let title_fs = (sw / 6.0).clamp(34.0, 96.0);
    let d = measure_text("OXIDATION", None, title_fs as u16, 1.0);
    draw_text(
        "OXIDATION",
        sw * 0.5 - d.width * 0.5,
        sh * 0.3,
        title_fs,
        GOLD,
    );

    for b in mode_buttons() {
        draw_rectangle(b.rect.x, b.rect.y, b.rect.w, b.rect.h, SIDEBAR_BG);
        draw_rectangle_lines(b.rect.x, b.rect.y, b.rect.w, b.rect.h, 2.0, b.color);
        // Fit the label inside the button whatever the screen width.
        let mut fs = b.rect.h * 0.45;
        let mut d = measure_text(b.label, None, fs as u16, 1.0);
        while d.width > b.rect.w - 56.0 && fs > 10.0 {
            fs -= 2.0;
            d = measure_text(b.label, None, fs as u16, 1.0);
        }
        // Key hint chip on the button's left edge.
        draw_text(
            &b.code.to_string(),
            b.rect.x + 18.0,
            b.rect.y + b.rect.h * 0.5 + fs * 0.35,
            fs * 0.9,
            b.color,
        );
        draw_text(
            b.label,
            b.rect.x + (b.rect.w - d.width) * 0.5 + 14.0,
            b.rect.y + b.rect.h * 0.5 + d.height * 0.5 - 2.0,
            fs,
            b.color,
        );
    }

    if best_wave > 0 {
        let rec = format!("BEST DEFENSE - WAVE {best_wave}");
        let fs = 20.0;
        let d = measure_text(&rec, None, fs as u16, 1.0);
        draw_text(&rec, sw * 0.5 - d.width * 0.5, sh * 0.82, fs, DIM);
    }

    let hint = "a tower defense of steel and corrosion";
    let fs = 18.0;
    let d = measure_text(hint, None, fs as u16, 1.0);
    draw_text(hint, sw * 0.5 - d.width * 0.5, sh * 0.9, fs, DIM);

    // Build stamp (git rev + UTC time): the one reliable way to tell an
    // updated install from a stale packaged copy.
    let stamp = env!("OXIDATION_BUILD");
    let d = measure_text(stamp, None, 13, 1.0);
    draw_text(
        stamp,
        sw - d.width - 8.0,
        sh - 8.0,
        13.0,
        Color::new(0.32, 0.34, 0.38, 1.0),
    );
}

// --- on-screen buttons (touch UI) -------------------------------------------

/// What a tapped verb-bar button does. Verb changes `app.verb`; the rest
/// act immediately (transport controls, wave start, quit-to-menu).
#[derive(Clone, Copy)]
pub enum TouchAction {
    Verb(TouchVerb),
    StartWave,
    Pause,
    Speed,
    RepairAll,
    Quit,
}

struct Btn {
    rect: Rect,
    action: TouchAction,
    label: String,
    active: bool,
}

/// The verb/transport buttons for the touch UI - the same list in both
/// layouts, only the placement differs.
fn touch_actions(app: &App) -> Vec<(TouchAction, String, bool, f32)> {
    let mut out = Vec::new();
    if app.sim.side() == Side::Defender {
        for (verb, label, w) in [
            (TouchVerb::Place, "BUILD", 74.0),
            (TouchVerb::Demolish, "DEMOL", 76.0),
            (TouchVerb::Repair, "REPAIR", 84.0),
            (TouchVerb::Upgrade, "UPGR", 66.0),
        ] {
            out.push((
                TouchAction::Verb(verb),
                label.to_string(),
                app.verb == verb,
                w,
            ));
        }
        out.push((TouchAction::RepairAll, "FIX ALL".into(), false, 84.0));
        if app.sim.phase() == Phase::Build {
            out.push((TouchAction::StartWave, "WAVE".into(), false, 70.0));
        }
    }
    out.push((
        TouchAction::Pause,
        if app.paused { ">" } else { "II" }.to_string(),
        app.paused,
        48.0,
    ));
    out.push((
        TouchAction::Speed,
        format!("{}x", app.speed as u32),
        app.speed > 1.0,
        60.0,
    ));
    out.push((TouchAction::Quit, "MENU".into(), false, 68.0));
    out
}

/// The button layout - only shown/clickable in touch UI; it must stay in
/// sync between draw and hit-test. Portrait: equal-width rows inside the
/// bottom panel, above the palette cards (the panel is sized for them via
/// `panel_height`). Landscape: a floating row just above the phase banner
/// at the map's bottom edge, wrapping upward when the window is too
/// narrow for one row.
fn touch_buttons(app: &App, v: &View) -> Vec<Btn> {
    let h = 46.0;
    let actions = touch_actions(app);
    let mut out = Vec::new();
    if v.portrait {
        // Rows of PANEL_COLS equal-width buttons; a short row is centered.
        let gap = 8.0;
        let w = (screen_width() - 20.0 - gap * (PANEL_COLS as f32 - 1.0))
            / PANEL_COLS as f32;
        for (row, chunk) in actions.chunks(PANEL_COLS).enumerate() {
            let row_w = chunk.len() as f32 * (w + gap) - gap;
            let mut x = (screen_width() - row_w) * 0.5;
            let y = v.panel_y + PANEL_STATS + row as f32 * BTN_PITCH;
            for (action, label, active, _) in chunk {
                out.push(Btn {
                    rect: Rect::new(x, y, w, h),
                    action: *action,
                    label: label.clone(),
                    active: *active,
                });
                x += w + gap;
            }
        }
        return out;
    }
    let mut y = v.panel_y - 40.0 - h - 8.0;
    let mut x = 10.0;
    for (action, label, active, w) in actions {
        if x + w > v.sidebar_x - 8.0 {
            x = 10.0;
            y -= h + 8.0;
        }
        out.push(Btn {
            rect: Rect::new(x, y, w, h),
            action,
            label,
            active,
        });
        x += w + 8.0;
    }
    out
}

/// Hit-test for the verb bar - checked before map taps.
pub fn touch_action_at(app: &App, v: &View, p: Vec2) -> Option<TouchAction> {
    touch_buttons(app, v)
        .into_iter()
        .find(|b| b.rect.contains(p))
        .map(|b| b.action)
}

fn draw_touch_bar(app: &App, v: &View) {
    for b in touch_buttons(app, v) {
        let (bg, fg) = if b.active {
            (SELECT_BG, GOLD)
        } else {
            (Color::new(0.02, 0.02, 0.03, 0.75), WHITE)
        };
        draw_rectangle(b.rect.x, b.rect.y, b.rect.w, b.rect.h, bg);
        draw_rectangle_lines(b.rect.x, b.rect.y, b.rect.w, b.rect.h, 1.5, EDGE);
        let mut fs = 18.0;
        let mut d = measure_text(&b.label, None, fs as u16, 1.0);
        while d.width > b.rect.w - 10.0 && fs > 9.0 {
            fs -= 1.0;
            d = measure_text(&b.label, None, fs as u16, 1.0);
        }
        draw_text(
            &b.label,
            b.rect.x + (b.rect.w - d.width) * 0.5,
            b.rect.y + b.rect.h * 0.5 + d.height * 0.5 - 2.0,
            fs,
            fg,
        );
    }
}

/// The two side-choice buttons on the title screen. Shared between
/// `draw_mode_select` and `mode_select_choice_at` so the visible box is
/// exactly the hit box - big finger-sized targets on touch screens.
struct ModeBtn {
    rect: Rect,
    code: char,
    label: &'static str,
    color: Color,
}

fn mode_buttons() -> [ModeBtn; 2] {
    let (sw, sh) = (screen_width(), screen_height());
    let w = (sw * 0.8).min(420.0);
    let h = (sh * 0.085).clamp(54.0, 72.0);
    let x = (sw - w) * 0.5;
    let y = sh * 0.45;
    [
        ModeBtn {
            rect: Rect::new(x, y, w, h),
            code: 'D',
            label: "DEFEND THE INGOT",
            color: Color::new(0.62, 0.70, 0.90, 1.0),
        },
        ModeBtn {
            rect: Rect::new(x, y + h + 18.0, w, h),
            code: 'R',
            label: "BECOME THE RUST",
            color: RUST_ORANGE,
        },
    ]
}

/// Hit-test for the title screen buttons - the same rects that are drawn.
pub fn mode_select_choice_at(p: Vec2) -> Option<char> {
    mode_buttons()
        .iter()
        .find(|b| b.rect.contains(p))
        .map(|b| b.code)
}

/// Structures with any damage — drives the DMG counter.
fn count_damaged(app: &App) -> usize {
    let g = app.sim.grid();
    let mut n = 0;
    for y in 0..g.height {
        for x in 0..g.width {
            if let Some(s) = g.structure(oxidation_sim::IVec2::new(x, y)) {
                if s.hp < s.max_hp {
                    n += 1;
                }
            }
        }
    }
    n
}

/// Tap target that resets the camera to the fit view — top-right of the
/// map region, drawn only while zoomed.
pub fn zoom_chip_rect(v: &View) -> Rect {
    Rect::new(v.sidebar_x - 56.0, 10.0, 48.0, 32.0)
}

fn draw_zoom_chip(app: &App, v: &View) {
    if app.cam.zoom <= 1.02 {
        return;
    }
    let r = zoom_chip_rect(v);
    draw_rectangle(r.x, r.y, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.6));
    draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, EDGE);
    let d = measure_text("FIT", None, 16, 1.0);
    draw_text(
        "FIT",
        r.x + (r.w - d.width) * 0.5,
        r.y + 21.5,
        16.0,
        WHITE,
    );
}

pub fn draw(app: &App, v: &View) {
    if v.portrait {
        draw_panel(app, v);
    } else {
        draw_sidebar(app, v);
    }
    draw_zoom_chip(app, v);
    draw_phase_banner(app, v);
    if app.touch_ui && !matches!(app.sim.phase(), Phase::Lost | Phase::Won) {
        draw_touch_bar(app, v);
    }
    if matches!(app.sim.phase(), Phase::Lost | Phase::Won) {
        draw_end_overlay(app);
    }
}
