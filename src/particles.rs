//! Lightweight juice layer: particles, tracers, rings, floating text and
//! banners, all fed from `SimEvent`s. Everything is stored in tile-space
//! world coordinates and converted through `View` at draw time, so window
//! resizes Just Work.

use macroquad::prelude::*;
use oxidation_sim::{Content, SimEvent, Vec2 as SVec2};

use crate::render::View;

const FLASH_TIME: f32 = 0.35;
const BANNER_TIME: f32 = 2.0;

struct Particle {
    pos: SVec2,
    vel: SVec2,
    ttl: f32,
    max: f32,
    size: f32, // tile units
    color: Color,
}

struct Tracer {
    from: SVec2,
    to: SVec2,
    ttl: f32,
}

struct Ring {
    pos: SVec2,
    max_r: f32, // tile units
    ttl: f32,
    max: f32,
    color: Color,
}

struct FloatText {
    pos: SVec2,
    text: String,
    ttl: f32,
    max: f32,
    color: Color,
}

struct Banner {
    text: String,
    ttl: f32,
}

pub struct Particles {
    parts: Vec<Particle>,
    tracers: Vec<Tracer>,
    rings: Vec<Ring>,
    texts: Vec<FloatText>,
    banners: Vec<Banner>,
    core_flash: f32,
}

impl Particles {
    pub fn new() -> Self {
        Particles {
            parts: Vec::new(),
            tracers: Vec::new(),
            rings: Vec::new(),
            texts: Vec::new(),
            banners: Vec::new(),
            core_flash: 0.0,
        }
    }

    fn burst(&mut self, pos: SVec2, n: usize, color: Color, speed: f32, size: f32, ttl: f32) {
        for _ in 0..n {
            let a = macroquad::rand::gen_range(0.0, 1.0f32) * std::f32::consts::TAU;
            let s = speed * (0.4 + 0.6 * macroquad::rand::gen_range(0.0, 1.0f32));
            let t = ttl * (0.6 + 0.6 * macroquad::rand::gen_range(0.0, 1.0f32));
            self.parts.push(Particle {
                pos,
                vel: SVec2::new(a.cos() * s, a.sin() * s),
                ttl: t,
                max: t,
                size: size * (0.6 + 0.8 * macroquad::rand::gen_range(0.0, 1.0f32)),
                color,
            });
        }
    }

    /// Short center-screen toast for player feedback ("NEED 30 CP" etc).
    pub fn banner(&mut self, text: impl Into<String>) {
        self.banners.push(Banner {
            text: text.into(),
            ttl: 1.4,
        });
    }

    /// Small rust ring marking where an attacker squad was deployed.
    pub fn deploy_ring(&mut self, pos: SVec2) {
        self.rings.push(Ring {
            pos,
            max_r: 1.2,
            ttl: 0.5,
            max: 0.5,
            color: Color::new(0.85, 0.35, 0.08, 0.9),
        });
    }

