"""The other layer-shell desktops, one monitor each: does the film move, and does it rest under a
fullscreen window? niri, Hyprland and COSMIC run in a window of a hidden Sway or KWin, as they cannot do without.

usage: test_others.py [labwc] [niri] [hyprland] [cosmic]"""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from hidden import OUT, RUN, Desktop, Sway, film, ok, pids, wait_for

CONFIG = Path(os.environ["HOME"]) / ".config"


class Other(Desktop):
    def __init__(self, name, *command, nested, outer=Sway):
        super().__init__()
        self.name = name
        self.outer = outer() if nested else None
        if not nested:
            self.bus()
        before = set(RUN.glob("wayland-*"))
        env = {"XDG_CURRENT_DESKTOP": name}
        if not nested:
            env |= {"WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1", "WLR_RENDERER": "gles2",
                    "WLR_RENDER_DRM_DEVICE": "/dev/dri/renderD128"}
        self.compositor = self.start(*command, log=f"{name}.log", env=env)

        def new():
            return [p for p in RUN.glob("wayland-*") if p not in before and not p.name.endswith(".lock")]

        wait_for(name, 15, new)
        time.sleep(2)
        os.environ["WAYLAND_DISPLAY"] = new()[0].name
        os.environ["XDG_CURRENT_DESKTOP"] = name

    @staticmethod
    def photograph(_, out):
        subprocess.run(["grim", str(out)], check=True)

    def end(self):
        super().end()
        if self.outer:
            self.outer.end()
        for left in RUN.iterdir():
            if not left.is_dir():
                left.unlink()


def labwc():
    (CONFIG / "labwc").mkdir(parents=True, exist_ok=True)
    (CONFIG / "labwc/rc.xml").write_text("<labwc_config/>")
    return Other("labwc", "labwc", nested=False)


def niri():
    (CONFIG / "niri").mkdir(parents=True, exist_ok=True)
    (CONFIG / "niri/config.kdl").write_text("hotkey-overlay { skip-at-startup; }\n")
    return Other("niri", "niri", nested=True)


class KWin(Desktop):
    """Only KWin, without Plasma, for a compositor that wants a newer host than Sway."""

    def __init__(self):
        super().__init__()
        self.bus()
        self.start(*"kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen --socket wayland-8".split(),
                   log="kwin.log")
        wait_for("KWin", 10, lambda: (RUN / "wayland-8").exists())
        os.environ["WAYLAND_DISPLAY"] = "wayland-8"
        time.sleep(1)


def hyprland():
    (CONFIG / "hypr").mkdir(parents=True, exist_ok=True)
    (CONFIG / "hypr/hyprland.lua").write_text(
        'hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })\n'
        "hl.config({ animations = { enabled = false }, misc = { disable_hyprland_logo = true },\n"
        "  ecosystem = { no_update_news = true, no_donation_nag = true } })\n")
    desktop = Other("Hyprland", "Hyprland", nested=True, outer=KWin)
    time.sleep(2)
    return desktop


class Cosmic(Other):
    """Its pictures cannot be read with grim, so its own count of shown ones has to do."""

    def __init__(self):
        os.environ["COSMIC_BACKEND"] = "winit"
        super().__init__("COSMIC", "cosmic-comp", nested=True, outer=KWin)

    @staticmethod
    def photograph(_, out):
        pass

    def moves(self, _):
        shown = lambda: json.loads(self.call("Report"))["monitors"][0]["shown"]
        before = shown()
        time.sleep(0.3)
        return shown() > before


def cosmic():
    desktop = Cosmic()
    # its own wallpaper shares the layer with ours; ours has to be above it
    desktop.start("cosmic-bg", log="cosmic-bg.log")
    time.sleep(2)
    return desktop


failed = 0
for make in (labwc, niri, hyprland, cosmic):
    if len(sys.argv) > 1 and make.__name__ not in sys.argv[1:]:
        continue
    desktop = None
    try:
        desktop = make()
        service = desktop.service()
        desktop.call("Set", "sss", film("hd30.mp4"), "", "fill")
        wait_for("the film", 10, lambda: desktop.moves(""))
        state = lambda: json.loads(desktop.call("Report"))
        desktop.photograph("", OUT / f"{desktop.name}.png")
        time.sleep(3)
        report = state()
        words = f"{desktop.name}: {report['films'][0]['way']}, {report['monitors'][0]['shown']} of {report['films'][0]['due']}"
        window = desktop.start("foot", "--fullscreen", "-o", "colors.alpha=1", "sleep", "1000", log="foot.log")
        wait_for("a rest under a window", 5, lambda: state()["films"][0]["state"] != "playing")
        window.kill()
        took = wait_for("the film again", 5, lambda: state()["films"][0]["state"] == "playing")
        wait_for("the film", 5, lambda: desktop.moves(""))
        ok(f"{words} pictures; it rests under a window and goes on {took:.1f} s after it")
        service.kill()
    except (AssertionError, RuntimeError, subprocess.CalledProcessError, StopIteration) as e:
        failed += 1
        print(f"FAIL  {make.__name__}: {e}", flush=True)
    if desktop:
        desktop.end()
sys.exit(failed)
