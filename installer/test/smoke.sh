#!/usr/bin/env bash
# Recorre el instalador y el desinstalador en una pantalla virtual, con una carpeta de usuario de prueba.
#   installer/test/smoke.sh <carpeta de capturas>
set -u
here=$(cd "$(dirname "$0")" && pwd)
exe="$here/../src-tauri/target/debug/instalar-vs-voxi"
shots=${1:-/tmp/instalador}
mkdir -p "$shots"
home=$(mktemp -d)
mkdir -p "$home/.codex" "$home/AppData/Claude" "$home/Escritorio"
echo '{}' > "$home/.claude.json"
export HOME="$home" USERPROFILE="$home" APPDATA="$home/AppData" XDG_DATA_HOME="$home/.local/share" XDG_DESKTOP_DIR="$home/Escritorio"
export VSVOXI_SETUP_REGISTRY="$home/registro.json" VSVOXI_SHOTS="$shots" VSVOXI_SETUP_SMOKE="$here/smoke.js"
run() { xvfb-run -a -s "-screen 0 1280x800x24" timeout 240 "$exe" "$@" 2>&1 | grep --line-buffered -E '^\[instalador\]' & local p=$!; for _ in $(seq 1 240); do sleep 1; grep -q "FIN\|ERROR" "$shots/log.txt" 2>/dev/null && break; done; wait $p 2>/dev/null; }
: > "$shots/log.txt"
xvfb-run -a -s "-screen 0 1280x800x24" timeout 200 "$exe" 2>&1 | grep --line-buffered -E '^\[instalador\]' | tee -a "$shots/log.txt" | { while read -r line; do case "$line" in *FIN*|*ERROR*) pkill -f instalar-vs-voxi; break;; esac; done; }
dir="$XDG_DATA_HOME/Programs/VS Voxi"
echo "--- instalado en $dir"; ls -la "$dir" "$dir/docs" 2>&1 | sed 's/^/   /'
echo "--- registro"; cat "$VSVOXI_SETUP_REGISTRY"; echo
echo "--- codex"; cat "$home/.codex/config.toml"
echo "--- claude"; cat "$home/.claude.json"; echo
echo "--- claude desktop"; cat "$home/AppData/Claude/claude_desktop_config.json"; echo
mkdir -p "$dir/data/projects"; echo prueba > "$dir/data/projects/mio.tacvs"
# Como Claude y Codex: VS Voxi sin ventana, y lo vuelven a arrancar en cuanto se cierra.
mkfifo "$home/entrada"; exec 3<>"$home/entrada"
relaunch() { while true; do "$dir/VS Voxi.exe" --mcp <&3 >/dev/null 2>&1; sleep 0.2; done; }
relaunch & relauncher=$!
sleep 2
echo "--- actualizar con VS Voxi en segundo plano"
mkdir -p "$shots/actualizar"
VSVOXI_SHOTS="$shots/actualizar" xvfb-run -a -s "-screen 0 1280x800x24" timeout 200 "$exe" 2>&1 | grep --line-buffered -E '^\[instalador\]' | tee -a "$shots/log.txt" | { while read -r line; do case "$line" in *FIN*|*ERROR*) pkill -f instalar-vs-voxi; break;; esac; done; }
sleep 2
xvfb-run -a -s "-screen 0 1280x800x24" timeout 200 "$dir/desinstalar.exe" --desinstalar "$dir" 2>&1 | grep --line-buffered -E '^\[instalador\]' | tee -a "$shots/log.txt" | { while read -r line; do case "$line" in *FIN*|*ERROR*) pkill -f desinstalar.exe; break;; esac; done; }
echo "--- tras desinstalar"; find "$home/.local/share/Programs" 2>&1 | sed 's/^/   /'
echo "--- codex"; cat "$home/.codex/config.toml"
echo "--- registro"; cat "$VSVOXI_SETUP_REGISTRY"; echo
kill $relauncher 2>/dev/null; pkill -f "$dir/VS Voxi.exe"
