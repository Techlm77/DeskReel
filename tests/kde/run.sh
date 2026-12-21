#!/bin/sh
# Test the Plasma wallpaper's own arithmetic. Needs Qt's qmltestrunner, no Plasma and no screen.
here=$(cd "$(dirname "$0")" && pwd)
runner=$(command -v qmltestrunner || echo /usr/lib/qt6/bin/qmltestrunner)
exec env QT_QPA_PLATFORM=offscreen "$runner" -input "$here"
