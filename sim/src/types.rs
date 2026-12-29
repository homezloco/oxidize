use serde::{Deserialize, Serialize};

/// Fixed simulation rate. One `Sim::tick()` advances `DT` seconds.
pub const TICKS_PER_SEC: u32 = 30;
pub const DT: f32 = 1.0 / TICKS_PER_SEC as f32;

// ---------------------------------------------------------------------------
// Math (own types on purpose: no glam dependency, converts trivially in the app)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Vec2 { x: 0.0, y: 0.0 };
    pub const fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn normalized(self) -> Self {
        let l = self.length();
        if l > 1e-6 {
            Vec2::new(self.x / l, self.y / l)
        } else {
            Vec2::ZERO
        }
    }
    pub fn dist(self, o: Vec2) -> f32 {
        Vec2::new(self.x - o.x, self.y - o.y).length()
    }
}

impl std::ops::Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, s: f32) -> Vec2 {
        Vec2::new(self.x * s, self.y * s)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IVec2 {
    pub x: i32,
    pub y: i32,
}

impl IVec2 {
    pub const ZERO: Self = IVec2 { x: 0, y: 0 };
    pub const fn new(x: i32, y: i32) -> Self {
        IVec2 { x, y }
    }
    /// Center of this tile in tile-space coordinates.
    pub fn center(self) -> Vec2 {
        Vec2::new(self.x as f32 + 0.5, self.y as f32 + 0.5)
    }
}

// ---------------------------------------------------------------------------
// Game vocabulary
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum StructureKind {
    Wall,
    Turret,
    Scrubber,
    Extractor,
    Galvanizer,
    Anode,
    /// Chain-lightning tower: primary shot arcs to nearby enemies.
    Electrolysis,
    Core,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum EnemyKind {
    /// Fast, cheap, swarms in the hundreds.
    Mite,
    /// Slow tank, leaves a rust trail.
    Sludge,
    /// Plants corrosion patches at range.
    Bloom,
    /// Flies: ignores walls and flow field, drifts straight at the core.
    Cloud,
    /// Boss: reaches the core and chews on it continuously.
    IronEater,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Side {
    Defender,
    Attacker,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Phase {
    /// Player is building; next wave waits for `Sim::start_wave()`.
    Build,
    /// A wave is active (spawn queue non-empty or enemies alive).
    Combat,
    /// Core destroyed while defending.
    Lost,
    /// Core destroyed while attacking.
    Won,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Terrain {
    /// Buildable, pathable.
    Floor,
    /// Rock: not buildable, blocks ground pathing.
    Rock,
}

// ---------------------------------------------------------------------------
// Grid / world state (all flat arrays, struct-of-arrays style)
// ---------------------------------------------------------------------------

/// Highest structure upgrade level (structures start at 1).
pub const MAX_LEVEL: u8 = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Structure {
    pub kind: StructureKind,
    pub hp: f32,
    pub max_hp: f32,
    /// Upgrade level, 1..=MAX_LEVEL.
    pub level: u8,
}

#[derive(Clone)]
pub struct Grid {
    pub width: i32,
    pub height: i32,
    /// Per-tile terrain.
    pub terrain: Vec<Terrain>,
    /// Per-tile corrosion, 0.0 (shiny) ..= 1.0 (fully rusted).
    pub corrosion: Vec<f32>,
    /// Per-tile structure slot.
    pub structures: Vec<Option<Structure>>,
    /// Per-tile unit direction pointing toward the core along the shortest
    /// unblocked path. IVec2::ZERO where unreachable or on the core.
    /// Recomputed whenever blocking structures change.
    pub flow: Vec<IVec2>,
    /// Tiles where enemies spawn (map edges).
    pub spawn_tiles: Vec<IVec2>,
    /// The core's tile.
    pub core_tile: IVec2,
}

impl Grid {
    pub fn contains(&self, p: IVec2) -> bool {
        p.x >= 0 && p.y >= 0 && p.x < self.width && p.y < self.height
    }
    pub fn idx(&self, p: IVec2) -> usize {
        (p.y * self.width + p.x) as usize
    }
    pub fn at(&self, p: IVec2) -> Option<usize> {
        self.contains(p).then(|| self.idx(p))
    }
    pub fn structure(&self, p: IVec2) -> Option<&Structure> {
        self.at(p).and_then(|i| self.structures[i].as_ref())
    }
    pub fn corrosion(&self, p: IVec2) -> f32 {
        self.at(p).map(|i| self.corrosion[i]).unwrap_or(0.0)
    }
    pub fn flow(&self, p: IVec2) -> IVec2 {
        self.at(p).map(|i| self.flow[i]).unwrap_or(IVec2::ZERO)
    }
    /// 4-connected neighbors in bounds.
    pub fn neighbors4(&self, p: IVec2) -> impl Iterator<Item = IVec2> + '_ {
        const DIRS: [IVec2; 4] = [
            IVec2 { x: 1, y: 0 },
            IVec2 { x: -1, y: 0 },
            IVec2 { x: 0, y: 1 },
            IVec2 { x: 0, y: -1 },
        ];
        DIRS.iter()
            .map(move |d| IVec2::new(p.x + d.x, p.y + d.y))
            .filter(|n| self.contains(*n))
    }
}

/// Enemy storage: parallel arrays, swap-remove on death.
/// `prev_pos` is the position at the previous tick, for render interpolation.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Enemies {
    pub pos: Vec<Vec2>,
    pub prev_pos: Vec<Vec2>,
    /// Facing/move direction (unit-ish) for render orientation.
    pub dir: Vec<Vec2>,
    pub hp: Vec<f32>,
    pub max_hp: Vec<f32>,
    pub kind: Vec<EnemyKind>,
}

impl Enemies {
    pub fn len(&self) -> usize {
        self.pos.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Sim -> render event channel
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub enum SimEvent {
    EnemySpawned {
        pos: Vec2,
        kind: EnemyKind,
    },
    EnemyDied {
        pos: Vec2,
        kind: EnemyKind,
    },
    /// Turret fired. `from`/`to` in tile-space world coords.
    ShotFired {
        from: Vec2,
        to: Vec2,
    },
    /// Enemy took a hit at pos.
    Hit {
        pos: Vec2,
    },
    StructurePlaced {
        tile: IVec2,
        kind: StructureKind,
    },
    StructureUpgraded {
        tile: IVec2,
        kind: StructureKind,
    },
    /// Structure died (corrosion or chewed through).
    StructureDestroyed {
        tile: IVec2,
        kind: StructureKind,
    },
    /// Corrosion visibly burst outward (sludge death, bloom plant, etc).
    CorrosionBurst {
        pos: Vec2,
        radius: f32,
    },
    WaveStarted {
        n: u32,
    },
    WaveCleared {
        n: u32,
        bonus: u32,
    },
    CoreHit {
        hp: f32,
    },
    PhaseChanged(Phase),
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceError {
    OutOfBounds,
    Occupied,
    NotAffordable,
    /// Rock, core tile, spawn tile, or other reserved tile.
    NotPlaceable,
    /// Ground enemies need at least one path from spawns to core.
    WouldBlockPath,
}
