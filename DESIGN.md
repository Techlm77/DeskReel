# Why DeskReel is built this way

```
deskreel          the window and the command line; runs only while you use it
deskreeld         the service; a few MB, always there while a wallpaper is wanted
deskreel-player   plays; started, watched and ended by the service
desktops/kde      Plasma's wallpaper: a few small QML files, no compiled code
```

| Crate | Holds | May not use |
|---|---|---|
| `crates/core` | settings, monitors, fitting, pause and restart rules, the endless timeline, messages | anything but serde and toml |
| `crates/player` | reading, decoding, showing | GTK, D-Bus |
| `crates/daemon` | the D-Bus service, the players, Plasma, the lock screen | GStreamer, GTK, Wayland |
| `crates/app` | GTK 4 and libadwaita window, command line | GStreamer, Wayland, the service's insides |

`crates/core/tests/architecture.rs` checks this table.

## The player is a process of its own

Graphics drivers crash, and they keep memory. Only the end of a process gives everything back. So:

- A player gets **one job and never another**. A new choice starts a new player; the old one goes when
  the new one can be seen. Sixty changes leave no more behind than one.
- The service talks to it through **its standard input and output**. When the service dies, the pipe
  breaks and the player leaves. When the player dies, the compositor removes its surface. Either way the
  desktop's own wallpaper is there again, and nobody has to tidy up.
- A player that dies is started again after 1 and 5 seconds, then without the graphics card's decoder,
  then not any more, and the window says so.

## One D-Bus service is the control interface

`io.github.Techlm77.DeskReel1` (`crates/daemon/src/bus.rs`). The window, the command line and Plasma's
wallpaper all use it, so they can never disagree. It carries words, never pictures, and only ever grows:
a wallpaper file of an older version must go on working with a newer service.

## The film never ends

The compressed pictures are read once and fed to the decoder again and again while the time runs on
(`core/src/timeline.rs`, `player/src/film/`). The decoder never learns that the film was over. The length
of a round is the picture track's own, so a longer sound track cannot make it stop. Films over 64 MB are
read from the disk as they play, by a second small pipeline that goes back to the start on its own.

## Pictures are handed over, not drawn

There are three routes, tried in this order (`player/src/film/decoders.rs`):

1. **Direct:** the decoder's own picture memory goes to the compositor. Only when the compositor can be
   told which colours the film uses. Sway's usual renderer cannot: it showed pure red (255, 0, 0) as
   (231, 0, 1), so it gets the second route.
2. **Converted by the graphics card** to red, green and blue, at the size the largest monitor needs.
3. **Through memory**, for computers without a usable decoder.

A route that fails is replaced by the next one while the film starts. The film is always decoded on the
card that draws the desktop; another card's pictures would not fit.

Cutting, scaling and turning are numbers given to the compositor (`core/src/fit.rs`), so several monitors
of any size share one decoder.

## Plasma

Plasma draws its desktop itself, so a wallpaper has to be part of it: a `Plasma/Wallpaper` package. It
shows the player's pictures with KDE's own `PipeWireSourceItem`, the part Plasma uses for window
previews. The pictures stay on the graphics card, and no code of ours is loaded into Plasma's process,
where a fault would take the panels down too.

- That item gives a picture back before it has drawn it, so the player keeps the newest three to itself.
- It only takes red-green-blue pictures, hence always route 2 or 3.
- Every stream has six picture memories, and Plasma must know them all when it connects. The player holds
  on to each picture at the start until it has seen all six.
- A stream cannot change its memories later. So under a covered desktop the decoder is not let go of, as
  elsewhere; after a minute the whole player ends instead.
- Plasma does not give back all the memory its desktop took for the film when DeskReel stops: 37 and 48 MiB
  more than before were measured after a stop, in two runs, until Plasma's desktop is started again. Where that
  comes from inside Plasma is not found out yet.
- Plasma keeps the settings of each kind of wallpaper apart. The way back is therefore only the old
  kind's name, which is written down before anything is changed.

## Resting

Two independent brakes, because each desktop offers something else:

| Desktop | How the player knows |
|---|---|
| Sway, labwc, niri, COSMIC | the compositor stops asking for pictures (`core/src/pause.rs`, `Sight`) |
| Hyprland | it never stops asking, but tells about fullscreen windows |
| Plasma | the wallpaper itself looks at Plasma's list of windows; KWin says when a monitor is off |
| All | the login manager and the screen saver say when the screen is locked |

First nothing is fed any more, at once. After 5 seconds the decoder goes (after a minute the whole player
on Plasma).

## Tests

- `cargo test` needs no desktop.
- `tests/container/run.sh` runs the rest on hidden desktops in a container, with the real graphics card
  and nothing else of the computer: `tests/desktop/test_sway.py`, `test_plasma.py`, `test_ways.py`
  (every route and file type, judged by the colours on a photograph), `test_others.py` (labwc, niri,
  Hyprland), `switch.py` (sixty changes, then the memory) and `measure.py` (cost and lost pictures over
  many rounds).
- The films have each picture's number drawn on them, so a photograph tells which picture it is.
