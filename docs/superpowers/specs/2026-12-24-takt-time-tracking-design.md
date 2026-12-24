# takt time tracking: a timer beside the plan, and events from what was tracked

Date: 2026-12-24
Status: implemented on `feat/time-tracking`, from `feat/interface`.

## What it does

`s` starts a timer on the selected event or task, or asks "What are you working on?" and offers the event on now, then recent titles (arrows or number keys). A pill in the title bar shows the running entry (dot in its calendar's colour, title, `0:42:10`, stop); a click on the title opens a card to change title, day, start, end and calendar, or discard. The day and week views draw tracked time as a slim lane at the right of each day. `y` splits each day into plan (60 %) and tracked blocks, which can be dragged, resized, drawn and deleted. `Shift+T` opens the timesheet: a day or a week, a total, a bar by calendar, entries by day with inline edit, **Add all**, **Fill from calendar**. **Add to calendar** makes an event (private property `takt=tracked`, times rounded by `[time] round_minutes`) and remembers its ID; for an entry tracked from an event it sets that event's end instead. On Windows, input idle for `[time] idle_minutes` while a timer runs is asked about on return.

## Why it is built this way

- **Own file.** `time.sqlite3` is beside the cache but not in it: the cache can be deleted and read again from Google, tracked time cannot. `takt-time` has no GPUI and no Google types, so its tests are plain.
- **One running entry** is a unique index on rows with no end, so two cannot exist even through a bug. Starting stops the running one at that instant; an entry that lasted no whole second is dropped rather than left as a row of nothing.
- **Last seen.** While a timer runs the main view notes the time once a minute. Starting a timer notes the time too, and a timer never seen since it began counts from its start. On the next start, a timer not seen for three minutes is offered "keep, take it off, stop when last seen". The same card answers the idle question; both end in `TimeStore::take_out` or `stop`.
- **Days are the display zone's**, and lengths are real elapsed time clipped to each day's start and end, so a 23-hour day totals 23 hours. The grid places blocks by wall-clock minutes, like events. Rounding is done on the wall clock, so +5:30 and +5:45 zones land on :00 and :15.
- **The pill ticks alone.** `TimerPill` is a view with its own 1 s task, running only while a timer runs and the window is showing (not in the tray, not minimised). GPUI marks a view's ancestors dirty when it notifies, so the bar and the main view build again each second, which is cheap; the cached calendar, sidebar and day heads are replayed. The tracked lanes grow with the existing 15 s tick.
- **Writes use their own IDs** (from `1 << 41`), as the tasks panel does with `1 << 40`, and go out as ordinary `Command::Write`. Add to calendar is a create; set the end is an update by instance ID with the etag. Both are marked on the entry only once sync answers. A failure puts its reason in a notice and leaves the entry unchanged.
- **Compare and drags** reuse the time grid's `time_area` and press-claiming but not its `Drag`, which is bound to `EventRef` and the write pipeline. Entry changes are local and instant, so no pending state exists.
- **Keys.** `s`, `y`, `Shift+T` are bound in the main view; `s` and `Shift+T` also in the tasks list and the timesheet, but never where an input is: both panels switch their key context while a row is edited. (This also fixes the tasks list's own letters being swallowed in its edit form.)

## Files

`crates/takt-time/` (store, totals, rounding, overlap, idle watch); in `takt`: `tracked.rs` (start box rows, event body), `idle.rs`, `time_demo.rs`, `ui/tracker.rs`, `timing.rs`, `timer_pill.rs`, `start_box.rs`, `entry_card.rs`, `entry_form.rs`, `time_lane.rs`, `time_drag.rs`, `time_writes.rs`, `timesheet.rs`, `time_tests.rs`.

## Limits

- Tracked time is not synced or backed up; it is one file.
- Totals count overlapping entries twice, as time trackers do: two entries that run at once are two hours of work in an hour.
- Idle detection is Windows only (`GetLastInputInfo`). A machine that sleeps is found out when input returns, as a gap, also when the input that woke it is the first thing the watch sees. The question belongs to the timer it was asked about: starting another one withdraws it.
- An entry over midnight counts on both days but is listed under the day it began, and cannot be set to end on another day from its card.
- Setting an event's end sends no guest notifications, and does not ask when the event has guests.
- Writes for tracked time are not sent through `send_write`: they have their own ID range and answer handler (`time_writes.rs`), so the editor's pending-write bookkeeping stays untouched.
- Not checked against a real Google account; the demo's stand-in sync and the tests' fake answers are the only ones.
- The compare view is narrow in a 7-day week at 1280 px: block titles truncate. The day view has room.
