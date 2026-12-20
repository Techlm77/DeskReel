//! What to do when the player dies: try again, a little later each time, then without the graphics
//! card's decoder (its driver is the likeliest culprit), and then give up and say so. Never an
//! endless loop: a player that dies every second would warm the room and flash the desktop.

use std::time::Duration;

/// A player that has run this long was all right; what comes after is a new story.
const FORGIVEN_AFTER: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Again { after: Duration, software: bool },
    GiveUp,
}

#[derive(Debug, Default)]
pub struct Restarts {
    deaths: u32,
}

impl Restarts {
    /// The player has died after running for `ran`.
    pub fn died(&mut self, ran: Duration) -> Next {
        if ran >= FORGIVEN_AFTER {
            self.deaths = 0;
        }
        self.deaths += 1;
        match self.deaths {
            1 => Next::Again { after: Duration::from_secs(1), software: false },
            2 => Next::Again { after: Duration::from_secs(5), software: false },
            3 => Next::Again { after: Duration::from_secs(5), software: true },
            4 => Next::Again { after: Duration::from_secs(30), software: true },
            _ => Next::GiveUp,
        }
    }

    /// The user chose something else, so everything may be tried again.
    pub fn forget(&mut self) {
        self.deaths = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_longer_then_does_without_the_graphics_card_then_gives_up() {
        let mut restarts = Restarts::default();
        let mut waits = vec![];
        while let Next::Again { after, software } = restarts.died(Duration::ZERO) {
            waits.push((after.as_secs(), software));
            assert!(waits.len() < 10, "an endless loop");
        }
        assert_eq!(waits, [(1, false), (5, false), (5, true), (30, true)]);
        assert_eq!(restarts.died(Duration::ZERO), Next::GiveUp);
    }

    #[test]
    fn one_crash_a_day_is_always_followed_by_a_quick_start() {
        let mut restarts = Restarts::default();
        for _ in 0..20 {
            let next = restarts.died(Duration::from_secs(86_400));
            assert_eq!(next, Next::Again { after: Duration::from_secs(1), software: false });
        }
    }

    #[test]
    fn a_new_choice_starts_over() {
        let mut restarts = Restarts::default();
        for _ in 0..5 {
            restarts.died(Duration::ZERO);
        }
        restarts.forget();
        assert!(matches!(restarts.died(Duration::ZERO), Next::Again { .. }));
    }
}
