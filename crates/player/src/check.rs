//! Can this file be shown? Asked when the user chooses it, so that the answer comes at once and
//! in the window, not as an empty desktop later.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use calloop::channel::{self, Channel};
use deskreel_core::fit::Size;
use deskreel_core::message::Check;
use deskreel_core::wallpaper::{Kind, kind_of_file};

use crate::film::{Film, Needs, Order, Playing, Route, Said, Way, missing_decoder, ways};
use crate::picture;

pub fn check(file: &Path) -> Check {
    match look(file) {
        Ok((size, way)) => Check::Good { width: size.width, height: size.height, way },
        Err(e) => Check::Bad { words: format!("{e:#}") },
    }
}

fn look(file: &Path) -> Result<(Size, String)> {
    let kind = kind_of_file(file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => anyhow!("The file is not there any more."),
        std::io::ErrorKind::PermissionDenied => anyhow!("You are not allowed to read this file."),
        std::io::ErrorKind::IsADirectory => anyhow!("This is a folder. Please choose a video or a picture."),
        _ => anyhow!("The file cannot be read: {e}."),
    })?;
    if kind == Kind::Picture {
        let picture = picture::open(file)?;
        return Ok((Size::new(picture.width(), picture.height()), "picture".into()));
    }
    gstreamer::init().context("GStreamer does not start")?;
    let mut film = Film::open(file)?;
    let ways = ways(&film.caps, Needs { card: None, direct: false, converted: false, software: false });
    if ways.is_empty() {
        return Err(anyhow!(missing_decoder(&film.caps)));
    }
    // in memory every decoder can show what it makes, whatever desktop this is
    let in_memory = ways.into_iter().filter(|w| w.route == Route::Memory);
    for way in in_memory {
        if first_picture(&mut film, &way)? {
            return Ok((film.upright(), way.decoder));
        }
    }
    Err(anyhow!("None of this computer's video decoders can play this file. It may be damaged."))
}

fn first_picture(film: &mut Film, way: &Way) -> Result<bool> {
    let (said, heard) = channel::channel();
    // small, because nobody looks at it
    let order = Order { run: 1, way, layouts: &[], size: Size::new(64, 64), pictures: None };
    let Ok(playing) = Playing::start(film, &order, said) else { return Ok(false) };
    let came = wait_for_picture(&heard);
    playing.stop(film);
    Ok(came)
}

fn wait_for_picture(heard: &Channel<Said>) -> bool {
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(5) {
        match heard.try_recv() {
            Ok(Said::Frame { .. }) => return true,
            Ok(Said::Failed { words, .. }) => {
                tracing::info!("{words}");
                return false;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    false
}
