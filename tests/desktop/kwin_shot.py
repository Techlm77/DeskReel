"""Photograph one of KWin's monitors: kwin_shot.py MONITOR OUT.png

KWin has to run with KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1, as it does on the hidden desktop."""
import os
import sys
import threading

import dbus
from PIL import Image

monitor, out = sys.argv[1:3]
shots = dbus.Interface(
    dbus.SessionBus().get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2"), "org.kde.KWin.ScreenShot2"
)
read, write = os.pipe()
content = bytearray()


def drain():
    while part := os.read(read, 1 << 20):
        content.extend(part)


reader = threading.Thread(target=drain)
reader.start()
about = shots.CaptureScreen(monitor, {"native-resolution": True}, dbus.types.UnixFd(write))
os.close(write)
reader.join()
size = (int(about["width"]), int(about["height"]))
# the number is Qt's QImage::Format; from 16 on the bytes are in the order red, green, blue
order = "RGBA" if int(about["format"]) in (16, 17, 18) else "BGRA"
Image.frombytes("RGBA", size, bytes(content), "raw", order, int(about["stride"])).convert("RGB").save(out)
