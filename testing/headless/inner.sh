#!/bin/bash
S=${COMMUNE_HEADLESS:-/tmp/commune-headless}
export ATSPI_DBUS_IMPLEMENTATION=dbus-daemon
echo -n test | gnome-keyring-daemon --unlock --components=secrets >/dev/null 2>&1
cat > "$S/sway.conf" <<'CONF'
output HEADLESS-1 resolution 1100x900
default_border none
CONF
sway -c "$S/sway.conf" > "$S/sway.log" 2>&1 &
for i in $(seq 50); do ls "$XDG_RUNTIME_DIR"/wayland-* >/dev/null 2>&1 && break; sleep 0.2; done
export WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-* | grep -v lock | head -1)")
export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.* | head -1)
env | grep -E 'WAYLAND|SWAYSOCK|DBUS_SESSION' > "$S/env"
# Extra environment for the application alone, one `export NAME=value` a
# line: `GTK_DEBUG=a11y`, `G_DEBUG=fatal-warnings`, `MALLOC_ARENA_MAX=2`.
[ -f "$S/app.env" ] && . "$S/app.env"
GSK_RENDERER=cairo GDK_BACKEND=wayland GTK_A11Y=atspi "$REPO/_build/src/commune" > "$S/app.log" 2>&1 &
echo $! > "$S/app.pid"
# Commands arrive as files: each is run inside this world and answered.
while true; do
  if [ -f "$S/cmd" ]; then
    mv "$S/cmd" "$S/cmd.run"; bash "$S/cmd.run" > "$S/cmd.out" 2>&1; echo done > "$S/cmd.done"
  fi
  [ -f "$S/quit" ] && break
  sleep 0.3
done
kill $(cat "$S/app.pid") 2>/dev/null; swaymsg exit 2>/dev/null
