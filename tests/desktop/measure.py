"""Play a numbered film for a while and write down what it costs.

usage: measure.py sway|software|plasma FILM SECONDS
"software" is Sway without any graphics card, as on a computer that cannot decode in hardware.
FILM is hd30, uhd60, hevc10 or one (a second long, so that the loop is most of it)."""
import json
import sys
import time

from hidden import Plasma, Sway, film, memory, pids, private, processor, resident, wait_for

FILMS = {
    "hd30": ("1920x1080", "30", "5"),
    "uhd60": ("3840x2160", "60", "5"),
    "hevc10": ("3840x2160", "60", "5", "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le",
               "-x265-params", "log-level=error", "-tag:v", "hvc1"),
    "one": ("1920x1080", "30", "1"),
}

kind, name, seconds = sys.argv[1], sys.argv[2], int(sys.argv[3])
path = film(f"{name}.mp4", *FILMS[name])
software = kind == "software"
desktop = Plasma() if kind == "plasma" else Sway("pixman") if software else Sway()
monitor = "Virtual-0" if kind == "plasma" else "HEADLESS-1"
shell = desktop.shell.pid if kind == "plasma" else desktop.compositor.pid
quiet = processor(shell), memory(shell), time.monotonic()
time.sleep(10)
quiet_load = 100 * (processor(shell) - quiet[0]) / (time.monotonic() - quiet[2])
service = desktop.service(**({"LIBVA_DRIVER_NAME": "none"} if software else {}))
desktop.call("Set", "sss", path, "", "fill")
wait_for("the film", 15, lambda: desktop.moves(monitor))
time.sleep(4)
player = pids("deskreel-player")[0]
first, shell_first, began = desktop.report(), (processor(shell), memory(shell)), time.monotonic()
compositor = processor(desktop.compositor.pid)
samples = []
while time.monotonic() - began < seconds:
    time.sleep(min(10, seconds))
    samples.append((round(time.monotonic() - began), *memory(player), *memory(shell), private(player)))
last = desktop.report()
length = last["seconds"] - first["seconds"]
f0, f1 = first["films"][0], last["films"][0]
loops = (f1["came"] - f0["came"]) * f1["pace_ms"] / 1000 / float(FILMS[name][2])
result = {
    "label": f"{kind}-{name}",
    "seconds": round(length),
    "loops": round(loops),
    "way": f1["way"],
    "processor_percent": round(100 * (last["processor_seconds"] - first["processor_seconds"]) / length, 2),
    "resident_memory": round(resident(player)),
    "private_first_last_most": [round(samples[0][5], 1), round(samples[-1][5], 1), round(max(s[5] for s in samples), 1)],
    "memory_first": round(samples[0][1], 1),
    "memory_last": round(samples[-1][1], 1),
    "memory_most": round(max(s[1] for s in samples), 1),
    "files_first_last": (samples[0][2], samples[-1][2]),
    "due": f1["due"] - f0["due"],
    "came": f1["came"] - f0["came"],
    "film_longest_gap_ms": round(f1["longest_gap_ms"], 1),
    "monitors": [
        {
            "name": b["name"],
            "handed": b["handed"] - a["handed"],
            "shown": b["shown"] - a["shown"],
            "dropped": b["dropped"] - a["dropped"],
            "longest_gap_ms": round(b["longest_gap_ms"], 1),
        }
        for a, b in zip(first["monitors"], last["monitors"])
    ],
    "desktop_processor_percent": round(100 * (processor(shell) - shell_first[0]) / (time.monotonic() - began), 2),
    "desktop_processor_percent_before": round(quiet_load, 2),
    "desktop_memory_before_first_last": (round(quiet[1][0]), round(samples[0][3]), round(samples[-1][3])),
    "desktop_files_before_first_last": (quiet[1][1], samples[0][4], samples[-1][4]),
    "compositor_processor_percent": round(100 * (processor(desktop.compositor.pid) - compositor) / (time.monotonic() - began), 2),
    "service_memory": round(memory(service.pid)[0], 1),
    "service_processor_seconds": processor(service.pid),
}
print(json.dumps(result, indent=1))
desktop.end()
