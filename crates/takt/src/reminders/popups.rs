//! Reading an event's `reminders` JSON.

use serde_json::Value;

/// Google allows a reminder up to four weeks ahead.
pub const MAX_MINUTES: i64 = 40_320;

/// How many minutes before the start each popup reminder of an event fires.
///
/// `reminders` is the event's own object. With `useDefault` the calendar's
/// `defaultReminders` apply (from the calendar list, passed as `defaults`),
/// otherwise `overrides`. Only the `popup` method counts: Google sends the
/// `email` reminders itself. An event with no `reminders` object has none.
/// The result is sorted and has no repeats.
pub fn popup_minutes(reminders: Option<&Value>, defaults: Option<&Value>) -> Vec<i64> {
    let Some(reminders) = reminders else {
        return Vec::new();
    };
    let list = if reminders
        .get("useDefault")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        defaults
    } else {
        reminders.get("overrides")
    };
    let mut minutes: Vec<i64> = list
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| entry.get("method").and_then(Value::as_str) == Some("popup"))
        .filter_map(|entry| entry.get("minutes").and_then(Value::as_i64))
        .filter(|minutes| (0..=MAX_MINUTES).contains(minutes))
        .collect();
    minutes.sort_unstable();
    minutes.dedup();
    minutes
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn overrides_are_used_when_the_defaults_are_not() {
        let reminders = json!({"useDefault": false, "overrides": [
            {"method": "popup", "minutes": 30},
            {"method": "email", "minutes": 1440},
            {"method": "popup", "minutes": 5},
        ]});
        let defaults = json!([{"method": "popup", "minutes": 10}]);
        assert_eq!(
            popup_minutes(Some(&reminders), Some(&defaults)),
            vec![5, 30]
        );
    }

    #[test]
    fn the_calendars_defaults_are_used_with_use_default() {
        let reminders = json!({"useDefault": true});
        let defaults = json!([
            {"method": "popup", "minutes": 10},
            {"method": "email", "minutes": 60},
            {"method": "popup", "minutes": 10},
        ]);
        assert_eq!(popup_minutes(Some(&reminders), Some(&defaults)), vec![10]);
        assert!(popup_minutes(Some(&reminders), None).is_empty());
    }

    #[test]
    fn use_default_ignores_overrides_left_in_the_json() {
        let reminders = json!({"useDefault": true,
            "overrides": [{"method": "popup", "minutes": 99}]});
        let defaults = json!([{"method": "popup", "minutes": 15}]);
        assert_eq!(popup_minutes(Some(&reminders), Some(&defaults)), vec![15]);
    }

    #[test]
    fn no_reminders_object_means_none() {
        assert!(popup_minutes(None, Some(&json!([{"method": "popup", "minutes": 10}]))).is_empty());
        assert!(popup_minutes(Some(&json!({})), None).is_empty());
    }

    #[test]
    fn zero_is_valid_and_nonsense_is_skipped() {
        let reminders = json!({"useDefault": false, "overrides": [
            {"method": "popup", "minutes": 0},
            {"method": "popup", "minutes": -5},
            {"method": "popup", "minutes": 40321},
            {"method": "popup", "minutes": 40320},
            {"method": "popup", "minutes": "soon"},
            {"method": "popup"},
            {"minutes": 7},
        ]});
        assert_eq!(popup_minutes(Some(&reminders), None), vec![0, 40_320]);
    }
}
