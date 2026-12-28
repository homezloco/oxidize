#!/usr/bin/env bash
# Build Oxidation for the web (wasm32-unknown-unknown) and stage dist/.
set -euo pipefail
cd "$(dirname "$0")"

cargo build --release --target wasm32-unknown-unknown

mkdir -p dist
cp target/wasm32-unknown-unknown/release/oxidation.wasm dist/oxidation.wasm
cp index.html dist/index.html
cp favicon.png dist/favicon.png

# Cache-bust the wasm URL so browsers never serve a stale build.
sed -i "s|oxidation\.wasm|oxidation.wasm?v=$(date +%s)|" dist/index.html

# macroquad's miniquad JS glue (bundled so dist/ is self-contained)
MQ_JS=$(find "$HOME/.cargo/registry/src" -name mq_js_bundle.js -path "*macroquad*" | head -1)
cp "$MQ_JS" dist/mq_js_bundle.js

echo "Built dist/ — serve it with any static file server, e.g.:"
echo "  cd dist && python3 -m http.server 8000"
echo "then open http://localhost:8000"
