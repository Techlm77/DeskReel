"""Every way from a file to the screen, and the files that need special care. The colours and the
picture's numbers are checked on a photograph, not only that something moves.

usage: test_ways.py [NAME...]"""
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

from hidden import FILMS, OUT, Sway, film, memory, ok, pids, wait_for

A = "HEADLESS-1"
# testsrc2's first six stripes, and where they are across the picture
STRIPES = [(255, 0, 0), (0, 255, 0), (255, 255, 0), (0, 0, 255), (255, 0, 255), (0, 255, 255)]


def colours_wrong_by(picture):
    """How far the stripes are from what the film holds. Things move over them, so the middle value
    of several places counts."""
    image = Image.open(picture).convert("RGB")
    wrong = []
    for n, stripe in enumerate(STRIPES):
        places = [image.getpixel((int(image.width * (n + 0.2) / 6), int(image.height * y / 100))) for y in range(3, 42, 4)]
        for colour, right in enumerate(stripe):
            wrong.append(abs(statistics.median(p[colour] for p in places) - right))
    return round(max(wrong))


def play(path, seconds=3, renderer="gles2", card="/dev/dri/renderD128", **env):
    """Play on a Sway of its own; returns what there is to judge."""
    sway = Sway(renderer, card)
    service = sway.service(**env)
    try:
        sway.call("Set", "sss", path, "", "fill", timeout=60)
        wait_for("the film", 20, lambda: sway.moves(A))
        time.sleep(seconds)
        sway.photograph(A, OUT / "way.png")
        report = json.loads(sway.call("Report"))
        assert sway.see(A) is not None, "the numbers cannot be read"
        film_, monitors = report["films"][0], report["monitors"]
        return film_, monitors, memory(pids("deskreel-player")[0])[0], colours_wrong_by(OUT / "way.png")
    finally:
        service.kill()
        sway.end()
        for left in Path(os.environ["XDG_RUNTIME_DIR"]).iterdir():
            if not left.is_dir():
                left.unlink()


def judge(name, result, way, colour=12):
    film_, monitors, mib, wrong = result
    lost = film_["due"] - film_["came"] + sum(m["dropped"] for m in monitors)
    line = f"{name}: {film_['way']}; {film_['came']} pictures, {lost} lost, {mib:.0f} MiB, colours off by {wrong}"
    assert way in film_["way"], line
    assert wrong <= colour, line
    ok(line)


def direct():
    """Sway's Vulkan renderer can be told the colours, so nothing has to be converted."""
    judge("direct", play(film("hd30.mp4"), renderer="vulkan"), "directly")


def card():
    judge("converted", play(film("hd30.mp4")), "converted by the graphics card")


def through_memory():
    judge("no shared pictures", play(film("hd30.mp4"), DESKREEL_ROUTE="memory"), "through memory")


def second_card():
    """The desktop is drawn by the processor's own graphics: the film has to be decoded there."""
    judge("another card", play(film("hd30.mp4"), card="/dev/dri/renderD129"), "varenderD129h264dec")


def no_card():
    """A computer without hardware decoding and without a graphics card for the desktop."""
    judge("no graphics card", play(film("hd30.mp4"), renderer="pixman", LIBVA_DRIVER_NAME="none"), "avdec_h264")


def ten_bit():
    x265 = "-c:v libx265 -preset ultrafast -pix_fmt yuv420p10le -x265-params log-level=error -tag:v hvc1".split()
    judge("HEVC in 10 bit, 4K60", play(film("hevc10.mp4", "3840x2160", "60", "3", *x265)), "vah265dec")


def other_codecs():
    vp9 = film("vp9.webm", "1280x720", "30", "2", "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8")
    judge("VP9 in WebM", play(vp9), "vp9")
    av1 = film("av1.mkv", "1280x720", "30", "2", "-c:v", "libsvtav1", "-preset", "12")
    judge("AV1 in Matroska", play(av1), "av1")


def old_codec():
    mpeg4 = film("old.avi", "640x480", "25", "2", "-c:v", "mpeg4", "-q:v", "2",
                 "-colorspace", "smpte170m")
    judge("MPEG-4 in AVI", play(mpeg4), "avdec_mpeg4")


def unusual():
    """Kinds that no graphics card decodes although it knows the codec: the next way has to come."""
    for pixels in ("yuv444p", "yuv420p10le"):
        path = film(f"{pixels}.mp4", "1280x720", "30", "2", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", pixels)
        judge(f"H.264 as {pixels}", play(path), "through memory")


def gif():
    judge("a GIF", play(film("a.gif", "640x360", "10", "2", "-pix_fmt", "rgb24", "-c:v", "gif")), "through memory", colour=60)


def longer_sound():
    """The sound ends 0.3 s after the picture: the loop must not wait for it."""
    path = FILMS / "sound.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", film("one.mp4", seconds="1"), "-f", "lavfi", "-i",
                    "sine=duration=1.3", "-c:v", "copy", "-c:a", "aac", str(path)], check=True)
    result = play(str(path), seconds=10)
    assert result[0]["longest_gap_ms"] < 50, result[0]
    judge(f"sound 0.3 s longer, longest gap {result[0]['longest_gap_ms']:.0f} ms", result, "vah264dec")


def big_film():
    """Too large to keep in memory: it is read from the disk while it plays, and loops as well."""
    path = film("big.mp4", "1920x1080", "30", "4", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-b:v", "200M", "-minrate", "200M", "-maxrate", "200M", "-bufsize", "100M", "-x264-params", "nal-hrd=cbr")
    size = Path(path).stat().st_size >> 20
    result = play(path, seconds=12)
    assert size > 64 and result[0]["longest_gap_ms"] < 50, (size, result[0])
    judge(f"{size} MiB film, 3 rounds, longest gap {result[0]['longest_gap_ms']:.0f} ms", result, "vah264dec")


def phone():
    """Filmed with the phone upright: stored lying down, with a note to turn it."""
    path = FILMS / "phone.mp4"
    turned = FILMS / "lying.mp4"
    numbered = film("hd2.mp4", "1920x1080", "30", "2")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", numbered, "-vf", "transpose=2", str(turned)], check=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-display_rotation", "270", "-i", str(turned), "-c", "copy",
                    str(path)], check=True)
    judge("a film with a note to turn it, converted", play(str(path)), "converted")
    judge("the same, direct", play(str(path), renderer="vulkan"), "directly")


ALL = [direct, card, through_memory, second_card, no_card, ten_bit, other_codecs, old_codec, unusual, gif, longer_sound, big_film, phone]
failed = 0
for test in ALL:
    if len(sys.argv) > 1 and test.__name__ not in sys.argv[1:]:
        continue
    try:
        test()
    except (AssertionError, RuntimeError, subprocess.CalledProcessError) as e:
        failed += 1
        print(f"FAIL  {test.__name__}: {e}", flush=True)
sys.exit(failed)
