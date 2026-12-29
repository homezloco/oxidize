//! Oxidation — macroquad front-end for the `oxidation-sim` tower defense.
//!
//! Owns the window, the fixed-timestep loop driving `Sim::tick()` at 30 Hz,
//! input handling, and the wiring between the `render`, `ui` and
//! `particles` modules. Supports both sides: defending the Ingot and
//! "Be the Rust" attacker mode.
//!
mod particles;
mod render;
mod sound;
mod storage;
mod ui;

use macroquad::prelude::*;
use oxidation_sim as sim;
use oxidation_sim::{Content, EnemyKind, Phase, Side, Sim, SimEvent, StructureKind};
use particles::Particles;
use render::View;

const DT: f32 = sim::DT;

/// navigator.maxTouchPoints, exposed by the JS plugin in index.html.
/// Some mobile WebViews deliver taps as clicks only — never as touch events —
/// so the game cannot wait for `touches()` to know it's on a touchscreen.
#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn oxidation_max_touch_points() -> f64;
    fn oxidation_take_tap(x: *mut f32, y: *mut f32) -> i32;
}

fn touch_capable() -> bool {
    #[cfg(target_arch = "wasm32")]
    unsafe {
        return oxidation_max_touch_points() > 0.0;
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// True once real DOM touch events have been observed — engines that emit
/// them also emit pointerdown, so the JS tap queue is then pure duplication
/// and gets ignored permanently.
static REAL_TOUCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// get_time() of the last mouse/touch press seen, for deduping queue taps.
static LAST_PRESS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Taps captured by the index.html pointerdown/click listeners — the
/// fallback channel for WebViews that emit neither touch nor mouse events.
fn drain_taps() -> Vec<Vec2> {
    #[allow(unused_mut)] // mutated only in the wasm cfg block
    let mut out = Vec::new();
    #[cfg(target_arch = "wasm32")]
    unsafe {
        let (mut x, mut y) = (0.0f32, 0.0f32);
        while oxidation_take_tap(&mut x, &mut y) != 0 {
            out.push(vec2(x, y));
        }
    }
    out
}

/// All presses this frame: real mouse clicks, real touches, and — only when
/// neither has fired recently — the JS tap queue (the only channel some
/// mobile WebViews provide). Sets `*touch_ui` when touch-capable input is
/// seen.
fn collect_presses(touch_ui: &mut bool) -> Vec<Vec2> {
    use std::sync::atomic::Ordering;
    let now = get_time();
    let mut presses = Vec::new();
    let ts = touches();
    if !ts.is_empty() {
        *touch_ui = true;
        REAL_TOUCH.store(true, Ordering::SeqCst);
    }
    // A starting touch also fires is_mouse_button_pressed via
    // simulate_mouse_with_touch — with a stale position — so skip the mouse
    // path whenever a touch just began.
    let touch_started = ts.iter().any(|t| t.phase == TouchPhase::Started);
    if is_mouse_button_pressed(MouseButton::Left) && !touch_started {
        let (mx, my) = mouse_position();
        presses.push(vec2(mx, my));
        LAST_PRESS.store(now.to_bits(), Ordering::SeqCst);
    }
    // touches() and the JS tap queue report device pixels, while the whole
    // game lives in logical space (screen_*/mouse_position divide by
    // dpi_scale). On a dpr>1 phone an unscaled touch lands dpi_scale times
    // too far down-right.
    let scale = screen_dpi_scale();
    for t in ts {
        if t.phase == TouchPhase::Started {
            presses.push(t.position / scale);
            LAST_PRESS.store(now.to_bits(), Ordering::SeqCst);
        }
    }
    let queued = drain_taps();
    let last = f64::from_bits(LAST_PRESS.load(Ordering::SeqCst));
    let recent_press = last > 0.0 && now - last < 0.25;
    if !REAL_TOUCH.load(Ordering::SeqCst) && !recent_press && !queued.is_empty() {
        *touch_ui = true;
        presses.extend(queued.into_iter().map(|p| p / scale));
    }
    presses
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Oxidation".to_owned(),
        window_width: 1600,
        window_height: 900,
        high_dpi: true,
        ..Default::default()
    }
}

/// Bake the content RON into the binary so the WASM build needs no filesystem.
fn load_content() -> Content {
    Content::from_ron(
        include_str!("../data/towers.ron"),
        include_str!("../data/enemies.ron"),
        include_str!("../data/waves.ron"),
    )
    .expect("invalid content RON")
}

/// What the sidebar palette selection refers to: the palette is the build
/// menu on defense and the squad roster on attack.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteEntry {
    Build(StructureKind),
    Squad(EnemyKind),
}

