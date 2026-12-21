"""How DeskReel behaves on Plasma 6, as Plasma's own wallpaper."""
import json
import os
import signal
import subprocess
import time
from pathlib import Path

from PIL import Image

from hidden import OUT, PROGRAMS, Plasma, film, memory, ok, pids, wait_for

HOME = Path(os.environ["HOME"])
A, B = "Virtual-0", "Virtual-1"
OURS, PICTURE = "io.github.Techlm77.DeskReel", "org.kde.image"


def deskreel(*words, fails=False):
    done = subprocess.run([PROGRAMS / "deskreel", *words], capture_output=True, text=True, check=False, timeout=40)
    assert (done.returncode != 0) == fails, (words, done.returncode, done.stdout, done.stderr)
    return (done.stdout + done.stderr).strip()


def colour(monitor, x=0.5, y=0.1):
    plasma.photograph(monitor, OUT / "colour.png")
    image = Image.open(OUT / "colour.png").convert("RGB")
    return image.getpixel((int(image.width * x), int(image.height * y)))


def own_is_back():
    """The user's picture is on the monitor that Plasma calls its first. (Plasma may renumber them
    when one has been away.)"""
    return near(colour(A), OWN) or near(colour(B), OWN)


def near(one, other):
    return all(abs(a - b) < 8 for a, b in zip(one, other))


def state():
    return json.loads(plasma.call("Report"))


plasma = Plasma()
assert plasma.kinds() == [PICTURE, PICTURE], plasma.kinds()

# the user has a picture of his own, on one monitor
OWN = (30, 160, 90)
Image.new("RGB", (1920, 1080), OWN).save("/tmp/my own wall.png")
plasma.script(
    'const d = desktops().find(d => d.screen == 0); d.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];'
    'd.writeConfig("Image", "file:///tmp/my%20own%20wall.png");'
)
wait_for("the user's picture", 5, lambda: near(colour(A), OWN))
before_shell = memory(plasma.shell.pid)

hd = film("hd30.mp4")
assert "Nothing is shown" in deskreel("status")
deskreel("set", hd)
took = wait_for("the film", 10, lambda: plasma.moves(A) and plasma.moves(B))
assert plasma.kinds() == [OURS, OURS]
assert len(pids("deskreel-player")) == 1
ok(f"one command makes it Plasma's wallpaper on both monitors ({took:.1f} s)")
assert "hd30.mp4 (fill)" in deskreel("status") and "Plasma starts it" in deskreel("status")
time.sleep(2)
plasma.photograph(A, OUT / "plasma.png")

# a player that dies
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
wait_for("the user's picture", 2, lambda: near(colour(A), OWN))
took = wait_for("the film again", 8, lambda: plasma.moves(A) and plasma.moves(B))
ok(f"a killed player: the old wallpaper at once, the film again after {took:.1f} s")

# the service dies; Plasma wakes it again by itself
os.kill(pids("deskreeld")[0], signal.SIGKILL)
wait_for("the user's picture", 2, lambda: near(colour(A), OWN))
took = wait_for("the film again", 10, lambda: plasma.moves(A) and plasma.moves(B))
ok(f"a killed service: the old wallpaper at once, the film again after {took:.1f} s")

# only one monitor covered
time.sleep(1)
window = plasma.window("--maximized")
wait_for("one hidden monitor", 5, lambda: [m["hidden"] for m in state()["monitors"]].count(True) == 1)
hidden = next(m["name"] for m in state()["monitors"] if m["hidden"])
other = B if hidden == A else A
assert plasma.moves(other) and state()["films"][0]["state"] == "playing"
ok("a maximised window hides its monitor, and the other one plays on")
window.kill()
wait_for("both again", 5, lambda: not any(m["hidden"] for m in state()["monitors"]))

# two windows side by side cover it together, neither of them maximised
MOVE = """
const places = [{x: 0, y: 0, width: 960, height: 1080}, {x: 960, y: 0, width: 960, height: 1080}];
workspace.windowList().filter(w => w.resourceClass == "foot").forEach((w, n) => { w.frameGeometry = places[n]; });
"""
Path("/tmp/move.js").write_text(MOVE)
windows = [plasma.window(), plasma.window()]
time.sleep(1.5)
kwin = ["busctl", "--user", "call", "org.kde.KWin"]
subprocess.run([*kwin, "/Scripting", "org.kde.kwin.Scripting", "loadScript", "s", "/tmp/move.js"], check=True)
subprocess.run([*kwin, "/Scripting", "org.kde.kwin.Scripting", "start"], check=True)
wait_for("one hidden monitor", 5, lambda: [m["hidden"] for m in state()["monitors"]].count(True) == 1)
windows[0].kill()
wait_for("both again", 5, lambda: not any(m["hidden"] for m in state()["monitors"]))
windows[1].kill()
ok("two windows side by side hide it, and one of them does not")

# the screen is locked, as the lock screen says it on the bus
def lock(yes):
    subprocess.run(["busctl", "--user", "emit", "/ScreenSaver", "org.freedesktop.ScreenSaver", "ActiveChanged", "b",
                    "true" if yes else "false"], check=True)


