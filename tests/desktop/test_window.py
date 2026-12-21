"""The window, pressed and read the way a screen reader does it."""
import os
import signal
import subprocess
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

from hidden import OUT, PROGRAMS, Sway, film, ok, pids, wait_for  # noqa: E402

A = "HEADLESS-1"
sway = Sway()
app = sway.start(PROGRAMS / "deskreel", log="window.log")


def everything(node=None):
    """All widgets of DeskReel's window."""
    if node is None:
        desktop = Atspi.get_desktop(0)
        for n in range(desktop.get_child_count()):
            program = desktop.get_child_at_index(n)
            if program and program.get_process_id() == app.pid:
                yield from everything(program)
        return
    yield node
    for n in range(node.get_child_count()):
        child = node.get_child_at_index(n)
        if child:
            yield from everything(child)


def shown(node):
    return node.get_state_set().contains(Atspi.StateType.SHOWING)


def texts():
    Atspi.get_desktop(0).clear_cache()
    words = []
    for node in everything():
        if shown(node):
            words += [node.get_name() or "", node.get_description() or ""]
    return " | ".join(w for w in words if w)


def press(name):
    Atspi.get_desktop(0).clear_cache()
    for node in everything():
        if shown(node) and node.get_name() == name and node.get_action_iface():
            actions = [node.get_action_name(n) for n in range(node.get_n_actions())]
            # labels have actions too, for their text
            if actions in (["click"], ["toggle"]):
                node.do_action(0)
                return
    raise AssertionError(f"there is no “{name}” to press in: {texts()}")


def says(words, seconds=6):
    try:
        wait_for(words, seconds, lambda: words in texts())
    except AssertionError as e:
        raise AssertionError(f"{e}; it says: {texts()}") from None


# issue #1: the very first start
says("None chosen yet")
says("Choose a video or a picture for your desktop.")
sway.photograph("HEADLESS-2", OUT / "window-first.png")
ok("the first start says what to do")

# something is chosen elsewhere, and the window knows
path = film("hd30.mp4")
gone = Path("/tmp/will go.mp4")
gone.write_bytes(Path(path).read_bytes())
sway.call("Set", "sss", gone, "", "fill")
says("Playing")
says("will go.mp4")
ok("a choice made elsewhere appears in the window")

press("Pause")
wait_for("a standing film", 5, lambda: not sway.moves(A))
says("Paused")
press("Pause")
wait_for("a moving film", 5, lambda: sway.moves(A))
ok("pause in the window")

press("Start at login")
autostart = Path(os.environ["HOME"]) / ".config/autostart/io.github.Techlm77.DeskReel.desktop"
wait_for("the autostart file", 3, autostart.exists)
press("Start at login")
wait_for("no autostart file", 3, lambda: not autostart.exists())
ok("start at login, on and off")

press("Stop")
says("Stopped. Your old wallpaper is shown.")
assert not sway.moves(A)
press("Start")
says("Playing")
wait_for("the film", 5, lambda: sway.moves(A))
ok("stop and start")

# the file is deleted, and then the player dies
gone.unlink()
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
says("The file is not there any more.", 8)
sway.photograph("HEADLESS-2", OUT / "window-trouble.png")
ok("a deleted file is said in the window")

# the service dies under the window's hands
sway.call("Set", "sss", path, "", "fill")
says("Playing")
os.kill(pids("deskreeld")[0], signal.SIGKILL)
time.sleep(1)
press("Pause")
says("Paused", 8)
ok("the window starts a service that has died")

subprocess.run([PROGRAMS / "deskreel", "stop"], check=True)
says("Stopped.")
app.terminate()
sway.end()
print("all well")
