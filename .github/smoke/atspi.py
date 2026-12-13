"""Finds a widget of the running Linux app by its accessible name and clicks it.

Used only by the smoke-test workflow. It goes through the accessibility interface (AT-SPI),
the same way a screen reader does, so the test also shows that the controls are labelled.
"""
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


def find(node, name, depth=0):
    if node is None or depth > 40:
        return None
    try:
        if node.get_name() == name and node.get_role() != Atspi.Role.FRAME:
            return node
        for i in range(node.get_child_count()):
            hit = find(node.get_child_at_index(i), name, depth + 1)
            if hit:
                return hit
    except Exception:
        return None
    return None


def main():
    name = sys.argv[1]
    deadline = time.time() + 15
    while time.time() < deadline:
        desktop = Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(i)
            hit = find(app, name)
            if hit:
                action = hit.get_action_iface()
                if hit.get_role() in (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON) and action and action.get_n_actions() > 0:
                    action.do_action(0)
                    print(f"pressed {name!r}")
                    return
                comp = hit.get_component_iface()
                r = comp.get_extents(Atspi.CoordType.SCREEN)
                x, y = r.x + r.width // 2, r.y + r.height // 2
                subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "1"], check=True)
                print(f"clicked {name!r} at {x},{y}")
                return
        time.sleep(0.5)
    sys.exit(f"no widget named {name!r}")


main()
