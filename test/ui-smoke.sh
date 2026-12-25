#!/bin/sh
# Prueba de humo de la interfaz con la app real (Linux con Xvfb e ImageMagick). Uso: test/ui-smoke.sh <carpeta capturas>
set -e
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SHOTS=${1:-/tmp/vsvoxi-shots}
mkdir -p "$SHOTS"; rm -f "$SHOTS"/*.png
DATA=$(mktemp -d)
ffmpeg -hide_banner -loglevel error -f lavfi -i "sine=frequency=330:duration=4" -af "volume=6,apulsator=hz=1.5" -ar 22050 "$DATA/voz_de_prueba.wav"
cp "$DATA/voz_de_prueba.wav" "$DATA/marta_muestra.wav"
echo nada > "$DATA/notas.txt"
ffmpeg -hide_banner -loglevel error -f lavfi -i "color=c=purple:s=300x300" -frames:v 1 "$DATA/caratula.jpg"
ffmpeg -hide_banner -loglevel error -f lavfi -i "aevalsrc=0.8*sin(440*t)|0.2*sin(880*t)*gt(t\,1):s=22050:d=3" "$DATA/dos_canales.wav"
# Una «voz» con pausas: 1 s de silencio, 2 s de tono, 2 s de silencio y 2 s de tono.
ffmpeg -hide_banner -loglevel error -f lavfi -i "aevalsrc='0.1*sin(2*PI*330*t)*(between(t,1,3)+between(t,5,7))':s=22050:d=7" "$DATA/pausas.wav"
python3 "$ROOT/test/fake_llama_server.py" 18765 & FAKE=$!
trap 'kill $FAKE 2>/dev/null' EXIT
(cd "$ROOT/src-tauri" && cargo build -q)
VSVOXI_SMOKE="$ROOT/test/ui-smoke.js" VSVOXI_TONE="$DATA/voz_de_prueba.wav" VSVOXI_SHOTS="$SHOTS" VOXI_LLAMA_URL=http://127.0.0.1:18765 \
  LQTAC_VOICE_DATA_ROOT="$DATA/data" VSVOXI_ROOT="$DATA" \
  timeout 230 xvfb-run -a -s "-screen 0 1600x1000x24" "$ROOT/src-tauri/target/debug/vs-voxi" || true
ls "$SHOTS"
test -f "$SHOTS/OK.png"
