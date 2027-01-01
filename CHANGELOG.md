# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and takt follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1] - 2027-01-01

Documentation only: takt itself behaves as it did in 0.2.0.

### Changed

- The README's notes on the recurrence golden test and on capturing its fixtures are back under Tests.

## [0.2.0] - 2026-12-29

### Added

- The MIT License, in the repository and in the release archives.

### Changed

- A task dragged onto the hours stays a task, with the date and time it was dropped on and no length, instead of becoming an event. It can be dragged again, dropped above the hours to take the time off, and put back with `Ctrl+Z`. The time is kept by takt only: Google Tasks stores no more than the date. `b` and Plan my day still make events.
- Views, the title bar, reminders and the insights read a calendar with years of history faster, a week about 7 times in a cache of 29,000 events: every read went through all past events and every changed occurrence of a series.
- Scrolling the calendar with a long task list open no longer draws the list again at each step: a third of the time a frame with 200 open tasks.

### Fixed

- takt no longer crashes when the insights panel is closed with its X button.
- The task panel writes times on the 12-hour clock when Google Calendar is set to it.

## [0.1.0] - 2026-12-24

The first release.

### Added

- Several Google accounts together, signed in with your own OAuth client. Refresh tokens are kept in the OS keychain.
- A local cache with incremental sync, so events show at once and can be read offline.
- Day, week, month and agenda views, with a mini calendar, a second time zone and keyboard control throughout.
- Creating, editing, deleting and dragging events: guests, replies, reminders, colours, Google Meet links, focus time, out of office and working locations. Only the changed fields are sent, and a save that clashes with a change made in Google is refused.
- Repeating events: the presets of Google Calendar, custom rules, and changes to this event, this and following events, or all events. A series change that stopped half way can be finished with Retry.
- Google Tasks: a panel with every list, subtasks, dates, reordering and completed tasks, and dated tasks on the calendar.
- Reminders as OS notifications, including those that came due in the last 15 minutes of sleep.
- A tray icon on Windows and macOS. Closing the window keeps takt running there; `close_to_tray = false` turns that off.
- A single running instance: starting takt again shows the open window.
- Themes: eleven built in, a light and a dark one chosen separately, and your own from a base colour, an accent colour and a contrast.
- A choice of interface font, monospaced font and text size. Inter and Geist Mono come with takt.
- Frosted glass on Windows 11 and macOS: the desktop shows blurred through the title bar and sidebar, and events glow through the command palette, the settings and an event's details. One setting turns it all off.
- A menu on right click, for events and for empty parts of the calendar, with duplicate (`Ctrl+D`), copy as text (`Ctrl+C`) and open in Google Calendar.
- The height of the hours can be changed, in the settings, with `Ctrl+=` and `Ctrl+-`, or with `Ctrl` and the wheel.
- A sheet with every keyboard shortcut (`?`).
- Time tracking: a timer (`s`) with a pill in the title bar, tracked time beside the plan on the day and week views (`y`), a timesheet (`Shift+T`), events made from tracked time, and a question about time away.
- A pill in the title bar for the event on now or next, with a Join button for its video call; `o` joins from anywhere, `i` shows today at a glance, the tray and reminders name the next call, and `Ctrl+Z` undoes the last change.
- A command palette (`Ctrl+K`) that finds events by title, jumps to a date and runs any command.
- Continuous integration on Windows and Ubuntu, and release archives built from a tag.
- Quick add (`c`): one line of plain language becomes an event or a task. takt reads days, times, lengths, repeats, places, guests, calendars, reminders and Meet links as you type, shows them as pills and as a ghost on the calendar, suggests the usual calendar, time, length, place and guests from your past events, and finishes `/calendar`, `with name` and `at place` words. `Shift+C` still opens the full editor.
- Insights (`Shift+I`): where the week, day or month went, worked out from the local cache. Hours by day and by calendar, meetings against own time against free working time, the longest focus stretch, the titles with the most time, each against the average of the four periods before, and a year of busy days.
- Planning: drag a task onto the day or week view to block time for it, `b` on a task to block the next free slot, `Shift+P` to plan your day or week from your open tasks (nothing is sent until you add it), and `f` to pick free time and copy it as text, with a second time zone if you like. Task estimates (`~45m`, `(1h)`, `1h30`) and your working hours (`[work]` in `config.toml`, which insights go by too) set how long and when.
- A demo with made-up events that needs no account: `cargo run -p takt --example demo`.

### Changed

- The editor is laid out like an issue in Linear: a plain title, then one row per property with an icon, and pills for what is on or off.
- Dark themes set the calendar into a lighter window. "Black" is the former takt Dark.
- Events that are over are drawn quieter, and stay as readable.
- In a small window the sidebar makes room while the editor or the tasks are open.

### Fixed

- Typing a time with a letter outside ASCII crashed the editor.
- Pressing Add twice before Google answered added a task twice.
- A late answer from Google could close a newer editor, close another task's form, or end a drag.
- Changing "this and following" events of a series with a count and skipped dates gave one event too many.
- A new event made after 23:30 started in the past.
- A sign-in could hang when the browser's request arrived in two parts.
- Reading the calendar again from scratch forgot which calendars were hidden in takt.
- A second start of takt could be ignored for good.
- A rule that repeats every minute or second froze every read; such a series is now shown as one event.
- One unreadable `[view]` setting dropped the others.
- "29 Feb" is found in the next leap year, "to-do" finds "to-do" in the palette, and an event with no length gets its reminder.

### Performance

- Reading a week with 300 repeating events that began years ago takes a third of the time.
- Release builds start about a fifth quicker.

[Unreleased]: https://github.com/ravmax-rdl/takt/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/ravmax-rdl/takt/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/ravmax-rdl/takt/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/ravmax-rdl/takt/releases/tag/v0.1.0
