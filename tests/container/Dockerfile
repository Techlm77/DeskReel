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
# these programs may ask for a higher priority, and a container that does not grant that cannot
# even start them
RUN for program in sway kwin_wayland niri Hyprland labwc; do setcap -r "/usr/bin/$program" 2>/dev/null || true; done
# an ordinary user: the compositors refuse to run as root, and so do some of KDE's parts
RUN useradd -m -u 1000 tester && install -d -o tester /w
WORKDIR /w
# Vulkan for Sway's other renderer, which can be told a film's colours
RUN pacman -Sy --noconfirm --needed vulkan-radeon vulkan-swrast && pacman -Scc --noconfirm
USER tester
USER root
RUN pacman -Sy --noconfirm --needed cosmic-comp cosmic-bg cosmic-session && pacman -Scc --noconfirm
USER tester
