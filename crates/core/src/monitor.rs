//! Which monitor is which.
//!
//! The plug's name ("DP-1") changes when cables are swapped, and two monitors of one make have the
//! same description. So a choice remembers both, and the better match wins.

use serde::{Deserialize, Serialize};

/// What is known about a monitor, as the compositor tells it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    /// The plug: "DP-1", "eDP-1".
    pub name: String,
    /// Make, model and serial number in one line, as far as the compositor says.
    #[serde(default)]
    pub description: String,
    /// Where it is and how large, in the desktop's own units.
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// How many real pixels it has, after turning.
    #[serde(default)]
    pub pixel_width: u32,
    #[serde(default)]
    pub pixel_height: u32,
}

/// How a settings file names a monitor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorName {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl MonitorName {
    pub fn of(monitor: &Monitor) -> Self {
        MonitorName { name: monitor.name.clone(), description: without_plug(monitor).to_owned() }
    }

    /// How well this name fits a monitor; 0 means it is another one.
    fn score(&self, monitor: &Monitor) -> u8 {
        let same_plug = self.name == monitor.name;
        let description = without_plug(monitor);
        let known = !self.description.is_empty() && !description.is_empty();
        match (known, known && self.description == description, same_plug) {
            (_, true, true) => 3,
            (_, true, false) => 2,
            // another monitor is in the same plug: it is not the one that was meant
            (true, false, _) => 0,
            (false, _, true) => 1,
            (false, _, false) => 0,
        }
    }
}

/// wlroots adds the plug to the description ("Dell U2720Q 123 (DP-1)"); KWin and GNOME do not.
fn without_plug(monitor: &Monitor) -> &str {
    monitor.description.strip_suffix(&format!("({})", monitor.name)).unwrap_or(&monitor.description).trim()
}

/// The entry of `choices` that means `monitor`, if any. `others` are all monitors there are: a
/// choice that fits another monitor better belongs to that one (two alike, next to each other).
pub fn choice_for<'a, T>(
    monitor: &Monitor,
    others: &[Monitor],
    choices: &'a [T],
    name: impl Fn(&T) -> &MonitorName,
) -> Option<&'a T> {
    choices
        .iter()
        .map(|choice| (name(choice).score(monitor), choice))
        .filter(|(score, choice)| {
            *score > 0 && !others.iter().any(|o| o.name != monitor.name && name(choice).score(o) > *score)
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, choice)| choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(name: &str, description: &str) -> Monitor {
        Monitor { name: name.into(), description: description.into(), ..Default::default() }
    }

    fn pick(m: &Monitor, all: &[Monitor], names: &[MonitorName]) -> Option<String> {
        choice_for(m, all, names, |n| n).map(|n| n.name.clone())
    }

    #[test]
    fn a_monitor_is_found_again_in_another_plug() {
        let now = monitor("DP-2", "Dell U2720Q 123");
        let saved = [MonitorName { name: "DP-1".into(), description: "Dell U2720Q 123".into() }];
        assert_eq!(pick(&now, std::slice::from_ref(&now), &saved), Some("DP-1".into()));
    }

    #[test]
    fn another_monitor_in_the_same_plug_is_not_mistaken_for_the_old_one() {
        let now = monitor("DP-1", "Acme TV");
        let saved = [MonitorName { name: "DP-1".into(), description: "Dell U2720Q 123".into() }];
        assert_eq!(pick(&now, std::slice::from_ref(&now), &saved), None);
    }

    #[test]
    fn two_alike_keep_their_own() {
        let all = [monitor("DP-1", "Dell U2720Q"), monitor("DP-2", "Dell U2720Q")];
        let saved = [MonitorName::of(&all[1]), MonitorName::of(&all[0])];
        assert_eq!(pick(&all[0], &all, &saved), Some("DP-1".into()));
        assert_eq!(pick(&all[1], &all, &saved), Some("DP-2".into()));
    }

    #[test]
    fn a_choice_for_one_of_two_alike_stays_with_that_one() {
        let all = [monitor("DP-1", "Dell U2720Q"), monitor("DP-2", "Dell U2720Q")];
        let saved = [MonitorName::of(&all[0])];
        assert_eq!(pick(&all[1], &all, &saved), None);
    }

    #[test]
    fn without_a_description_the_plug_has_to_do() {
        let now = monitor("HEADLESS-1", "");
        let saved = [MonitorName { name: "HEADLESS-1".into(), description: String::new() }];
        assert_eq!(pick(&now, std::slice::from_ref(&now), &saved), Some("HEADLESS-1".into()));
    }

    #[test]
    fn the_plug_at_the_end_of_a_description_does_not_count() {
        let m = monitor("DP-1", "Dell U2720Q 123 (DP-1)");
        assert_eq!(MonitorName::of(&m).description, "Dell U2720Q 123");
    }
}
