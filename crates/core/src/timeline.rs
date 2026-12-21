//! A film that never ends.
//!
//! The compressed pictures are fed to the decoder again and again while the time runs on, so the
//! decoder never learns that the film was over and there is nothing to stumble over. How long one
//! round takes is the picture track's own length: a sound track that is longer, as many clips have,
//! cannot make the loop stop.

use std::time::Duration;

/// Gives every picture its time, round after round.
#[derive(Debug, Default, Clone)]
pub struct Timeline {
    /// The film's time of the first picture that is shown.
    first: Option<Duration>,
    /// Where the last picture of the film ends, as far as it is known.
    end: Duration,
    /// When this round began.
    round: Duration,
}

impl Timeline {
    /// Begin in the middle of a film whose length is known, at the picture shown at `start`.
    pub fn starting_at(first: Duration, end: Duration, start: Duration) -> Self {
        // the round began before the timeline did, so it is kept as a debt in `first`
        Timeline { first: Some(first.max(start)), end, round: Duration::ZERO }
    }

    /// When to show the picture that the file shows at `at` for `lasts`.
    pub fn place(&mut self, at: Duration, lasts: Duration) -> Duration {
        self.end = self.end.max(at + lasts);
        // a film's first packet is its first picture: nothing before a key picture can be shown
        let first = *self.first.get_or_insert(at);
        self.round + at.saturating_sub(first)
    }

    /// The file is at its end; the next picture is its first one again, at `first`.
    pub fn next_round(&mut self, first: Duration) {
        self.round += self.end.saturating_sub(self.first.unwrap_or(first));
        self.first = Some(first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACE: Duration = Duration::from_nanos(41_708_333); // 23.976 a second

    /// The times at which a film's pictures are shown over some rounds, in the order they are fed.
    fn times(pictures: &[u32], rounds: usize, offset: Duration) -> Vec<Duration> {
        let mut timeline = Timeline::default();
        let mut times = vec![];
        for round in 0..rounds {
            if round > 0 {
                timeline.next_round(offset);
            }
            times.extend(pictures.iter().map(|n| timeline.place(offset + PACE * *n, PACE)));
        }
        times
    }

    #[test]
    fn many_rounds_make_one_even_row() {
        let mut all = times(&[0, 1, 2, 3, 4], 1000, Duration::ZERO);
        all.sort();
        for (n, at) in all.iter().enumerate() {
            assert_eq!(*at, PACE * n as u32, "picture {n}");
        }
    }

    #[test]
    fn pictures_that_are_fed_out_of_order_keep_their_place() {
        // as an encoder writes them: the third before the second
        let mut all = times(&[0, 2, 1, 4, 3], 3, Duration::ZERO);
        assert!(all[1] > all[2]);
        all.sort();
        assert_eq!(all, (0..15).map(|n| PACE * n).collect::<Vec<_>>());
    }

    #[test]
    fn a_film_that_does_not_start_at_zero_starts_at_once() {
        let all = times(&[0, 1], 2, Duration::from_millis(83));
        assert_eq!(all, [Duration::ZERO, PACE, PACE * 2, PACE * 3]);
    }

    #[test]
    fn going_on_in_the_middle_joins_the_next_round_without_a_gap() {
        let mut timeline = Timeline::starting_at(Duration::ZERO, PACE * 5, PACE * 3);
        let mut all: Vec<_> = [3, 4].iter().map(|n| timeline.place(PACE * *n, PACE)).collect();
        timeline.next_round(Duration::ZERO);
        all.extend([0, 1, 2, 3, 4].iter().map(|n| timeline.place(PACE * *n, PACE)));
        timeline.next_round(Duration::ZERO);
        all.push(timeline.place(Duration::ZERO, PACE));
        assert_eq!(all, (0..8).map(|n| PACE * n).collect::<Vec<_>>());
    }
}
