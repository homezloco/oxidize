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

    // Sidebar palette rows are clickable for both sides.
    let (mx, my) = mouse_position();
    if is_mouse_button_pressed(MouseButton::Left) && mx >= v.sidebar_x {
        if let Some(entry) = ui::palette_entry_at(app, v, vec2(mx, my)) {
            toggle(app, entry);
        }
        return;
    }

    match app.sim.side() {
        Side::Defender => defender_input(app, v),
        Side::Attacker => attacker_input(app, v),
    }
}

/// Build phase verbs: place / demolish / repair / start wave.
fn defender_input(app: &mut App, v: &View) {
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

    // LMB places, X+LMB demolishes, R+LMB repairs. Ignore the sidebar.
    let (mx, my) = mouse_position();
    if is_mouse_button_pressed(MouseButton::Left) && mx < v.sidebar_x {
        let tile = v.px_to_tile(vec2(mx, my));
        if is_key_down(KeyCode::X) {
            app.dirty |= app.sim.demolish(tile).is_some();
        } else if is_key_down(KeyCode::R) {
            app.dirty |= app.sim.repair(tile);
        } else if is_key_down(KeyCode::E) {
            app.dirty |= app.sim.upgrade(tile);
        } else if let Some(PaletteEntry::Build(kind)) = app.selected {
            app.dirty |= app.sim.place(kind, tile).is_ok();
        }
    }
}

/// Assault verbs: pick a squad, send it from a spawn (edge) tile.
fn attacker_input(app: &mut App, v: &View) {
    for (i, &key) in DIGIT_KEYS.iter().enumerate() {
        if i >= app.squad_kinds.len() {
            break;
        }
        if is_key_pressed(key) {
            toggle(app, PaletteEntry::Squad(app.squad_kinds[i]));
        }
    }
    let (mx, my) = mouse_position();
    if is_mouse_button_pressed(MouseButton::Left) && mx < v.sidebar_x {
        let tile = v.px_to_tile(vec2(mx, my));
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

    loop {
        let Some(a) = app.as_mut() else {
            clear_background(Color::new(0.05, 0.06, 0.08, 1.0));
            ui::draw_mode_select(best_wave);
            if is_key_pressed(KeyCode::D) {
                app = Some(App::new(content.clone(), next_seed()));
            } else if is_key_pressed(KeyCode::R) {
                app = Some(App::new_attacker(content.clone(), next_seed()));
            }
            next_frame().await;
            continue;
        };

        // Victory or defeat: ENTER wipes the save and returns to mode select.
        if matches!(a.sim.phase(), Phase::Lost | Phase::Won) && is_key_pressed(KeyCode::Enter) {
            storage::clear("save");
            app = None;
            continue;
        }

        // Q abandons the current run (wiping its save) and returns to the
        // mode-select screen — the only way to switch sides mid-run.
        if is_key_pressed(KeyCode::Q) {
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
