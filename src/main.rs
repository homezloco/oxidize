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
use oxidation_sim::{Content, EnemyKind, IVec2, Phase, Side, Sim, SimEvent, StructureKind};
use particles::Particles;
use render::View;

const DT: f32 = sim::DT;

// navigator.maxTouchPoints, exposed by the JS plugin in index.html.
// Some mobile WebViews deliver taps as clicks only — never as touch events —
// so the game cannot wait for `touches()` to know it's on a touchscreen.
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
/// get_time() of the last touch *event* seen. Some WebViews still fire a
/// synthetic mousedown ~300 ms after touchend despite preventDefault —
/// that phantom click must not become a second press.
static LAST_TOUCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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

/// Per-touch tracking for tap-vs-drag: a finger that travels less than
/// `TAP_SLOP` px acts on release; further movement pans the camera.
const TAP_SLOP: f32 = 16.0;

#[derive(Clone, Copy)]
struct TouchTrack {
    start: Vec2,
    last: Vec2,
    /// True once the gesture turned into a pan/pinch — no tap on release.
    panning: bool,
}

/// Live touch state, carried across frames so taps resolve on release and
/// drags/pinches become camera movement.
#[derive(Default)]
struct TouchState {
    active: std::collections::HashMap<u64, TouchTrack>,
    /// Previous frame's two-finger (distance, midpoint), for pinch deltas.
    pinch: Option<(f32, Vec2)>,
}

/// Everything the player did this frame.
#[derive(Default)]
struct FrameInput {
    /// Taps/clicks that should act (logical px).
    presses: Vec<Vec2>,
    /// One- or two-finger camera drag, logical px.
    pan: Vec2,
    /// Pinch zoom: (scale factor, screen-space anchor in logical px).
    pinch: Option<(f32, Vec2)>,
    /// Live aim position while an armed single finger is down — drives
    /// the placement ghost; the release press lands on the aimed tile.
    aim: Option<Vec2>,
}

