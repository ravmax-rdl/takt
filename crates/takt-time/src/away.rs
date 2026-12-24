//! Noticing that the user left the computer while a timer ran.

use chrono::{DateTime, TimeDelta, Utc};

/// A stretch with no keyboard or mouse input, found once input came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Away {
    /// When the last input before the gap was.
    pub from: DateTime<Utc>,
    /// When the first input after it was.
    pub to: DateTime<Utc>,
}

impl Away {
    pub fn length(&self) -> TimeDelta {
        self.to - self.from
    }
}

/// Watches the time since the last input. Fed one sample at a time, it says
/// when someone who was away at least `threshold` is back.
#[derive(Debug, Clone)]
pub struct IdleWatch {
    threshold: TimeDelta,
    away_from: Option<DateTime<Utc>>,
    /// When the last sample was: a long silence between two samples means
    /// the machine slept, whatever the input says on waking.
    last_sample: Option<DateTime<Utc>>,
}

impl IdleWatch {
    /// A threshold of no minutes never reports anything.
    pub fn new(threshold_minutes: u32) -> Self {
        Self {
            threshold: TimeDelta::minutes(i64::from(threshold_minutes)),
            away_from: None,
            last_sample: None,
        }
    }

    /// Forgets a gap in progress: the timer was stopped or started, so the
    /// gap is not about it.
    pub fn reset(&mut self) {
        self.away_from = None;
        self.last_sample = None;
    }

    pub fn is_away(&self) -> bool {
        self.away_from.is_some()
    }

    /// `idle` is how long ago the last input was, as of `now`.
    pub fn sample(&mut self, now: DateTime<Utc>, idle: TimeDelta) -> Option<Away> {
        if self.threshold <= TimeDelta::zero() {
            return None;
        }
        let before = self.last_sample.replace(now);
        if idle < self.threshold
            && let Some(before) = before.filter(|before| now - *before > self.threshold)
        {
            // Nothing looked for longer than the threshold, and the input that
            // woke the machine is fresh: it was away since the last look.
            let away = Away {
                from: self.away_from.take().unwrap_or(before),
                to: now - idle,
            };
            return (away.length() >= self.threshold).then_some(away);
        }
        if idle >= self.threshold {
            // Not back yet. The same gap keeps its start.
            self.away_from.get_or_insert(now - idle);
            return None;
        }
        let from = self.away_from.take()?;
        let away = Away {
            from,
            to: now - idle,
        };
        (away.length() >= self.threshold).then_some(away)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, 14, 0, 0).unwrap() + TimeDelta::minutes(minutes)
    }

    #[test]
    fn a_gap_is_reported_when_input_comes_back() {
        let mut watch = IdleWatch::new(10);
        // Last input at 14:10; samples every few minutes.
        assert_eq!(watch.sample(at(5), TimeDelta::minutes(1)), None);
        assert_eq!(watch.sample(at(15), TimeDelta::minutes(5)), None);
        assert_eq!(watch.sample(at(21), TimeDelta::minutes(11)), None);
        assert!(watch.is_away());
        assert_eq!(watch.sample(at(30), TimeDelta::minutes(20)), None);
        let away = watch.sample(at(33), TimeDelta::seconds(2)).expect("back");
        assert_eq!(away.from, at(10));
        assert_eq!(away.to, at(33) - TimeDelta::seconds(2));
        assert!(away.length() >= TimeDelta::minutes(22));
        assert!(!watch.is_away());
        // Reported once.
        assert_eq!(watch.sample(at(34), TimeDelta::seconds(2)), None);
    }

    #[test]
    fn a_short_pause_is_not_a_gap() {
        let mut watch = IdleWatch::new(10);
        assert_eq!(watch.sample(at(5), TimeDelta::minutes(4)), None);
        assert_eq!(watch.sample(at(9), TimeDelta::seconds(5)), None);
        assert!(!watch.is_away());
    }

    #[test]
    fn zero_minutes_turns_it_off() {
        let mut watch = IdleWatch::new(0);
        assert_eq!(watch.sample(at(60), TimeDelta::minutes(50)), None);
        assert_eq!(watch.sample(at(61), TimeDelta::seconds(1)), None);
    }

    #[test]
    fn resetting_drops_a_gap_in_progress() {
        let mut watch = IdleWatch::new(10);
        watch.sample(at(30), TimeDelta::minutes(20));
        watch.reset();
        assert_eq!(watch.sample(at(31), TimeDelta::seconds(1)), None);
    }

    #[test]
    fn waking_with_the_input_that_wakes_the_machine_is_found_too() {
        let mut watch = IdleWatch::new(10);
        assert_eq!(watch.sample(at(0), TimeDelta::seconds(3)), None);
        // Asleep for 90 minutes; the first sample after has fresh input.
        let away = watch
            .sample(at(90), TimeDelta::seconds(2))
            .expect("it was away");
        assert_eq!(away.from, at(0));
        assert_eq!(away.to, at(90) - TimeDelta::seconds(2));
        // Reported once.
        assert_eq!(watch.sample(at(91), TimeDelta::seconds(2)), None);
    }

    #[test]
    fn samples_close_together_are_not_a_sleep() {
        let mut watch = IdleWatch::new(10);
        assert_eq!(watch.sample(at(0), TimeDelta::seconds(3)), None);
        assert_eq!(watch.sample(at(5), TimeDelta::seconds(2)), None);
        assert_eq!(watch.sample(at(9), TimeDelta::seconds(1)), None);
    }

    #[test]
    fn waking_from_sleep_finds_the_gap_in_one_sample_each_side() {
        let mut watch = IdleWatch::new(10);
        assert_eq!(watch.sample(at(0), TimeDelta::seconds(3)), None);
        // The lid closed at 14:00 and opened at 15:30; nothing moved yet.
        assert_eq!(watch.sample(at(90), TimeDelta::minutes(90)), None);
        let away = watch.sample(at(91), TimeDelta::seconds(1)).unwrap();
        assert_eq!(away.from, at(0));
    }
}