/// Which build verb a tap applies in defender mode. On desktop the X/R/E
/// chord keys override this per click; on touch it's set by the verb bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TouchVerb {
    Place,
    Demolish,
    Repair,
    Upgrade,
}

pub struct App {
    pub sim: Sim,
    pub content: Content,
    /// Placeable structures (everything but Core), in palette order 1..=n.
    pub build_kinds: Vec<StructureKind>,
    /// Deployable squads (every enemy kind), in palette order 1..=n.
    pub squad_kinds: Vec<EnemyKind>,
    pub selected: Option<PaletteEntry>,
    pub show_flow: bool,
    accumulator: f32,
    pub particles: Particles,
    /// True when sim state changed since the last autosave.
    dirty: bool,
    /// Seconds until the next periodic autosave.
    save_cd: f32,
    /// P toggles. While paused the sim does not advance.
    pub paused: bool,
    /// Game speed multiplier (1x/2x/3x), cycled with G.
    pub speed: f32,
    /// Highest defender wave cleared ever (synced from main for the end overlay).
    pub best_wave: u32,
    /// True once any touch input is seen — enables the on-screen verb bar,
    /// bigger palette rows, and tap-to-continue on overlays.
    pub touch_ui: bool,
    /// The verb the touch bar applies to map taps (defender mode).
    pub verb: TouchVerb,
    /// Set by the MENU touch button; the main loop performs the quit.
    pub want_quit: bool,
}

impl App {
    fn from_sim(sim: Sim, content: Content) -> App {
        let build_kinds = content
            .structures
            .iter()
            .map(|d| d.kind)
            .filter(|&k| k != StructureKind::Core)
            .collect();
        let squad_kinds = content.enemies.iter().map(|d| d.kind).collect();
        App {
            sim,
            content,
            build_kinds,
            squad_kinds,
            selected: None,
            show_flow: false,
            accumulator: 0.0,
            particles: Particles::new(),
            dirty: false,
            save_cd: 10.0,
            paused: false,
            speed: 1.0,
            best_wave: 0,
            touch_ui: touch_capable(),
            verb: TouchVerb::Place,
            want_quit: false,
        }
    }

    /// Fresh defender run.
    fn new(content: Content, seed: u64) -> App {
        Self::from_sim(Sim::new(content.clone(), seed), content)
    }

    /// Fresh attacker run ("Be the Rust"): the map comes with an AI-built
    /// fortress and the player deploys squads instead of building.
    fn new_attacker(content: Content, seed: u64) -> App {
        Self::from_sim(Sim::new_attacker(content.clone(), seed), content)
    }

    /// Resume the persisted run if one exists and still matches this content.
    /// The side (defender/attacker) comes from the save itself.
    fn restore_saved(content: Content) -> Option<App> {
        let data = storage::load("save")?;
        match Sim::restore(content.clone(), &data) {
            Ok(sim) => Some(Self::from_sim(sim, content)),
            // Stale/corrupt save from an older build — drop it.
            Err(_) => {
                storage::clear("save");
                None
            }
        }
    }
}

const DIGIT_KEYS: [KeyCode; 9] = [
    KeyCode::Key1,
    KeyCode::Key2,
    KeyCode::Key3,
    KeyCode::Key4,
    KeyCode::Key5,
    KeyCode::Key6,
    KeyCode::Key7,
    KeyCode::Key8,
    KeyCode::Key9,
];

fn toggle(app: &mut App, entry: PaletteEntry) {
    app.selected = if app.selected == Some(entry) {
        None
    } else {
        Some(entry)
    };
}

fn handle_input(app: &mut App, v: &View) {
    if is_key_pressed(KeyCode::Escape) {
        app.selected = None;
    }
    if is_key_pressed(KeyCode::F) {
        app.show_flow = !app.show_flow;
    }
    if is_key_pressed(KeyCode::P) {
        app.paused = !app.paused;
    }
    if is_key_pressed(KeyCode::G) {
        app.speed = if app.speed >= 3.0 {
            1.0
        } else {
            app.speed + 1.0
        };
    }
    // K: stress key — drops a 200-mite swarm to prove out the SoA/flow-field
    // scale headroom (and for the joy of watching a rust flood).
    if is_key_pressed(KeyCode::K) {
        app.sim.debug_spawn(EnemyKind::Mite, 200);
    }

    // Press positions this frame: mouse, real touches, or the JS tap
    // queue (WebViews that emit neither).
    let presses = collect_presses(&mut app.touch_ui);
    for p in presses {
        // Sidebar palette rows are tappable for both sides.
        if p.x >= v.sidebar_x {
            if let Some(entry) = ui::palette_entry_at(app, v, p) {
                toggle(app, entry);
            }
            continue;
        }
        // On-screen verb/transport buttons (touch UI only).
        if app.touch_ui {
            if let Some(act) = ui::touch_action_at(app, p) {
                apply_touch_action(app, act);
                continue;
            }
        }
        match app.sim.side() {
            Side::Defender => defender_press(app, v, p),
            Side::Attacker => attacker_press(app, v, p),
        }
    }

    match app.sim.side() {
        Side::Defender => defender_input(app, v),
        Side::Attacker => attacker_input(app, v),
    }
}

