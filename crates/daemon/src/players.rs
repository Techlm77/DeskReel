//! The player processes: start them, pass words both ways, and make sure they go.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use deskreel_core::files;
use deskreel_core::message::{FromPlayer, Job, ToPlayer, from_line, to_line};
use deskreel_core::names::PLAYER_PROGRAM;

use crate::events::Event;

/// How long a player may take to end. One that hangs in a graphics driver is killed.
const PATIENCE: Duration = Duration::from_secs(3);

pub struct Players {
    events: Sender<Event>,
    alive: HashMap<u64, Alive>,
}

struct Alive {
    process: u32,
    /// Its end is the sign to leave.
    input: Option<ChildStdin>,
    leaving: Option<Instant>,
}

impl Players {
    pub fn new(events: Sender<Event>) -> Self {
        Players { events, alive: HashMap::new() }
    }

    pub fn start(&mut self, id: u64, job: &Job) {
        let mut command = Command::new(files::program(PLAYER_PROGRAM));
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                let words = format!("DeskReel's player cannot be started ({e}). Please install DeskReel again.");
                let _ = self.events.send(Event::Player { id, word: FromPlayer::Trouble { words } });
                let _ = self.events.send(Event::PlayerEnded { id, hopeless: true });
                return;
            }
        };
        tracing::info!("player {id} started as process {}", child.id());
        let mut input = child.stdin.take();
        if let Some(input) = &mut input {
            // if it has ended already, its end is reported like any other
            let _ = input.write_all(to_line(job).as_bytes());
        }
        self.alive.insert(id, Alive { process: child.id(), input, leaving: None });
        let events = self.events.clone();
        std::thread::spawn(move || listen(id, child, &events));
    }

    pub fn tell(&mut self, id: u64, word: &ToPlayer) {
        if let Some(input) = self.alive.get_mut(&id).and_then(|p| p.input.as_mut()) {
            let _ = input.write_all(to_line(word).as_bytes());
        }
    }

    pub fn end(&mut self, id: u64) {
        if let Some(player) = self.alive.get_mut(&id) {
            player.input = None;
            player.leaving = Some(Instant::now());
        }
    }

    pub fn ended(&mut self, id: u64) {
        self.alive.remove(&id);
    }

    /// Kill players that were told to go and did not. Returns when to look again.
    pub fn look_after(&mut self) -> Option<Duration> {
        let mut wait: Option<Duration> = None;
        for player in self.alive.values_mut() {
            let Some(since) = player.leaving else { continue };
            let left = PATIENCE.saturating_sub(since.elapsed());
            if left.is_zero() {
                tracing::warn!("process {} does not end and is killed", player.process);
                // SAFETY: the process is our child and has not been waited for yet: its number
                // cannot belong to another one, as `ended` takes it off this list afterwards
                unsafe { libc::kill(player.process as i32, libc::SIGKILL) };
                player.leaving = None;
            } else {
                wait = Some(wait.map_or(left, |w| w.min(left)));
            }
        }
        wait
    }
}

/// Pass on what a player says until it ends, and then how it ended.
fn listen(id: u64, mut child: Child, events: &Sender<Event>) {
    if let Some(output) = child.stdout.take() {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(word) = from_line::<FromPlayer>(&line) {
                let _ = events.send(Event::Player { id, word });
            }
        }
    }
    let status = child.wait();
    tracing::info!("player {id} has ended: {status:?}");
    // 2 is the player's word that another try would not help
    let hopeless = status.is_ok_and(|s| s.code() == Some(2));
    let _ = events.send(Event::PlayerEnded { id, hopeless });
}
