//! The rules of the service, each told as something that happens to a user.

use std::time::Duration;

use super::*;
use deskreel_core::wallpaper::Wallpaper;

const fn s(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn film(file: &str) -> Wallpaper {
    Wallpaper { file: file.into(), fit: Fit::Fill }
}

/// A service on a layer-shell desktop with one film chosen.
fn with_film(file: &str) -> Service {
    let mut service = Service::new(Settings::default(), false);
    service.settings.choose(None, film(file));
    service
}

fn screen(file: &str) -> Screen {
    Screen {
        width: 1920,
        height: 1080,
        file: file.into(),
        fit: Fit::Fill,
        kind: Kind::Film,
        hidden: false,
        owner: ":1.5".into(),
    }
}

/// A service on Plasma whose two monitors have just asked for a film.
fn with_plasma() -> Service {
    let mut service = Service::new(Settings::default(), true);
    assert!(service.attach("DP-1", screen("/a.mp4"), s(0)));
    assert!(service.attach("DP-2", screen("/a.mp4"), s(0)));
    service
}

fn started(list: &[Do]) -> Vec<u64> {
    list.iter().filter_map(|d| if let Do::Start { id, .. } = d { Some(*id) } else { None }).collect()
}

fn ended(list: &[Do]) -> Vec<u64> {
    list.iter().filter_map(|d| if let Do::End { id } = d { Some(*id) } else { None }).collect()
}

#[test]
fn the_first_start_without_any_file_does_nothing_and_is_no_error() {
    let mut service = Service::new(Settings::default(), false);
    assert_eq!(service.settle(s(0)), (vec![], None));
    assert_eq!(service.state(), (State::Nothing, String::new()));
    assert!(service.is_idle());
}

#[test]
fn choosing_a_film_starts_one_player_and_only_one() {
    let mut service = with_film("/a.mp4");
    assert_eq!(started(&service.settle(s(0)).0), [1]);
    assert_eq!(service.settle(s(1)), (vec![], None));
    assert_eq!(service.state().0, State::Playing);
}

#[test]
fn the_old_film_stays_until_the_new_one_is_seen() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.heard(1, FromPlayer::Shown, s(1));
    service.settings.choose(None, film("/b.mp4"));
    let (list, _) = service.settle(s(2));
    assert_eq!((started(&list), ended(&list)), (vec![2], vec![]));
    service.heard(2, FromPlayer::Shown, s(3));
    assert_eq!(ended(&service.settle(s(3)).0), [1]);
    // the old one's end is no crash
    service.ended(1, false, s(3));
    assert_eq!(service.settle(s(4)), (vec![], None));
}

#[test]
fn a_command_can_wait_until_the_film_is_there() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    assert!(!service.is_up());
    assert_eq!(service.heard(1, FromPlayer::Shown, s(1)), [Do::Changed]);
    assert!(service.is_up());
    service.settings.choose(None, film("/b.mp4"));
    service.settle(s(2));
    assert!(!service.is_up(), "what is there is still the old one");
    service.heard(2, FromPlayer::Shown, s(3));
    assert!(service.is_up());
}

#[test]
fn sixty_quick_changes_leave_one_player() {
    let mut service = with_film("/a.mp4");
    let mut alive = std::collections::BTreeSet::new();
    for n in 0..60 {
        service.settings.choose(None, film(&format!("/{n}.mp4")));
        let (list, _) = service.settle(s(n));
        alive.extend(started(&list));
        ended(&list).iter().for_each(|id| assert!(alive.remove(id)));
        assert!(alive.len() <= 2, "players pile up: {alive:?}");
    }
    let last = *alive.last().unwrap();
    service.heard(last, FromPlayer::Shown, s(100));
    let (list, _) = service.settle(s(100));
    ended(&list).iter().for_each(|id| assert!(alive.remove(id)));
    assert_eq!(alive.into_iter().collect::<Vec<_>>(), [last]);
}

#[test]
fn a_player_that_dies_is_started_again_and_then_given_up_in_words() {
    let mut service = with_film("/a.mp4");
    let mut now = s(0);
    let mut tries = vec![];
    for _ in 0..20 {
        let (list, wait) = service.settle(now);
        if let Some(Do::Start { id, job }) = list.iter().find(|d| matches!(d, Do::Start { .. })) {
            tries.push(job.software);
            service.ended(*id, false, now);
        }
        now += wait.unwrap_or(s(1));
    }
    assert_eq!(tries, [false, false, false, true, true]);
    let (state, words) = service.state();
    assert_eq!(state, State::Trouble);
    assert!(words.contains("choose the file again"));
    // choosing again is a fresh try
    service.settings.choose(None, film("/a.mp4"));
    service.chosen();
    assert_eq!(started(&service.settle(now).0).len(), 1);
}

#[test]
fn a_film_that_cannot_be_shown_says_why_and_is_not_tried_for_ever() {
    let mut service = with_film("/broken.mp4");
    service.settle(s(0));
    let words = "“broken.mp4” cannot be shown.".to_owned();
    service.heard(1, FromPlayer::Trouble { words: words.clone() }, s(1));
    service.ended(1, true, s(1));
    assert_eq!(service.settle(s(2)), (vec![], None));
    assert_eq!(service.state(), (State::Trouble, words));
}

