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

## Download

Builds for Windows (x64), Linux (x64) and macOS (Apple silicon) are on the [releases page](https://github.com/ravmax-rdl/takt/releases). They are not signed, so Windows and macOS warn before the first start. The macOS build has not been tried on a Mac yet. takt needs [your own OAuth client](#setting-up-google-access) before you can sign in.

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

Tracked time is kept beside the cache, in `time.sqlite3`. The cache can be deleted and read again from Google; tracked time exists nowhere else, so keep that file.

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
| `c` | New event or task, written as one line (see [Quick add](#quick-add)) |
| `Shift+C` | New event in the full editor |
| `e` | Edit the selected event |
| `o` | Join the call of the selected event, else of the one on now or next |
| `i` | Today at a glance ("Up next") |
| `Ctrl+Z` | Undo the last change made to an event. A plan added with `Shift+P` counts as one change |
| `Delete` / `Backspace` | Delete the selected event, after asking |
| `Ctrl+D` | Duplicate the selected event: the editor opens on the copy |
| `Ctrl+C` | Copy the selected event as text |
| `g` | Show or hide the tasks panel |
| `s` | Start the timer on the selected event or task, or ask what you are working on; stop the one that runs |
| `Shift+T` | Show or hide the timesheet |
| `y` | Day and week: put the plan beside the tracked time |
| `Shift+I` | Show or hide the insights panel |
| `[` / `]` | With insights open: the year before / after in its year of squares |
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

### Next up and joining calls

The title bar shows the event that matters: the one under way (`Design review, 25m left`) or the next one within 12 hours (`Standup in 12m`), with its calendar's colour. Click it to open the event. In the last 10 minutes before an event with a call, and while it is on, a **Join** button appears beside it. Declined and all-day events and hidden calendars are left out. On a narrow window the pill goes first.

takt finds the call in the event's conference data, its Meet link, its location and its description, and knows Google Meet, Zoom, Teams, Webex, Whereby, Jitsi, Around, Discord, Slack huddles and GoTo. Only `https` links count, and a link to a service's help or pricing page is not a call. `o` opens the selected event's call; with no call there, the one on now or the next one's. The details have **Join Google Meet** (or the service's name) and **Copy link**, the right-click menu has the same, and the palette has **Join next call**.

`i`, or pointing at the pill, opens **today at a glance**: how many events are left, how long they take and when you are free, then each event with its time and Join button, the gaps between them, and today's tasks. When the day is over it shows tomorrow's first event. `↑` `↓` and `Enter` open a row, `o` joins it and `Esc` closes the card.

![Today at a glance, dark](docs/images/up-next-dark.png)

The tray icon's tooltip names the next event, and its menu starts with that event and a Join row. A reminder for an event with a call says where, and has a Join button where the system shows buttons.

### Undoing

`Ctrl+Z` takes back the last change made in takt to a single event: creating, editing, moving, resizing, deleting or replying, up to 20 of them. A plan added with `Shift+P` counts as one. After each change a notification offers **Undo** for 8 seconds. An edit is undone by sending the old values of the fields that were changed; if the event was changed in Google meanwhile, takt says it could not undo. Deleting an event is undone by creating it again, as a new event without guests' replies or its call; its guests are emailed only if the delete emailed them. Undoing a new event emails its guests the cancellation if they got the invitation. Deleting repeats, splitting a series and deleting an invitation someone else organised cannot be undone.

### Reminders and the tray

takt shows your events' popup reminders as OS notifications (email reminders are Google's to send). Clicking one brings takt forward and selects the event. A reminder that came due while the computer slept is still shown if it is at most 15 minutes old; older ones are skipped.

**Closing the window keeps takt running in the tray** (Windows and macOS), so reminders still arrive. Click the tray icon to reopen the window; its menu has the next event and its Join row (when there is a next event), Open takt, New event, Start or Stop timer, Sync now and Quit. Quit is the only way to stop takt. On Linux there is no tray, and closing the window quits. Starting takt a second time shows the running window instead of starting another.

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

### Quick add

`c` (or the New event button, or Ctrl+K, New event) opens a card with one line to type in. takt reads what it understands as you type and fills the pills under it; the rest is the title. The words it took are marked in the line, and a line under it says what the title will be. The event is drawn on the calendar as you type, and the view moves to its day; Esc puts the view back.

![Quick add with its event drawn on the calendar, dark](docs/images/quick-add-dark.png)

```text
Lunch with Sam tomorrow at 12:30 for 1h at Café Nero /work !10m gmeet
Standup every weekday 9:30 for 15m
Trip 24-27 dec
task Buy milk friday /groceries
```

- Days: `today`, `tmr`, `fri`, `next fri`, `24 dec`, `dec 24`, `24/12`, `2027-01-05`, `in 3 days`, `next week`, and ranges: `24-27 dec`, `mon-wed`.
- Times: `3pm`, `15:00`, `at 3` (1 to 7 mean the afternoon), `noon`, `3-4pm`, `9 to 5`, `from 14:00 to 15:30`, `tomorrow morning`, `tonight`, `in 2 hours`. A time that has passed today means tomorrow.
- Lengths: `for 45m`, `for 1h30`, `for 2 hours`, `30min`. Repeats: `daily`, `every 2 weeks`, `every mon and wed`, `every weekday`, with `until 1 mar` or `for 10 times`.
- `at Café Nero` or `@ Office` is the place, an email address a guest, `with Sam` a guest when Sam was invited before. `/work` or `#work` picks a calendar (or, in a task, a list) by the start of its name. `!10m` or `remind me 1h before` is a reminder; `gmeet`, `meet link` or `video call` adds a Meet link; `all day` makes it all day. Text in "quotes" is always title.
- `task ` or `todo ` at the start, or `Ctrl+Tab`, makes it a task. A task takes a day and a list only.

`Enter` creates it. `Ctrl+E` opens the full editor with everything carried over. `Alt+D`, `Alt+T`, `Alt+L`, `Alt+R`, `Alt+C` and `Alt+M` open the menus of the day, time, length, repeat, calendar and reminder pills, with number keys; a menu writes its words into the line. The cross on a pill leaves what it read out of the event: the words go back into the title.

Suggestions come from your own past events in the local cache (nothing is sent anywhere): typing `gym` offers `Gym · 07:00 · 1h · Personal`, and `Tab` takes it. After `/`, `with ` or `at ` and a letter, a list finishes the word from your calendars, past guests and past places.

### Changing events

`Shift+C` opens the editor on a new event; `e` or a double click opens it on an existing one. In the editor, `Enter` in the title or `Ctrl+Enter` anywhere saves and `Esc` cancels. Dates and times are typed: `20 Oct`, `fri`, `tomorrow`, `+3`; `9`, `930`, `9:30pm`, `noon`.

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

`g`, or the last button before the window's own, opens the tasks panel on the right: every task list of every account, with the completed tasks folded away. Type a title and an optional date (`fri`, `+3`, `24 Dec`) and press `Enter` to add. Click a task to select it; the checkbox completes it, and its buttons edit, delete, add a subtask or move it (↑ ↓, ⇥ makes it a subtask, ⇤ makes it a task again). With the list focused: `j`/`k` select, `Space` completes, `e` edits, `Delete` deletes (twice), `Alt+↑`/`Alt+↓` move, `Tab`/`Shift+Tab` indent and outdent, `s` starts the timer on the task, `a` focuses the add row.

Tasks with a date show on the day, week and month views with a round checkbox. An open task dated before today stays on its own day, in red. Like event changes, task changes need a connection and keep what you typed when they fail.

### Tracking time

| | |
|---|---|
| ![The plan beside tracked time, dark](docs/images/time-compare-dark.png) | ![The timesheet, light](docs/images/time-timesheet-light.png) |

`s` starts a timer. With an event selected it tracks that event; with a task selected (its details open, or selected in the tasks panel), that task; with neither, a box asks "What are you working on?" and lists the event that is on now, then titles used before, to pick with the arrow keys or by number. `s` again stops it. Event menu, event details, task rows and the palette have **Start timer** too. Starting a timer stops the one that runs.

The running entry sits in the title bar: a dot in its calendar's colour, its title and `0:42:10`. The stop button stops it; a click on the title opens a card to change the title, day, start time and calendar, or to discard it. The timer survives a restart. If takt was closed while it ran, it asks what to do with the time in between.

Tracked time shows on the day and week views as a slim line at the right edge of each day, in its calendar's colour; hover for its title and length, click for its card. `y` puts the plan at the left of each day and the tracked time at the right, as blocks you can drag, resize, draw on empty space and delete (`Delete`, pressed twice).

`Shift+T`, or the clock button in the bar, opens the timesheet: a day or a week, what it adds up to, a bar by calendar, and the entries by day. Click one to change it. The button on an entry adds it to its calendar as an event (marked as made by takt, so it is never added twice); for an entry tracked from an event it sets that event's end to when you stopped. **Add all** says how many it will add (entries tracked from an event are left to their own button). **Fill from calendar** lists past events with no tracked time to track with one click.

If nothing was typed or moved for ten minutes while a timer ran (Windows only), takt asks when you return: keep the time, take it off (the entry is split around the gap), or stop the entry when you left.

```toml
[time]
round_minutes = 5   # events made from tracked time start and end on a multiple of this; 0 keeps them exact
idle_minutes = 10   # minutes without input before takt asks about the time away; 0 turns it off
```

The tray menu starts and stops the timer, and its tooltip says what runs.

### Insights

`Shift+I`, the chart button in the title bar, or "Insights" in the palette opens where the time goes, beside the calendar. It shows what the calendar shows (a day, a week or a month; in the agenda, the week around the selected day; `j` / `k` move it) and is worked out from the local cache, so nothing leaves your machine.

![Insights, dark](docs/images/insights-dark.png)

From the top:

- The total time planned, with how far it is from the usual: the average of the four periods before (weeks that had no events are left out).
- A thin stacked bar for each day, coloured by calendar. Point at a day for its hours; click to go there.
- Hours by calendar. Click a calendar to take its part out of the charts and numbers (the calendar itself stays as it is); click again to bring it back.
- Meetings, own time and free time within the working hours. An event with another guest is a meeting; one without is own time.
- Focus: the longest stretch of working hours without a meeting (click to go there), and how many are 90 minutes or longer.
- The five titles with the most time. Click one to search for it in the palette.
- A year of squares, one per day, shaded by busy hours, with the week on screen outlined. Click a day to go there; the arrows or `[` / `]` change the year.

Time that several events share counts once, and is split evenly between their calendars. Declined events, events shown as free, all-day events (they are only counted: "days with all-day events") and calendars hidden in the sidebar are left out. The working hours are 09:00 to 17:30 on weekdays, for the insights as for planning and sharing free time; to change them, in `config.toml`:

```toml
[work]
start = "09:00"
end = "17:30"
days = ["mon", "tue", "wed", "thu", "fri"]
```

### Planning and free time

| | |
|---|---|
| ![Plan my day, dark](docs/images/plan-dark.png) | ![Share free time, light](docs/images/share-light.png) |

Four things put your tasks and your free time on the calendar.

- **Drag a task onto the hours.** In the day or week view, press on a task in the panel (or on a task chip in the calendar) and drag; it snaps to 15 minutes. Dropping it gives the task that date and time. It stays a task: it has no length, blocks no time, and can be ticked off or dragged again where it is. Drop it above the hours to keep the day and take the time off; `Ctrl+Z` puts it back where it was. Google Tasks stores only the date of a task, so the time is kept in takt's cache: it does not show in Google Calendar or on another device, it goes when the date is changed anywhere, and deleting the cache deletes it.
- **Block time for a task.** `b` on a selected task makes an event as long as its estimate in the next free slot that holds it, and says where. The event goes to your main calendar (the one the last block went to, once there is one) and remembers its task, so the panel shows where the task is, for example `Thu 14:00`; click that to go there. Completing the task leaves the event.
- **Plan my day** (`Shift+P`, the sparkles button in the tasks panel, or Ctrl+K). takt proposes blocks for your open tasks, drawn dashed on the grid: overdue first, then what is due on that day, then by date, with `Undated` to include tasks with no date. Drag a proposal to move it (the others flow around it), or press its × to leave the task out. **Again tomorrow** (**Again Monday** on a Friday) and **This week** change the range. When today's working hours are over, the first plan is for the next working day. Nothing is sent until **Add** (`Enter`); then every proposal becomes an event, and one that fails is named and kept. `Esc` leaves.
- **Share free time** (`f`, or Ctrl+K). The free slots of the shown days light up. Click one to take it or leave it, drag on empty time to add your own. The card shows the text that `Enter` or **Copy** puts on the clipboard, with a minimum length (30m or 1h), plain or bullet style and an optional second time zone.

```
Thu 24 Dec  10:00–11:30, 14:00–16:00
Mon 28 Dec  09:00–12:00
(times in GMT+5:30)
```

Everything also works by keyboard: in plan, `Tab` walks the proposals, `Alt+↑` / `Alt+↓` moves one by 15 minutes and `Delete` drops it; in share, `Tab` walks the free slots, `Space` takes or leaves one and `Delete` leaves it. A stretch drawn by hand is removed with `Delete`.

A task's time is written in its title or notes: `~45m`, `(1h)` or `1h30`. It shows as a small label in the panel and is left out of the event's title. A task with none takes 30 minutes. While plan or share is on, the calendar's own clicks and drags are off and the title bar says which mode it is.

What counts as busy: a timed event you have not declined and have not marked as free. An all-day event blocks nothing, except out of office. Free time is within your working hours (`[work]`, see [Insights](#insights)), from now on for today. These are the defaults, in `config.toml`:

```toml
[plan]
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

This opens the main window over made-up events in a temporary cache, with no sign-in and no sync. The argument is the view to open in, and more can follow it:

| Argument | What it does |
|---|---|
| `light`, `dark` | override the system's appearance |
| `new` | opens the editor on a new event |
| `tasks` | opens the tasks panel |
| `insights` | opens where the time goes, over half a year of made-up weeks |
| `underway` | starts with a call that began twenty minutes ago; without it, "Team sync", which has a Zoom link, starts four minutes after the demo opens |
| `away` | asks about time tracked while takt was closed |
| `idle` | asks about time away after 1 minute without input, not 10 |
| `first-run` | shows the setup screen |

Changes are applied to the temporary cache, so the editor, drags and deletes can be tried. Repeating events answer all three scopes of the prompt; the demo does not reset occurrences changed on their own when a series changes, as Google does.

## Tests

```bash
cargo test --workspace
```

GitHub Actions runs the formatter, Clippy and these tests on Windows and Ubuntu for every push.

The recurrence golden test (`crates/takt-recur/tests/golden.rs`) compares takt's expansion with Google's `events.instances` output for the series captured in `crates/takt-recur/tests/fixtures`.

To capture them again or add a series, sign in with takt, create the series in a calendar named `takt-fixtures`, then run:

```bash
cargo run -p takt-google --example capture -- --config "<path to config.toml>" --email "<your email>" --calendar takt-fixtures --from 2026-01-01 --to 2028-01-01 --out crates/takt-recur/tests/fixtures
```

The capture keeps only an allowlist of event fields (`id`, `status`, `summary`, `start`, `end`, `recurrence`, `recurringEventId`, `originalStartTime`, `iCalUID`, `eventType`, `kind`) and drops every other field, so attendees, descriptions and locations never land in the repository. As a safety net, any value left under an `email` key (such as `creator.email` or `organizer.email`, if they were ever allowlisted) is replaced with a placeholder; email addresses elsewhere, for example inside a kept `summary`, are not. Still, review the files before committing them.

## Releases

Pushing a tag such as `v0.1.0` builds takt for Windows (x64), Linux (x64) and macOS (Apple silicon) and attaches the archives to a draft GitHub release, to be published by hand. The builds are not signed.

## Known limits

- The Tasks API stores only the date of a task's due time, and does not expose recurring tasks.
- Writes have been tested against a fake Google server only, not yet against the real API.
- Hiding a calendar is a local choice and does not change the calendar's setting in Google.
- Repeating-event edits (this, following, all) are checked against recorded web and API behaviour and a fake server, not yet against a real calendar.
- Focus time, out of office and working location events need a Google Workspace account and its primary calendar; elsewhere Google refuses them.
- A description that contains HTML is edited as HTML.
- Tasks are reordered with buttons and keys, not by dragging. The agenda shows tasks without a checkbox. Task writes, like event writes, have been tested against a fake Google only.
- Quick add reads English only. It does not know a time zone typed in the line (the event is in the calendar's time zone), and the ghost of an event that spans days marks only its first day.
- Planning counts every calendar shown in takt as busy time, and puts blocks into the account's main calendar (or the one the last block went to). The blocks are written like any other event, so they have been tested against a fake Google only. A task already planned is left out of new plans until its event is gone.
- Logs rotate daily and only the last 14 days are kept.
- Tracked time lives only in `time.sqlite3`. takt does not back it up or sync it between computers.
- Idle detection works on Windows only. Setting an event's end, like other event writes, notifies no guests, and a repeating event's occurrence is changed on its own.
- Entries over midnight count on both days, but the timesheet lists them under the day they began.

## License

takt is under the [MIT License](LICENSE). The fonts it carries, Geist, Geist Mono and Inter, are under the SIL Open Font License; the texts are in `crates/takt/assets/fonts`.
