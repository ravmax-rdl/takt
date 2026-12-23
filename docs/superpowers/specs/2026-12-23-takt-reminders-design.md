# takt reminders and tray: design

Date: 2026-12-23
Status: implemented on `feat/reminders`
Scope: sub-project 6 of 6 (ENG-56, ENG-57). It builds on `2026-10-17-takt-foundation-design.md`, which promises "OS notifications, system tray. Replaces the browser tab's notifications".

## Decisions

| Decision | Choice |
|---|---|
| Which reminders | Google's `popup` reminders only; Google sends the `email` ones. `useDefault` takes the calendar's `defaultReminders` (from the calendar list JSON), otherwise `overrides`. An event with no `reminders` object has none. |
| Where the clock runs | A scheduler that is pure: it gets `now` as an argument and knows nothing of GPUI. `reminders::{popups, scheduler, ledger, text}`. The GPUI loop (`reminders::service`) only calls it. |
| What it reads | `Store::reminder_sources(range, tz)`: the cache's own expansion (`occurrences`), so recurring occurrences, moved and cancelled exceptions and hidden calendars are already handled, plus each event's `iCalUID` and `reminders` and the calendar's defaults. |
| Declined | A declined occurrence gives no reminder. Tentative and unanswered do. |
| All-day | Minutes count back from local midnight in the display zone (Google's "1 day before at 9:00" is 900). |
| Same event on two accounts | Reminders are keyed `iCalUID|start|minutes`, so one fires once. A copy the user declined is skipped before this, so it cannot hide an accepted one. Copies with different reminders keep all of them. |
| Never twice | The ledger, `reminders.json` next to the cache (not in the synced tables): key to due time. It is written before the notification is shown, so a crash loses a notification rather than repeating it. Entries older than a day plus the grace period are pruned. |
| Sleep and restart | A reminder is shown when its time has come, is at most the **grace period** past, its event has not ended and it is not in the ledger. The grace period is 15 minutes (`late_minutes`): long enough for a lid opened just before a meeting, short enough that nothing long over is announced. Older ones are dropped silently. The same rule serves the first look after starting takt. |
| Re-planning | The loop wakes every 15 s. It keeps a read-only connection and compares SQLite's `PRAGMA data_version`; when sync (or an edit) committed, or 30 minutes passed, it re-reads 29 days ahead on a background thread. This needs no hook into sync events, which the main view consumes. A moved event has a new key, so it is reminded for its new time; a deleted one drops out of the plan. |
| Toast | Title: the event's. Body: "Starts in 10 min · 14:00–14:30", then the location. Clock follows the account's 24-hour setting. |
| Notifications | GPUI's own `App::show_system_notification` (WinRT toast on Windows, notify-rust on Linux, the user notification centre on macOS): no new dependency. |
| Windows identity | An unpackaged exe needs an AppUserModelID to show toasts. `shell::init` calls `set_app_identity("dev.takt.takt", "takt")`, which makes GPUI write `HKCU\Software\Classes\AppUserModelId\dev.takt.takt\DisplayName`. takt also writes `IconUri` (an `icon.png` it copies into the data directory) and `IconBackgroundColor`. No Start menu shortcut is made. |
| Click on a toast | Shows the window and selects the event: the main view goes to the event's day and selects it when it loads (up to three reloads), then opens its details. |
| Tray | `tray-icon`, on Windows and macOS only: it runs on the thread GPUI pumps. Menu: Open takt, New event, Sync now, Quit; a left click opens. Linux has no tray (it would need GTK), so closing the window quits there. |
| Close to tray | GPUI cannot hide a window, so on Windows takt calls `ShowWindow(SW_HIDE)` through `raw-window-handle` and a two-line `user32` declaration; on macOS `App::hide`. `on_window_should_close` returns false after hiding. Default on (`close_to_tray = true`), only where a tray icon was created. Quit from the tray calls `cx.quit()`, which runs the existing quit hook that shuts sync down. |
| Single instance | `interprocess` local socket named `takt-<user>` (named pipe on Windows). A second launch that can connect sends `show` and exits; the first shows its window. A stale socket file is replaced. If the socket cannot be used, takt runs without the check. |
| Icon | `assets/icon.png`, `icon.ico`, `tray.png`: an #5E6AD2 rounded square with a white pulse line. `build.rs` embeds the ICO in the Windows exe (`winresource`; a missing resource compiler only warns). |

## Config

```toml
[reminders]
enabled = true        # show popup reminders as notifications
tray = true           # tray icon (Windows, macOS)
close_to_tray = true  # closing the window keeps takt running in the tray
late_minutes = 15     # how long after its time a reminder may still be shown
```

Read like `[view]`: a missing section or file gives these defaults, a wrongly typed value is logged and the defaults are used.

## Trying it without an account

`cargo run -p takt --example demo -- notify` opens the demo with a tray icon, shows a test notification after two seconds, and has an event three minutes out with reminders at 2 and 1 minutes. On Windows it writes the AppUserModelId key above, which can be deleted afterwards.

## Limits

- Several reminders due at once are shown one by one; there is no summary notification.
- Only the open window or the tray can be clicked: a notification clicked after takt quit starts nothing.
- Reminders for events further than 29 days ahead are not planned.
- Hiding the window is Windows and macOS only and was checked on Windows.
- Notification action buttons (snooze) are not offered.