/// One defender verb from the touch bar.
fn apply_touch_action(app: &mut App, act: ui::TouchAction) {
    match act {
        ui::TouchAction::Verb(verb) => app.verb = verb,
        ui::TouchAction::StartWave => {
            if app.sim.phase() == Phase::Build {
                app.sim.start_wave();
                app.dirty = true;
            }
        }
        ui::TouchAction::Pause => app.paused = !app.paused,
        ui::TouchAction::Speed => {
            app.speed = if app.speed >= 3.0 {
                1.0
            } else {
                app.speed + 1.0
            };
        }
        ui::TouchAction::Quit => app.want_quit = true,
    }
}

/// A press on the defender map: keyboard chords (X/R/E held) win, then the
/// touch verb bar's mode, defaulting to placing the selected structure.
fn defender_press(app: &mut App, v: &View, p: Vec2) {
    let tile = v.px_to_tile(p);
    // Held chord keys win; otherwise the touch verb bar's mode applies.
    let verb = if is_key_down(KeyCode::X) {
        TouchVerb::Demolish
    } else if is_key_down(KeyCode::R) {
        TouchVerb::Repair
    } else if is_key_down(KeyCode::E) {
        TouchVerb::Upgrade
    } else {
        app.verb
    };
    match verb {
        TouchVerb::Demolish => app.dirty |= app.sim.demolish(tile).is_some(),
        TouchVerb::Repair => app.dirty |= app.sim.repair(tile),
        TouchVerb::Upgrade => app.dirty |= app.sim.upgrade(tile),
        TouchVerb::Place => {
            if let Some(PaletteEntry::Build(kind)) = app.selected {
                app.dirty |= app.sim.place(kind, tile).is_ok();
            }
        }
    }
}

/// A press on the attacker map: send the selected squad from an edge tile.
fn attacker_press(app: &mut App, v: &View, p: Vec2) {
    let tile = v.px_to_tile(p);
    if let Some(PaletteEntry::Squad(kind)) = app.selected {
        if app.sim.spawn_squad(kind, tile) {
            app.dirty = true;
            app.particles.deploy_ring(tile.center());
        } else if !app.sim.grid().spawn_tiles.contains(&tile) {
            app.particles.banner("DEPLOY FROM THE EDGE");
        } else {
            let cost = app.sim.content().enemy(kind).spawn_cost;
            app.particles
                .banner(format!("NEED {cost} CP — corrode more tiles"));
        }
    }
}

/// Build phase verbs: place / demolish / repair / start wave.
fn defender_input(app: &mut App, _v: &View) {
    for (i, &key) in DIGIT_KEYS.iter().enumerate() {
        if i >= app.build_kinds.len() {
            break;
        }
        if is_key_pressed(key) {
            toggle(app, PaletteEntry::Build(app.build_kinds[i]));
        }
    }
    if is_key_pressed(KeyCode::Space) && app.sim.phase() == Phase::Build {
        app.sim.start_wave();
        app.dirty = true;
    }
}

