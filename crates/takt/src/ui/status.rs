//! How fresh each account is, in words.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use takt_sync::SyncState;

use crate::model::CalendarModel;

pub fn status_text(state: &SyncState, now: DateTime<Utc>, tz: Tz) -> String {
    match state {
        SyncState::Synced(at) => {
            let seconds = (now - *at).num_seconds().max(0);
            if seconds < 60 {
                format!("synced {seconds}s ago")
            } else if seconds < 3600 {
                format!("synced {}m ago", seconds / 60)
            } else {
                format!("synced at {}", at.with_timezone(&tz).format("%H:%M"))
            }
        }
        SyncState::Syncing => "syncing…".into(),
        SyncState::Offline(since) => {
            format!("offline since {}", since.with_timezone(&tz).format("%H:%M"))
        }
        SyncState::Error(message) => format!("error: {message}"),
        SyncState::NeedsReauth => "sign-in needed".into(),
    }
}

/// "Synced 2m ago", for the account that was read longest ago. `None` until
/// every account has been read once in this session.
pub fn last_sync(model: &CalendarModel, now: DateTime<Utc>) -> Option<String> {
    oldest(
        model
            .snapshot
            .accounts
            .iter()
            .map(|account| model.statuses.get(&account.account_id)),
        now,
        model.tz,
    )
}

fn oldest<'a>(
    states: impl Iterator<Item = Option<&'a SyncState>>,
    now: DateTime<Utc>,
    tz: Tz,
) -> Option<String> {
    let times: Vec<DateTime<Utc>> = states
        .map(|state| match state {
            Some(SyncState::Synced(at)) => Some(*at),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let at = times.into_iter().min()?;
    let text = status_text(&SyncState::Synced(at), now, tz);
    Some(text.replacen('s', "S", 1))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use chrono::{TimeZone, Utc};
    use takt_sync::SyncState;

    use super::{oldest, status_text};

    #[test]
    fn status_texts() {
        let now = Utc.with_ymd_and_hms(2026, 10, 17, 14, 0, 30).unwrap();
        let tz = chrono_tz::UTC;
        assert_eq!(
            status_text(
                &SyncState::Synced(Utc.with_ymd_and_hms(2026, 10, 17, 14, 0, 18).unwrap()),
                now,
                tz
            ),
            "synced 12s ago"
        );
        assert_eq!(
            status_text(
                &SyncState::Synced(Utc.with_ymd_and_hms(2026, 10, 17, 13, 55, 0).unwrap()),
                now,
                tz
            ),
            "synced 5m ago"
        );
        assert_eq!(status_text(&SyncState::Syncing, now, tz), "syncing…");
        assert_eq!(
            status_text(
                &SyncState::Offline(Utc.with_ymd_and_hms(2026, 10, 17, 13, 2, 0).unwrap()),
                now,
                tz
            ),
            "offline since 13:02"
        );
        assert_eq!(
            status_text(&SyncState::NeedsReauth, now, tz),
            "sign-in needed"
        );
        assert_eq!(
            status_text(&SyncState::Error("HTTP 500".into()), now, tz),
            "error: HTTP 500"
        );
    }

    #[test]
    fn the_footer_speaks_for_the_stalest_account() {
        let now = Utc.with_ymd_and_hms(2026, 10, 17, 14, 0, 0).unwrap();
        let synced =
            |minute| SyncState::Synced(Utc.with_ymd_and_hms(2026, 10, 17, 13, minute, 0).unwrap());
        let (old, new) = (synced(50), synced(58));
        let text =
            |states: &[Option<&SyncState>]| oldest(states.iter().copied(), now, chrono_tz::UTC);
        assert_eq!(
            text(&[Some(&new), Some(&old)]).as_deref(),
            Some("Synced 10m ago")
        );
        // An account that is not up to date has its own line instead.
        assert_eq!(text(&[Some(&new), Some(&SyncState::Syncing)]), None);
        assert_eq!(text(&[Some(&new), None]), None);
        assert_eq!(text(&[]), None);
    }
}
