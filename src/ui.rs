//! HUD: right-hand sidebar (resources + palette), bottom phase banner,
//! end-of-run overlays, and the mode-select title screen.

use macroquad::prelude::*;
use oxidation_sim::{Phase, Side};

use crate::render::{enemy_color, lerp_color, structure_color, View};
use crate::{App, PaletteEntry, TouchVerb};

const SIDEBAR_BG: Color = Color::new(0.08, 0.09, 0.11, 1.0);
const EDGE: Color = Color::new(0.25, 0.27, 0.32, 1.0);
const DIM: Color = Color::new(0.45, 0.47, 0.52, 1.0);
const SELECT_BG: Color = Color::new(0.9, 0.75, 0.3, 0.16);
const RUST_ORANGE: Color = Color::new(0.85, 0.4, 0.15, 1.0);

/// Palette row pitch — taller on touch so fingers hit reliably.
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
/// cursor math — keep in sync if the sidebar layout changes.
fn palette_origin(app: &App) -> f32 {
    let mut y = 44.0 + 26.0;
    if app.sim.side() == Side::Attacker {
        y += 12.0;
    }
    y += 24.0 + 26.0 + 26.0 + 30.0 + 8.0 + 34.0 + 26.0 + 26.0;
    y
}

/// Palette entry under a sidebar click, for click-to-select.
pub fn palette_entry_at(app: &App, v: &View, p: Vec2) -> Option<PaletteEntry> {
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
        draw_centered_banner(v, "PAUSED — P to resume");
        return;
    }
    let mut msg = match app.sim.side() {
        Side::Defender => match app.sim.phase() {
            Phase::Build => "BUILD PHASE — SPACE to start wave".to_string(),
            Phase::Combat => format!("WAVE {} IN PROGRESS", app.sim.wave()),
            _ => return,
        },
        Side::Attacker => match app.selected {
            Some(PaletteEntry::Squad(kind)) => {
                let def = app.sim.content().enemy(kind);
                if app.sim.can_spawn(kind) {
                    format!("SEND {} — {} CP", def.name.to_uppercase(), def.spawn_cost)
                } else {
                    format!("NEED {} CP — corroded tiles grow income", def.spawn_cost)
                }
            }
            _ => "ASSAULT — pick a squad, click a glowing edge tile".to_string(),
        },
    };
    if app.speed > 1.0 {
        msg.push_str(&format!("  [{}x]", app.speed as u32));
    }
    draw_centered_banner(v, &msg);
}

fn draw_centered_banner(v: &View, msg: &str) {
    let h = 40.0;
    let y = screen_height() - h;
    draw_rectangle(0.0, y, v.sidebar_x, h, Color::new(0.0, 0.0, 0.0, 0.55));
    let fs = 22.0;
    let d = measure_text(msg, None, fs as u16, 1.0);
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

    let title_fs = 96.0;
    let d = measure_text("OXIDATION", None, title_fs as u16, 1.0);
    draw_text(
        "OXIDATION",
        sw * 0.5 - d.width * 0.5,
        sh * 0.34,
        title_fs,
        GOLD,
    );

    let opts = [
        ("[D]  DEFEND THE INGOT", Color::new(0.62, 0.70, 0.90, 1.0)),
        ("[R]  BECOME THE RUST", RUST_ORANGE),
    ];
    let mut y = sh * 0.55;
    for (text, c) in opts {
        let fs = 36.0;
        let d = measure_text(text, None, fs as u16, 1.0);
        draw_text(text, sw * 0.5 - d.width * 0.5, y, fs, c);
        y += 56.0;
    }

    if best_wave > 0 {
        let rec = format!("BEST DEFENSE — WAVE {best_wave}");
        let fs = 20.0;
        let d = measure_text(&rec, None, fs as u16, 1.0);
        draw_text(&rec, sw * 0.5 - d.width * 0.5, sh * 0.82, fs, DIM);
    }

    let hint = "a tower defense of steel and corrosion";
    let fs = 18.0;
    let d = measure_text(hint, None, fs as u16, 1.0);
    draw_text(hint, sw * 0.5 - d.width * 0.5, sh * 0.9, fs, DIM);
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
    Quit,
}

struct Btn {
    rect: Rect,
    action: TouchAction,
    label: String,
    active: bool,
}

/// The button bar along the bottom of the map area. Only shown/clickable
/// in touch UI; layout must stay in sync between draw and hit-test.
fn touch_buttons(app: &App, v: &View) -> Vec<Btn> {
    let h = 46.0;
    let y = screen_height() - 40.0 - h - 8.0;
    let mut x = 10.0;
    let mut out = Vec::new();
    let push = |out: &mut Vec<Btn>,
                x: &mut f32,
                w: f32,
                action: TouchAction,
                label: String,
                active: bool| {
        if *x + w < v.sidebar_x - 8.0 {
            out.push(Btn {
                rect: Rect::new(*x, y, w, h),
                action,
                label,
                active,
            });
        }
        *x += w + 8.0;
    };

    if app.sim.side() == Side::Defender {
        let verbs = [
            (TouchVerb::Place, "BUILD", 74.0),
            (TouchVerb::Demolish, "DEMOL", 76.0),
            (TouchVerb::Repair, "REPAIR", 84.0),
            (TouchVerb::Upgrade, "UPGR", 66.0),
        ];
        for (verb, label, w) in verbs {
            let active = app.verb == verb;
            push(
                &mut out,
                &mut x,
                w,
                TouchAction::Verb(verb),
                label.to_string(),
                active,
            );
        }
        if app.sim.phase() == Phase::Build {
            push(
                &mut out,
                &mut x,
                70.0,
                TouchAction::StartWave,
                "WAVE".into(),
                false,
            );
        }
    }
    push(
        &mut out,
        &mut x,
        48.0,
        TouchAction::Pause,
        if app.paused { "▶" } else { "II" }.to_string(),
        app.paused,
    );
    push(
        &mut out,
        &mut x,
        60.0,
        TouchAction::Speed,
        format!("{}x", app.speed as u32),
        app.speed > 1.0,
    );
    push(
        &mut out,
        &mut x,
        68.0,
        TouchAction::Quit,
        "MENU".into(),
        false,
    );
    out
}

/// Hit-test for the verb bar — checked before map taps.
pub fn touch_action_at(app: &App, p: Vec2) -> Option<TouchAction> {
    touch_buttons(app, &View::new(app.sim.grid()))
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
        let fs = 18.0;
        let d = measure_text(&b.label, None, fs as u16, 1.0);
        draw_text(
            &b.label,
            b.rect.x + (b.rect.w - d.width) * 0.5,
            b.rect.y + b.rect.h * 0.5 + d.height * 0.5 - 2.0,
            fs,
            fg,
        );
    }
}

/// Tap zones on the title screen matching draw_mode_select's option rows.
/// Returns 'D' or 'R'.
pub fn mode_select_choice_at(p: Vec2) -> Option<char> {
    let sh = screen_height();
    for (i, ch) in ['D', 'R'].iter().enumerate() {
        let cy = sh * 0.55 + i as f32 * 56.0;
        if (p.y - cy).abs() < 30.0 {
            return Some(*ch);
        }
    }
    None
}

pub fn draw(app: &App, v: &View) {
    draw_sidebar(app, v);
    draw_phase_banner(app, v);
    if app.touch_ui && !matches!(app.sim.phase(), Phase::Lost | Phase::Won) {
        draw_touch_bar(app, v);
    }
    if matches!(app.sim.phase(), Phase::Lost | Phase::Won) {
        draw_end_overlay(app);
    }
}
