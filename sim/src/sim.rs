//! Public Sim API. Implementation lives in this module tree.
//!
//! Contract for the app (FROZEN — do not change signatures):
//! - `Sim::new(content, seed)` builds a map (core at center, spawn tiles on
//!   edges, seeded rocks/rust patches) in Phase::Build.
//! - `Sim::tick()` advances exactly DT seconds.
//! - Everything the renderer needs is readable via the methods below and the
//!   public fields on Grid/Enemies/Structure in types.rs.

use crate::content::{Content, EnemyDef, StructureDef, WaveDef};
use crate::types::*;
use serde::{Deserialize, Serialize};

/// Tiny deterministic RNG (xoshiro256**). In-house instead of the `rand`
/// crate so its entire state serializes into saves — and wasm builds never
/// touch getrandom.
#[derive(Clone, Serialize, Deserialize)]
struct Rng {
    state: [u64; 4],
}

impl Rng {
    fn seed(seed: u64) -> Rng {
        // splitmix64 to expand the seed into the 4-word state.
        let mut sm = seed;
        let mut next = || {
            sm = sm.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        };
        Rng {
            state: [next(), next(), next(), next()],
        }
    }

    fn next_u64(&mut self) -> u64 {
        let [mut s0, mut s1, mut s2, mut s3] = self.state;
        let result = s1.wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s1 << 17;
        s2 ^= s0;
        s3 ^= s1;
        s1 ^= s2;
        s0 ^= s3;
        s2 ^= t;
        s3 = s3.rotate_left(45);
        self.state = [s0, s1, s2, s3];
        result
    }

    /// Uniform integer in `[lo, hi)`.
    fn int(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next_u64() % (hi - lo).max(1) as u64) as i32
    }

    /// Uniform index in `[0, n)`.
    fn index(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    /// Uniform float in `[0.0, 1.0)`.
    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform float in `[lo, hi)`.
    fn f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.unit() * (hi - lo)
    }
}

const UNREACHABLE: i32 = -1;
const BLOOM_PLANT_SECS: f32 = 4.0;
const PATCH_CORROSION: f32 = 0.6;
const CORE_CONTACT_DIST: f32 = 0.55;
// 1 -> 2: Structure gained `level` (upgrades).
const SAVE_VERSION: u32 = 2;

