"""How DeskReel behaves on a layer-shell desktop, from the very first start. Uses the programs as
a user does: the command line, and kill."""
import json
import os
import signal
import subprocess
import time
from pathlib import Path

from PIL import Image

from hidden import OUT, PROGRAMS, Sway, film, memory, ok, pids, processor, wait_for

HOME = Path(os.environ["HOME"])
A, B = "HEADLESS-1", "HEADLESS-2"


def deskreel(*words, fails=False):
    """Type a command; returns what it prints."""
    done = subprocess.run([PROGRAMS / "deskreel", *words], capture_output=True, text=True, check=False, timeout=40)
    assert (done.returncode != 0) == fails, (words, done.returncode, done.stdout, done.stderr)
    return (done.stdout + done.stderr).strip()


def colour(monitor, x=0.5, y=0.1):
    sway.photograph(monitor, OUT / "colour.png")
    image = Image.open(OUT / "colour.png").convert("RGB")
    return image.getpixel((int(image.width * x), int(image.height * y)))


sway = Sway()
BACK = (0x20, 0x30, 0x40)  # the desktop's own wallpaper
hd, small = film("hd30.mp4"), film("small.mp4", "640x360", "30", "2")
text = Path("/tmp/shopping.mp4")
text.write_text("milk, bread, tea\n")
assert not (HOME / ".config/deskreel").exists() and not pids("deskreeld")

# issue #1: the first start, on an empty home folder, with nothing running
assert "Nothing is shown" in deskreel("status")
ok("the first start needs no file and says so")
words = deskreel("set", "/tmp/gone.mp4", fails=True)
assert "/tmp/gone.mp4" in words and "Errno" not in words, words
words = deskreel("set", str(text), fails=True)
assert "shopping.mp4" in words and ("not a film" in words or "no moving picture" in words), words
ok(f"a file that is no video: {words}")
words = deskreel("set", "/tmp", fails=True)
assert "folder" in words, words
words = deskreel("set", hd, "--monitor", "DP-9", fails=True)
assert "DP-9" in words and A in words, words
ok(f"a monitor that is not there: {words}")
assert colour(A) == BACK
for pid in pids("deskreeld"):
    os.kill(pid, signal.SIGKILL)
deskreel("set", hd)
took = wait_for("the film", 5, lambda: sway.moves(A) and sway.moves(B))
ok(f"choosing a file works with nothing running; both monitors move {took:.1f} s later")
assert len(pids("deskreel-player")) == 1
ok("two monitors share one player")

# a player that dies
player = pids("deskreel-player")[0]
os.kill(player, signal.SIGKILL)
wait_for("the desktop's own wallpaper", 1, lambda: colour(A) == BACK)
took = wait_for("the film again", 6, lambda: sway.moves(A))
ok(f"a killed player: the old wallpaper at once, the film again after {took:.1f} s")

# the service dies: nothing of it may stay
service = pids("deskreeld")[0]
os.kill(service, signal.SIGKILL)
wait_for("the player to leave", 3, lambda: not pids("deskreel-player"))
assert colour(A) == BACK
ok("a killed service takes its player along, and the old wallpaper is there")
deskreel("status")
wait_for("the film again", 5, lambda: sway.moves(A))
ok("the next start shows the choice again")

# one monitor, and the ways to fit
deskreel("set", small, "--monitor", B, "--fit", "fit")
wait_for("another film there", 5, lambda: sway.moves(B))
assert "small.mp4 (fit)" in deskreel("status") and "hd30.mp4 (fill)" in deskreel("status")
ok("each monitor can have its own film")
wide = film("wide.mp4", "1920x800", "30", "1")
deskreel("set", wide, "--fit", "fit")
wait_for("bars", 5, lambda: colour(A, y=0.02) == (0, 0, 0) and colour(A, y=0.2) != BACK)
deskreel("set", wide, "--fit", "fill")
wait_for("no bars", 5, lambda: max(colour(A, x=0.3, y=0.02)) > 100)
deskreel("set", wide, "--fit", "stretch")
wait_for("the stretched film", 5, lambda: sway.see(A) is not None and sway.see(B) is not None)
ok("fill, fit and stretch")
deskreel("set", hd)

# pictures
Image.linear_gradient("L").resize((3000, 2000)).convert("RGB").save("/tmp/grey.png")
picture = Image.new("RGB", (4000, 2250), (200, 40, 90))
picture.save("/tmp/a picture.jpg", quality=95)
deskreel("set", "/tmp/a picture.jpg")
wait_for("the picture", 5, lambda: all(abs(a - b) < 4 for a, b in zip(colour(B), (200, 40, 90))))
time.sleep(1)
wait_for("one player", 5, lambda: len(pids("deskreel-player")) == 1)
still = memory(pids("deskreel-player")[0])[0]
before = processor(pids("deskreel-player")[0])
time.sleep(3)
assert processor(pids("deskreel-player")[0]) == before
ok(f"a still picture: {still:.0f} MiB and no processor time")

