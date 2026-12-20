//! The player. It is started by the service with one job, does it, and ends; it can be killed at
//! any time, and then the desktop's own wallpaper is there again.
//!
//! `deskreel-player` reads its job as the first line of its input (see `deskreel_core::message`).
//! `deskreel-player --check FILE` says whether a file can be shown, and
//! `deskreel-player --monitors` which monitors there are.

mod check;
mod desk;
mod film;
mod picture;
mod player;
mod usage;
mod wayland;

use std::io::BufRead;
use std::os::fd::AsRawFd;

use anyhow::{Context, Result, anyhow};
use calloop::generic::{FdWrapper, Generic};
use calloop::{EventLoop, Interest, Mode, PostAction, channel};
use calloop_wayland_source::WaylandSource;
use deskreel_core::message::{self, FromPlayer, Job, ToPlayer, from_line, to_line};
use wayland_client::Connection;

use desk::Desk;
use desk::layer::LayerDesk;
use desk::plasma::PlasmaDesk;
use desk::plasma::dark::Dark;
use player::{Over, Player, say};
use wayland::Card;

fn main() -> std::process::ExitCode {
    let filter = tracing_subscriber::EnvFilter::try_from_env("DESKREEL_LOG").unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).without_time().init();
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let word = arguments.first().and_then(|a| a.to_str());
    let done = match (word, arguments.get(1)) {
        (Some("--check"), Some(file)) => {
            print!("{}", to_line(&check::check(file.as_ref())));
            Ok(0)
        }
        (Some("--monitors"), _) => monitors().map(|()| 0),
        (None, _) => play(),
        _ => Err(anyhow!("usage: deskreel-player [--check FILE | --monitors]")),
    };
    match done {
        Ok(code) => code.into(),
        Err(e) => {
            tracing::error!("{e:#}");
            if word.is_none() {
                say(&FromPlayer::Trouble { words: format!("{e:#}") });
            }
            2.into()
        }
    }
}

fn connect() -> Result<Connection> {
    Connection::connect_to_env().map_err(|_| {
        anyhow!("There is no Wayland desktop here. DeskReel does not work in an X11 session yet: please choose a Wayland one when you log in.")
    })
}

fn monitors() -> Result<()> {
    print!("{}", to_line(&wayland::monitors(&connect()?)?));
    Ok(())
}

/// Play until told to stop. The number is what the service reads: 2 means that starting again
/// would not help.
fn play() -> Result<u8> {
    let mut first = String::new();
    std::io::stdin().lock().read_line(&mut first)?;
    let job: Job = from_line(&first).context("The player was started without a job it understands.")?;

    let mut events: EventLoop<Player> = EventLoop::try_new()?;
    let handle = events.handle();
    let fault = |e| anyhow!("waiting for events: {e}");
    let connection = connect()?;
    let card = Card::ask(&connection).unwrap_or_else(|e| {
        tracing::warn!("the graphics card is unknown: {e:#}");
        Card::default()
    });
    let desk = match job.desk {
        message::Desk::Layer { everywhere, monitors } => {
            let (desk, queue) = LayerDesk::new(&connection, everywhere, monitors)?;
            let source = WaylandSource::new(connection, queue);
            handle
                .insert_source(source, |_, queue, player: &mut Player| match player.desk() {
                    Desk::Layer(desk) => queue.dispatch_pending(desk),
                    Desk::Plasma(_) => Ok(0),
                })
                .map_err(|e| fault(e.error))?;
            Desk::Layer(desk)
        }
        message::Desk::Plasma { screens } => {
            let desk = PlasmaDesk::new(screens)?;
            // SAFETY: the loop's file lives as long as the loop, and the desk keeps the loop
            let file = unsafe { FdWrapper::new(desk.main_loop().loop_().fd().as_raw_fd()) };
            let main_loop = desk.main_loop().clone();
            handle
                .insert_source(Generic::new(file, Interest::READ, Mode::Level), move |_, _, _| {
                    main_loop.loop_().iterate(pipewire::loop_::Timeout::None);
                    Ok(PostAction::Continue)
                })
                .map_err(|e| fault(e.error))?;
            watch_dark(&handle, connection).unwrap_or_else(|e| {
                tracing::info!("monitors that are switched off are not noticed: {e:#}");
            });
            Desk::Plasma(desk)
        }
    };

    gstreamer::init().context("GStreamer does not start")?;
    let (said, from_films) = channel::channel();
    handle
        .insert_source(from_films, |event, _, player: &mut Player| {
            if let channel::Event::Msg(word) = event {
                player.hear_film(word);
            }
        })
        .map_err(|e| fault(e.error))?;
    handle
        .insert_source(listen()?, |event, _, player: &mut Player| match event {
            channel::Event::Msg(word) => player.hear(word),
            channel::Event::Closed => player.over = Some(Over::Done),
        })
        .map_err(|e| fault(e.error))?;

    let mut player = Player::new(desk, card, job.software, said);
    loop {
        let wait = player.settle();
        if let Some(over) = player.over {
            return Ok(if over == Over::Hopeless { 2 } else { 0 });
        }
        events.dispatch(wait, &mut player).map_err(|e| {
            tracing::error!("{e}");
            anyhow!("The connection to the desktop has broken.")
        })?;
    }
}

/// The service's words, read on a thread of their own. Its end is the sign that the service is
/// gone.
fn listen() -> Result<channel::Channel<ToPlayer>> {
    let (tell, heard) = channel::channel();
    std::thread::Builder::new().name("listener".into()).spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Some(word) = from_line::<ToPlayer>(&line)
                && tell.send(word).is_err()
            {
                break;
            }
        }
    })?;
    Ok(heard)
}

fn watch_dark(handle: &calloop::LoopHandle<'static, Player>, connection: Connection) -> Result<()> {
    let (mut dark, queue) = Dark::watch(&connection)?;
    handle
        .insert_source(WaylandSource::new(connection, queue), move |_, queue, player: &mut Player| {
            let count = queue.dispatch_pending(&mut dark);
            if let Desk::Plasma(desk) = player.desk() {
                dark.monitors().for_each(|(monitor, dark)| desk.set_dark(monitor, dark));
            }
            count
        })
        .map_err(|e| anyhow!("{}", e.error))?;
    Ok(())
}
