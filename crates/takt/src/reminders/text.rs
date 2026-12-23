//! The words of a reminder toast.

use chrono::{DateTime, Datelike as _, TimeDelta, Utc};
use chrono_tz::Tz;

use crate::calls::Service;

use super::scheduler::Reminder;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastText {
    pub title: String,
    pub body: String,
}

/// Title: the event's. Body: when it starts and how soon, then the location.
///
/// ```text
/// Design review
/// Starts in 10 min · 14:00–14:30
/// Room 3
/// ```
pub fn toast_text(reminder: &Reminder, now: DateTime<Utc>, tz: Tz, use_24h: bool) -> ToastText {
    let title = reminder
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("(No title)")
        .to_owned();
    let today = now.with_timezone(&tz).date_naive();
    let day = day_label(reminder.start_date, today);
    let when = if reminder.all_day {
        format!("All day · {day}")
    } else {
        let start = reminder.start.with_timezone(&tz);
        let end = reminder.end.with_timezone(&tz);
        let range = if reminder.end > reminder.start {
            format!("{}–{}", clock(start, use_24h), clock(end, use_24h))
        } else {
            clock(start, use_24h)
        };
        let range = if start.date_naive() == today {
            range
        } else {
            format!("{day} {range}")
        };
        format!("{} · {range}", relative(reminder.start - now))
    };
    let mut body = when;
    if let Some(location) = reminder
        .location
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        body.push('\n');
        body.push_str(location);
    }
    if let Some(call) = &reminder.call {
        body.push('\n');
        body.push_str(&match call.service {
            Service::Other => "Video call".to_owned(),
            service => format!("Call on {}", service.name()),
        });
    }
    ToastText { title, body }
}

fn clock(time: DateTime<Tz>, use_24h: bool) -> String {
    if use_24h {
        time.format("%H:%M").to_string()
    } else {
        time.format("%-I:%M %p").to_string()
    }
}

fn day_label(date: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ => format!("{} {} {}", date.format("%a"), date.day(), date.format("%b")),
    }
}

/// "Starts in 10 min", "Started 3 min ago". Time to go rounds up to whole
/// minutes (59 s is "in 1 min"), time gone rounds down.
fn relative(until: TimeDelta) -> String {
    let seconds = until.num_seconds();
    match seconds {
        s if s > 0 => format!("Starts in {}", duration((s + 59) / 60)),
        s if s <= -60 => format!("Started {} ago", duration(-s / 60)),
        _ => "Starting now".into(),
    }
}

fn duration(minutes: i64) -> String {
    match minutes {
        m if m < 60 => format!("{m} min"),
        m if m < 24 * 60 => match (m / 60, m % 60) {
            (h, 0) => format!("{h} h"),
            (h, r) => format!("{h} h {r} min"),
        },
        m => match m / (24 * 60) {
            1 => "1 day".into(),
            d => format!("{d} days"),
        },
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, TimeZone as _};

    use super::super::scheduler::EventRef;
    use super::*;

    fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .unwrap()
    }

    fn reminder(start: DateTime<Utc>, minutes: i64) -> Reminder {
        Reminder {
            key: "k".into(),
            fire_at: start - TimeDelta::minutes(minutes),
            minutes,
            start,
            end: start + TimeDelta::minutes(30),
            all_day: false,
            start_date: start.date_naive(),
            title: Some("Design review".into()),
            location: Some("Room 3".into()),
            event: EventRef {
                account_id: "a".into(),
                calendar_id: "c".into(),
                event_id: "e".into(),
                instance_id: "e".into(),
            },
            call: None,
        }
    }

    #[test]
    fn title_time_and_location() {
        let r = reminder(utc(23, 14, 0), 10);
        let text = toast_text(&r, utc(23, 13, 50), Tz::UTC, true);
        assert_eq!(text.title, "Design review");
        assert_eq!(text.body, "Starts in 10 min · 14:00–14:30\nRoom 3");
    }

    #[test]
    fn the_twelve_hour_clock_and_the_display_zone() {
        let r = reminder(utc(23, 14, 0), 10);
        let text = toast_text(&r, utc(23, 13, 50), Tz::America__New_York, false);
        assert_eq!(text.body, "Starts in 10 min · 9:00 AM–9:30 AM\nRoom 3");
    }

    #[test]
    fn late_reminders_say_so() {
        let r = reminder(utc(23, 14, 0), 10);
        assert!(
            toast_text(&r, utc(23, 14, 0), Tz::UTC, true)
                .body
                .starts_with("Starting now")
        );
        assert!(
            toast_text(&r, utc(23, 14, 4), Tz::UTC, true)
                .body
                .starts_with("Started 4 min ago")
        );
    }

    #[test]
    fn another_day_is_named() {
        let r = reminder(utc(24, 9, 0), 900);
        let text = toast_text(&r, utc(23, 18, 0), Tz::UTC, true);
        assert_eq!(text.body, "Starts in 15 h · Tomorrow 09:00–09:30\nRoom 3");
        let far = reminder(utc(30, 9, 0), 2880);
        let text = toast_text(&far, utc(28, 9, 0), Tz::UTC, true);
        assert_eq!(
            text.body,
            "Starts in 2 days · Wed 30 Dec 09:00–09:30\nRoom 3"
        );
    }

    #[test]
    fn all_day_events_have_no_countdown() {
        let mut r = reminder(utc(25, 0, 0), 900);
        r.all_day = true;
        r.end = utc(26, 0, 0);
        r.start_date = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        r.location = None;
        let text = toast_text(&r, utc(24, 9, 0), Tz::UTC, true);
        assert_eq!(text.body, "All day · Tomorrow");
    }

    #[test]
    fn a_missing_title_and_blank_location() {
        let mut r = reminder(utc(23, 14, 0), 10);
        r.title = Some("  ".into());
        r.location = Some(" ".into());
        let text = toast_text(&r, utc(23, 13, 50), Tz::UTC, true);
        assert_eq!(text.title, "(No title)");
        assert_eq!(text.body, "Starts in 10 min · 14:00–14:30");
    }

    #[test]
    fn an_event_with_a_call_says_where() {
        use crate::calls::{Call, Service};
        let mut r = reminder(utc(23, 14, 0), 10);
        r.call = Some(Call {
            service: Service::Zoom,
            url: "https://zoom.us/j/123456789".into(),
        });
        let text = toast_text(&r, utc(23, 13, 50), Tz::UTC, true);
        assert_eq!(
            text.body,
            "Starts in 10 min · 14:00–14:30\nRoom 3\nCall on Zoom"
        );
        r.location = None;
        r.call = Some(Call {
            service: Service::Other,
            url: "https://calls.example.org/room".into(),
        });
        let text = toast_text(&r, utc(23, 13, 50), Tz::UTC, true);
        assert_eq!(text.body, "Starts in 10 min · 14:00–14:30\nVideo call");
    }

    #[test]
    fn a_few_seconds_to_go_reads_as_one_minute() {
        let r = reminder(utc(23, 14, 0), 1);
        let now = utc(23, 13, 59) + TimeDelta::seconds(1);
        assert!(
            toast_text(&r, now, Tz::UTC, true)
                .body
                .starts_with("Starts in 1 min")
        );
    }

    #[test]
    fn durations_round_down_to_whole_units() {
        assert_eq!(duration(59), "59 min");
        assert_eq!(duration(60), "1 h");
        assert_eq!(duration(95), "1 h 35 min");
        assert_eq!(duration(24 * 60), "1 day");
        assert_eq!(duration(3 * 24 * 60 + 100), "3 days");
    }
}
