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
- Touch: first `touches()` event flips `App::touch_ui` — the palette
  becomes tappable cards, verb buttons live in the bottom panel
  (BUILD/DEMOL/REPAIR/UPGR then FIX ALL/WAVE/II/speed/MENU via
  `ui::touch_buttons`/`touch_action_at`), tap-to-continue overlays, and
  `app.verb` selects the tap verb (keyboard X/R/E chords still override).
  FIX ALL (`TouchAction::FixAll`) repairs every damaged structure,
  most-damaged-first, until scrap runs out.
- Aim mode: while a build/verb selection is armed in touch UI, a
  single-finger drag on the map drives an aim cursor with a live ghost
  (green/red validity, range ring for towers) instead of panning, and the
  release applies at that tile — panning is then two-finger only. With no
  verb armed, one finger pans as before. `FrameInput` carries the aim
  state; the ghost offset math lives in `draw_build_ghost`/`draw_verb_ghost`.
- HUD extras: `DMG n` count of damaged structures in the stats line;
  structures under 35% integrity flash a red outline; a FIT chip in the
  map's top-right (zoomed-in only) resets the camera on tap.
- Layout: portrait screens (`sh > sw`) drop the right sidebar — the map
  fills the width and a bottom panel holds stats/verbs/palette
  (`ui::panel_height` feeds `View::new`; portrait maps are width-bound, so
  panel height costs no map size). Landscape keeps the sidebar.
- Input: `App::cam` adds pinch-zoom and drag-pan on top of the
  fit-to-region view. `collect_presses` must run exactly once per frame —
  it consumes `touches()` deltas into a `FrameInput` (taps fire on
  touch-Ended under `TAP_SLOP`; drags pan; two fingers pinch), so a second
  call in the same frame eats every gesture. WebViews fire a synthetic
  mousedown ~300ms after touchend — mouse presses are suppressed while a
  touch is active or recent. Touch input arrives three ways: `touches()`
  (device px — divide by `screen_dpi_scale`), synthesized mouse, and the
  JS tap queue in index.html (CSS px — the only channel in some WebViews,
  dropped once a real touch is seen).
- macroquad's built-in font is ASCII-ish: `—`, `▶` and other General
  Punctuation glyphs render as boxes; `×` (Latin-1) is fine. Keep HUD
  strings to ASCII.
- Corrosion pressure is intentional design: `update_corrosion` +
  `update_structure_corrosion_damage` run every tick in every phase,
  including build — structures on corroded tiles take
  `corrosion × corrosion_dps × corrosion_resist` dps continuously, and
  corrosion never recedes on its own (scrubbers/galvanizers/anodes/repair
  are the counters).
