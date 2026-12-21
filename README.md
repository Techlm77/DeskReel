# DeskReel

Videos and pictures as your desktop's background on Linux. Small, light, and gone without a trace
when you do not want it any more.

DeskReel does not put a window over your desktop. The film is the real background: your icons,
panels and right-click menu stay where they are.

> **This is an early version (2.0, alpha).** It works on KDE Plasma 6 and on Hyprland, Sway, niri,
> labwc and COSMIC. It does **not** work on GNOME, Cinnamon, Xfce or any X11 session yet. There are no
> packages yet either: you build it yourself, which takes a few minutes.

## What it does

- **Plays a video or shows a picture** on every monitor, or a different one on each.
- **Loops without a hitch.** The film never really ends for the decoder, so there is nothing to
  stumble over, even when its sound is longer than its picture.
- **Lets the graphics card do the work** where it can, and uses the processor where it cannot.
- **Rests when nobody looks:** under a fullscreen or maximised window, on a locked screen, and while
  the monitors are off.
- **Gives your old wallpaper back** when you stop it, when it crashes and when you remove it.
- Never goes online. Plays no sound.

## What it needs

- **KDE Plasma 6** (tested with 6.8), or a Wayland desktop with a background layer: **Hyprland, Sway,
  niri, labwc, COSMIC**. Others of that kind, such as river and Wayfire, may work too.
- GStreamer 1.24 or newer, GTK 4.14, libadwaita 1.5 and PipeWire.
- For films: an AMD or Intel graphics card saves the most work. It was tested on AMD only. On NVIDIA
  the pictures take a longer way through memory, and nobody has tried that yet.

## What it costs

Measured on 20 December 2026 on one computer (Ryzen 7 7800X3D, Radeon AI PRO R9700), on hidden
desktops with two monitors and no screen attached, each for one minute, a 5-second film looping 12
times. Memory is the player's own share (PSS); "of a core" is processor time.

| Film | Sway | Plasma |
|---|---|---|
| 1080p, 30 pictures a second, H.264 | 54 MiB, 1.3 % of a core | 45 MiB, 0.7 % |
| 4K, 60 a second, H.264 | 72 MiB, 1.8 % | 62 MiB, 1.8 % |
| 4K, 60 a second, H.265 10-bit | 64 MiB, 2.4 % | 56 MiB, 1.5 % |
| 1080p30 without any graphics card | 119 MiB, 11.7 % | not tried |

Not one picture was lost in these runs, nor in half an hour of a 1-second film on each desktop
(1,800 rounds, 54,000 pictures on each monitor), where the open files stayed the same. Plasma's own desktop used 14 to 16 MiB and 0.6 to 2.6 % of
a core more while it showed the film. The service uses about 4 MiB and no processor time. A still
picture costs a 10 MiB player on Sway and none at all on Plasma. Under a window the film stops at
once; after 5 seconds the decoder is let go of, and on Plasma after a minute the player ends.

The old DeskReel, decoding without the graphics card as well, used 340 MB of memory in all and 17 %
of a core for a 1080p film, and up to 541 MB after sixty changes of film. Counted the same way, this
one uses 138 MB and 11.7 % without the graphics card, 78 MB and 1.3 % with it, and stays the same
after sixty changes. (The two were measured on different hidden desktops, so take the comparison
as rough.)

## Build and run it on Arch Linux and CachyOS

1. Install what it needs. CachyOS has the same packages under the same names:

   ```sh
   sudo pacman -S --needed base-devel git rust clang gtk4 libadwaita pipewire \
       gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugin-va gst-libav
   ```

2. Get it and build it:

   ```sh
   git clone -b v2 https://github.com/Techlm77/DeskReel.git
   cd DeskReel
   cargo build --release --locked
   ```

3. Open the window and choose a file:

   ```sh
   target/release/deskreel
   ```

Nothing is installed system-wide. Keep the folder where it is while you use DeskReel: the programs
run from there. If your graphics card is from AMD or Intel, hardware decoding also needs its VA-API
driver, which comes with `mesa` (AMD) or `intel-media-driver` (Intel).

**On Plasma** DeskReel becomes a normal wallpaper. You also find it under *Configure Desktop and
Wallpaper…* as a wallpaper type, after you have used its own window once.

**On Sway, Hyprland, niri, labwc and COSMIC** it draws on the background layer. Those desktops do not all
start programs at login by themselves; `deskreel login on` tells you the line to add.

## From a terminal

```
deskreel set FILE                  show FILE on all monitors
deskreel set FILE --monitor DP-1   … or only on this one
deskreel set FILE --fit fit        show all of it; “fill” and “stretch” are the other two
deskreel pause      deskreel resume
deskreel stop       deskreel start
deskreel status     deskreel monitors
deskreel help       everything else
```

## Remove it

```sh
target/release/deskreel remove
```

brings your old wallpaper back and deletes everything DeskReel has written for you. Then delete the
folder you built it in.

## What is not there yet

- **GNOME, Cinnamon, Xfce, MATE and X11.** GNOME comes next.
- **Packages.** Arch, Debian, Ubuntu and Fedora are planned.
- **Sound.** Films are silent.
- **HDR.** HDR films play, but look pale.
- **Plasma's lock screen** shows your old picture, not the film.
- **Animated pictures:** a GIF plays like a film; animated WebP stands still.
- **Several desktops or activities in Plasma:** each activity keeps its own wallpaper, and DeskReel sets
  it for the one you are in.
- On **Hyprland** a film rests only under a fullscreen window, not under several tiled ones. There is no
  way to see that from outside yet.
- On **COSMIC** its own wallpaper program has to start before DeskReel, or it covers the film.
- A see-through window that is maximised counts as covering the desktop in Plasma, so the film behind
  it stands still.
- A panel or docked window that keeps part of a monitor for itself (NowCaption's docked captions, for
  example) stops DeskReel from seeing that a maximised window covers that monitor, so the film keeps
  playing under it.
- After DeskReel stops, **Plasma** keeps about 40 MiB more memory until Plasma restarts.

## If something goes wrong

The window says what is wrong and what helps. If you want to report it, please add the output of
`deskreel report`; it names your desktop, the decoder in use and how evenly the film plays.

Fedora and openSUSE leave the decoders for H.264 and H.265 out of their own packages. DeskReel tells you
which package is missing.

## How it is built

[DESIGN.md](DESIGN.md) says what the parts are and why. [LICENSE](LICENSE): MIT.

DeskReel 2 replaces the older Python program of this repository completely; none of its code is left.
It was written with the help of Claude, an AI by Anthropic.
