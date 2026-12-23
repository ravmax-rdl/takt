# takt insights: where the time goes

Date: 2026-12-24
Status: implemented on `feat/insights`, from `feat/interface`.

## What it does

`Shift+I`, the chart button in the bar, or "Insights" in the palette opens a side panel (one at a time with the editor and the tasks). It shows the day, week or month the calendar shows (the week around the selected day in the agenda), and `j`/`k` move it. From the top: the total with its difference to the usual; a thin stacked bar per day coloured by calendar; hours by calendar; meetings, own time and free time in the working hours; the longest stretch without a meeting and how many are 90 minutes or more; the five titles with the most time; and a year of squares shaded by busy hours. Everything comes from the local cache.

## How it is built

- `insights.rs` is the numbers: pure, no GPUI, no clock, tested with plain unit tests (overlaps, midnight, DST days in New York, offsets in London, working hours, usual, year grid).
- `insights_read.rs` reads the cache: the visible calendars, and the occurrences of a stretch of days as `Event`s. It needs two facts the store did not give, so `Occurrence` now has `guests` (attendees besides the user) and `free` (transparent events); `EventFields` reads `transparency`.
- `ui/insights_panel.rs` is the view, `ui/insights_charts.rs` the three charts (bars, split bar, year), each one `canvas` paint. `ui/insights_view.rs` joins it to `MainView`.

## Decisions

| Question | Choice |
|---|---|
| Overlaps | Time with at least one event counts once. Events of different calendars share it evenly; two events of one calendar are that calendar's time, once. Calendars add up to the total. |
| What is left out | Declined events, events marked free, all-day events (counted as "days with all-day events"), calendars hidden in the sidebar. |
| Meetings and own time | An event with an attendee besides the user is a meeting, else own time. Within the working hours only (09:00 to 17:30 on weekdays, or `[insights]` in config.toml); time over both is a meeting. Free is what is left of the working hours. Time outside them is in the total only. |
| Focus | The working hours of a day minus its meetings. Own events do not break a stretch. A stretch is counted from 90 minutes. |
| Titles | Capitals and edge spaces do not make a title. Each event's own length is added, overlaps not shared, cut to the period. |
| Usual | The mean of the four periods before (a day is compared with the same weekday, in weeks), leaving out periods without a single event, since the cache may not reach back. |
| Time zones | One local day at a time in the display zone: a DST day is 23 or 25 hours; a working time inside a spring-forward gap moves to the first time after it. |
| Hiding a calendar | A choice of the panel, not saved, applied to every number and the year. The list keeps its order when a row is hidden, and a way back when all are. |
| Durations | `entry::format_minutes`, except from 24 hours on: "42h 30m", not "1d 18h". |
| Year | 53 (rarely 54) columns of weeks from the week start. Four strengths of the accent at under 2, 4, 6 hours and more. The week on screen is outlined. `[` and `]` or the arrows change the year; moving the calendar returns to its year. |

## Speed

- The period is read with the four before it on the background executor, and read again only when the calendar leaves what was read. Hiding a calendar or moving inside it works the numbers out again from memory.
- A year is read once per year shown and `CalendarModel::data_epoch` (bumped on every sync change), kept for the years next to it, and worked out in the background. The panel opens with the period and the year follows.
- Release, store of 20,000 events: 28 ms for a year of single events (9,933 of them in the year), 7 ms for five weeks. With 500 repeating series among the 20,000, which gives 76,000 occurrences in the year: 115 ms and 28 ms. Debug builds are about five times slower.
- The panel is a cached view. Nothing repeats while idle; a hover redraws only when it changes the day or square under the pointer.

## Limits

- Rows (calendars, longest stretch, titles) and the charts are for the pointer; only the year, `Shift+I` and `j`/`k` have keys.
- Per-calendar and per-title numbers have no difference to the usual.
- Resource attendees (rooms) count as guests. The cache has no working hours from Google, so they come from config.toml.
- A year read for an account with many series is the slowest part; it never blocks the window, but it can show for a moment as "Reading the year".
- Three tests in `ui::main_view` seed events one and three hours from now, which fall on two days late in the evening UTC; they failed at 22:00 UTC while this was built, and are not touched by it.
