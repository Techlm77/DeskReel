"""Hidden desktops for the tests: Sway or Plasma without a monitor, inside the container.

Nothing here may run outside it: it starts compositors, a bus and PipeWire."""
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

PROGRAMS = Path(os.environ["PROGRAMS"])
OUT = Path("/out")
RUN = Path(os.environ["XDG_RUNTIME_DIR"])
FILMS = Path("/tmp/films")
NUMBERED = "/src/tests/films/numbered.sh"
BUS = ("io.github.Techlm77.DeskReel", "/io/github/Techlm77/DeskReel", "io.github.Techlm77.DeskReel1")

if not Path("/.dockerenv").exists():
    sys.exit("these tests run only in their container: see tests/container/run.sh")


def film(name, size="1920x1080", rate="30", seconds="5", *encoder):
    """A numbered film, made once for each run of the container."""
    FILMS.mkdir(exist_ok=True)
    path = FILMS / name
    if not path.exists():
        subprocess.run([NUMBERED, path, size, rate, seconds, *encoder], check=True)
    return str(path)


def number(picture):
    """Which picture of a numbered film a photograph shows, or None."""
    image = Image.open(picture).convert("L")
    width, height = image.size

    def white(block):
        return image.getpixel((int(width * (block + 0.5) / 16), height // 2)) > 128

    if not white(1) or white(2):
        return None
    return sum(1 << bit for bit in range(12) if white(bit + 3))


def wait_for(what, seconds, check):
    """Wait until `check` is true and return how long that took; fail after `seconds`."""
    began = time.monotonic()
    while time.monotonic() - began < seconds:
        if check():
            return time.monotonic() - began
        time.sleep(0.05)
    raise AssertionError(f"{what}: not within {seconds} s")


def ok(words):
    print(f"ok    {words}", flush=True)


def memory(pid):
    """A process's own share of memory in MiB, and its open files."""
    text = Path(f"/proc/{pid}/smaps_rollup").read_text()
    pss = next(int(line.split()[1]) for line in text.splitlines() if line.startswith("Pss:"))
    return pss / 1024, len(os.listdir(f"/proc/{pid}/fd"))


def private(pid):
    """Memory that belongs to this process alone, in MiB. Unlike PSS it does not change when
    another process that shared libraries with it ends, so it shows growth best."""
    text = Path(f"/proc/{pid}/smaps_rollup").read_text()
    fields = ("Private_Clean:", "Private_Dirty:")
    return sum(int(line.split()[1]) for line in text.splitlines() if line.startswith(fields)) / 1024


def resident(pid):
    """All memory a process has at hand, shared or not, in MiB: what the old version was measured by."""
    text = Path(f"/proc/{pid}/status").read_text()
    return next(int(line.split()[1]) for line in text.splitlines() if line.startswith("VmRSS:")) / 1024


def processor(pid):
    """Processor time a process has used, in seconds."""
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def pids(program):
    found = subprocess.run(["pgrep", "-x", program[:15]], capture_output=True, text=True, check=False)
    return [int(pid) for pid in found.stdout.split()]


class Desktop:
    """What both kinds have in common."""

    def __init__(self):
        self.started = []

    def start(self, *command, log, env=None):
        with open(OUT / log, "w", encoding="utf-8") as out:
            process = subprocess.Popen(command, stdout=out, stderr=out, env={**os.environ, **(env or {})})
        self.started.append(process)
        return process

    def bus(self):
        line = subprocess.run(
            ["dbus-daemon", "--session", "--fork", "--print-address"], capture_output=True, text=True, check=True
        )
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = line.stdout.strip()

    def call(self, member, signature="", *values, timeout=25):
        """Call the service. Returns the answer, or raises with the service's words."""
        command = ["busctl", "--user", "--json=short", f"--timeout={timeout}", "call", *BUS, member]
        if signature:
            command += [signature, *map(str, values)]
        done = subprocess.run(command, capture_output=True, text=True, check=False)
        if done.returncode:
            raise RuntimeError(done.stderr.strip())
        answer = json.loads(done.stdout)["data"] if done.stdout.strip() else []
        return answer[0] if answer else None

    def status(self):
        return json.loads(self.call("Status"))

    def report(self):
        return json.loads(self.call("Report"))

    def service(self, **env):
        process = self.start(PROGRAMS / "deskreeld", log="deskreeld.log", env={"DESKREEL_LOG": "debug", **env})
        wait_for("the service", 5, lambda: self.has_name(BUS[0]))
        return process

    @staticmethod
    def has_name(name):
        done = subprocess.run(["busctl", "--user", "status", name], capture_output=True, check=False)
        return done.returncode == 0

    def see(self, monitor, name="see.png"):
        """The number of the picture on a monitor now."""
        self.photograph(monitor, OUT / name)
        return number(OUT / name)

    def moves(self, monitor):
        first = self.see(monitor)
        time.sleep(0.25)
        second = self.see(monitor)
        return first is not None and second is not None and first != second

    def end(self):
        for process in reversed(self.started):
            if process.poll() is None:
                process.send_signal(signal.SIGTERM)
        for process in self.started:
            try:
                process.wait(3)
            except subprocess.TimeoutExpired:
                process.kill()


class Sway(Desktop):
    """Two monitors of different size, scale and refresh rate."""

    CONFIG = """
output HEADLESS-1 mode 1920x1080@60Hz position 0 0
output HEADLESS-2 mode 2560x1440@144Hz scale 1.25 position 1920 0
output * bg #203040 solid_color
default_border none
xwayland disable
"""

    def __init__(self, renderer="gles2", card="/dev/dri/renderD128"):
        super().__init__()
        self.bus()
        config = RUN / "sway.conf"
        config.write_text(self.CONFIG)
        env = {
            "WLR_BACKENDS": "headless",
            "WLR_HEADLESS_OUTPUTS": "2",
            "WLR_LIBINPUT_NO_DEVICES": "1",
            "WLR_RENDERER": renderer,
            "WLR_RENDER_DRM_DEVICE": card,
        }
        os.environ["XDG_CURRENT_DESKTOP"] = "sway"
        self.compositor = self.start("sway", "-c", config, log="sway.log", env=env)
        wait_for("Sway", 10, lambda: list(RUN.glob("sway-ipc.*")))
        os.environ["SWAYSOCK"] = str(next(RUN.glob("sway-ipc.*.sock")))
        os.environ["WAYLAND_DISPLAY"] = next(p.name for p in RUN.glob("wayland-?"))
        time.sleep(0.5)

    @staticmethod
    def msg(*words):
        done = subprocess.run(["swaymsg", *words], capture_output=True, text=True, check=True)
        return done.stdout

    @staticmethod
    def photograph(monitor, out):
        subprocess.run(["grim", "-o", monitor, str(out)], check=True)

    def window(self, *options):
        """An ordinary opaque window."""
        return self.start("foot", "-o", "colors.alpha=1", *options, "sleep", "1000", log="foot.log")


class Plasma(Desktop):
    """Plasma 6 with two monitors, as KWin's virtual ones."""

    def __init__(self, monitors=2):
        super().__init__()
        os.environ.update(
            XDG_CURRENT_DESKTOP="KDE",
            KDE_FULL_SESSION="true",
            KDE_SESSION_VERSION="6",
            XDG_SESSION_TYPE="wayland",
            XDG_MENU_PREFIX="plasma-",
            QT_QPA_PLATFORM="wayland",
            QT_FORCE_STDERR_LOGGING="1",
            KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
            WAYLAND_DISPLAY="wayland-9",
        )
        self.bus()
        self.start("pipewire", log="pipewire.log")
        wait_for("PipeWire", 5, lambda: (RUN / "pipewire-0").exists())
        self.start("wireplumber", log="wireplumber.log")
        self.compositor = self.start(
            *("kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen --no-global-shortcuts").split(),
            *("--output-count", str(monitors), "--socket", "wayland-9"),
            log="kwin.log",
        )
        wait_for("KWin", 15, lambda: (RUN / "wayland-9").exists())
        time.sleep(1)
        subprocess.run(["dbus-update-activation-environment", "--all"], check=True)
        self.shell = None
        self.start_shell()

    def start_shell(self):
        self.shell = self.start("plasmashell", log="plasmashell.log")
        wait_for("Plasma's desktop", 30, lambda: self.has_name("org.kde.plasmashell") and self.kinds())
        time.sleep(2)

    @staticmethod
    def script(text):
        """Ask Plasma's own scripting."""
        done = subprocess.run(
            ["busctl", "--user", "--json=short", "call", "org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell",
             "evaluateScript", "s", text],
            capture_output=True, text=True, check=False)
        return json.loads(done.stdout)["data"][0] if done.stdout.strip() else ""

    def kinds(self):
        """The kind of wallpaper on each monitor, by Plasma's own word."""
        text = self.script('print(desktops().filter(d => d.screen >= 0).map(d => d.wallpaperPlugin).join(" "))')
        return text.split()

    @staticmethod
    def photograph(monitor, out):
        subprocess.run(["python3", "/src/tests/desktop/kwin_shot.py", monitor, str(out)], check=True)

    def window(self, *options):
        return self.start("foot", *options, "sleep", "1000", log="foot.log")
