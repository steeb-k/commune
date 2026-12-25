#!/bin/bash
# Run the development build of Commune in a private world: its own D-Bus
# session, keyring, settings, data dirs and a headless compositor. Nothing
# of the real desktop session, the real keyring or ~/.local is touched; the
# build's resources are bound over the path the binary has baked in.
set -eu
S=${COMMUNE_HEADLESS:-/tmp/commune-headless}
REPO=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$S"; rm -rf "$S/run"; mkdir -p "$S/run" "$S/home/.config" "$S/home/.local/share" "$S/home/.cache" "$S/home/Downloads" "$S/share" "$S/schemas"
chmod 700 "$S/run"
# The directory the build has baked in for its resources (meson --prefix).
PKGDATA=$(sed -n 's/.*const RESOURCES_FILE.*concat!("\([^"]*\)".*/\1/p' "$REPO/src/config.rs")
mkdir -p "$PKGDATA" 2>/dev/null || true
[ -x "$S/vclick" ] || (cd "$REPO/testing/headless" && wayland-scanner client-header vp.xml "$S/vp.h" && wayland-scanner private-code vp.xml "$S/vp-proto.c" && gcc -I"$S" -o "$S/vclick" vclick.c "$S/vp-proto.c" -lwayland-client)
cp "$REPO/_build/data/resources/resources.gresource" "$REPO/_build/src/ui-resources.gresource" "$S/share/" 2>/dev/null || true
cp "$REPO"/_build/data/*.gschema.xml "$S/schemas/"; glib-compile-schemas "$S/schemas"
exec bwrap --dev-bind / / \
  --bind "$S/share" "$PKGDATA" \
  env -i PATH="$PATH" HOME="$S/home" USER="$USER" LANG=en_US.UTF-8 \
    ATSPI_DBUS_IMPLEMENTATION=dbus-daemon XDG_RUNTIME_DIR="$S/run" XDG_CONFIG_HOME="$S/home/.config" XDG_DATA_HOME="$S/home/.local/share" \
    XDG_CACHE_HOME="$S/home/.cache" XDG_DOWNLOAD_DIR="$S/home/Downloads" \
    GSETTINGS_SCHEMA_DIR="$S/schemas" GSETTINGS_BACKEND=keyfile \
    COMMUNE_CALL_TEST_MEDIA=1 WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
  dbus-run-session -- env REPO="$REPO" COMMUNE_HEADLESS="$S" bash "$REPO/testing/headless/inner.sh"