#[test]
fn one_bad_file_does_not_stop_the_other_monitor() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.heard(1, FromPlayer::Trouble { words: "“b.mp4” cannot be shown.".into() }, s(1));
    service.heard(1, FromPlayer::Shown, s(1));
    assert_eq!(service.settle(s(2)), (vec![], None));
    assert_eq!(service.state(), (State::Playing, "“b.mp4” cannot be shown.".into()));
}

#[test]
fn a_bad_new_choice_takes_the_old_film_down() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.heard(1, FromPlayer::Shown, s(0));
    service.settings.choose(None, film("/bad.mp4"));
    service.settle(s(1));
    service.heard(2, FromPlayer::Trouble { words: "no".into() }, s(2));
    service.ended(2, true, s(2));
    assert_eq!(ended(&service.settle(s(2)).0), [1]);
}

#[test]
fn stopping_ends_the_player_and_keeps_the_choice() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.settings.on = false;
    assert_eq!(ended(&service.settle(s(1)).0), [1]);
    assert!(service.is_idle() && !service.settings.is_empty());
    service.settings.on = true;
    assert_eq!(started(&service.settle(s(2)).0), [2]);
}

#[test]
fn pause_is_told_once_and_to_new_players_too() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.settings.paused = true;
    assert_eq!(service.settle(s(1)).0, [Do::Tell { id: 1, word: ToPlayer::Pause(true) }]);
    assert_eq!(service.settle(s(2)).0, []);
    assert_eq!(service.state().0, State::Paused);
    service.settings.choose(None, film("/b.mp4"));
    let (list, _) = service.settle(s(3));
    assert!(list.contains(&Do::Tell { id: 2, word: ToPlayer::Pause(true) }));
}

#[test]
fn a_locked_screen_pauses_without_changing_the_settings() {
    let mut service = with_film("/a.mp4");
    service.settle(s(0));
    service.set_locked(true);
    assert_eq!(service.settle(s(1)).0, [Do::Tell { id: 1, word: ToPlayer::Pause(true) }]);
    assert!(!service.settings.paused);
    service.set_locked(false);
    assert_eq!(service.settle(s(2)).0, [Do::Tell { id: 1, word: ToPlayer::Pause(false) }]);
}

#[test]
fn plasmas_monitors_share_one_player() {
    let mut service = with_plasma();
    let (list, wait) = service.settle(s(0));
    assert_eq!((started(&list), wait), (vec![], Some(GATHER)));
    let (list, _) = service.settle(GATHER);
    let Some(Do::Start { job: Job { desk: Desk::Plasma { screens }, .. }, .. }) = list.first() else {
        panic!("{list:?}")
    };
    assert_eq!(screens.len(), 2);
}

#[test]
fn plasma_is_told_where_its_pictures_are_and_when_they_end() {
    let mut service = with_plasma();
    service.settle(s(1));
    let stream = FromPlayer::Stream { monitor: "DP-1".into(), node: 42, serial: 7, width: 1920, height: 1080 };
    let what = Shown::Film { node: 42, width: 1920, height: 1080 };
    let told = Do::Show { monitor: "DP-1".into(), owner: ":1.5".into(), what: what.clone() };
    assert_eq!(service.heard(1, stream, s(2)), [told]);
    assert_eq!(service.shown("DP-1"), Some((":1.5".into(), what)));
    let list = service.ended(1, false, s(3));
    assert!(list.contains(&Do::Show { monitor: "DP-1".into(), owner: ":1.5".into(), what: Shown::Nothing }));
}

#[test]
fn a_covered_plasma_gives_all_memory_back_after_a_while() {
    let mut service = with_plasma();
    service.settle(s(1));
    service.set_hidden("DP-1", ":1.5", true);
    let (list, wait) = service.settle(s(10));
    assert_eq!(list, [Do::Tell { id: 1, word: ToPlayer::Hidden { monitor: "DP-1".into(), hidden: true } }]);
    assert_eq!(wait, None, "the other monitor is still seen");
    service.set_hidden("DP-2", ":1.5", true);
    assert_eq!(service.settle(s(20)).1, Some(s(60)));
    assert_eq!(ended(&service.settle(s(80)).0), [1]);
    assert!(!service.is_idle());
    service.set_hidden("DP-2", ":1.5", false);
    assert_eq!(started(&service.settle(s(500)).0), [2]);
}

#[test]
fn a_plasma_that_goes_takes_its_monitors_with_it() {
    let mut service = with_plasma();
    service.settle(s(1));
    service.left(":1.99", s(2));
    assert_eq!(service.screens().len(), 2);
    service.left(":1.5", s(2));
    assert_eq!(ended(&service.settle(s(2)).0), [1]);
    assert!(service.is_idle());
}

#[test]
fn the_lock_screen_does_not_take_a_monitor_away_from_the_desktop() {
    let mut service = with_plasma();
    let other = Screen { owner: ":1.77".into(), ..screen("/a.mp4") };
    assert!(!service.attach("DP-1", other, s(1)));
    service.set_hidden("DP-1", ":1.77", true);
    service.detach("DP-1", ":1.77", s(1));
    assert!(!service.screens()["DP-1"].hidden);
}

#[test]
fn still_pictures_need_no_player_on_plasma() {
    let mut service = Service::new(Settings::default(), true);
    service.attach("DP-1", Screen { kind: Kind::Picture, ..screen("/a.png") }, s(0));
    assert_eq!(started(&service.settle(s(5)).0), [0u64; 0]);
    assert_eq!(service.shown("DP-1").unwrap().1, Shown::Picture);
    assert!(service.is_up());
}
