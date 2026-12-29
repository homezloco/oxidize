use crate::types::{EnemyKind, StructureKind};
use serde::Deserialize;

/// All data-driven content. Loaded once from RON by the app via
/// `Content::from_ron(towers_ron, enemies_ron, waves_ron)` (strings typically
/// baked in with `include_str!` so the WASM build needs no filesystem).
#[derive(Debug, Clone)]
pub struct Content {
    pub map: MapDef,
    pub starting_scrap: u32,
    pub core_hp: f32,
    /// Fraction of build cost refunded on demolish.
    pub refund_fraction: f32,
    /// Repair cost = cost * repair_fraction * missing_hp_fraction.
    pub repair_fraction: f32,
    /// Structure hp lost per second = tile corrosion * corrosion_dps.
    pub corrosion_dps: f32,
    /// How fast corrosion diffuses toward more-corroded neighbors (per tick).
    pub corrosion_spread: f32,
    /// Waves beyond `waves.len()` repeat the last defined wave scaled by
    /// count * count_growth^n, hp * hp_growth^n.
    pub wave_count_growth: f32,
    pub wave_hp_growth: f32,
    pub structures: Vec<StructureDef>,
    pub enemies: Vec<EnemyDef>,
    pub waves: Vec<WaveDef>,
}

impl Content {
    pub fn from_ron(
        towers: &str,
        enemies: &str,
        waves: &str,
    ) -> Result<Self, ron::error::SpannedError> {
        let t: TowersFile = ron::from_str(towers)?;
        let e: EnemiesFile = ron::from_str(enemies)?;
        let w: WavesFile = ron::from_str(waves)?;
        Ok(Content {
            map: w.map,
            starting_scrap: t.starting_scrap,
            core_hp: t.core_hp,
            refund_fraction: t.refund_fraction,
            repair_fraction: t.repair_fraction,
            corrosion_dps: t.corrosion_dps,
            corrosion_spread: t.corrosion_spread,
            wave_count_growth: e.wave_count_growth,
            wave_hp_growth: e.wave_hp_growth,
            structures: t.structures,
            enemies: e.enemies,
            waves: w.waves,
        })
    }

    pub fn structure(&self, kind: StructureKind) -> &StructureDef {
        self.structures
            .iter()
            .find(|d| d.kind == kind)
            .expect("missing StructureDef")
    }
    pub fn enemy(&self, kind: EnemyKind) -> &EnemyDef {
        self.enemies
            .iter()
            .find(|d| d.kind == kind)
            .expect("missing EnemyDef")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MapDef {
    /// Grid dimensions in tiles.
    pub width: i32,
    pub height: i32,
    /// Random rock obstacles (seeded), as a fraction of interior tiles.
    #[serde(default)]
    pub obstacle_density: f32,
    /// Number of pre-corroded blobs seeded near map edges.
    #[serde(default)]
    pub rust_patches: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StructureDef {
    pub kind: StructureKind,
    pub name: String,
    #[serde(default)]
    pub cost: u32,
    #[serde(default)]
    pub integrity: f32,
    /// Blocks ground pathing (walls, turrets...). Scrubbers/etc may be false.
    #[serde(default)]
    pub blocks_pathing: bool,
    /// Attack range in tiles; 0 = no weapon.
    #[serde(default)]
    pub range: f32,
    #[serde(default)]
    pub damage: f32,
    /// Shots per second.
    #[serde(default)]
    pub fire_rate: f32,
    /// Scrubber: removes corrosion within this radius at clean_rate/sec.
    #[serde(default)]
    pub clean_radius: f32,
    #[serde(default)]
    pub clean_rate: f32,
    /// Multiplier on incoming corrosion damage (0 = immune, 1 = normal).
    #[serde(default)]
    pub corrosion_resist: f32,
    /// Extractor income.
    #[serde(default)]
    pub scrap_per_sec: f32,
    /// Anode: pulls corrosion from neighbors into its own tile.
    #[serde(default)]
    pub rust_attraction: f32,
    /// Electrolysis: extra enemies the shot arcs to (0 = single target).
    #[serde(default)]
    pub chain: u8,
    /// Electrolysis: max hop distance between chained targets, in tiles.
    #[serde(default = "default_chain_range")]
    pub chain_range: f32,
}

fn default_chain_range() -> f32 {
    2.5
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnemyDef {
    pub kind: EnemyKind,
    pub name: String,
    #[serde(default)]
    pub hp: f32,
    /// Tiles per second.
    #[serde(default)]
    pub speed: f32,
    /// Damage dealt to core on contact (then despawns, unless core_dps > 0).
    #[serde(default)]
    pub core_damage: f32,
    #[serde(default)]
    pub scrap_reward: u32,
    /// Corrosion added to the tile underneath, per second (rust trail).
    #[serde(default)]
    pub corrosion_rate: f32,
    /// hp/s regained, scaled by tile corrosion (rust heals rust).
    #[serde(default)]
    pub rust_heal: f32,
    /// Ignores walls/flow; moves straight at the core.
    #[serde(default)]
    pub flies: bool,
    /// Corrosion burst radius released on death (0 = none).
    #[serde(default)]
    pub death_burst: f32,
    /// Bloom: periodically plants a corrosion patch of this radius.
    #[serde(default)]
    pub plant_radius: f32,
    /// If > 0: on reaching the core, stays and deals this damage/sec
    /// instead of despawning (IronEater).
    #[serde(default)]
    pub core_dps: f32,
    /// Render hint: body size as a fraction of a tile.
    #[serde(default)]
    pub size: f32,
    /// Attacker mode: CP cost to spawn one squad.
    #[serde(default)]
    pub spawn_cost: u32,
    /// Attacker mode: enemies spawned per squad.
    #[serde(default)]
    pub squad_count: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpawnGroup {
    pub kind: EnemyKind,
    pub count: u32,
    /// Seconds into the wave before this group starts spawning.
    #[serde(default)]
    pub start: f32,
    /// Seconds between individual spawns.
    #[serde(default = "one")]
    pub interval: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct WaveDef {
    pub groups: Vec<SpawnGroup>,
    /// Scrap bonus when the wave is cleared.
    #[serde(default)]
    pub bonus: u32,
}

// -- File shapes (private; merged into Content) --

#[derive(Deserialize)]
struct TowersFile {
    starting_scrap: u32,
    core_hp: f32,
    refund_fraction: f32,
    repair_fraction: f32,
    corrosion_dps: f32,
    corrosion_spread: f32,
    structures: Vec<StructureDef>,
}

#[derive(Deserialize)]
struct EnemiesFile {
    wave_count_growth: f32,
    wave_hp_growth: f32,
    enemies: Vec<EnemyDef>,
}

#[derive(Deserialize)]
struct WavesFile {
    map: MapDef,
    waves: Vec<WaveDef>,
}
