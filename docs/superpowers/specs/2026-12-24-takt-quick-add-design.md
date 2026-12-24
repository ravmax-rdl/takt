# takt quick add: one line becomes an event or a task

Date: 2026-12-24
Status: implemented on `feat/quick-add`, from `feat/interface`.

## What it does

`c` opens a card with one line to type in, as Linear's create panel does. takt reads the line as it is typed. What it understands fills pills under the line (day, time, length, repeat, calendar, place, guests, reminder, Meet) and is marked in the line itself; every other word is the title, and a line under the input says what the title will be. Tabs switch between Event and Task (`Ctrl+Tab`, or `task ` first). `Enter` creates, `Ctrl+E` opens the full editor with everything carried over, `Esc` closes. `Shift+C` and "New event in the editor" still open the editor directly.

While the card is open on an event, its time is drawn on the grid as a ghost, like a drag in progress. The view moves to the day when it is not shown and goes back if the card is cancelled. The card sits under the day names, and lower for an all-day event, so the ghost stays visible.

## Why it is built this way

- **The line is the only state.** A pill shows the words that made it. A menu (Alt+D, T, L, R, C, M, or a click) writes words into the line in place of the old ones, so what is on screen is always what would be created. The cross on a pill stops reading its words, which then stay in the title; the stop lasts while those words stay in the line.
- **The reader is cautious.** A word that is also an ordinary one (`sat`, `may`, `morning`, `at` before a lower-case word) counts only when what is around it says so. A bare hour is a time only after `at`, and not before a name (`at 5 Park Lane`). Nothing is dropped: parts keep their byte ranges, and the title is what is left. Tested with a property test over any text.
- **Pure modules, then glue.** `quick.rs` reads (no GPUI), `quick_plan.rs` turns a reading into an `EventDraft` or task and defaults what was not said from the view, `habits.rs` learns from past events. `ui/composer.rs` and `composer/view.rs` are the card; `composer_flow.rs` is what the main view does for it (ghost, write, answer).
- **The writes are the editor's.** An event is `EventDraft::insert_body` sent as `WriteOp::Create` with `Pending::Compose`; a task is `tasks::create_body` as `TaskOp::Create`. Failure keeps the line and says why; success closes the card and selects the event.
- **History is local.** `Store::past_events` reads the cache in the background when the card opens. Suggestions are per title: the usual start, length, calendar, place and guests (what most of the events had), and the weekday when three or more agree and they are at least 60 %.

## What is read

Days (`today`, `tmr`, `fri`, `next fri`, `24 dec`, `24/12`, `2027-01-05`, `in 3 days`, `next week`, ranges), times (`3pm`, `15:00`, `at 3`, `noon`, `3-4pm`, `9 to 5`, `tonight`, `in 2 hours`), lengths, repeats with `until` or a count (as `rule::Rule`), `at Place` and `@ Place`, emails and `with Name` for people invited before, `/calendar` and `#list`, `!10m` and `remind me 1h before`, `gmeet`, `all day`. A task reads a day and a list only.

## Limits

- English only. Dates are day first; a slash date with both numbers up to 12 counts only where a date is said (`on`) or something else follows.
- `at Place` needs a capital letter, a digit, `@`, or a place used before (`at home` works; `at the pub` and `at cafe nero` stay in the title). Completion after `at` helps.
- The line cannot name a time zone. Events are in the zone the view uses.
- The ghost of an event over several days marks the first day only, and there is none in the agenda.
- The calendar's colour and a guest's name come from the cache; with no cache yet there are no suggestions.
- The highlight is painted over the input once it has been laid out, as a translucent tint. GPUI's single-line input has no text styling to mark words under its glyphs.