/// Assault verbs: pick a squad, send it from a spawn (edge) tile.
fn attacker_input(app: &mut App, _v: &View) {
    for (i, &key) in DIGIT_KEYS.iter().enumerate() {
        if i >= app.squad_kinds.len() {
            break;
        }
        if is_key_pressed(key) {
            toggle(app, PaletteEntry::Squad(app.squad_kinds[i]));
        }
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let content = load_content();
    // A valid save resumes straight into the run (side comes from the save);
    // otherwise boot into mode select. `app == None` means "show the menu".
    let mut app = App::restore_saved(content.clone());
    let next_seed = || macroquad::rand::gen_range(0, u64::MAX);
    let mut sounds = sound::Sounds::load().await;
    // Highest defender wave ever cleared; persisted in its own slot.
    let mut best_wave = storage::load("best")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    // Input probe on the mode select: counts the presses the wasm side sees
    // and marks the last spot — evidence on WebViews with odd input.
    let mut probe = (0u32, Vec2::ZERO);

    loop {
        let Some(a) = app.as_mut() else {
            clear_background(Color::new(0.05, 0.06, 0.08, 1.0));
            ui::draw_mode_select(best_wave);
            // Taps may arrive as touches, mouse clicks, or — in some
            // mobile WebViews — only via the JS tap queue.
            let mut menu_touch = false;
            for p in collect_presses(&mut menu_touch) {
                probe = (probe.0 + 1, p);
                match ui::mode_select_choice_at(p) {
                    Some('R') => app = Some(App::new_attacker(content.clone(), next_seed())),
                    Some(_) => app = Some(App::new(content.clone(), next_seed())),
                    None => {}
                }
                // A tap started this run — show the touch verb bar
                // immediately rather than on the first in-game tap.
                if let Some(a) = app.as_mut() {
                    a.touch_ui = true;
                }
            }
            draw_text(
                &format!(
                    "presses: {}  {}x{} dpr {:.2}  last {:.0},{:.0}",
                    probe.0,
                    screen_width() as u32,
                    screen_height() as u32,
                    screen_dpi_scale(),
                    probe.1.x,
                    probe.1.y,
                ),
                12.0,
                screen_height() - 20.0,
                18.0,
                Color::new(0.45, 0.5, 0.55, 1.0),
            );
            if probe.0 > 0 {
                draw_circle(probe.1.x, probe.1.y, 14.0, Color::new(0.9, 0.75, 0.2, 0.8));
            }
            if is_key_pressed(KeyCode::D) {
                app = Some(App::new(content.clone(), next_seed()));
            } else if is_key_pressed(KeyCode::R) {
                app = Some(App::new_attacker(content.clone(), next_seed()));
            }
            next_frame().await;
            continue;
        };

        // Victory or defeat: ENTER (or any tap in touch UI) wipes the save
        // and returns to mode select.
        let mut end_touch = a.touch_ui;
        let tap = !collect_presses(&mut end_touch).is_empty();
        a.touch_ui = end_touch;
        if matches!(a.sim.phase(), Phase::Lost | Phase::Won)
            && (is_key_pressed(KeyCode::Enter) || (a.touch_ui && tap))
        {
            storage::clear("save");
            app = None;
            continue;
        }

        // Q abandons the current run (wiping its save) and returns to the
        // mode-select screen — the only way to switch sides mid-run.
        if is_key_pressed(KeyCode::Q) || a.want_quit {
            storage::clear("save");
            app = None;
            continue;
        }

        let view = View::new(a.sim.grid());
        handle_input(a, &view);

        // Fixed timestep: advance the sim in 1/30s steps, keep the leftover
        // for enemy render interpolation. Paused = no sim time accrues;
        // the speed multiplier just accrues wall-clock time faster.
        if !a.paused {
            a.accumulator = (a.accumulator + get_frame_time() * a.speed).min(0.25);
        }
        while a.accumulator >= DT {
            a.sim.tick();
            a.accumulator -= DT;
        }
        let alpha = a.accumulator / DT;

        // Feed the juice layer and flag state worth persisting.
        for ev in a.sim.take_events() {
            sounds.on_event(&ev);
            if let SimEvent::WaveCleared { n, .. } = ev {
                if a.sim.side() == Side::Defender && n > best_wave {
                    best_wave = n;
                    storage::save("best", &n.to_string());
                }
            }
            a.dirty |= matches!(
                ev,
                SimEvent::PhaseChanged(_)
                    | SimEvent::WaveStarted { .. }
                    | SimEvent::WaveCleared { .. }
                    | SimEvent::StructurePlaced { .. }
                    | SimEvent::StructureDestroyed { .. }
            );
            a.particles.on_event(&ev, a.sim.content());
        }
        a.particles.update(get_frame_time());

        // Autosave on meaningful changes plus every 10s; a finished run wipes
        // the save so a reload goes back to mode select.
        if matches!(a.sim.phase(), Phase::Lost | Phase::Won) {
            if a.dirty {
                storage::clear("save");
                a.dirty = false;
            }
        } else {
            a.save_cd -= get_frame_time();
            if a.dirty || a.save_cd <= 0.0 {
                storage::save("save", &a.sim.save());
                a.dirty = false;
                a.save_cd = 10.0;
            }
        }

        a.best_wave = best_wave;
        clear_background(Color::new(0.05, 0.06, 0.08, 1.0));
        render::draw(a, &view, alpha);
        a.particles.draw(&view);
        a.particles.draw_screen(&view);
        ui::draw(a, &view);

        next_frame().await;
    }
}