# pausing
deskreel("set", hd)
wait_for("the film", 5, lambda: sway.moves(A))
deskreel("pause")
wait_for("a standing film", 3, lambda: not sway.moves(A))
assert sway.see(A) is not None
sway.call("Report")
deskreel("resume")
wait_for("a moving film", 3, lambda: sway.moves(A))
ok("pause and resume")


def state():
    return json.loads(sway.call("Report"))


# nobody can see it: a window over each monitor
time.sleep(1)
windows = []
for monitor in (A, B):
    sway.msg("focus", "output", monitor)
    windows.append(sway.window())
    time.sleep(0.7)
wait_for("the film to stop", 3, lambda: state()["films"][0]["state"] == "held")
wait_for("the decoder to go", 8, lambda: state()["films"][0]["state"] == "let go")
player = pids("deskreel-player")[0]
before, began = processor(player), time.monotonic()
time.sleep(10)
assert processor(player) - before <= 0.011, processor(player) - before
ok(f"covered: the decoder is gone, {memory(player)[0]:.0f} MiB, no processor time in 10 s")
windows[0].kill()
took = wait_for("the film again", 3, lambda: state()["films"][0]["state"] == "playing")
wait_for("a moving film", 3, lambda: sway.moves(A))
ok(f"uncovered: it goes on after {took:.1f} s")
windows[1].kill()

# a monitor goes, comes, and is switched off
sway.msg("output", B, "unplug")
time.sleep(1)
assert sway.moves(A)
sway.msg("create_output")
name = None


def third():
    global name
    names = [o["name"] for o in json.loads(sway.msg("-t", "get_outputs")) if o["name"] != A]
    name = names[0] if names else None
    return name and sway.moves(name)


wait_for("the film on a new monitor", 5, third)
ok("a monitor is unplugged and a new one plugged in while it plays")
sway.msg("output", "*", "power", "off")
wait_for("a rest", 3, lambda: state()["films"][0]["state"] != "playing")
sway.msg("output", "*", "power", "on")
wait_for("a moving film", 3, lambda: sway.moves(A))
ok("monitors that are off let the film rest")

# the film's file disappears while it plays, then it is started again
gone = Path("/tmp/will-go.mp4")
gone.write_bytes(Path(hd).read_bytes())
deskreel("set", str(gone))
wait_for("the film", 5, lambda: sway.moves(A))
gone.unlink()
time.sleep(6)
assert sway.moves(A)
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
wait_for("the trouble in words", 8, lambda: "cannot be shown" in deskreel("status"))
words = deskreel("status")
assert "not there any more" in words, words
assert colour(A) == BACK
ok("a deleted film: " + words.splitlines()[1])

# one of two files is gone: the other monitor does not suffer
deskreel("set", hd)
gone.write_bytes(Path(hd).read_bytes())
deskreel("set", str(gone), "--monitor", name)
wait_for("two films", 5, lambda: sway.moves(A) and sway.moves(name))
gone.unlink()
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
wait_for("one film", 8, lambda: sway.moves(A) and colour(name) == BACK)
words = deskreel("status")
assert words.startswith("Playing") and "not there any more" in words, words
ok("with one of two files gone, the other monitor plays on")

# paused from the start
deskreel("pause")
deskreel("set", hd)
wait_for("the film", 5, lambda: sway.moves(A))
deskreel("pause")
os.kill(pids("deskreel-player")[0], signal.SIGKILL)
wait_for("a standing film", 8, lambda: sway.see(A) is not None and not sway.moves(A))
deskreel("resume")
wait_for("a moving film", 3, lambda: sway.moves(A))
ok("a player that begins paused shows its first picture")

# stop keeps the choice, start shows it, remove forgets it
deskreel("login", "on")
assert (HOME / ".config/autostart/io.github.Techlm77.DeskReel.desktop").exists()
deskreel("stop")
wait_for("the old wallpaper", 3, lambda: colour(A) == BACK)
assert not pids("deskreel-player")
deskreel("start")
wait_for("the film", 5, lambda: sway.moves(A))
deskreel("remove")
wait_for("the old wallpaper", 3, lambda: colour(A) == BACK)
wait_for("the service to go", 3, lambda: not pids("deskreeld"))
left = [str(p) for p in HOME.rglob("*") if "deskreel" in str(p).lower()]
assert not left, left
ok("stop, start, and remove without a trace")
sway.end()
print("all well")