/// Everything `Sim::restore` can't rebuild on its own. Derived state
/// (flow field, cached structure lists, scratch buffers, events) is
/// re-computed after load instead of being serialized.
#[derive(Serialize, Deserialize)]
struct Save {
    version: u32,
    rng: Rng,
    phase: Phase,
    tick: u32,
    wave: u32,
    scrap: u32,
    core_hp: f32,
    core_max_hp: f32,
    wave_t: f32,
    spawn_queue: Vec<QueuedSpawn>,
    terrain: Vec<Terrain>,
    corrosion: Vec<f32>,
    structures: Vec<Option<Structure>>,
    enemies: Enemies,
    plant_t: Vec<f32>,
    at_core: Vec<bool>,
    core_chew_t: Vec<f32>,
    fire_cd: Vec<f32>,
    extractor_acc: Vec<f32>,
    side: Side,
    cp_acc: f32,
    fortress_blueprints: Vec<FortressBlueprint>,
    fortress_respawn: Vec<f32>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct QueuedSpawn {
    time: f32,
    kind: EnemyKind,
    hp_scale: f32,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct FortressBlueprint {
    idx: usize,
    kind: StructureKind,
}

#[derive(Clone, Copy)]
struct Cleaner {
    idx: usize,
    radius: f32,
    rate: f32,
    halve_diffusion: bool,
}

#[derive(Clone, Copy)]
struct Anode {
    idx: usize,
    rate: f32,
}

pub struct Sim {
    content: Content,
    grid: Grid,
    enemies: Enemies,
    rng: Rng,
    phase: Phase,
    tick: u32,
    wave: u32,
    scrap: u32,
    core_hp: f32,
    core_max_hp: f32,
    events: Vec<SimEvent>,

    // Attacker mode state.
    side: Side,
    cp_acc: f32,
    fortress_blueprints: Vec<FortressBlueprint>,
    fortress_respawn: Vec<f32>,

    // Wave spawn state.
    wave_t: f32,
    spawn_queue: Vec<QueuedSpawn>,

    // Enemy private parallel state (not part of the public SoA contract).
    plant_t: Vec<f32>,
    at_core: Vec<bool>,
    core_chew_t: Vec<f32>,
    dead_flags: Vec<bool>,

    // Grid private state / scratch.
    corrosion_next: Vec<f32>,
    flow_dist: Vec<i32>,
    flow_queue: Vec<usize>,
    fire_cd: Vec<f32>,
    extractor_acc: Vec<f32>,
    dead_structures: Vec<usize>,

    // Cached sparse structure lists. Rebuilt when structures change.
    cleaners: Vec<Cleaner>,
    anodes: Vec<Anode>,
    extractors: Vec<usize>,
    weapons: Vec<usize>,
}

impl Sim {
    pub fn new(content: Content, seed: u64) -> Self {
        let mut rng = Rng::seed(seed);
        let width = content.map.width.max(1);
        let height = content.map.height.max(1);
        let tiles = (width * height) as usize;
        let core_tile = IVec2::new(width / 2, height / 2);

        let mut grid = Grid {
            width,
            height,
            terrain: vec![Terrain::Floor; tiles],
            corrosion: vec![0.0; tiles],
            structures: vec![None; tiles],
            flow: vec![IVec2::ZERO; tiles],
            spawn_tiles: Vec::new(),
            core_tile,
        };

        grid.spawn_tiles = border_tiles(width, height);
        let core_idx = grid.idx(core_tile);
        grid.structures[core_idx] = Some(Structure {
            kind: StructureKind::Core,
            hp: content.core_hp,
            max_hp: content.core_hp,
            level: 1,
        });

        seed_rocks(&content, &mut grid, &mut rng);
        seed_rust_patches(&content, &mut grid, &mut rng);

        let mut sim = Sim {
            core_hp: content.core_hp,
            core_max_hp: content.core_hp,
            content,
            grid,
            enemies: Enemies::default(),
            rng,
            phase: Phase::Build,
            tick: 0,
            wave: 0,
            scrap: 0,
            events: Vec::new(),
            side: Side::Defender,
            cp_acc: 0.0,
            fortress_blueprints: Vec::new(),
            fortress_respawn: Vec::new(),
            wave_t: 0.0,
            spawn_queue: Vec::new(),
            plant_t: Vec::new(),
            at_core: Vec::new(),
            core_chew_t: Vec::new(),
            dead_flags: Vec::new(),
            corrosion_next: vec![0.0; tiles],
            flow_dist: vec![UNREACHABLE; tiles],
            flow_queue: Vec::with_capacity(tiles),
            fire_cd: vec![0.0; tiles],
            extractor_acc: vec![0.0; tiles],
            dead_structures: Vec::new(),
            cleaners: Vec::new(),
            anodes: Vec::new(),
            extractors: Vec::new(),
            weapons: Vec::new(),
        };
        sim.scrap = sim.content.starting_scrap;
        sim.recompute_flow();
        sim.rebuild_structure_lists();
        sim
    }

    /// Build the same deterministic map, then install the AI defender's
    /// fortress. The attacker earns CP instead of placing structures.
    pub fn new_attacker(content: Content, seed: u64) -> Sim {
        let mut sim = Sim::new(content, seed);
        sim.build_fortress();
        sim.side = Side::Attacker;
        // Opening war chest: enough for two mite squads so the player can
        // probe the fortress immediately instead of waiting on income.
        sim.cp_acc = 60.0;
        sim
    }

    /// Advance one fixed 1/30s step. No-op in Phase::Lost or Phase::Won.
    pub fn tick(&mut self) {
        if self.is_terminal() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);

        if self.side == Side::Defender && self.phase == Phase::Combat {
            self.wave_t += DT;
            self.process_spawn_queue();
        }

        self.update_enemy_motion();
        if self.is_terminal() {
            return;
        }
        self.update_corrosion();
        self.update_structure_corrosion_damage();
        self.update_enemy_rust_heal();
        self.update_weapons();
        self.update_extractors();
        self.update_attacker_mode();
        self.update_wave_completion();
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Ticks elapsed since Sim::new.
    pub fn tick_count(&self) -> u32 {
        self.tick
    }

    /// Current wave number (1-based; 0 before the first wave starts).
    pub fn wave(&self) -> u32 {
        self.wave
    }

    pub fn scrap(&self) -> u32 {
        self.scrap
    }

    /// (current, max) core hp.
    pub fn core_hp(&self) -> (f32, f32) {
        (self.core_hp, self.core_max_hp)
    }

    /// Enemies alive plus enemies still queued to spawn this wave.
    /// In attacker mode there is no wave queue, so this is just the alive count.
    pub fn enemies_remaining(&self) -> u32 {
        if self.side == Side::Attacker {
            self.enemies.len() as u32
        } else {
            (self.enemies.len() + self.spawn_queue.len()) as u32
        }
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn enemies(&self) -> &Enemies {
        &self.enemies
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn side(&self) -> Side {
        self.side
    }

    /// Attacker-mode Corrosion Points (floored; the accumulator is f32).
    pub fn cp(&self) -> u32 {
        self.cp_acc.floor().max(0.0) as u32
    }

    /// Mean tile corrosion, 0.0..=1.0.
    pub fn corrosion_coverage(&self) -> f32 {
        if self.grid.corrosion.is_empty() {
            0.0
        } else {
            self.grid.corrosion.iter().sum::<f32>() / self.grid.corrosion.len() as f32
        }
    }

    /// True when this is an attacker sim and a squad is affordable.
    pub fn can_spawn(&self, kind: EnemyKind) -> bool {
        self.side == Side::Attacker && self.cp_acc >= self.enemy_def(kind).spawn_cost as f32
    }

    /// Spend CP to spawn one enemy squad on a legal edge spawn tile.
    pub fn spawn_squad(&mut self, kind: EnemyKind, tile: IVec2) -> bool {
        if self.side != Side::Attacker || self.is_terminal() {
            return false;
        }
        if !self.grid.spawn_tiles.contains(&tile) {
            return false;
        }
        let def = self.enemy_def(kind);
        let cost = def.spawn_cost;
        let count = def.squad_count;
        if self.cp_acc < cost as f32 {
            return false;
        }
        self.cp_acc -= cost as f32;
        for _ in 0..count {
            self.spawn_enemy_at(tile, kind, 1.0);
        }
        true
    }

    /// Stress-test/debug: drop `count` enemies of `kind` on random spawn
    /// tiles immediately, bypassing squads, CP and wave rules.
    pub fn debug_spawn(&mut self, kind: EnemyKind, count: u32) {
        if self.grid.spawn_tiles.is_empty() {
            return;
        }
        for _ in 0..count {
            let tile_idx = self.rng.index(self.grid.spawn_tiles.len());
            let tile = self.grid.spawn_tiles[tile_idx];
            self.spawn_enemy_at(tile, kind, 1.0);
        }
    }

    /// Validate a placement without performing it.
    /// Checks: in bounds, Floor terrain, empty, affordable, and (for
    /// blocks_pathing structures) does not cut every ground path from
    /// spawn tiles to the core. Core/Galvanizer/etc placeability follows
    /// the same rules; the Core itself is map-generated, not placeable.
    pub fn can_place(&self, kind: StructureKind, tile: IVec2) -> Result<(), PlaceError> {
        if self.side == Side::Attacker {
            return Err(PlaceError::NotPlaceable);
        }
        if !self.grid.contains(tile) {
            return Err(PlaceError::OutOfBounds);
        }
        let idx = self.grid.idx(tile);
        if self.grid.terrain[idx] != Terrain::Floor || kind == StructureKind::Core {
            return Err(PlaceError::NotPlaceable);
        }
        if tile == self.grid.core_tile || self.grid.spawn_tiles.contains(&tile) {
            return Err(PlaceError::NotPlaceable);
        }
        if self.grid.structures[idx].is_some() {
            return Err(PlaceError::Occupied);
        }
        let def = self.structure_def(kind);
        if def.cost > self.scrap {
            return Err(PlaceError::NotAffordable);
        }
        if def.blocks_pathing && !self.all_spawns_reachable(Some(idx)) {
            return Err(PlaceError::WouldBlockPath);
        }
        Ok(())
    }

    pub fn place(&mut self, kind: StructureKind, tile: IVec2) -> Result<(), PlaceError> {
        if self.side == Side::Attacker {
            return Err(PlaceError::NotPlaceable);
        }
        self.can_place(kind, tile)?;
        let idx = self.grid.idx(tile);
        let def = self.structure_def(kind);
        let cost = def.cost;
        let hp = def.integrity;
        let blocks_pathing = def.blocks_pathing;
        self.scrap -= cost;
        self.grid.structures[idx] = Some(Structure {
            kind,
            hp,
            max_hp: hp,
            level: 1,
        });
        self.fire_cd[idx] = 0.0;
        self.extractor_acc[idx] = 0.0;
        self.events.push(SimEvent::StructurePlaced { tile, kind });
        if blocks_pathing {
            self.recompute_flow();
        }
        self.rebuild_structure_lists();
        Ok(())
    }

    /// Remove a structure, refunding refund_fraction * cost. Refuses Core.
    /// Returns scrap refunded.
    pub fn demolish(&mut self, tile: IVec2) -> Option<u32> {
        if self.side == Side::Attacker {
            return None;
        }
        let idx = self.grid.at(tile)?;
        let structure = self.grid.structures[idx].clone()?;
        if structure.kind == StructureKind::Core {
            return None;
        }
        let def = self.structure_def(structure.kind);
        let refund = (def.cost as f32 * self.content.refund_fraction).round() as u32;
        let blocks_pathing = def.blocks_pathing;
        self.grid.structures[idx] = None;
        self.fire_cd[idx] = 0.0;
        self.extractor_acc[idx] = 0.0;
        self.scrap += refund;
        if blocks_pathing {
            self.recompute_flow();
        }
        self.rebuild_structure_lists();
        Some(refund)
    }

    /// Repair a damaged structure to full hp for
    /// cost * repair_fraction * missing_fraction scrap (rounded up, min 1).
    /// Returns false if nothing damaged / unaffordable / no structure.
    pub fn repair(&mut self, tile: IVec2) -> bool {
        if self.side == Side::Attacker {
            return false;
        }
        let Some(idx) = self.grid.at(tile) else {
            return false;
        };
        let Some(structure) = self.grid.structures[idx].as_ref() else {
            return false;
        };
        if structure.hp >= structure.max_hp || structure.max_hp <= 0.0 {
            return false;
        }
        let kind = structure.kind;
        let hp = structure.hp;
        let max_hp = structure.max_hp;
        let def = self.structure_def(kind);
        let missing = ((max_hp - hp) / max_hp).clamp(0.0, 1.0);
        let cost = (def.cost as f32 * self.content.repair_fraction * missing)
            .ceil()
            .max(1.0) as u32;
        if cost > self.scrap {
            return false;
        }
        self.scrap -= cost;
        if let Some(structure) = self.grid.structures[idx].as_mut() {
            structure.hp = structure.max_hp;
        }
        true
    }

    /// Scrap cost to upgrade the structure at `tile` to the next level —
    /// `cost * current_level`. None when it can't be upgraded (empty tile,
    /// Core, already MAX_LEVEL, or attacker mode).
    pub fn upgrade_cost(&self, tile: IVec2) -> Option<u32> {
        if self.side == Side::Attacker {
            return None;
        }
        let structure = self.grid.structure(tile)?;
        if structure.kind == StructureKind::Core || structure.level >= MAX_LEVEL {
            return None;
        }
        Some(self.structure_def(structure.kind).cost * structure.level as u32)
    }

    /// Upgrade a structure one level: +50% stats (damage, cleaning, income,
    /// anode pull), +60% max hp, +10% weapon range. Heals by the gained
    /// integrity. Returns false when not upgradeable or unaffordable.
    pub fn upgrade(&mut self, tile: IVec2) -> bool {
        let Some(cost) = self.upgrade_cost(tile) else {
            return false;
        };
        if cost > self.scrap {
            return false;
        }
        let idx = self.grid.idx(tile);
        let Some(structure) = self.grid.structures[idx].as_ref() else {
            return false;
        };
        let kind = structure.kind;
        let new_level = structure.level + 1;
        let new_max = self.structure_def(kind).integrity * hp_mult(new_level);
        self.scrap -= cost;
        let structure = self.grid.structures[idx].as_mut().expect("checked above");
        structure.level = new_level;
        structure.hp += new_max - structure.max_hp;
        structure.max_hp = new_max;
        self.rebuild_structure_lists();
        self.events.push(SimEvent::StructureUpgraded { tile, kind });
        true
    }

    /// Build -> Combat. Starts spawning the next wave. No-op otherwise.
    pub fn start_wave(&mut self) {
        if self.side == Side::Attacker || self.phase != Phase::Build {
            return;
        }
        self.wave += 1;
        self.phase = Phase::Combat;
        self.wave_t = 0.0;
        self.spawn_queue.clear();

        let waves_len = self.content.waves.len() as u32;
        let over = self.wave.saturating_sub(waves_len);
        let wave_def = self.current_wave_def().cloned();
        if let Some(wave_def) = wave_def {
            let count_scale = self.content.wave_count_growth.powi(over as i32);
            let hp_scale = self.content.wave_hp_growth.powi(over as i32);
            for group in &wave_def.groups {
                let count = if over > 0 {
                    (group.count as f32 * count_scale).round().max(1.0) as u32
                } else {
                    group.count
                };
                for i in 0..count {
                    self.spawn_queue.push(QueuedSpawn {
                        time: group.start + i as f32 * group.interval,
                        kind: group.kind,
                        hp_scale,
                    });
                }
            }
        }
        self.events.push(SimEvent::WaveStarted { n: self.wave });
        self.events.push(SimEvent::PhaseChanged(Phase::Combat));
    }

    /// Drain pending events for the render layer.
    pub fn take_events(&mut self) -> Vec<SimEvent> {
        std::mem::take(&mut self.events)
    }

    // ------------------------------------------------------------------
    // Persistence
    // ------------------------------------------------------------------

    /// Serialize the full run state to RON. Everything `restore` needs that
    /// it can't rebuild on its own (flow field, structure caches, scratch
    /// buffers, and the event queue are all re-derived instead).
    pub fn save(&self) -> String {
        ron::to_string(&Save {
            version: SAVE_VERSION,
            rng: self.rng.clone(),
            phase: self.phase,
            tick: self.tick,
            wave: self.wave,
            scrap: self.scrap,
            core_hp: self.core_hp,
            core_max_hp: self.core_max_hp,
            wave_t: self.wave_t,
            spawn_queue: self.spawn_queue.clone(),
            terrain: self.grid.terrain.clone(),
            corrosion: self.grid.corrosion.clone(),
            structures: self.grid.structures.clone(),
            enemies: self.enemies.clone(),
            plant_t: self.plant_t.clone(),
            at_core: self.at_core.clone(),
            core_chew_t: self.core_chew_t.clone(),
            fire_cd: self.fire_cd.clone(),
            extractor_acc: self.extractor_acc.clone(),
            side: self.side,
            cp_acc: self.cp_acc,
            fortress_blueprints: self.fortress_blueprints.clone(),
            fortress_respawn: self.fortress_respawn.clone(),
        })
        .expect("save serialization")
    }

    /// Rebuild a Sim from `save()` output. `content` must be the same content
    /// the save was created with (map dimensions are validated); any mismatch
    /// is an Err so the caller can fall back to a fresh game.
    pub fn restore(content: Content, data: &str) -> Result<Sim, String> {
        let s: Save = ron::from_str(data).map_err(|e| e.to_string())?;
        if s.version != SAVE_VERSION {
            return Err(format!("unsupported save version {}", s.version));
        }
        let width = content.map.width.max(1);
        let height = content.map.height.max(1);
        let tiles = (width * height) as usize;
        if s.terrain.len() != tiles
            || s.corrosion.len() != tiles
            || s.structures.len() != tiles
            || s.fire_cd.len() != tiles
            || s.extractor_acc.len() != tiles
        {
            return Err("save grid does not match content map".to_owned());
        }
        let n = s.enemies.len();
        if s.enemies.prev_pos.len() != n
            || s.enemies.dir.len() != n
            || s.enemies.hp.len() != n
            || s.enemies.max_hp.len() != n
            || s.enemies.kind.len() != n
            || s.plant_t.len() != n
            || s.at_core.len() != n
            || s.core_chew_t.len() != n
        {
            return Err("corrupt enemy save data".to_owned());
        }
        if !s
            .structures
            .iter()
            .flatten()
            .any(|st| st.kind == StructureKind::Core)
        {
            return Err("save has no core".to_owned());
        }
        if s.fortress_respawn.len() != s.fortress_blueprints.len()
            || s.fortress_blueprints.iter().any(|bp| bp.idx >= tiles)
            || !s.cp_acc.is_finite()
            || s.fortress_respawn.iter().any(|t| !t.is_finite())
        {
            return Err("corrupt fortress save data".to_owned());
        }

        let grid = Grid {
            width,
            height,
            terrain: s.terrain,
            corrosion: s.corrosion,
            structures: s.structures,
            flow: vec![IVec2::ZERO; tiles],
            spawn_tiles: border_tiles(width, height),
            core_tile: IVec2::new(width / 2, height / 2),
        };
        let mut sim = Sim {
            content,
            grid,
            enemies: s.enemies,
            rng: s.rng,
            phase: s.phase,
            tick: s.tick,
            wave: s.wave,
            scrap: s.scrap,
            core_hp: s.core_hp,
            core_max_hp: s.core_max_hp,
            events: Vec::new(),
            side: s.side,
            cp_acc: s.cp_acc.max(0.0),
            fortress_blueprints: s.fortress_blueprints,
            fortress_respawn: s.fortress_respawn,
            wave_t: s.wave_t,
            spawn_queue: s.spawn_queue,
            plant_t: s.plant_t,
            at_core: s.at_core,
            core_chew_t: s.core_chew_t,
            dead_flags: vec![false; n],
            corrosion_next: vec![0.0; tiles],
            flow_dist: vec![UNREACHABLE; tiles],
            flow_queue: Vec::with_capacity(tiles),
            fire_cd: s.fire_cd,
            extractor_acc: s.extractor_acc,
            dead_structures: Vec::new(),
            cleaners: Vec::new(),
            anodes: Vec::new(),
            extractors: Vec::new(),
            weapons: Vec::new(),
        };
        sim.recompute_flow();
        sim.rebuild_structure_lists();
        Ok(sim)
    }

    // ------------------------------------------------------------------
    // Map / pathing
    // ------------------------------------------------------------------

    fn structure_def(&self, kind: StructureKind) -> &StructureDef {
        self.content.structure(kind)
    }

    fn enemy_def(&self, kind: EnemyKind) -> &EnemyDef {
        self.content.enemy(kind)
    }

    fn tile_passable(&self, idx: usize, extra_block: Option<usize>) -> bool {
        passable_tile(&self.content, &self.grid, idx, extra_block)
    }

    fn all_spawns_reachable(&self, extra_block: Option<usize>) -> bool {
        all_spawns_reachable(&self.content, &self.grid, extra_block)
    }

    fn is_terminal(&self) -> bool {
        matches!(self.phase, Phase::Lost | Phase::Won)
    }

    /// Install a fixed-script fortress for attacker mode. Every candidate is
    /// run through normal placement validation, so rocks or unusual map sizes
    /// simply cause that tile to be skipped rather than producing a broken
    /// fortress. Blocking candidates are also checked against spawn reachability.
    fn build_fortress(&mut self) {
        self.fortress_blueprints.clear();
        self.fortress_respawn.clear();
        let banked_scrap = self.scrap;
        self.scrap = u32::MAX / 4;

        for (tile, kind) in self.fortress_plan() {
            if self.can_place(kind, tile).is_err() {
                continue;
            }
            if self.place(kind, tile).is_ok() {
                self.fortress_blueprints.push(FortressBlueprint {
                    idx: self.grid.idx(tile),
                    kind,
                });
                self.fortress_respawn.push(0.0);
            }
        }

        self.scrap = banked_scrap;
        self.recompute_flow();
        self.rebuild_structure_lists();
        debug_assert!(self.all_spawns_reachable(None));
    }

    /// Wall and turret rings at Chebyshev distances 6 and 4, each with broad
    /// cardinal gaps. Support structures and extractors sit inside the ring.
    fn fortress_plan(&self) -> Vec<(IVec2, StructureKind)> {
        const WALL_R: i32 = 6;
        const TURRET_R: i32 = 4;
        let c = self.grid.core_tile;
        let mut plan = Vec::new();

        for y in c.y - WALL_R..=c.y + WALL_R {
            for x in c.x - WALL_R..=c.x + WALL_R {
                let dx = x - c.x;
                let dy = y - c.y;
                if dx.abs().max(dy.abs()) != WALL_R {
                    continue;
                }
                let gap =
                    (dx.abs() == WALL_R && dy.abs() <= 1) || (dy.abs() == WALL_R && dx.abs() <= 1);
                if !gap {
                    plan.push((IVec2::new(x, y), StructureKind::Wall));
                }
            }
        }

        for y in c.y - TURRET_R..=c.y + TURRET_R {
            for x in c.x - TURRET_R..=c.x + TURRET_R {
                let dx = x - c.x;
                let dy = y - c.y;
                if dx.abs().max(dy.abs()) != TURRET_R {
                    continue;
                }
                let gap = (dx.abs() == TURRET_R && dy.abs() <= 2)
                    || (dy.abs() == TURRET_R && dx.abs() <= 2);
                if !gap {
                    plan.push((IVec2::new(x, y), StructureKind::Turret));
                }
            }
        }

        for (x, y, kind) in [
            (0, 2, StructureKind::Scrubber),
            (0, -2, StructureKind::Scrubber),
            (2, 0, StructureKind::Galvanizer),
            (-2, 0, StructureKind::Galvanizer),
        ] {
            plan.push((IVec2::new(c.x + x, c.y + y), kind));
        }
        for (x, y) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
            plan.push((IVec2::new(c.x + x, c.y + y), StructureKind::Extractor));
        }
        plan
    }

    /// BFS outward from the core over ground-passable tiles, then point each
    /// tile at its lowest-distance 4-neighbor.
    fn recompute_flow(&mut self) {
        self.flow_dist.fill(UNREACHABLE);
        self.flow_queue.clear();
        let core_idx = self.grid.idx(self.grid.core_tile);
        self.flow_dist[core_idx] = 0;
        self.flow_queue.push(core_idx);

        let mut head = 0;
        while head < self.flow_queue.len() {
            let idx = self.flow_queue[head];
            head += 1;
            let next_dist = self.flow_dist[idx] + 1;
            for n in cardinal_neighbor_indices(&self.grid, idx) {
                if self.flow_dist[n] == UNREACHABLE && self.tile_passable(n, None) {
                    self.flow_dist[n] = next_dist;
                    self.flow_queue.push(n);
                }
            }
        }

        for y in 0..self.grid.height {
            for x in 0..self.grid.width {
                let tile = IVec2::new(x, y);
                let idx = self.grid.idx(tile);
                if self.flow_dist[idx] == UNREACHABLE {
                    self.grid.flow[idx] = IVec2::ZERO;
                    continue;
                }
                let mut best = self.flow_dist[idx];
                let mut dir = IVec2::ZERO;
                for n in self.grid.neighbors4(tile) {
                    let ni = self.grid.idx(n);
                    if self.flow_dist[ni] >= 0 && self.flow_dist[ni] < best {
                        best = self.flow_dist[ni];
                        dir = IVec2::new(n.x - tile.x, n.y - tile.y);
                    }
                }
                self.grid.flow[idx] = dir;
            }
        }
    }

    fn rebuild_structure_lists(&mut self) {
        self.cleaners.clear();
        self.anodes.clear();
        self.extractors.clear();
        self.weapons.clear();
        for (idx, slot) in self.grid.structures.iter().enumerate() {
            let Some(structure) = slot else {
                continue;
            };
            let kind = structure.kind;
            let mult = stat_mult(structure.level);
            let clean_radius = self.structure_def(kind).clean_radius;
            let clean_rate = self.structure_def(kind).clean_rate * mult;
            let rust_attraction = self.structure_def(kind).rust_attraction * mult;
            let scrap_per_sec = self.structure_def(kind).scrap_per_sec;
            let range = self.structure_def(kind).range;
            let damage = self.structure_def(kind).damage;
            let fire_rate = self.structure_def(kind).fire_rate;
            if clean_radius > 0.0 && (clean_rate > 0.0 || kind == StructureKind::Galvanizer) {
                self.cleaners.push(Cleaner {
                    idx,
                    radius: clean_radius,
                    rate: clean_rate,
                    halve_diffusion: kind == StructureKind::Galvanizer,
                });
            }
            if rust_attraction > 0.0 {
                self.anodes.push(Anode {
                    idx,
                    rate: rust_attraction,
                });
            }
            if scrap_per_sec > 0.0 {
                self.extractors.push(idx);
            }
            if range > 0.0 && damage > 0.0 && fire_rate > 0.0 {
                self.weapons.push(idx);
            }
        }
    }

    // ------------------------------------------------------------------
    // Waves / spawning
    // ------------------------------------------------------------------

    fn current_wave_def(&self) -> Option<&WaveDef> {
        let idx = self.wave.saturating_sub(1) as usize;
        self.content
            .waves
            .get(idx)
            .or_else(|| self.content.waves.last())
    }

    fn current_wave_bonus(&self) -> u32 {
        self.current_wave_def().map(|w| w.bonus).unwrap_or(0)
    }

    fn process_spawn_queue(&mut self) {
        let mut write = 0usize;
        let queue_len = self.spawn_queue.len();
        for read in 0..queue_len {
            let queued = self.spawn_queue[read];
            if queued.time <= self.wave_t {
                self.spawn_enemy(queued);
            } else {
                self.spawn_queue[write] = queued;
                write += 1;
            }
        }
        self.spawn_queue.truncate(write);
    }

    fn spawn_enemy(&mut self, queued: QueuedSpawn) {
        if self.grid.spawn_tiles.is_empty() {
            return;
        }
        let tile_idx = self.rng.index(self.grid.spawn_tiles.len());
        let tile = self.grid.spawn_tiles[tile_idx];
        self.spawn_enemy_at(tile, queued.kind, queued.hp_scale);
    }

    fn spawn_enemy_at(&mut self, tile: IVec2, kind: EnemyKind, hp_scale: f32) {
        let jx = (self.rng.unit() - 0.5) * 0.7;
        let jy = (self.rng.unit() - 0.5) * 0.7;
        let pos = tile.center() + Vec2::new(jx, jy);
        let def = self.enemy_def(kind);
        let hp = def.hp * hp_scale;
        let needs_plant = def.plant_radius > 0.0;
        let to_core = self.grid.core_tile.center() - pos;
        let plant_delay = if needs_plant {
            self.next_plant_delay()
        } else {
            0.0
        };

        self.enemies.pos.push(pos);
        self.enemies.prev_pos.push(pos);
        self.enemies.dir.push(to_core.normalized());
        self.enemies.hp.push(hp);
        self.enemies.max_hp.push(hp);
        self.enemies.kind.push(kind);
        self.plant_t.push(plant_delay);
        self.at_core.push(false);
        self.core_chew_t.push(0.0);
        self.events.push(SimEvent::EnemySpawned { pos, kind });
    }

    fn next_plant_delay(&mut self) -> f32 {
        BLOOM_PLANT_SECS - 0.4 + self.rng.unit() * 0.8
    }

    fn update_wave_completion(&mut self) {
        if self.side == Side::Attacker || self.phase != Phase::Combat {
            return;
        }
        if !self.spawn_queue.is_empty() || !self.enemies.is_empty() {
            return;
        }
        let bonus = self.current_wave_bonus();
        self.scrap += bonus;
        self.phase = Phase::Build;
        self.events.push(SimEvent::WaveCleared {
            n: self.wave,
            bonus,
        });
        self.events.push(SimEvent::PhaseChanged(Phase::Build));
    }

    // ------------------------------------------------------------------
    // Enemies
    // ------------------------------------------------------------------

    fn update_enemy_motion(&mut self) {
        let core_center = self.grid.core_tile.center();
        let mut i = 0;
        while i < self.enemies.len() {
            let pos = self.enemies.pos[i];
            let kind = self.enemies.kind[i];
            let def = self.enemy_def(kind);
            let speed = def.speed;
            let core_dps = def.core_dps;
            let core_damage = def.core_damage;
            let plant_radius = def.plant_radius;

            self.enemies.prev_pos[i] = pos;

            if self.at_core[i] {
                self.damage_core(core_dps * DT, false);
                self.core_chew_t[i] -= DT;
                if self.core_chew_t[i] <= 0.0 {
                    self.core_chew_t[i] += 1.0;
                    self.events.push(SimEvent::CoreHit { hp: self.core_hp });
                }
                if self.is_terminal() {
                    return;
                }
                i += 1;
                continue;
            }

            if plant_radius > 0.0 {
                self.plant_t[i] -= DT;
                if self.plant_t[i] <= 0.0 {
                    self.apply_corrosion_patch(pos, plant_radius, PATCH_CORROSION);
                    self.events.push(SimEvent::CorrosionBurst {
                        pos,
                        radius: plant_radius,
                    });
                    self.plant_t[i] = self.next_plant_delay();
                }
            }

            let to_core = core_center - pos;
            let move_dir = if self.enemy_def(kind).flies {
                to_core.normalized()
            } else {
                let tile = tile_of_pos(pos);
                let flow = tile
                    .and_then(|t| self.grid.at(t))
                    .map(|idx| self.grid.flow[idx])
                    .unwrap_or(IVec2::ZERO);
                if tile == Some(self.grid.core_tile) || flow == IVec2::ZERO {
                    to_core.normalized()
                } else {
                    Vec2::new(flow.x as f32, flow.y as f32)
                }
            };
            self.enemies.dir[i] = move_dir;
            self.enemies.pos[i] = pos + move_dir * (speed * DT);
            let new_pos = self.enemies.pos[i];

            if new_pos.dist(core_center) <= CORE_CONTACT_DIST {
                if core_dps > 0.0 {
                    self.enemies.pos[i] = core_center;
                    self.at_core[i] = true;
                    self.core_chew_t[i] = 1.0;
                    self.damage_core(core_dps * DT, true);
                } else {
                    self.damage_core(core_damage, true);
                    self.remove_enemy(i);
                    continue;
                }
                if self.is_terminal() {
                    return;
                }
            }
            i += 1;
        }
    }

    fn update_enemy_rust_heal(&mut self) {
        for i in 0..self.enemies.len() {
            let kind = self.enemies.kind[i];
            let rust_heal = self.enemy_def(kind).rust_heal;
            if rust_heal <= 0.0 {
                continue;
            }
            let Some(idx) = tile_of_pos(self.enemies.pos[i]).and_then(|t| self.grid.at(t)) else {
                continue;
            };
            let healed = self.enemy_def(kind).rust_heal * self.grid.corrosion[idx] * DT;
            self.enemies.hp[i] = (self.enemies.hp[i] + healed).min(self.enemies.max_hp[i]);
        }
    }

    fn remove_enemy(&mut self, i: usize) {
        self.enemies.pos.swap_remove(i);
        self.enemies.prev_pos.swap_remove(i);
        self.enemies.dir.swap_remove(i);
        self.enemies.hp.swap_remove(i);
        self.enemies.max_hp.swap_remove(i);
        self.enemies.kind.swap_remove(i);
        self.plant_t.swap_remove(i);
        self.at_core.swap_remove(i);
        self.core_chew_t.swap_remove(i);
    }

    fn kill_enemy(&mut self, i: usize) {
        let pos = self.enemies.pos[i];
        let kind = self.enemies.kind[i];
        let def = self.enemy_def(kind);
        let scrap_reward = def.scrap_reward;
        let death_burst = def.death_burst;
        self.scrap += scrap_reward;
        self.events.push(SimEvent::EnemyDied { pos, kind });
        if death_burst > 0.0 {
            self.apply_corrosion_patch(pos, death_burst, PATCH_CORROSION);
            self.events.push(SimEvent::CorrosionBurst {
                pos,
                radius: death_burst,
            });
        }
        self.remove_enemy(i);
    }

    fn apply_corrosion_patch(&mut self, pos: Vec2, radius: f32, value: f32) {
        if radius <= 0.0 {
            return;
        }
        let min_x = (pos.x - radius).floor() as i32;
        let max_x = (pos.x + radius).floor() as i32;
        let min_y = (pos.y - radius).floor() as i32;
        let max_y = (pos.y + radius).floor() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let tile = IVec2::new(x, y);
                let Some(idx) = self.grid.at(tile) else {
                    continue;
                };
                if tile.center().dist(pos) <= radius {
                    self.grid.corrosion[idx] = self.grid.corrosion[idx].max(value);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Corrosion / structure damage / economy
    // ------------------------------------------------------------------

    fn update_corrosion(&mut self) {
        self.corrosion_next.copy_from_slice(&self.grid.corrosion);
        let spread = self.content.corrosion_spread;

        for idx in 0..self.grid.corrosion.len() {
            let c = self.grid.corrosion[idx];
            let mut max_neighbor = 0.0f32;
            for n in cardinal_neighbor_indices(&self.grid, idx) {
                max_neighbor = max_neighbor.max(self.grid.corrosion[n]);
            }
            self.corrosion_next[idx] = if max_neighbor > c {
                (c + spread * (max_neighbor - c)).clamp(0.0, 1.0)
            } else {
                c
            };
        }

        // Galvanizers halve the spread contribution inside their radius;
        // scrubbers and galvanizers then actively clean.
        for i in 0..self.cleaners.len() {
            let cleaner = self.cleaners[i];
            let center = tile_center_of_idx(&self.grid, cleaner.idx);
            self.for_each_tile_in_radius(center, cleaner.radius, |sim, tile_idx| {
                if cleaner.halve_diffusion {
                    let old = sim.grid.corrosion[tile_idx];
                    let diffused = sim.corrosion_next[tile_idx];
                    sim.corrosion_next[tile_idx] = (old + (diffused - old) * 0.5).clamp(0.0, 1.0);
                }
                sim.corrosion_next[tile_idx] =
                    (sim.corrosion_next[tile_idx] - cleaner.rate * DT).clamp(0.0, 1.0);
            });
        }

        // Anodes move corrosion from nearby tiles into their own tile.
        for i in 0..self.anodes.len() {
            let anode = self.anodes[i];
            let center = tile_center_of_idx(&self.grid, anode.idx);
            self.for_each_tile_in_radius(center, 1.5, |sim, source_idx| {
                if source_idx == anode.idx {
                    return;
                }
                let wanted = anode.rate * DT;
                let available = sim.corrosion_next[source_idx];
                let space = 1.0 - sim.corrosion_next[anode.idx];
                let moved = wanted.min(available).min(space).max(0.0);
                sim.corrosion_next[source_idx] -= moved;
                sim.corrosion_next[anode.idx] += moved;
            });
        }

        // Rust trails are deposited after diffusion/cleaning for this tick.
        for i in 0..self.enemies.len() {
            let rate = self.enemy_def(self.enemies.kind[i]).corrosion_rate;
            if rate <= 0.0 {
                continue;
            }
            let Some(idx) = tile_of_pos(self.enemies.pos[i]).and_then(|t| self.grid.at(t)) else {
                continue;
            };
            self.corrosion_next[idx] = (self.corrosion_next[idx] + rate * DT).min(1.0);
        }

        self.grid.corrosion.copy_from_slice(&self.corrosion_next);
    }

    fn update_structure_corrosion_damage(&mut self) {
        self.dead_structures.clear();
        for idx in 0..self.grid.structures.len() {
            let Some(structure) = self.grid.structures[idx].as_ref() else {
                continue;
            };
            let kind = structure.kind;
            let hp = structure.hp;
            let corrosion_resist = self.structure_def(kind).corrosion_resist;
            if corrosion_resist <= 0.0 {
                continue;
            }
            let damage =
                self.grid.corrosion[idx] * self.content.corrosion_dps * DT * corrosion_resist;
            if damage <= 0.0 {
                continue;
            }
            let new_hp = hp - damage;
            if let Some(slot) = self.grid.structures[idx].as_mut() {
                slot.hp = new_hp;
            }
            if new_hp <= 0.0 {
                self.dead_structures.push(idx);
            }
        }

        if self.dead_structures.is_empty() {
            return;
        }
        let mut needs_flow = false;
        for i in 0..self.dead_structures.len() {
            let idx = self.dead_structures[i];
            let Some(structure) = self.grid.structures[idx].as_ref() else {
                continue;
            };
            let kind = structure.kind;
            let tile = tile_of_idx(&self.grid, idx);
            if self.structure_def(kind).blocks_pathing {
                needs_flow = true;
            }
            self.grid.structures[idx] = None;
            self.fire_cd[idx] = 0.0;
            self.extractor_acc[idx] = 0.0;
            self.events
                .push(SimEvent::StructureDestroyed { tile, kind });
        }
        if needs_flow {
            self.recompute_flow();
        }
        self.rebuild_structure_lists();
    }

    fn update_extractors(&mut self) {
        for i in 0..self.extractors.len() {
            let idx = self.extractors[i];
            let Some(structure) = self.grid.structures[idx].as_ref() else {
                continue;
            };
            let rate =
                self.structure_def(structure.kind).scrap_per_sec * stat_mult(structure.level);
            self.extractor_acc[idx] += rate * DT;
            let whole = self.extractor_acc[idx].floor() as u32;
            if whole > 0 {
                self.extractor_acc[idx] -= whole as f32;
                self.scrap += whole;
            }
        }
    }

    /// Attacker economy plus defender fortress maintenance.
    fn update_attacker_mode(&mut self) {
        if self.side != Side::Attacker {
            return;
        }
        self.cp_acc += (3.0 + 25.0 * self.corrosion_coverage()) * DT;
        self.update_fortress_maintenance();
    }

    /// Every 20 ticks, surviving blueprint structures self-repair by 10% of
    /// max hp. Destroyed blueprint structures respawn after 15 seconds when
    /// their tile is free and rebuilding them would not seal off the map.
    fn update_fortress_maintenance(&mut self) {
        let repair_tick = self.tick % 20 == 0;
        let mut needs_flow = false;
        let mut lists_changed = false;

        for i in 0..self.fortress_blueprints.len() {
            let blueprint = self.fortress_blueprints[i];
            match self.grid.structures[blueprint.idx].as_ref() {
                Some(structure) if structure.kind == blueprint.kind => {
                    self.fortress_respawn[i] = 0.0;
                    if repair_tick && structure.hp < structure.max_hp {
                        if let Some(slot) = self.grid.structures[blueprint.idx].as_mut() {
                            slot.hp = (slot.hp + slot.max_hp * 0.1).min(slot.max_hp);
                        }
                    }
                }
                Some(_) => {
                    // Some non-blueprint structure occupies the tile. Hold the
                    // timer rather than rebuilding on top of it.
                }
                None => {
                    self.fortress_respawn[i] += DT;
                    if self.fortress_respawn[i] >= 15.0 {
                        let def = self.structure_def(blueprint.kind);
                        let blocks_pathing = def.blocks_pathing;
                        let hp = def.integrity;
                        let can_rebuild =
                            !blocks_pathing || self.all_spawns_reachable(Some(blueprint.idx));
                        if can_rebuild {
                            self.grid.structures[blueprint.idx] = Some(Structure {
                                kind: blueprint.kind,
                                hp,
                                max_hp: hp,
                                level: 1,
                            });
                            self.fire_cd[blueprint.idx] = 0.0;
                            self.extractor_acc[blueprint.idx] = 0.0;
                            self.fortress_respawn[i] = 0.0;
                            if blocks_pathing {
                                needs_flow = true;
                            }
                            lists_changed = true;
                            self.events.push(SimEvent::StructurePlaced {
                                tile: tile_of_idx(&self.grid, blueprint.idx),
                                kind: blueprint.kind,
                            });
                        }
                    }
                }
            }
        }

        if needs_flow {
            self.recompute_flow();
        }
        if lists_changed {
            self.rebuild_structure_lists();
        }
    }

    fn damage_core(&mut self, amount: f32, emit: bool) {
        if amount <= 0.0 || self.is_terminal() {
            return;
        }
        self.core_hp = (self.core_hp - amount).max(0.0);
        if emit {
            self.events.push(SimEvent::CoreHit { hp: self.core_hp });
        }
        if self.core_hp <= 0.0 && !self.is_terminal() {
            self.phase = if self.side == Side::Attacker {
                Phase::Won
            } else {
                Phase::Lost
            };
            self.events.push(SimEvent::PhaseChanged(self.phase));
        }
    }

    // ------------------------------------------------------------------
    // Weapons
    // ------------------------------------------------------------------

    fn update_weapons(&mut self) {
        let count = self.enemies.len();
        self.dead_flags.clear();
        self.dead_flags.resize(count, false);
        if count == 0 {
            return;
        }
        let core_center = self.grid.core_tile.center();

        for wi in 0..self.weapons.len() {
            let idx = self.weapons[wi];
            let Some(structure) = self.grid.structures[idx].as_ref() else {
                continue;
            };
            let kind = structure.kind;
            let range = self.structure_def(kind).range * range_mult(structure.level);
            let damage = self.structure_def(kind).damage * stat_mult(structure.level);
            let fire_rate = self.structure_def(kind).fire_rate;
            self.fire_cd[idx] -= DT;
            if self.fire_cd[idx] > 0.0 {
                continue;
            }

            let from = tile_center_of_idx(&self.grid, idx);
            let mut target: Option<usize> = None;
            let mut target_core_dist = f32::MAX;
            for ei in 0..self.enemies.len() {
                if self.dead_flags[ei] {
                    continue;
                }
                let pos = self.enemies.pos[ei];
                if pos.dist(from) > range {
                    continue;
                }
                let core_dist = pos.dist(core_center);
                if core_dist < target_core_dist {
                    target_core_dist = core_dist;
                    target = Some(ei);
                }
            }
            let Some(ei) = target else {
                self.fire_cd[idx] = 0.0;
                continue;
            };

            self.fire_cd[idx] = 1.0 / fire_rate;
            let to = self.enemies.pos[ei];
            self.events.push(SimEvent::ShotFired { from, to });
            self.events.push(SimEvent::Hit { pos: to });
            self.enemies.hp[ei] -= damage;
            if self.enemies.hp[ei] <= 0.0 {
                self.dead_flags[ei] = true;
            }

            // Chain lightning: the shot arcs to `chain` extra targets, each
            // within `chain_range` of the previous hit, damage decaying 40%
            // per hop.
            let chain = self.structure_def(kind).chain as usize;
            if chain > 0 {
                let chain_range = self.structure_def(kind).chain_range;
                let mut hit: Vec<usize> = vec![ei];
                let mut last = ei;
                let mut link_damage = damage * 0.6;
                for _ in 0..chain {
                    let from_pos = self.enemies.pos[last];
                    let mut best: Option<usize> = None;
                    let mut best_d = f32::MAX;
                    for j in 0..self.enemies.len() {
                        if self.dead_flags[j] || hit.contains(&j) {
                            continue;
                        }
                        let d = self.enemies.pos[j].dist(from_pos);
                        if d <= chain_range && d < best_d {
                            best_d = d;
                            best = Some(j);
                        }
                    }
                    let Some(j) = best else { break };
                    let to = self.enemies.pos[j];
                    self.events.push(SimEvent::ShotFired { from: from_pos, to });
                    self.events.push(SimEvent::Hit { pos: to });
                    self.enemies.hp[j] -= link_damage;
                    if self.enemies.hp[j] <= 0.0 {
                        self.dead_flags[j] = true;
                    }
                    hit.push(j);
                    last = j;
                    link_damage *= 0.6;
                }
            }
        }

        for i in (0..self.enemies.len()).rev() {
            if self.dead_flags[i] {
                self.kill_enemy(i);
            }
        }
    }

    // ------------------------------------------------------------------
    // Small tile helpers
    // ------------------------------------------------------------------

    fn for_each_tile_in_radius(
        &mut self,
        center: Vec2,
        radius: f32,
        mut f: impl FnMut(&mut Sim, usize),
    ) {
        let min_x = (center.x - radius).floor() as i32;
        let max_x = (center.x + radius).floor() as i32;
        let min_y = (center.y - radius).floor() as i32;
        let max_y = (center.y + radius).floor() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let tile = IVec2::new(x, y);
                let Some(idx) = self.grid.at(tile) else {
                    continue;
                };
                if tile.center().dist(center) <= radius {
                    f(self, idx);
                }
            }
        }
    }
}

/// Upgrade scaling: +50% per level for damage, cleaning, income, anode pull.
fn stat_mult(level: u8) -> f32 {
    1.0 + 0.5 * level.saturating_sub(1) as f32
}

/// Upgrade scaling: +60% per level for max integrity.
fn hp_mult(level: u8) -> f32 {
    1.0 + 0.6 * level.saturating_sub(1) as f32
}

/// Upgrade scaling: +10% per level for weapon range.
fn range_mult(level: u8) -> f32 {
    1.0 + 0.1 * level.saturating_sub(1) as f32
}

fn border_tiles(width: i32, height: i32) -> Vec<IVec2> {
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
                out.push(IVec2::new(x, y));
            }
        }
    }
    out
}

