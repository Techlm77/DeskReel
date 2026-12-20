# The hidden desktops DeskReel is tested on: Sway, labwc, niri and Plasma 6, without a monitor.
# Nothing here reaches the desktop of the person who runs it: see run.sh.
FROM archlinux:latest
RUN pacman -Syu --noconfirm --needed \
      sway swaybg labwc niri hyprland foot grim wlr-randr \
      gtk4 libadwaita gstreamer gst-plugin-va gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav \
      mesa libva-utils pipewire wireplumber dbus dbus-python python python-gobject python-pillow \
      plasma-desktop plasma-workspace kwin kpipewire kscreen breeze-icons qt6-tools \
      ttf-dejavu ffmpeg procps-ng \
 && pacman -Scc --noconfirm
# an ordinary user: the compositors refuse to run as root, and so do some of KDE's parts
RUN useradd -m -u 1000 tester && install -d -o tester /w
USER tester
WORKDIR /w
