//! When nobody can see the wallpaper, and how much is then let go.
//!
//! Three steps, because each gives back more and takes longer to undo: stop at once, let go of the
//! video decoder after a few seconds, and end the player after a minute. The first two are the
//! player's, the third is the service's: only a process that has ended gives all its memory back.
//! (On Plasma the first and the third; elsewhere the first and the second, because there only the
//! player itself can find out that it is seen again.)

use std::time::Duration;

/// Switching between two windows must not restart the decoder each time.
pub const LET_GO_AFTER: Duration = Duration::from_secs(5);

/// A player takes less than a second to start, and until then the last picture stands still.
pub const END_AFTER: Duration = Duration::from_secs(60);

/// What the player does with a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Play,
    /// Nothing is fed and nothing is shown, but the decoder is ready to go on.
    Hold,
    /// The decoder is gone; one picture stays where it is.
    LetGo,
}

/// Follows one film: told when it may play, it says what to do now and when to ask again.
#[derive(Debug, Default)]
pub struct Rest {
    /// Since when nothing needs the film.
    since: Option<Duration>,
}

impl Rest {
    /// `wanted` is whether the film should be moving: not paused, and somebody can see it. `now`
    /// is any clock that runs on. The second value is how long to wait before asking again.
    pub fn step(&mut self, wanted: bool, now: Duration) -> (Step, Option<Duration>) {
        if wanted {
            self.since = None;
            return (Step::Play, None);
        }
        let since = *self.since.get_or_insert(now);
        match LET_GO_AFTER.checked_sub(now.saturating_sub(since)) {
            Some(left) if !left.is_zero() => (Step::Hold, Some(left)),
            _ => (Step::LetGo, None),
        }
    }
}

/// When the service ends a player that nobody can see. Not for a film the user paused: that one
/// stands still in plain view.
pub fn end_in(hidden_since: Option<Duration>, now: Duration) -> Option<Duration> {
    hidden_since.map(|since| END_AFTER.saturating_sub(now.saturating_sub(since)))
}

/// What a compositor's silence says.
///
/// Every picture shown asks to be told when the next one is welcome. Sway, labwc, niri and Wayfire
/// do not answer while the wallpaper is covered or the monitor is off. COSMIC then answers about
/// once a second, so after a silence one quick answer is asked for before it is believed.
#[derive(Debug, Default)]
pub struct Sight {
    asked: Option<Duration>,
    sight: Seen,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Seen {
    #[default]
    Yes,
    No,
    /// An answer came after a silence; a second, quick one decides.
    Perhaps,
}

/// An answer to a picture that is seen comes with the monitor's next refresh.
const QUICK: Duration = Duration::from_millis(250);

impl Sight {
    /// What was found out last.
    pub fn is_seen(&self) -> bool {
        self.sight == Seen::Yes
    }

    /// Whether a picture that is shown now should ask.
    pub fn should_ask(&self) -> bool {
        self.asked.is_none()
    }

    pub fn ask(&mut self, now: Duration) {
        self.asked = Some(now);
    }

    /// The compositor answered. True when it has to be asked once more to be believed.
    pub fn answered(&mut self, now: Duration) -> bool {
        let quick = self.asked.take().is_some_and(|asked| now.saturating_sub(asked) <= QUICK);
        self.sight = match self.sight {
            Seen::Yes => Seen::Yes,
            Seen::Perhaps if quick => Seen::Yes,
            _ => Seen::Perhaps,
        };
        self.sight == Seen::Perhaps
    }

    /// Whether the wallpaper can be seen. Asked when a picture is due; a film that is slow has to
    /// wait for its own next picture, hence its pace.
    pub fn seen(&mut self, now: Duration, pace: Duration) -> bool {
        let silence = self.asked.map_or(Duration::ZERO, |asked| now.saturating_sub(asked));
        if self.sight == Seen::Yes && silence > Duration::from_millis(400).max(pace * 4) {
            self.sight = Seen::No;
        }
        self.sight == Seen::Yes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_film_that_is_seen_plays() {
        assert_eq!(Rest::default().step(true, s(1)), (Step::Play, None));
    }

    #[test]
    fn a_covered_film_stops_at_once_and_lets_go_later() {
        let mut rest = Rest::default();
        assert_eq!(rest.step(false, s(10)), (Step::Hold, Some(s(5))));
        assert_eq!(rest.step(false, s(12)), (Step::Hold, Some(s(3))));
        assert_eq!(rest.step(false, s(15)), (Step::LetGo, None));
        assert_eq!(rest.step(false, s(999)), (Step::LetGo, None));
        assert_eq!(rest.step(true, s(1000)), (Step::Play, None));
    }

    #[test]
    fn looking_at_it_again_starts_the_wait_over() {
        let mut rest = Rest::default();
        rest.step(false, s(0));
        rest.step(true, s(4));
        assert_eq!(rest.step(false, s(6)), (Step::Hold, Some(s(5))));
    }

    #[test]
    fn the_player_is_ended_only_after_a_while() {
        assert_eq!(end_in(None, s(1000)), None);
        assert_eq!(end_in(Some(s(100)), s(100)), Some(END_AFTER));
        assert_eq!(end_in(Some(s(100)), s(100) + END_AFTER), Some(s(0)));
    }

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn silence_means_covered_and_two_answers_mean_seen() {
        let mut sight = Sight::default();
        sight.ask(ms(0));
        assert!(sight.seen(ms(300), ms(16)));
        assert!(!sight.seen(ms(450), ms(16)));
        assert!(sight.answered(ms(9_000)), "asks once more");
        assert!(!sight.seen(ms(9_000), ms(16)));
        sight.ask(ms(9_000));
        assert!(!sight.answered(ms(9_016)));
        assert!(sight.seen(ms(9_016), ms(16)));
    }

    #[test]
    fn an_answer_a_second_is_not_believed() {
        // COSMIC, with a window over the wallpaper
        let mut sight = Sight::default();
        sight.ask(ms(0));
        assert!(!sight.seen(ms(500), ms(16)));
        for second in 1..20 {
            assert!(sight.answered(ms(second * 995)));
            assert!(!sight.seen(ms(second * 995), ms(16)));
            sight.ask(ms(second * 995));
        }
    }

    #[test]
    fn a_slow_film_is_not_mistaken_for_a_covered_one() {
        // two pictures a second, on a compositor that answers with the next one
        let mut sight = Sight::default();
        sight.ask(ms(0));
        assert!(sight.seen(ms(900), ms(500)));
    }
}
