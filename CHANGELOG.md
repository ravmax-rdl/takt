# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and takt follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Everything so far; no version has been released yet.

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
- Themes: ten built in, a light and a dark one chosen separately, and your own from a base colour, an accent colour and a contrast.
- A choice of interface font, monospaced font and text size. Inter and Geist Mono come with takt.
- Frosted glass on Windows 11 and macOS: the desktop shows blurred through the title bar and sidebar, and events glow through the command palette, the settings and an event's details. One setting turns it all off.
- A command palette (`Ctrl+K`) that finds events by title, jumps to a date and runs any command.
- Continuous integration on Windows and Ubuntu, and release archives built from a tag.
- Planning: drag a task onto the day or week view to block time for it, `b` on a task to block the next free slot, `Shift+P` to plan your day or week from your open tasks (nothing is sent until you add it), and `f` to pick free time and copy it as text, with a second time zone if you like. Task estimates (`~45m`, `(1h)`, `1h30`) and working hours (`[plan]` in `config.toml`) set how long and when.
- A demo with made-up events that needs no account: `cargo run -p takt --example demo`.

[Unreleased]: https://github.com/ravmax-rdl/takt/commits/main
