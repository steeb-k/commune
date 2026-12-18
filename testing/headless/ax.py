#!/usr/bin/env python3
"""ax.py tree [depth] | click <name> [nth] | type <name> <text> | find <substr>"""
import sys, gi
gi.require_version('Atspi', '2.0')
from gi.repository import Atspi
def app():
    d = Atspi.get_desktop(0)
    for i in range(d.get_child_count()):
        a = d.get_child_at_index(i)
        if a and 'ommune' in (a.get_name() or ''): return a
    sys.exit('app not on the accessibility bus: ' + str([d.get_child_at_index(i).get_name() for i in range(d.get_child_count())]))
def walk(n, depth=0, maxd=40):
    if n is None or depth > maxd: return
    yield n, depth
    try: c = n.get_child_count()
    except Exception: return
    for i in range(min(c, 300)):
        try: ch = n.get_child_at_index(i)
        except Exception: continue
        yield from walk(ch, depth + 1, maxd)
def showing(n):
    try: return n.get_state_set().contains(Atspi.StateType.SHOWING)
    except Exception: return False
def label(n):
    try: return (n.get_name() or '').strip(), n.get_role_name()
    except Exception: return '', '?'
cmd = sys.argv[1]
a = app()
if cmd == 'tree':
    maxd = int(sys.argv[2]) if len(sys.argv) > 2 else 40
    for n, d in walk(a, 0, maxd):
        name, role = label(n)
        if (name or role in ('text','entry','password text')) and showing(n): print('  ' * min(d, 12) + f'{role}: {name}')
elif cmd == 'find':
    for n, d in walk(a):
        name, role = label(n)
        if sys.argv[2].lower() in name.lower(): print(role, '|', name, '|', 'showing' if showing(n) else 'hidden')
elif cmd in ('click', 'type'):
    want = sys.argv[2]; nth = int(sys.argv[3]) if cmd == 'click' and len(sys.argv) > 3 else 0
    role = None
    if '::' in want: role, want = want.split('::', 1)
    hits = [n for n, d in walk(a) if label(n)[0] == want and showing(n) and (role is None or label(n)[1] == role)]
    def pressable(n):
        try:
            i = n.get_action_iface(); return i is not None and i.get_n_actions() > 0
        except Exception: return False
    if cmd == 'click':
        hits = [n for n in hits if pressable(n)] or hits
    else:
        hits = [n for n in hits if n.get_editable_text_iface() is not None] or hits
    if len(hits) <= nth: sys.exit(f'NOT FOUND: {want} ({len(hits)} hits)')
    n = hits[nth]
    if cmd == 'type':
        n.grab_focus()
        ed = n.get_editable_text_iface()
        ed.set_text_contents(sys.argv[3]) if ed else sys.exit('not editable')
        print('typed')
    else:
        act = n.get_action_iface()
        # A row or a label is not itself pressable; its nearest pressable ancestor is.
        while False:
            n = n.get_parent(); act = n.get_action_iface()
        if act is None: sys.exit('no action')
        act.do_action(0); print('clicked', label(n))