fn seed_rocks(content: &Content, grid: &mut Grid, rng: &mut Rng) {
    let interior_w = (grid.width - 2).max(0);
    let interior_h = (grid.height - 2).max(0);
    let interior_count = (interior_w * interior_h).max(0) as usize;
    let target = ((interior_count as f32 * content.map.obstacle_density).round() as usize)
        .min(interior_count);
    let mut placed = 0usize;
    let mut attempts = 0usize;
    let max_attempts = interior_count.saturating_mul(20).max(1);

    while placed < target && attempts < max_attempts {
        attempts += 1;
        let x = rng.int(1, grid.width - 1);
        let y = rng.int(1, grid.height - 1);
        let tile = IVec2::new(x, y);
        if (tile.x - grid.core_tile.x)
            .abs()
            .max((tile.y - grid.core_tile.y).abs())
            <= 4
        {
            continue;
        }
        let idx = grid.idx(tile);
        if grid.terrain[idx] != Terrain::Floor {
            continue;
        }
        if !all_spawns_reachable(content, grid, Some(idx)) {
            continue;
        }
        grid.terrain[idx] = Terrain::Rock;
        placed += 1;
    }
}

fn seed_rust_patches(content: &Content, grid: &mut Grid, rng: &mut Rng) {
    for _ in 0..content.map.rust_patches {
        let edge = rng.int(0, 4);
        let inset = rng.int(1, 6);
        let along_x = rng.int(2, (grid.width - 2).max(3));
        let along_y = rng.int(2, (grid.height - 2).max(3));
        let anchor = match edge {
            0 => IVec2::new(inset, along_y),
            1 => IVec2::new(grid.width - 1 - inset, along_y),
            2 => IVec2::new(along_x, inset),
            _ => IVec2::new(along_x, grid.height - 1 - inset),
        };
        let radius = rng.int(1, 4);
        let value = rng.f32(0.4, 0.8);
        for y in anchor.y - radius..=anchor.y + radius {
            for x in anchor.x - radius..=anchor.x + radius {
                let tile = IVec2::new(x, y);
                let Some(idx) = grid.at(tile) else {
                    continue;
                };
                if tile.center().dist(anchor.center()) <= radius as f32 {
                    grid.corrosion[idx] = grid.corrosion[idx].max(value);
                }
            }
        }
    }
}

