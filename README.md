# Oxidation

A tower defense where the enemy is corrosion itself. Build metal structures
on a grid; waves of rust creatures spawn at the map edges and path toward the
**Pristine Ingot** at the center. Corrosion spreads tile by tile — it damages
your structures and *heals* the enemies crawling through it. Keep the Ingot
shiny.

- `sim/` — `oxidation-sim`: pure deterministic 30 Hz simulation, no rendering
  deps. Saves are byte-exact replays.
- `src/` — this macroquad app: rendering, input, HUD, particles, procedural
  audio.
- `data/*.ron` — towers / enemies / waves, baked in via `include_str!`
  (WASM-safe).

Two ways to play, chosen on the title screen when starting a fresh run:

- **Defend the Ingot** (`D`) — classic tower defense: build structures,
  survive the waves. Clears your personal best-wave record into persistent
  storage.
- **Become the Rust** (`R`) — attacker mode: spend Corrosion Points to send
  squads of rust creatures from the map edge against an auto-built AI
  fortress that rebuilds what you destroy. Corrosion coverage drives your CP
  income — spreading rust funds the army.

## Structures

| Structure          | Role                                                            |
|--------------------|-----------------------------------------------------------------|
| Wall               | Cheap high-integrity blocker                                    |
| Zinc Turret        | Basic single-target DPS                                         |
| Scrubber           | Cleans corrosion off nearby tiles                               |
| Scrap Extractor    | Scrap income — but rusts fast (economy = risk)                  |
| Galvanizer         | Slows corrosion spread around it                                |
| Sacrificial Anode  | Pulls corrosion onto itself to protect neighbors                |
| Electrolyzer       | Chain lightning — shots arc to 2 extra enemies, 60% dmg per hop |

Structures upgrade to **level 3** (`E` + click): +50% stats, +60% integrity,
+10% range per level.

## Touch / mobile

The game detects touch input automatically and switches to a touch UI:

- Palette rows get taller tap targets; the sidebar widens on portrait phones
- A **verb bar** appears at the bottom of the map: `BUILD` / `DEMOL` /
  `REPAIR` / `UPGR` pick the tap verb, plus `WAVE`, pause, speed and `MENU`
  buttons
- Title-screen options and end screens are tappable
- The page disables pull-to-refresh, pinch-zoom and text selection over the
  canvas; playable standalone when added to the home screen

## Controls

| Input                | Defender                            | Attacker ("Be the Rust")            |
|----------------------|-------------------------------------|-------------------------------------|
| `1`–`7` / `1`–`5`    | Select structure from build palette | Select squad from deploy palette    |
| Left mouse           | Place selected structure            | Send squad (on a glowing edge tile) |
| `X` + Left mouse     | Demolish structure (partial refund) | —                                   |
| `R` + Left mouse     | Repair damaged structure            | —                                   |
| `E` + Left mouse     | Upgrade structure (max level 3)     | —                                   |
| `Space`              | Start the next wave (build phase)   | —                                   |
| `P`                  | Pause / resume                      | Pause / resume                      |
| `G`                  | Cycle speed 1x → 2x → 3x            | Cycle speed                         |
| `F`                  | Toggle flow-field debug overlay     | Toggle flow-field debug overlay     |
| `K`                  | Debug: drop a 200-mite swarm        | Debug: drop a 200-mite swarm        |
| `Esc`                | Deselect                            | Deselect                            |
| `Q`                  | Abandon run → mode select           | Abandon run → mode select           |
| `Enter`              | Back to mode select (game over)     | Back to mode select (victory/defeat)|

| Mode select          |                                                              |
|----------------------|--------------------------------------------------------------|
| `D` / `R`            | Start a Defender / Attacker run (skipped when a save resumes) |

## Persistence

The run autosaves continuously — close the tab and it resumes exactly where
you left off (wave, structures, corrosion map, mid-wave enemies, RNG state).
Finished runs wipe their save. On wasm the save lives in `localStorage`; on
native it's `oxidation-save.ron`. Your best cleared wave persists
independently in a second slot and is shown on the title screen.

## Run natively

```sh
cargo run --release
```

Headless smoke test (CI-friendly):

```sh
xvfb-run -a cargo run --release
```

## Build for the web

```sh
rustup target add wasm32-unknown-unknown   # once
./build-wasm.sh
cd dist && python3 -m http.server 8000     # or any static file server
```

Open http://localhost:8000 — the page loads `./oxidation.wasm` via the
standard macroquad JS glue.

## Tests

```sh
cargo test -p oxidation-sim
```

22 tests cover determinism (seeded sims diverge identically post-restore),
flow-field connectivity, corrosion mechanics, wave lifecycle, attacker-mode
fortress validity, save round-trips, chain-lightning arcs, and a scripted
**balance benchmark** — a casual strategy must clear wave 5 across multiple
seeds, so accidental difficulty regressions fail CI.