    pub fn on_event(&mut self, ev: &SimEvent, content: &Content) {
        match *ev {
            SimEvent::ShotFired { from, to } => {
                self.tracers.push(Tracer {
                    from,
                    to,
                    ttl: 0.08,
                });
            }
            SimEvent::Hit { pos } => {
                self.burst(pos, 5, Color::new(1.0, 0.9, 0.4, 1.0), 3.0, 0.08, 0.25);
            }
            SimEvent::EnemySpawned { pos, .. } => {
                self.burst(pos, 4, Color::new(0.7, 0.2, 0.1, 1.0), 1.5, 0.08, 0.3);
            }
            SimEvent::EnemyDied { pos, kind } => {
                self.burst(pos, 12, Color::new(0.62, 0.28, 0.08, 1.0), 2.5, 0.12, 0.5);
                let reward = content.enemy(kind).scrap_reward;
                if reward > 0 {
                    self.texts.push(FloatText {
                        pos,
                        text: format!("+{reward}"),
                        ttl: 0.9,
                        max: 0.9,
                        color: Color::new(0.95, 0.8, 0.3, 1.0),
                    });
                }
            }
            SimEvent::StructurePlaced { tile, .. } => {
                self.burst(
                    tile.center(),
                    6,
                    Color::new(0.9, 0.9, 0.95, 1.0),
                    2.0,
                    0.07,
                    0.25,
                );
            }
            SimEvent::StructureUpgraded { tile, .. } => {
                self.burst(
                    tile.center(),
                    10,
                    Color::new(1.0, 0.8, 0.2, 1.0),
                    2.5,
                    0.09,
                    0.4,
                );
            }
            SimEvent::StructureDestroyed { tile, .. } => {
                self.burst(
                    tile.center(),
                    16,
                    Color::new(0.5, 0.45, 0.4, 1.0),
                    3.5,
                    0.14,
                    0.7,
                );
            }
            SimEvent::CorrosionBurst { pos, radius } => {
                self.rings.push(Ring {
                    pos,
                    max_r: radius,
                    ttl: 0.55,
                    max: 0.55,
                    color: Color::new(0.85, 0.35, 0.08, 0.9),
                });
            }
            SimEvent::WaveStarted { n } => {
                self.banners.push(Banner {
                    text: format!("WAVE {n}"),
                    ttl: BANNER_TIME,
                });
            }
            SimEvent::WaveCleared { n, bonus } => {
                self.banners.push(Banner {
                    text: format!("WAVE {n} CLEARED  +{bonus} SCRAP"),
                    ttl: BANNER_TIME,
                });
            }
            SimEvent::CoreHit { .. } => {
                self.core_flash = FLASH_TIME;
            }
            SimEvent::PhaseChanged(_) => {}
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.core_flash = (self.core_flash - dt).max(0.0);
        let damp = (1.0 - 4.0 * dt).max(0.0);
        self.parts.retain_mut(|p| {
            p.ttl -= dt;
            p.pos = p.pos + p.vel * dt;
            p.vel = p.vel * damp;
            p.ttl > 0.0
        });
        self.tracers.retain_mut(|t| {
            t.ttl -= dt;
            t.ttl > 0.0
        });
        self.rings.retain_mut(|r| {
            r.ttl -= dt;
            r.ttl > 0.0
        });
        self.texts.retain_mut(|t| {
            t.ttl -= dt;
            t.pos.y -= 0.8 * dt;
            t.ttl > 0.0
        });
        self.banners.retain_mut(|b| {
            b.ttl -= dt;
            b.ttl > 0.0
        });
    }

    /// World-space effects (above enemies, below UI).
    pub fn draw(&self, v: &View) {
        for t in &self.tracers {
            let a = v.world_to_px(t.from);
            let b = v.world_to_px(t.to);
            let alpha = (t.ttl / 0.08).clamp(0.0, 1.0);
            draw_line(a.x, a.y, b.x, b.y, 2.0, Color::new(1.0, 0.95, 0.6, alpha));
        }
        for r in &self.rings {
            let p = v.world_to_px(r.pos);
            let t = 1.0 - r.ttl / r.max;
            let mut c = r.color;
            c.a *= 1.0 - t;
            draw_circle_lines(p.x, p.y, r.max_r * t * v.tile_px, 2.5, c);
        }
        for p in &self.parts {
            let c = v.world_to_px(p.pos);
            let mut col = p.color;
            col.a *= (p.ttl / p.max).clamp(0.0, 1.0);
            draw_circle(c.x, c.y, (p.size * v.tile_px).max(1.0), col);
        }
        for t in &self.texts {
            let c = v.world_to_px(t.pos);
            let mut col = t.color;
            col.a *= (t.ttl / t.max).clamp(0.0, 1.0);
            let fs = (v.tile_px * 0.5).max(10.0);
            let d = measure_text(&t.text, None, fs as u16, 1.0);
            draw_text(&t.text, c.x - d.width * 0.5, c.y, fs, col);
        }
    }

    /// Screen-space effects (above everything but the sidebar).
    pub fn draw_screen(&self, v: &View) {
        // Wave banners, centered at the top of the map area.
        let cx = v.origin.x + v.map_px.x * 0.5;
        let mut y = v.origin.y + 64.0;
        for (i, b) in self.banners.iter().enumerate() {
            let alpha = (b.ttl / 0.5).min(1.0);
            let fs = 44.0 - i as f32 * 8.0;
            let d = measure_text(&b.text, None, fs as u16, 1.0);
            draw_text(
                &b.text,
                cx - d.width * 0.5,
                y,
                fs,
                Color::new(1.0, 0.85, 0.4, alpha),
            );
            y += fs + 8.0;
        }
        // Red screen-edge flash when the core is hit.
        if self.core_flash > 0.0 {
            let a = self.core_flash / FLASH_TIME * 0.45;
            let c = Color::new(0.9, 0.05, 0.05, a);
            let (sw, sh) = (screen_width(), screen_height());
            let t = 28.0;
            draw_rectangle(0.0, 0.0, sw, t, c);
            draw_rectangle(0.0, sh - t, sw, t, c);
            draw_rectangle(0.0, 0.0, t, sh, c);
            draw_rectangle(sw - t, 0.0, t, sh, c);
        }
    }
}