fn passable_tile(content: &Content, grid: &Grid, idx: usize, extra_block: Option<usize>) -> bool {
    if extra_block == Some(idx) || grid.terrain[idx] != Terrain::Floor {
        return false;
    }
    match grid.structures[idx].as_ref() {
        Some(structure) => !content.structure(structure.kind).blocks_pathing,
        None => true,
    }
}

fn all_spawns_reachable(content: &Content, grid: &Grid, extra_block: Option<usize>) -> bool {
    let core_idx = grid.idx(grid.core_tile);
    if !passable_tile(content, grid, core_idx, extra_block) {
        return false;
    }
    let mut seen = vec![false; grid.terrain.len()];
    let mut queue = Vec::with_capacity(grid.terrain.len());
    seen[core_idx] = true;
    queue.push(core_idx);
    let mut head = 0usize;
    while head < queue.len() {
        let idx = queue[head];
        head += 1;
        for n in cardinal_neighbor_indices(grid, idx) {
            if !seen[n] && passable_tile(content, grid, n, extra_block) {
                seen[n] = true;
                queue.push(n);
            }
        }
    }
    grid.spawn_tiles.iter().all(|tile| seen[grid.idx(*tile)])
}

fn cardinal_neighbor_indices(grid: &Grid, idx: usize) -> impl Iterator<Item = usize> + '_ {
    let x = idx as i32 % grid.width;
    let y = idx as i32 / grid.width;
    [
        (x < grid.width - 1).then(|| idx + 1),
        (x > 0).then(|| idx - 1),
        (y < grid.height - 1).then(|| idx + grid.width as usize),
        (y > 0).then(|| idx - grid.width as usize),
    ]
    .into_iter()
    .flatten()
}

fn tile_of_pos(pos: Vec2) -> Option<IVec2> {
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return None;
    }
    Some(IVec2::new(pos.x.floor() as i32, pos.y.floor() as i32))
}

fn tile_of_idx(grid: &Grid, idx: usize) -> IVec2 {
    IVec2::new(idx as i32 % grid.width, idx as i32 / grid.width)
}

fn tile_center_of_idx(grid: &Grid, idx: usize) -> Vec2 {
    tile_of_idx(grid, idx).center()
}
