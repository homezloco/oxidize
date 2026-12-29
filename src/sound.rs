//! Procedural audio: all SFX are synthesized at startup into tiny WAV blobs
//! (mono 16-bit PCM) and played through macroquad's audio. No asset files,
//! which keeps the wasm bundle self-contained.

use macroquad::audio::{load_sound_from_bytes, play_sound, PlaySoundParams, Sound};
use macroquad::prelude::get_time;
use oxidation_sim::SimEvent;

const RATE: u32 = 22_050;

/// Encode 16-bit mono PCM samples into a complete RIFF/WAV byte string.
fn wav(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 2).to_le_bytes()); // byte rate
    b.extend_from_slice(&2u16.to_le_bytes()); // block align
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

/// Waveform at time t for a linear frequency sweep from f0 to f1 Hz.
fn sweep(wave: u8, f0: f32, f1: f32, t: f32, dur: f32) -> f32 {
    let phase = 2.0 * std::f32::consts::PI * (f0 * t + (f1 - f0) * t * t / (2.0 * dur));
    match wave {
        0 => phase.sin(),                                        // sine
        1 => (phase / std::f32::consts::PI).fract() * 2.0 - 1.0, // saw
        _ => {
            if phase.sin() >= 0.0 {
                1.0
            } else {
                -1.0
            }
        } // square
    }
}

/// Render `dur` seconds of a sweep (or `f0`-Hz noise when `noise=true`),
/// with a linear fade-out so it doesn't click.
fn synth(wave: u8, f0: f32, f1: f32, dur: f32, vol: f32, noise: bool) -> Vec<i16> {
    let n = (dur * RATE as f32) as usize;
    let mut lfsr: u32 = 0xACE1;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let env = 1.0 - i as f32 / n as f32;
            let v = if noise {
                // Linear-feedback shift register — cheap white noise.
                lfsr = (lfsr >> 1) ^ ((lfsr & 1) * 0xE000);
                ((lfsr & 0xFFFF) as f32 / 32768.0) - 1.0
            } else {
                sweep(wave, f0, f1, t, dur)
            };
            (v * env * vol * 12000.0) as i16
        })
        .collect()
}

/// A short ascending arpeggio — used for the win screen.
fn arpeggio(freqs: &[f32], note_dur: f32, vol: f32) -> Vec<i16> {
    let n = (note_dur * RATE as f32) as usize;
    let mut out = Vec::with_capacity(n * freqs.len());
    for &f in freqs {
        for j in 0..n {
            let t = j as f32 / RATE as f32;
            let env = 1.0 - j as f32 / n as f32;
            out.push((sweep(0, f, f, t, note_dur) * env * vol * 12000.0) as i16);
        }
    }
    out
}

pub struct Sounds {
    shoot: Sound,
    chain: Sound,
    hit: Sound,
    die: Sound,
    place: Sound,
    wave: Sound,
    win: Sound,
    lose: Sound,
    /// Wall-clock time each spammy channel last played, for throttling.
    last: [f64; 4],
}

impl Sounds {
    pub async fn load() -> Sounds {
        async fn mk(samples: Vec<i16>) -> Sound {
            load_sound_from_bytes(&wav(&samples))
                .await
                .expect("synth wav decode failed")
        }
        // ~1.5s of samples total — sequential loads are fine.
        Sounds {
            shoot: mk(synth(1, 900.0, 250.0, 0.06, 0.9, false)).await,
            chain: mk(synth(1, 1600.0, 300.0, 0.05, 0.7, false)).await,
            hit: mk(synth(0, 0.0, 0.0, 0.03, 0.5, true)).await,
            die: mk(synth(1, 320.0, 60.0, 0.14, 0.9, false)).await,
            place: mk(synth(0, 520.0, 640.0, 0.05, 0.7, false)).await,
            wave: mk(synth(2, 220.0, 440.0, 0.35, 0.6, false)).await,
            win: mk(arpeggio(&[392.0, 523.0, 659.0, 784.0], 0.22, 0.8)).await,
            lose: mk(synth(0, 220.0, 55.0, 0.7, 0.9, false)).await,
            last: [0.0; 4],
        }
    }

    /// Play `sound` if at least `min_gap` wall-seconds passed since `last`,
    /// which it updates. Static so callers can split-borrow `self.last` and
    /// a `Sound` field.
    fn blip(last: &mut f64, sound: &Sound, min_gap: f64, vol: f32) {
        let now = get_time();
        if now - *last >= min_gap {
            *last = now;
            play_sound(
                sound,
                PlaySoundParams {
                    looped: false,
                    volume: vol,
                },
            );
        }
    }

    /// Map a sim event onto a sound. Spammy channels (shots, hits, deaths,
    /// spawns) are throttled so a 200-mite wave doesn't stack 200 samples.
    pub fn on_event(&mut self, ev: &SimEvent) {
        match ev {
            SimEvent::ShotFired { .. } => Self::blip(&mut self.last[0], &self.shoot, 0.06, 0.35),
            SimEvent::Hit { .. } => Self::blip(&mut self.last[1], &self.hit, 0.08, 0.3),
            SimEvent::EnemyDied { .. } => Self::blip(&mut self.last[2], &self.die, 0.07, 0.4),
            SimEvent::EnemySpawned { .. } => Self::blip(&mut self.last[3], &self.chain, 0.10, 0.2),
            SimEvent::StructurePlaced { .. } | SimEvent::StructureUpgraded { .. } => {
                play_sound(
                    &self.place,
                    PlaySoundParams {
                        looped: false,
                        volume: 0.6,
                    },
                );
            }
            SimEvent::WaveStarted { .. } => play_sound(
                &self.wave,
                PlaySoundParams {
                    looped: false,
                    volume: 0.7,
                },
            ),
            SimEvent::PhaseChanged(oxidation_sim::Phase::Won) => play_sound(
                &self.win,
                PlaySoundParams {
                    looped: false,
                    volume: 0.8,
                },
            ),
            SimEvent::PhaseChanged(oxidation_sim::Phase::Lost) => play_sound(
                &self.lose,
                PlaySoundParams {
                    looped: false,
                    volume: 0.8,
                },
            ),
            _ => {}
        }
    }
}
