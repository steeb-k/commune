#!/bin/bash
S=${COMMUNE_HEADLESS:-/tmp/commune-headless}
rm -f "$S/cmd.done"; printf '%s\n' "$1" > "$S/cmd.tmp"; mv "$S/cmd.tmp" "$S/cmd"
for i in $(seq 400); do [ -f "$S/cmd.done" ] && break; sleep 0.3; done
cat "$S/cmd.out"
