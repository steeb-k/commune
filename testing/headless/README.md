# A desktop nobody is looking at

`run.sh` starts the development build (`_build/src/commune`) where it can be
driven and photographed without touching the desktop of whoever is at the
machine: a headless sway, a private D-Bus session, its own keyring, settings,
`HOME` and XDG folders, all under `$COMMUNE_HEADLESS` (default
`/tmp/commune-headless`). `bwrap` binds the build's resources over the
directory the binary has baked in, so nothing is installed. Pair it with
`testing/local-homeserver.sh`; never sign a real account in to it.

Needs `sway`, `bwrap`, `dbus-run-session`, `gnome-keyring-daemon`, `grim`,
`wtype`, `wayland-scanner`, `gcc` and the Python bindings for AT-SPI.

```sh
setsid nohup testing/headless/run.sh > /tmp/commune-headless.log 2>&1 &
D=testing/headless/do.sh        # runs a command inside that world
H=${COMMUNE_HEADLESS:-/tmp/commune-headless}
$D "python3 testing/headless/ax.py tree"            # what is on screen
$D "python3 testing/headless/ax.py click 'button::Log In'"
$D "$H/vclick 1100 900 397 609"                     # a pointer click at x y
$D "$H/vclick 1100 900 right 0 397 609"             # the same with the secondary button
$D "wtype -s 700 -d 20 'some text'"                 # keys, to what has focus
$D "grim $H/shot.png"                               # a screenshot
touch $H/quit                                       # the end
```

`$H/app.env`, when it exists, is sourced before the application starts and
is for its environment alone: `export G_DEBUG=fatal-warnings`, or an
`LD_LIBRARY_PATH` pointing at a GTK built with symbols, which is how the
accessibility crash of 23 December was read (`doc/guardrails.md`). An empty
file is no change; remember to empty it.

What cost time to find out, on 17 December 2026:

* `GSK_RENDERER=cairo`, or the Vulkan renderer loses its surface and the
  application overflows its stack at startup.
* `ATSPI_DBUS_IMPLEMENTATION=dbus-daemon` on the environment of
  `dbus-run-session` itself, or the accessibility bus tries `dbus-broker`
  through a systemd that is not there and nothing can be read.
* `swaymsg seat … cursor press` reports success and clicks nothing: a
  headless seat has no pointer. `vclick.c` is a `wlr-virtual-pointer` client
  that gives it one for as long as it runs.
* `wtype` needs `-s 700` first, or its keys go before GTK has noticed that
  the seat grew a keyboard.
* AT-SPI can press buttons and switches but not list rows, radio rows or
  combo rows, and cannot set the text of an entry — click and type those.
* Signing in to `http://localhost:8008`: Another Homeserver, Advanced…, turn
  Auto-Discovery off, then the URL. A second session of a seeded user has to
  reset the crypto identity to get past verification.