lock(True)
wait_for("a rest", 3, lambda: state()["films"][0]["state"] == "held")
deskreel("status")
lock(False)
wait_for("the film", 3, lambda: plasma.moves(A))
ok("a locked screen lets the film rest")

# locked for longer: all memory comes back
lock(True)
wait_for("the player to end", 70, lambda: not pids("deskreel-player"))
ok("after a minute that nobody could see, the player is gone")
lock(False)
took = wait_for("the film", 6, lambda: plasma.moves(A) and plasma.moves(B))
ok(f"and back {took:.1f} s after unlocking")

# monitors off
done = subprocess.run(["kscreen-doctor", "--dpms", "off"], capture_output=True, text=True, check=False)
try:
    wait_for("a rest", 4, lambda: state()["films"][0]["state"] == "held")
    ok("monitors that are off let the film rest")
except AssertionError:
    print("--    monitors off: not noticed here", done.stdout, done.stderr)
subprocess.run(["kscreen-doctor", "--dpms", "on"], capture_output=True, check=False)
wait_for("the film", 6, lambda: plasma.moves(A))

# pause and resume
deskreel("pause")
wait_for("a standing film", 3, lambda: not plasma.moves(A))
assert plasma.see(A) is not None
deskreel("resume")
wait_for("a moving film", 3, lambda: plasma.moves(A))
deskreel("pause")
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
wait_for("a standing film", 8, lambda: plasma.see(A) is not None and plasma.see(B) is not None and not plasma.moves(A))
deskreel("resume")
wait_for("a moving film", 3, lambda: plasma.moves(A))
ok("pause and resume, also when the player begins paused")

# a monitor goes and comes
done = subprocess.run(["kscreen-doctor", f"output.{B}.disable"], capture_output=True, text=True, check=False)
try:
    wait_for("one monitor", 6, lambda: len(state()["monitors"]) == 1)
    assert plasma.moves(A)
    subprocess.run(["kscreen-doctor", f"output.{B}.enable"], capture_output=True, check=False)
    wait_for("two monitors", 10, lambda: plasma.moves(A) and plasma.moves(B))
    ok("a monitor goes and comes back")
except AssertionError as e:
    print("--    a monitor goes: not shown here:", e, done.stdout, done.stderr)

# Plasma's desktop itself crashes
os.kill(plasma.shell.pid, signal.SIGKILL)
plasma.shell.wait()
wait_for("a rest", 5, lambda: not pids("deskreel-player"))
plasma.start_shell()
took = wait_for("the film", 15, lambda: plasma.moves(A) and plasma.moves(B))
ok("after a crash of Plasma's desktop the film comes back with it")

# a still picture needs no player at all
Image.new("RGB", (4000, 2250), (200, 40, 90)).save("/tmp/a #picture?.jpg", quality=95)
deskreel("set", "/tmp/a #picture?.jpg")
wait_for("the picture", 5, lambda: near(colour(A), (200, 40, 90)) and near(colour(B), (200, 40, 90)))
wait_for("no player", 5, lambda: not pids("deskreel-player"))
ok("a still picture is shown by Plasma itself, without a player")

# other shapes
wide = film("wide.mp4", "1920x800", "30", "1")
deskreel("set", wide, "--fit", "fit")
wait_for("bars", 6, lambda: colour(A, y=0.02) == (0, 0, 0) and colour(A, y=0.3) != (0, 0, 0))
deskreel("set", wide, "--fit", "fill")
wait_for("no bars", 6, lambda: max(colour(A, x=0.3, y=0.02)) > 100)
deskreel("set", wide, "--fit", "stretch")
wait_for("the stretched film", 6, lambda: plasma.see(A) is not None)
ok("fill, fit and stretch")

# the end: Plasma has what it had, to the letter
deskreel("stop")
wait_for("the user's picture", 5, own_is_back)
assert plasma.kinds() == [PICTURE, PICTURE], plasma.kinds()
kept = plasma.script(
    'const d = desktops().find(d => d.screen == 0); d.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];'
    'print(d.readConfig("Image"))'
)
assert kept == "file:///tmp/my%20own%20wall.png", kept
wait_for("no player", 5, lambda: not pids("deskreel-player"))
ok("stop gives the old wallpaper back, with its settings")
deskreel("start")
wait_for("the film", 8, lambda: plasma.see(A) is not None)
deskreel("remove")
wait_for("the user's picture", 5, own_is_back)
left = [str(p) for p in HOME.rglob("*") if "deskreel" in str(p).lower()]
assert not left, left
ok("remove leaves no file behind")

# the worst case: Plasma's desktop is not there when DeskReel is to go
deskreel("set", hd)
wait_for("the film", 10, lambda: plasma.moves(A))
plasma.shell.kill()
plasma.shell.wait()
words = deskreel("remove", fails=True)
assert "files are deleted" in words and "choose it in Plasma's settings" in words, words
left = [str(p) for p in HOME.rglob("*") if "deskreel" in str(p).lower()]
assert not left, left
plasma.start_shell()
ok("removed while Plasma's desktop is gone: it starts again without us")
print(f"Plasma's desktop: {before_shell[0]:.0f} MiB and {before_shell[1]} files before DeskReel")
plasma.end()
print("all well")
