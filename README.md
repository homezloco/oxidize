# Oxidation

A tower defense where the enemy is corrosion itself. Build metal structures
on a grid; waves of rust creatures spawn at the map edges and path toward the
**Pristine Ingot** at the center. Corrosion spreads tile by tile — it damages
your structures and *heals* the enemies crawling through it. Keep the Ingot
shiny.

- `sim/` — `oxidation-sim`: pure deterministic 30 Hz simulation, no rendering deps.
- `src/` — this macroquad app: rendering, input, HUD, particles.
- `data/*.ron` — towers / enemies / waves, baked in via `include_str!` (WASM-safe).

Two ways to play, chosen on the title screen when starting a fresh run:

- **Defend the Ingot** (`D`) — classic tower defense: build structures,
  survive the waves.
- **Become the Rust** (`R`) — attacker mode: spend Corrosion Points to send
  squads of rust creatures from the map edge against an AI-built fortress.
  Corrosion coverage drives your CP income.

## Controls

| Input                | Defender                            | Attacker ("Be the Rust")            |
|----------------------|-------------------------------------|-------------------------------------|
| `1`–`6` / `1`–`5`    | Select structure from build palette | Select squad from deploy palette    |
| Left mouse           | Place selected structure            | Send squad (on a glowing edge tile) |
| `X` + Left mouse     | Demolish structure (partial refund) | —                                   |
| `R` + Left mouse     | Repair damaged structure            | —                                   |
| `Space`              | Start the next wave (build phase)   | —                                   |
| `F`                  | Toggle flow-field debug overlay     | Toggle flow-field debug overlay     |
| `Esc`                | Deselect                            | Deselect                            |
| `Enter`              | Back to mode select (game over)     | Back to mode select (victory/defeat)|

| Mode select          |                                     |
|----------------------|-------------------------------------|
| `D` / `R`            | Start a Defender / Attacker run (shown only with no save to resume) |

## Run natively

```sh
cargo run --release
```

## Build for the web

```sh
rustup target add wasm32-unknown-unknown   # once
./build-wasm.sh
cd dist && python3 -m http.server 8000     # or any static file server
```

Open http://localhost:8000 — the page loads `./oxidation.wasm` via the
standard macroquad JS glue.
