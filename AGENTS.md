# Oxidation

Rust tower-defense where the enemy is corrosion itself. Workspace:

- `sim/` — `oxidation-sim`: pure deterministic sim (no rendering deps). Fixed
  30 Hz `Sim::tick()`. Public API is frozen in `sim/src/sim.rs` + `types.rs`.
- `src/` — macroquad app: input/render/UI, drives the sim.
- `data/*.ron` — towers/enemies/waves, loaded via `include_str!` (WASM-safe).

## Commands

- Sim tests: `cargo test -p oxidation-sim`
- Build/run native: `cargo run --release`
- WASM: `./build-wasm.sh` then serve `dist/` (e.g. `python3 -m http.server -d dist`)
- Headless smoke test: `xvfb-run -a cargo run --release`

## Conventions

- Sim must stay deterministic: the in-house `Rng` (xoshiro256**) in sim.rs is
  the only randomness source — no `rand` crate (keeps saves serializable and
  wasm free of getrandom), no `Instant`/`SystemTime`.
- Sim internals may be refactored freely; the `Sim` method signatures and the
  public types in `types.rs`/`content.rs` are the app contract.
- Two modes via `Side::{Defender, Attacker}`: defender builds against waves;
  attacker spends CP (income scales with corrosion coverage) to send squads
  against an auto-built AI fortress. Victory = `Phase::Won`.
- Structures upgrade to `MAX_LEVEL` (3): +50% stats, +60% integrity, +10%
  range per level via `stat_mult`/`hp_mult`/`range_mult` in sim.rs.
- App-side controls: P pause, G speed cycle (1-3x). These never touch the
  sim — speed just multiplies frame time into the fixed-step accumulator.
- Persistence: `Sim::save()/restore()` (RON, SAVE_VERSION in sim.rs). App-side
  `src/storage.rs` is a keyed string-slot store — localStorage on wasm
  (miniquad plugin in index.html takes key+value pointers) and
  `oxidation-{key}.ron` files on native. Slots: "save" (sim snapshot,
  autosaved dirty-flag + 10s; finished runs wipe it) and "best" (best
  defender wave cleared).
- Audio: `src/sound.rs` synthesizes WAVs procedurally at startup (no assets)
  and maps SimEvents to throttled `play_sound` calls.
- Keys: P pause, G speed 1x/2x/3x, K debug-drops a 200-mite stress swarm.
- Touch: first `touches()` event flips `App::touch_ui` — bigger palette
  rows, an on-screen verb bar (BUILD/DEMOL/REPAIR/UPGR/WAVE/II/speed/MENU
  via `ui::touch_buttons`/`touch_action_at`), tap-to-continue overlays, and
  `app.verb` selects the tap verb (keyboard X/R/E chords still override).
  Narrow screens (<700px) give the sidebar 55% instead of 75%.
