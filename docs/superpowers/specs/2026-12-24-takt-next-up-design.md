# takt next up: design

Date: 2026-12-24
Status: implemented, released in 0.1.0
Scope: what is on now and next, joining its video call, and undo. Builds on `2026-12-23-takt-interface-design.md` (panes, theme) and `2026-12-23-takt-reminders-design.md` (tray, notifications).

## What it does

- A quiet pill in the title bar, right of the dates: the event under way ("Design review, 25m left") or the next one within 12 hours ("Standup in 12m"), with its calendar's colour. It changes only when its text does, on the 15-second tick that already exists. A click opens the event's details. In the last 10 minutes before an event with a call, and while it is on, a "Join" button in the accent sits beside it.
- `O` joins a call: the selected event's, else the one on now, else the next one with a call; with none it says so. The details have "Join Google Meet" and "Copy link", the right-click menu "Join …" and "Copy link to call", the palette "Join next call".
- `I`, or hovering the pill, opens a card: "3 events left, 2h 15m. Free from 16:45.", then the rest of today as rows (time, colour, title, Join), faint "1h 30m free" lines between events, and today's open tasks. Past the last event it shows tomorrow's first. Arrows and Enter open a row, `O` joins it, `Esc` closes.
- The tray tooltip says "Standup at 09:00"; its menu starts with "Standup, 09:00, in 12m" (opens it) and "Join Zoom". Reminders name the call ("Call on Zoom") and, where the system draws buttons, have a "Join" button.
- `Ctrl+Z` takes back the last of up to 20 changes; each change shows "Moved to Thu 14:00" or "Deleted" with Undo for 8 seconds.

## How it is built

| Part | Where |
|---|---|
| Finding a call | `calls.rs`, pure. Order: `conferenceData` video entry, `hangoutLink`, `location`, `description`. The first three are structured, so any https address counts (unknown services are "call"). In free text only a recognised meeting address counts: Meet codes, Zoom `/j/ /my/ /w/`, Teams `meetup-join` and `/meet/`, Webex, Whereby, Jitsi, Around, Discord, Slack huddles, GoTo. The host is matched exactly or as a subdomain, so `zoom.us.evil.test` and a Zoom support page are not calls. HTML is read for `href`s and text, `&amp;` is undone, and Google's `google.com/url?q=` wrapper is opened up. Web links stay web links. |
| What matters | `next_up.rs`, pure but for `read`. `read` takes today's and tomorrow's timed events and today's tasks from the cache on the background executor, so it works for days the view is not showing. `focus`, `glance`, `call_to_join` and `tray_next` take `now`. Declined, all-day and hidden calendars' events are left out; of several under way the latest start wins. |
| Refreshing | On the 15-second tick every fourth time, and after every read of the view. The text is worked out from `Utc::now()` when drawn, so the data need not be fresh to the minute. No new timer. |
| The pill and card | `ui/up_next.rs`. The pill is drawn in the cached bar pane and records its bounds, so the card opens under it. It is left out when the bar has no room (the dates and the view switch keep theirs). Hover opens the card after 200 ms and closes it 260 ms after the pointer leaves pill and card; `I` pins it. |
| Undo | `undo.rs`, pure: each write the view sends is kept until Google answers it (`ui/undo_ui.rs`), then turned into its inverse. An update sends the old values of the fields it sent (the write's `base`), with the etag the event had after the change, so Google's own conflict check applies. A create is undone by a delete after checking the cache still holds the same etag (own undos of later edits refresh it), and emails the guests when the invitation did. An invitation someone else organised is not offered for undo, since making it again would give the user a new event of their own. A delete of one plain event is undone by creating it again from the JSON it had, without IDs, replies and the old call; guests are emailed again only if the delete emailed them, and the message says when they are not. |

## Limits

- Undo covers single events and changes to one occurrence or to all events of a series. Deleting an occurrence or a series and splitting a series cannot be taken back exactly and give no entry. There is no redo, and the stack is lost when takt closes.
- An event deleted and made again is a new event: a new ID, no replies, no call.
- The pill and `O` read the cache, so they are as current as the last sync.
- The tray text and the notification "Join" button could not be seen working here (no way to look at the tray menu or the toast buttons from the tests); the pure parts are tested. Whether a button shows depends on the system.
- `O` with an event selected that has no call joins another event's call and says so.
- A call link in free text that does not look like a meeting of a known service is not found.
