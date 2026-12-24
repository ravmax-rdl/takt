# takt

A desktop client for Google Calendar and Google Tasks, written in Rust with [gpui-kit](https://github.com/longbridge/gpui-kit).

It shows several Google accounts together in day, week, month and agenda views, reads from a local cache, and creates, edits, deletes and drags events, repeating ones included. A side panel holds your tasks. Reminders arrive as OS notifications, and takt stays in the system tray when you close its window.

![The week view](docs/images/week-light.png)

| | |
|---|---|
| ![Month view, dark](docs/images/month-dark.png) | ![Agenda](docs/images/agenda-light.png) |
| ![Tasks panel](docs/images/tasks-light.png) | ![Event editor, dark](docs/images/editor-dark.png) |
| ![Command palette](docs/images/palette-dark.png) | ![Settings](docs/images/settings-dark.png) |

The interface follows the system's light or dark appearance, with a theme for each; see [Appearance](#appearance). `crates/takt/src/ui/theme.rs` works every colour out from a theme's three inputs.

Changes are listed in [CHANGELOG.md](CHANGELOG.md). The designs are under `docs/superpowers/specs/`: `2026-10-17-takt-foundation-design.md` (accounts, cache, sync), `2026-11-11-takt-views-design.md` (views), `2026-11-12-takt-editing-design.md` (editing), `2026-11-12-takt-recurrence-design.md` (repeating events), `2026-12-23-takt-tasks-design.md` (tasks), `2026-12-23-takt-reminders-design.md` (reminders and tray) and `2026-12-23-takt-interface-design.md` (the look: themes, frosted glass, layout, speed).

## Building

You need a recent stable Rust toolchain (the crates use edition 2024; it builds with rustc 1.97).

On Linux, GPUI also needs some system development packages. On Debian/Ubuntu these were needed to build here:

```bash
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev
```

Depending on the distribution you may also need the libxcb, Wayland, fontconfig and Vulkan loader development packages (for example `libxcb1-dev`, `libwayland-dev`, `libfontconfig-dev`, `libvulkan-dev`).

macOS and Windows need nothing beyond the Rust toolchain, as far as we know.

## Setting up Google access

takt uses your own OAuth client. Do this once:

1. In the [Google Cloud console](https://console.cloud.google.com/), create a project.
2. Enable the **Google Calendar API** and the **Google Tasks API**.
3. Under **APIs & Services → OAuth consent screen**, choose External and fill in the required fields. Set the publishing status to **In production**. While it is in Testing, Google expires every sign-in after 7 days. An unverified production app shows a "Google hasn't verified this app" warning once per account; choose Advanced → continue.
4. Under **Credentials**, create an **OAuth client ID** of type **Desktop app**.
5. Put its ID and secret in `config.toml` (paths below). takt's first-run screen shows the exact path.

```toml
[google]
client_id = "<your id>.apps.googleusercontent.com"
client_secret = "<your secret>"
```

### Where takt keeps its files

| | Config file | Cache (`takt.sqlite3`) and `logs/` |
|---|---|---|
| Windows | `%APPDATA%\takt\config\config.toml` | `%LOCALAPPDATA%\takt\data` |
| macOS | `~/Library/Application Support/takt/config.toml` | `~/Library/Application Support/takt` |
| Linux | `~/.config/takt/config.toml` (or `$XDG_CONFIG_HOME/takt`) | `~/.local/share/takt` (or `$XDG_DATA_HOME/takt`) |

Refresh tokens are stored in the OS keychain under the service name `takt`, one entry per account email: the macOS Keychain, the Windows Credential Manager, or the Secret Service on Linux (GNOME Keyring, KWallet). Access tokens stay in memory.

## Running

```bash
cargo run -p takt --release
```

takt opens in the week view. The title bar switches between day, week, month and agenda; the mini calendar in the sidebar jumps to a date; clicking a calendar in the sidebar shows or hides it in takt only (nothing is sent to Google). An event's details float over the calendar, on the side away from the event. The panel on the right holds the editor or your tasks.

| Key | Action |
|---|---|
| `d` / `1`, `w` / `2`, `m` / `3`, `a` / `4` | Day, week, month, agenda |
| `j`, `n`, `PageDown` | Next day, week or month. In the agenda, `j` is the next row |
| `k`, `p`, `PageUp` | Previous day, week or month. In the agenda, `k` is the previous row, and on the first row it loads earlier days |
| `t` | Jump to today |
| `←` / `h`, `→` / `l` | Move the selected day |
| `↑` / `↓` | Month: move the selected day by a week. Day and week: previous / next event on the selected day |
| `Tab` / `Shift+Tab` | Next / previous event in the view |
| `Enter` | Open the selected event's details; with no event selected, open the selected day |
| `Esc` | Close details; pressed again, clear the selection |
| `c` | New event |
| `e` | Edit the selected event |
| `Delete` / `Backspace` | Delete the selected event, after asking |
| `Ctrl+D` | Duplicate the selected event: the editor opens on the copy |
| `Ctrl+C` | Copy the selected event as text |
| `g` | Show or hide the tasks panel |
| `Shift+P` | Plan my day: propose where open tasks go; `Enter` adds them, `Esc` leaves |
| `f` | Share free time: pick free slots and copy them as text |
| `b` (task selected) | Block time: put the task into the next free slot |
| `Ctrl+K` | Command palette: find an event, jump to a date, run a command |
| `Ctrl+B` | Show or hide the sidebar |
| `Ctrl+=`, `Ctrl+-`, `Ctrl+0` | Day and week: taller hours, shorter hours, the usual height. `Ctrl` with the wheel does the same around the pointer |
| `?` | Every shortcut on one sheet |
| `Ctrl+,` | Settings |
| `Ctrl+R` | Sync now |

On macOS, `Ctrl` is `Cmd`.

### Reminders and the tray

takt shows your events' popup reminders as OS notifications (email reminders are Google's to send). Clicking one brings takt forward and selects the event. A reminder that came due while the computer slept is still shown if it is at most 15 minutes old; older ones are skipped.

**Closing the window keeps takt running in the tray** (Windows and macOS), so reminders still arrive. Click the tray icon to reopen the window; its menu has Open takt, New event, Sync now and Quit. Quit is the only way to stop takt. On Linux there is no tray, and closing the window quits. Starting takt a second time shows the running window instead of starting another.

Set what you want in `config.toml`; these are the defaults:

```toml
[reminders]
enabled = true        # show popup reminders as notifications
tray = true           # tray icon (Windows, macOS)
close_to_tray = true  # false: closing the window quits takt
late_minutes = 15     # how long after its time a reminder may still be shown
```

To try notifications and the tray with no account: `cargo run -p takt --example demo -- notify`. On Windows that registers takt's notification identity under `HKCU\Software\Classes\AppUserModelId\dev.takt.takt`; delete the key to undo it.

Set `TAKT_LOG=debug` for more detailed logs.

### Changing events

`c` opens the editor on a new event; `e` or a double click opens it on an existing one. In the editor, `Enter` in the title or `Ctrl+Enter` anywhere saves and `Esc` cancels. Dates and times are typed: `20 Oct`, `fri`, `tomorrow`, `+3`; `9`, `930`, `9:30pm`, `noon`.

With the mouse, in the day and week views: drag an event to move it, drag its bottom edge to change its end, drag on empty space to draw a new event, double-click empty space for an hour-long one. In the month and in the all-day strip, drag an event to another day.

The details have Edit and Delete, and Yes / Maybe / No for an invitation.

![The menu of an event](docs/images/menu-dark.png)

A right click on an event opens its menu: reply, edit, duplicate, copy as text, open in Google Calendar, delete. On an empty part of the calendar the menu starts a new event at that time, or an all-day one.

What to know:

- Changes go straight to Google and need a connection. Offline, a save fails with a message and the editor keeps what you typed.
- takt sends only the fields you changed. If the event changed in Google in those same fields while you were editing, the save is refused, the editor says what changed, and saving again puts your version over it.
- Google emails an event's guests only when asked. The editor has a tick box for it; deleting or dragging an event you organize that has guests asks first.

### Repeating events

The editor has a **Repeats** field with the choices Google Calendar offers for the start date (daily, weekly on that weekday, monthly on that day or on that weekday of the month, annually, every weekday) and **Custom…** for an interval, chosen weekdays and an end (never, on a date, after a number of times). A rule of another shape, such as one imported from another calendar, is shown in words and can only be changed in Google Calendar.

Saving, deleting, dragging or answering an occurrence of a repeating event asks which events to change:

| Key | Scope |
|---|---|
| `1` | This event |
| `2` | This and following events |
| `3` | All events |

`Enter` takes the highlighted choice, the arrow keys move it, `Esc` cancels. Only the choices that fit are listed: a changed rule cannot be saved for one event, a reply is for one event or for all, and the first occurrence has no "following".

Limits:

- "This and following" is two steps for Google: a new series is created, then the old one is ended. If the second step fails and the first cannot be taken back, takt says so and offers **Retry**.
- Occurrences changed on their own are made again on the new series when a split changes only the title, as the web does; for a change of time or rule, Google resets them.
- A series whose rule takt cannot read cannot be changed in takt.
- Not yet checked against a real Google account; see Known limits.

### Tasks

`g`, or the last button before the window's own, opens the tasks panel on the right: every task list of every account, with the completed tasks folded away. Type a title and an optional date (`fri`, `+3`, `24 Dec`) and press `Enter` to add. Click a task to select it; the checkbox completes it, and its buttons edit, delete, add a subtask or move it (↑ ↓, ⇥ makes it a subtask, ⇤ makes it a task again). With the list focused: `j`/`k` select, `Space` completes, `e` edits, `Delete` deletes (twice), `Alt+↑`/`Alt+↓` move, `Tab`/`Shift+Tab` indent and outdent, `a` focuses the add row.

Tasks with a date show on the day, week and month views with a round checkbox. An open task dated before today stays on its own day, in red. Like event changes, task changes need a connection and keep what you typed when they fail.

### Planning and free time

| | |
|---|---|
| ![Plan my day, dark](docs/images/plan-dark.png) | ![Share free time, light](docs/images/share-light.png) |

Three things work from the same idea: what is free in your working day.

- **Drag a task onto the hours.** In the day or week view, press on a task in the panel (or on a task chip above the hours) and drag. A block the length of its estimate follows the pointer, snapping to 15 minutes. Dropping it creates an event with the task's title in your main calendar (the one the last block went to, once there is one). The event remembers its task, so the panel shows where the task is, for example `Thu 14:00`; click that to go there. Completing the task leaves the event. `b` on a selected task puts it into the next free slot that holds it and says where.
- **Plan my day** (`Shift+P`, the sparkles button in the tasks panel, or Ctrl+K). takt proposes blocks for your open tasks, drawn dashed on the grid: overdue first, then what is due on that day, then by date, with `Undated` to include tasks with no date. Drag a proposal to move it (the others flow around it), or press its × to leave the task out. **Again tomorrow** (**Again Monday** on a Friday) and **This week** change the range. When today's working hours are over, the first plan is for the next working day. Nothing is sent until **Add** (`Enter`); then every proposal becomes an event, and one that fails is named and kept. `Esc` leaves.
- **Share free time** (`f`, or Ctrl+K). The free slots of the shown days light up. Click one to take it or leave it, drag on empty time to add your own. The card shows the text that `Enter` or **Copy** puts on the clipboard, with a minimum length (30m or 1h), plain or bullet style and an optional second time zone.

```
Thu 24 Dec  10:00–11:30, 14:00–16:00
Mon 28 Dec  09:00–12:00
(times in GMT+5:30)
```

Everything also works by keyboard: in plan, `Tab` walks the proposals, `Alt+↑` / `Alt+↓` moves one by 15 minutes and `Delete` drops it; in share, `Tab` walks the free slots, `Space` takes or leaves one and `Delete` leaves it. A stretch drawn by hand is removed with `Delete`.

A task's time is written in its title or notes: `~45m`, `(1h)` or `1h30`. It shows as a small label in the panel and is left out of the event's title. A task with none takes 30 minutes. While plan or share is on, the calendar's own clicks and drags are off and the title bar says which mode it is.

What counts as busy: a timed event you have not declined and have not marked as free. An all-day event blocks nothing, except out of office. Free time is within your working hours, from now on for today. These are the defaults, in `config.toml`:

```toml
[plan]
work_start = "09:00"
work_end = "17:30"
work_days = ["mon", "tue", "wed", "thu", "fri"]
block_minutes = 30   # a task with no estimate
break_minutes = 5    # kept free around events and between planned blocks
max_minutes = 120    # the longest single block; a longer task goes into parts
```

### View settings

Optional, in the same `config.toml`:

```toml
[view]
default = "week"                          # day, week, month or agenda
time_zone = "Europe/Berlin"               # default: the OS time zone
secondary_time_zone = "America/New_York"  # a second column of hour labels in day and week
week_start = "monday"                     # default: your Google Calendar setting
```

### Appearance

![Event details over the week view, dark](docs/images/week-dark.png)

`Ctrl+,`, or the gear at the bottom of the sidebar, opens the settings. Changes apply as you make them:

- **Theme**: eleven built in. Light and dark are chosen separately and follow the system unless you fix one. **Customize** copies the current theme so you can change its base colour, accent colour and contrast; takt works out the rest and keeps text readable.
- **Material**: frosted or opaque. Auto is frosted on Windows 11, unless Transparency effects are off in Windows, and on macOS. Linux is opaque.
  - The title bar and sidebar let the desktop behind the window show, blurred.
  - The command palette, the settings and an event's details are glass: the events under them glow through.
  - Menus, dialogs and messages are slightly see-through, without a blur.
  - A frosted window has no Alt+Space menu on Windows.
- **Hour height**: compact, default or tall, for the day and week views.
- **Text**: any installed font, a monospaced font, and three sizes.

takt writes these to `appearance.toml`, beside `config.toml`. You can edit it by hand or share a theme from it:

```toml
mode = "system"        # system, light or dark
light = "takt Light"
dark = "Plum"
window = "auto"        # auto, frosted or opaque
font = "Inter"
mono_font = "Geist Mono"
text_size = "default"  # small, default or large
sidebar = true
hour_height = 52       # pixels, 28 to 140

[[theme]]
name = "Plum"
base = "#17131c"
accent = "#b07cff"
contrast = 50          # 0 to 100
```

takt reads the file at startup, and rewrites it without your comments when you change a setting.

### Trying it without an account

```bash
cargo run -p takt --example demo -- month
```

This opens the main window over made-up events (and tasks with estimates, to plan) in a temporary cache, with no sign-in and no sync. The argument is the view to open in; add `new` to open with the editor on a new event, `tasks` to open with the tasks panel, `first-run` to see the setup screen, and `light` or `dark` to override the system's appearance. Changes are applied to the temporary cache, so the editor, drags and deletes can be tried. Repeating events answer all three scopes of the prompt; the demo does not reset occurrences changed on their own when a series changes, as Google does.

## Tests

```bash
cargo test --workspace
```

GitHub Actions runs the formatter, Clippy and these tests on Windows and Ubuntu for every push.

## Releases

Pushing a tag such as `v0.1.0` builds takt for Windows (x64), Linux (x64) and macOS (Apple silicon) and attaches the archives to a draft GitHub release, to be published by hand. The builds are not signed.

The recurrence golden test (`crates/takt-recur/tests/golden.rs`) compares takt's expansion with Google's `events.instances` output for the series captured in `crates/takt-recur/tests/fixtures`.

To capture them again or add a series, sign in with takt, create the series in a calendar named `takt-fixtures`, then run:

```bash
cargo run -p takt-google --example capture -- --config "<path to config.toml>" --email "<your email>" --calendar takt-fixtures --from 2026-01-01 --to 2028-01-01 --out crates/takt-recur/tests/fixtures
```

The capture keeps only an allowlist of event fields (`id`, `status`, `summary`, `start`, `end`, `recurrence`, `recurringEventId`, `originalStartTime`, `iCalUID`, `eventType`, `kind`) and drops every other field, so attendees, descriptions and locations never land in the repository. As a safety net, any value left under an `email` key (such as `creator.email` or `organizer.email`, if they were ever allowlisted) is replaced with a placeholder; email addresses elsewhere, for example inside a kept `summary`, are not. Still, review the files before committing them.

## Known limits

- The Tasks API stores only the date of a task's due time, and does not expose recurring tasks.
- Writes have been tested against a fake Google server only, not yet against the real API.
- Hiding a calendar is a local choice and does not change the calendar's setting in Google.
- Repeating-event edits (this, following, all) are checked against recorded web and API behaviour and a fake server, not yet against a real calendar.
- Focus time, out of office and working location events need a Google Workspace account and its primary calendar; elsewhere Google refuses them.
- A description that contains HTML is edited as HTML.
- Tasks are reordered with buttons and keys, not by dragging. The agenda shows tasks without a checkbox. Task writes, like event writes, have been tested against a fake Google only.
- Planning counts every calendar shown in takt as busy time, and puts blocks into the account's main calendar (or the one the last block went to). The blocks are written like any other event, so they have been tested against a fake Google only. A task already planned is left out of new plans until its event is gone.
- Logs rotate daily and only the last 14 days are kept.
