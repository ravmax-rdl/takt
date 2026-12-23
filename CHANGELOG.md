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
- A light and a dark appearance that follow the system, built from the design system in Figma.
- Continuous integration on Windows and Ubuntu, and release archives built from a tag.
- A demo with made-up events that needs no account: `cargo run -p takt --example demo`.

[Unreleased]: https://github.com/ravmax-rdl/takt/commits/main
