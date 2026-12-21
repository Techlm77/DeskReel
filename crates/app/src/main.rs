//! DeskReel's window and its command line. Both only talk to the service over D-Bus, like anybody
//! else could; nothing here plays or keeps anything.

mod arguments;
mod commands;
mod service;
mod window;

use std::process::ExitCode;

use arguments::Command;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args_os().skip(1).map(|w| w.to_string_lossy().into_owned()).collect();
    match arguments::read(&words) {
        Ok(Command::Window) => window::open(),
        Ok(Command::Help) => {
            print!("{}", arguments::HELP);
            ExitCode::SUCCESS
        }
        Ok(command) => match commands::run(command) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(words) => {
                eprintln!("{words}");
                ExitCode::FAILURE
            }
        },
        Err(words) => {
            eprintln!("{words}\nTry “deskreel help”.");
            ExitCode::from(2)
        }
    }
}