/// All input this frame: mouse clicks, touch taps (deferred to release),
/// drag-pan and pinch gestures, and — only when neither mouse nor touch
/// has fired recently — the JS tap queue (the only channel some mobile
/// WebViews provide). Sets `*touch_ui` when touch-capable input is seen.
fn collect_presses(track: &mut TouchState, touch_ui: &mut bool, aim_ok: bool) -> FrameInput {
    use std::sync::atomic::Ordering;
    let now = get_time();
    let mut out = FrameInput::default();
    let ts = touches();
    if !ts.is_empty() {
        *touch_ui = true;
        REAL_TOUCH.store(true, Ordering::SeqCst);
        LAST_TOUCH.store(now.to_bits(), Ordering::SeqCst);
    }
    // A starting touch fires is_mouse_button_pressed via
    // simulate_mouse_with_touch — and flaky WebViews deliver a synthetic
    // click ~300 ms after touchend. Skip mouse presses while a touch is
    // starting or was seen recently.
    let touch_started = ts.iter().any(|t| t.phase == TouchPhase::Started);
    let last_touch = f64::from_bits(LAST_TOUCH.load(Ordering::SeqCst));
    let recent_touch = last_touch > 0.0 && now - last_touch < 0.5;
    if is_mouse_button_pressed(MouseButton::Left) && !touch_started && !recent_touch {
        let (mx, my) = mouse_position();
        out.presses.push(vec2(mx, my));
        LAST_PRESS.store(now.to_bits(), Ordering::SeqCst);
    }
    // touches() reports device pixels, while the whole game lives in
    // logical space (screen_*/mouse_position divide by dpi_scale). On a
    // dpr>1 phone an unscaled touch lands dpi_scale times too far
    // down-right.
    let scale = screen_dpi_scale();
    for t in ts {
        let pos = t.position / scale;
        match t.phase {
            TouchPhase::Started => {
                track.active.insert(
                    t.id,
                    TouchTrack {
                        start: pos,
                        last: pos,
                        panning: false,
                    },
                );
            }
            TouchPhase::Moved | TouchPhase::Stationary => {
                // With two fingers the midpoint drives pan (below);
                // single-finger drags pan directly — unless a verb is
                // armed, in which case the finger is the aim cursor and
                // the release lands where it stops.
                let solo = track.active.len() <= 1;
                if let Some(tr) = track.active.get_mut(&t.id) {
                    if (pos - tr.start).length() > TAP_SLOP && !(aim_ok && solo) {
                        tr.panning = true;
                    }
                    if tr.panning && solo {
                        out.pan += pos - tr.last;
                    }
                    tr.last = pos;
                }
            }
            TouchPhase::Ended => match track.active.remove(&t.id) {
                Some(tr) if tr.panning => {}
                // A tap that began and ended inside one frame shows up only
                // as this Ended — still a tap.
                _ => {
                    out.presses.push(pos);
                    LAST_PRESS.store(now.to_bits(), Ordering::SeqCst);
                }
            },
            TouchPhase::Cancelled => {
                track.active.remove(&t.id);
            }
        }
    }
    // Two+ fingers: pinch around the midpoint, pan with it. Any tap in
    // progress is cancelled — a second finger means "camera gesture".
    if track.active.len() >= 2 {
        for tr in track.active.values_mut() {
            tr.panning = true;
        }
        let mut pts = track.active.values().map(|t| t.last);
        let (a, b) = (pts.next().unwrap(), pts.next().unwrap());
        let d = a.distance(b);
        let mid = (a + b) * 0.5;
        if let Some((pd, pm)) = track.pinch {
            if pd > 1.0 {
                out.pinch = Some((d / pd, mid));
            }
            out.pan += mid - pm;
        }
        track.pinch = Some((d, mid));
    } else {
        track.pinch = None;
    }
    // An armed verb turns the lone live finger into the aim cursor; a
    // finger that pinched stays a panner until it lifts.
    out.aim = if aim_ok && track.active.len() == 1 {
        let tr = track.active.values().next().unwrap();
        (!tr.panning).then_some(tr.last)
    } else {
        None
    };
    // The JS tap queue already reports CSS pixels — the game's logical
    // space — so no scaling here (see index.html).
    let queued = drain_taps();
    let last = f64::from_bits(LAST_PRESS.load(Ordering::SeqCst));
    let recent_press = last > 0.0 && now - last < 0.25;
    if !REAL_TOUCH.load(Ordering::SeqCst) && !recent_press && !queued.is_empty() {
        *touch_ui = true;
        out.presses.extend(queued);
    }
    out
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

/// Map camera for touch devices: pinch sets `zoom` (a multiplier on the
/// fit-to-region tile size), drags add to `pan` (a pixel offset from the
/// fit origin). `View::new` clamps both against the map region each frame.
#[derive(Clone, Copy)]
pub struct Cam {
    pub zoom: f32,
    pub pan: Vec2,
}

impl Default for Cam {
    fn default() -> Cam {
        Cam {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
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
    /// Pinch/drag camera on the map region.
    pub cam: Cam,
    /// Live aim position while an armed finger is on the map — drives the
    /// placement/verb ghost. None when no finger is down or a drag is
    /// panning instead.
    pub aim: Option<Vec2>,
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
            cam: Cam::default(),
            aim: None,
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

fn handle_input(app: &mut App, v: &View, input: FrameInput) {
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

    // Camera gestures move the map; View::new clamps them next frame.
    app.cam.pan += input.pan;
    if let Some((factor, mid)) = input.pinch {
        // Keep the world point under the pinch midpoint fixed on screen.
        let w = v.px_to_world(mid);
        let zoom = (app.cam.zoom * factor).clamp(1.0, 6.0);
        app.cam.pan = mid - v.fit_origin - w * v.fit_tile * zoom;
        app.cam.zoom = zoom;
    }

    for p in input.presses {
        // While zoomed, the FIT chip in the map's top-right snaps the
        // camera back to the overview.
        if app.cam.zoom > 1.02 && ui::zoom_chip_rect(v).contains(p) {
            app.cam = Cam::default();
            continue;
        }
        // On-screen verb/transport buttons float over the map (touch UI).
        if app.touch_ui {
            if let Some(act) = ui::touch_action_at(app, v, p) {
                apply_touch_action(app, act);
                continue;
            }
        }
        // Palette rows/cards in the UI region are tappable for both sides.
        if v.in_ui(p) {
            if let Some(entry) = ui::palette_entry_at(app, v, p) {
                toggle(app, entry);
            }
            continue;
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
        ui::TouchAction::RepairAll => {
            let (fixed, any) = repair_all(app);
            app.particles.banner(if fixed > 0 {
                format!("REPAIRED {fixed}")
            } else if any {
                "NOT ENOUGH SCRAP".to_string()
            } else {
                "NOTHING DAMAGED".to_string()
            });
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
        TouchVerb::Upgrade => {
            if app.sim.upgrade(tile) {
                app.dirty = true;
            } else if let Some(s) = app.sim.grid().structure(tile) {
                // A tap that can't upgrade should say why — silent failure
                // reads as broken input on a touch screen.
                if s.level >= sim::MAX_LEVEL {
                    app.particles.banner("MAX LEVEL");
                } else if app.sim.upgrade_cost(tile).is_some() {
                    app.particles.banner("NOT ENOUGH SCRAP");
                }
            }
        }
        TouchVerb::Place => {
            if let Some(PaletteEntry::Build(kind)) = app.selected {
                match app.sim.place(kind, tile) {
                    Ok(()) => app.dirty = true,
                    Err(e) => {
                        if let Some(msg) = place_error_text(e) {
                            app.particles.banner(msg);
                        }
                    }
                }
            }
        }
    }
}

fn place_error_text(e: sim::PlaceError) -> Option<&'static str> {
    match e {
        // Off-grid taps land in the letterbox around the map — no banner.
        sim::PlaceError::OutOfBounds => None,
        sim::PlaceError::Occupied => Some("OCCUPIED"),
        sim::PlaceError::NotAffordable => Some("NOT ENOUGH SCRAP"),
        sim::PlaceError::NotPlaceable => Some("CAN'T BUILD THERE"),
        sim::PlaceError::WouldBlockPath => Some("WOULD BLOCK THE PATH"),
    }
}

/// Repair every damaged structure, most-damaged-first, until the scrap
/// runs out. Returns (repaired, had_anything_to_repair).
fn repair_all(app: &mut App) -> (usize, bool) {
    let g = app.sim.grid();
    let mut hurt: Vec<(IVec2, f32)> = Vec::new();
    for y in 0..g.height {
        for x in 0..g.width {
            let t = IVec2::new(x, y);
            if let Some(s) = g.structure(t) {
                if s.hp < s.max_hp {
                    hurt.push((t, 1.0 - s.hp / s.max_hp.max(1.0)));
                }
            }
        }
    }
    let any = !hurt.is_empty();
    hurt.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut fixed = 0;
    for (t, _) in &hurt {
        // The sim's repair spends scrap per structure; false here means
        // unaffordable — a cheaper one further down may still fit.
        if app.sim.repair(*t) {
            fixed += 1;
        }
    }
    if fixed > 0 {
        app.dirty = true;
    }
    (fixed, any)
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
    // A: repair everything damaged, most-damaged-first — the keyboard
    // twin of the touch bar's FIX ALL.
    if is_key_pressed(KeyCode::A) {
        let (fixed, any) = repair_all(app);
        if fixed > 0 {
            app.particles.banner(format!("REPAIRED {fixed}"));
        } else if any {
            app.particles.banner("NOT ENOUGH SCRAP");
        }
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
    // Touch tracking lives across the menu/game boundary so a tap spanning
    // the transition still resolves correctly.
    let mut tstate = TouchState::default();

    loop {
        let Some(a) = app.as_mut() else {
            clear_background(Color::new(0.05, 0.06, 0.08, 1.0));
            ui::draw_mode_select(best_wave);
            // Taps may arrive as touches, mouse clicks, or — in some
            // mobile WebViews — only via the JS tap queue.
            let mut menu_touch = false;
            for p in collect_presses(&mut tstate, &mut menu_touch, false).presses {
                match ui::mode_select_choice_at(p) {
                    Some('R') => app = Some(App::new_attacker(content.clone(), next_seed())),
                    Some(_) => app = Some(App::new(content.clone(), next_seed())),
                    None => {}
                }
                // A tap started this run — show the touch verb bar
                // immediately rather than on the first in-game tap.
                // Mouse clicks keep the desktop UI.
                if let Some(a) = app.as_mut() {
                    a.touch_ui = menu_touch;
                }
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
        // and returns to mode select. One collect per frame — re-reading
        // touches() here would eat the gesture deltas before handle_input.
        // An armed verb (a selection, or demolish/repair/upgrade) turns a
        // held finger into the aim cursor instead of a camera drag.
        let aim_ok = match a.sim.side() {
            Side::Defender => a.verb != TouchVerb::Place || a.selected.is_some(),
            Side::Attacker => a.selected.is_some(),
        };
        let mut end_touch = a.touch_ui;
        let frame_input = collect_presses(&mut tstate, &mut end_touch, aim_ok);
        a.touch_ui = end_touch;
        a.aim = frame_input.aim;
        if matches!(a.sim.phase(), Phase::Lost | Phase::Won)
            && (is_key_pressed(KeyCode::Enter)
                || (a.touch_ui && !frame_input.presses.is_empty()))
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

        let panel_h = ui::panel_height(a);
        let view = View::new(a.sim.grid(), &mut a.cam, panel_h);
        handle_input(a, &view, frame_input);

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
