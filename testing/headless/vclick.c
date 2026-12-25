// vclick W H x y [x y ...] [scroll N] [right 0] — pointer clicks in a wlroots
// compositor. After `right 0` every click is with the secondary button.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <wayland-client.h>
#include "vp.h"
static struct zwlr_virtual_pointer_manager_v1 *mgr;
static void global(void *d, struct wl_registry *r, uint32_t name, const char *iface, uint32_t v) {
  if (!strcmp(iface, zwlr_virtual_pointer_manager_v1_interface.name))
    mgr = wl_registry_bind(r, name, &zwlr_virtual_pointer_manager_v1_interface, 1);
}
static void gone(void *d, struct wl_registry *r, uint32_t n) {}
static const struct wl_registry_listener L = { global, gone };
int main(int argc, char **argv) {
  struct wl_display *dpy = wl_display_connect(NULL);
  if (!dpy) { fprintf(stderr, "no display\n"); return 1; }
  struct wl_registry *reg = wl_display_get_registry(dpy);
  wl_registry_add_listener(reg, &L, NULL);
  wl_display_roundtrip(dpy);
  if (!mgr) { fprintf(stderr, "no virtual pointer manager\n"); return 1; }
  struct zwlr_virtual_pointer_v1 *p = zwlr_virtual_pointer_manager_v1_create_virtual_pointer(mgr, NULL);
  wl_display_roundtrip(dpy); usleep(300000);
  int W = atoi(argv[1]), H = atoi(argv[2]); uint32_t t = 1000, button = 0x110;
  for (int i = 3; i + 1 < argc; i += 2) {
    if (!strcmp(argv[i], "scroll")) {
      int n = atoi(argv[i + 1]);
      for (int k = 0; k < abs(n); k++) {
        zwlr_virtual_pointer_v1_axis_source(p, 0);
        zwlr_virtual_pointer_v1_axis(p, t += 20, 0, wl_fixed_from_int(n > 0 ? 30 : -30));
        zwlr_virtual_pointer_v1_frame(p); wl_display_roundtrip(dpy); usleep(40000);
      }
      continue;
    }
    if (!strcmp(argv[i], "right")) { button = 0x111; continue; }
    int x = atoi(argv[i]), y = atoi(argv[i + 1]);
    zwlr_virtual_pointer_v1_motion_absolute(p, t += 20, x - 2, y - 2, W, H); zwlr_virtual_pointer_v1_frame(p);
    wl_display_roundtrip(dpy); usleep(80000);
    zwlr_virtual_pointer_v1_motion_absolute(p, t += 20, x, y, W, H); zwlr_virtual_pointer_v1_frame(p);
    wl_display_roundtrip(dpy); usleep(200000);
    zwlr_virtual_pointer_v1_button(p, t += 20, button, 1); zwlr_virtual_pointer_v1_frame(p);
    wl_display_roundtrip(dpy); usleep(80000);
    zwlr_virtual_pointer_v1_button(p, t += 20, button, 0); zwlr_virtual_pointer_v1_frame(p);
    wl_display_roundtrip(dpy); usleep(500000);
  }
  zwlr_virtual_pointer_v1_destroy(p); wl_display_roundtrip(dpy);
  return 0;
}
