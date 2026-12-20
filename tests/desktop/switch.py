"""The owner's own test of the old version: change the film sixty times, then look at the memory.
The old version went from 340 MB to 488-541 MB.

usage: switch.py sway|plasma [CHANGES]"""
import sys
import time

from hidden import Plasma, Sway, film, memory, pids, wait_for

kind, changes = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 60
films = [film("a.mp4"), film("b.mp4", "1920x1080", "30", "3"), film("c.mp4", "2560x1440", "60", "2")]
desktop = Plasma() if kind == "plasma" else Sway()
monitor = "Virtual-0" if kind == "plasma" else "HEADLESS-1"
shell = desktop.shell.pid if kind == "plasma" else desktop.compositor.pid
service = desktop.service()


def set_film(n):
    desktop.call("Set", "sss", films[n % len(films)], "", "fill")


def look(words):
    """Once everything has settled."""
    wait_for("one player", 10, lambda: len(pids("deskreel-player")) == 1)
    time.sleep(3)
    player, desk, own = memory(pids("deskreel-player")[0]), memory(shell), memory(service.pid)
    print(f"{words}: player {player[0]:.0f} MiB, {player[1]} files; service {own[0]:.1f} MiB, {own[1]} files; "
          f"desktop {desk[0]:.0f} MiB, {desk[1]} files", flush=True)


before = memory(shell)
print(f"without DeskReel: desktop {before[0]:.0f} MiB, {before[1]} files")
set_film(0)
wait_for("the film", 15, lambda: desktop.moves(monitor))
look("the first film")
for n in range(1, changes + 1):
    set_film(n)
    # as fast as the old test did it, so that some players never get to show a picture
    time.sleep(0.8)
    if n % 15 == 0:
        look(f"after {n} changes")
set_film(0)
look("the first film again")
for n in range(30):
    desktop.call("Pause")
    time.sleep(0.1)
    desktop.call("Resume")
    time.sleep(0.2)
wait_for("the film", 5, lambda: desktop.moves(monitor))
look("after 30 pauses")
desktop.call("Stop")
wait_for("no player", 5, lambda: not pids("deskreel-player"))
time.sleep(3)
after = memory(shell)
print(f"after stopping: desktop {after[0]:.0f} MiB, {after[1]} files")
desktop.end()
