# takt interface: Linear-style components, themes, frosted glass

Date: 2026-12-23
Status: implemented on `feat/linear-ui`, from `main` at `cc7e2ba`. Approved in conversation (option 1 of three, plus themes and fonts); glass for floating cards was asked for afterwards.

## Why

takt should feel as fast and as native as Zed, Waku and Zeron, and look as close to Linear as a calendar can. The colours are the user's to change, and so is the font.

Measured on `main` (release demo, week view, 1288×824, 165 Hz panel): scrolling costs 5.7 to 5.9 ms of CPU per wheel event. A frame has 6.1 ms. Every scroll rebuilds the whole window.

## Goals

1. A component set close to Linear's: dim navigation, few and small icons, soft separators, one accent.
2. Themes generated from three inputs, with built-in ones and the user's own.
3. The interface font, monospace font and text size can be changed in the app.
4. A frosted title bar and sidebar where the system supports it, and glass for what floats over the calendar.
5. Under 3 ms of CPU per wheel event in the same measurement.

## Not goals

- Importing VS Code or Zed themes.
- A frosted calendar surface. Text over a moving desktop is harder to read.
- A patched GPUI. Zeron keeps a fork of the renderer for its backdrop blur; takt stays on the released crates.
- Changes to sync, storage formats or the Google side.

## Approaches considered

| | Trades off |
|---|---|
| **Extend the current design system (chosen)** | Keeps the layout model, tokens and tests. The look moves toward Linear by way of generated tokens. |
| Frost and speed only | Smallest change; leaves cramped overlaps and the spare title bar. |
| New near-black look | Largest change; discards the design system finished the same day. |

## 1. Themes

Linear generates a theme from a base colour, an accent colour and a contrast value in a perceptually uniform space, instead of listing about a hundred colours. takt does the same in OKLCH.

`ThemeSpec { name, base, accent, contrast }`. Whether it is dark follows from the lightness of `base`. Every token is a step in lightness from the base:

- Surfaces: the window chrome is the base; the calendar surface sits one step above it, and popovers above that.
- Borders and hover fills are the text colour at low alpha, so they work on every surface, frosted ones included.
- Text has three levels. Each is pushed away from the surface until it reaches a WCAG ratio that `contrast` sets, so no theme can produce unreadable text.
- `contrast` runs from 0 to 100; 50 is the default. It scales border strength, the steps between surfaces and the text ratios.

Built-in: takt Dark, takt Light, Midnight, Graphite, Nord, Rosé, Forest, Sand, Paper and Solarized Light. The user's own come from `[[theme]]` tables.

Light and dark are chosen separately, so a theme that follows the system has one of each.

## 2. Settings file

`appearance.toml`, beside `config.toml`. takt writes it, so it does not hold the OAuth secret and `config.toml` keeps its comments.

```toml
mode = "system"            # system, light or dark
light = "takt Light"
dark = "takt Dark"
window = "auto"            # auto, frosted or opaque
font = "Inter"
mono_font = "Geist Mono"
text_size = "default"      # small, default or large
sidebar = true

[[theme]]
name = "Plum"
base = "#17131c"
accent = "#b07cff"
contrast = 50
```

A value that cannot be read is logged and replaced by its default. The file is written in the background, through a temporary file.

## 3. Frosted window

- `auto` frosts on Windows 11 and macOS and follows Windows' "Transparency effects" switch, which is read again whenever the window is activated. Linux stays opaque: blur there depends on the compositor.
- Of the window itself, only the chrome (title bar, sidebar) is translucent. The calendar surface is opaque.
- The tint over the blur gets denser until secondary text reads at 4.5:1 against both a white and a black desktop. The sum is done per theme, not by eye.
- GPUI turns ClearType off for a non-opaque window. That is the price of frost, and why `opaque` exists.
- Windows draws its own caption buttons under a see-through title bar. A frosted window gives up its system menu (Alt+Space) to hide them.

### Glass over the calendar

The palette, the settings and an event's details are frosted glass (`ui/glass.rs`). GPUI blurs what is behind a window, not what the window has drawn, and has no backdrop filter up to 0.3.16. It does draw blurred rectangles, as shadows, and what lies under a card is mostly rectangles.

- The calendar notes the position and colour of its filled events while it is laid out. A cached pane drawn from its last frame keeps its notes.
- A card paints its own colour, then each event near it as a blurred shadow, then its tint. The glow follows when the calendar scrolls under the details.
- Text, lines, outlined events and the agenda's rows are left out. Over them the glass is plain.
- A glow keeps the event's hue and has a limited lightness. The tint is the thinnest at which secondary text reads at 4.5:1 and tertiary text at 3.8:1 over every hue.
- Without a card open, none of this is painted.

The component library draws menus, dialogs and messages, so nothing can be painted under them. They get a translucent colour, dense enough that text below differs from its background by at most 1.08:1.

The `window` setting turns the glass on and off with the frost.

## 4. Layout

- One bar. The toolbar moves into the title bar: sidebar toggle, dates, arrows, Today, view switch, search, tasks, window buttons. The calendar gets the 48 px back.
- `Ctrl+B` hides the sidebar.
- Details float over the calendar, on the side away from the event, so the columns keep their width.
- Overlapping events stack: an event that starts at least 30 minutes after the one under it covers it from an indent. Events whose titles would collide still share the width. The selected event comes to the front.
- The current-time line is drawn under events, with its time in the gutter.
- Navigation text is dimmer than content. Header separators inside the surface go.

## 5. Palette and settings

`Ctrl+K` opens a palette over the calendar: events found by title in the cache, a date when the text reads as one, and every command with its key. `Ctrl+,` opens the appearance settings, where changes apply as they are made.

Event search asks the store for events whose title contains the text and returns the nearest occurrence of each, upcoming ones first. It runs in the background, and a newer query replaces an older one.

## 6. Speed

- Tokens are worked out when the theme changes, not on every read.
- The sidebar and the calendar are views of their own, cached by GPUI. A scroll redraws the calendar only.
- Hour lines are painted in one pass instead of being 168 elements.
- Events and hour labels out of view are not built.
- No repeating animation. An idle window draws nothing between the 15-second ticks.
- The day headers, all-day events and tasks above the hours are a cached view too, beside the hours: GPUI does not reuse a cached view inside one that is being drawn again.

Result, old and new builds in alternating runs of 2.5 s:

| | Before | After |
|---|---|---|
| Without the glass | 5.7 to 5.9 ms per wheel event | 3.2 to 3.8 ms |
| With the glass, later the same day | 5.1 to 5.2 ms | 2.8 ms |

That is 40 to 45% less. The 3 ms goal is met in the second session and missed in the first, so it holds only just. What is left is mostly GPUI's own layout, paint and present.

The glass itself is within the noise of the measurement: at best 2.69 ms with and without it, and 3.02 against 2.94 ms while the details are open.

Measure with `QueryProcessCycleTime`. Windows' process times are counted in clock ticks that drift against the display's refresh, and read anything from 1.6 to 6.7 ms for the same work.

## 7. Tests

| Where | What |
|---|---|
| Colour | OKLCH round trips; every built-in theme and a sweep of odd custom ones reach their text ratios, on opaque and frosted chrome |
| Glass | Text ratios over events of any colour; text under a menu stays faint; the glow stays inside round corners; the notes match the events on screen, and go when the view changes |
| Settings | Round trip, unreadable values, unknown theme names |
| Layout | Stacking: chains, equal starts, short gaps, independent clusters |
| Store | Title search: recurring events, hidden calendars, order, LIKE wildcards typed as text |
| Window | Palette opens, finds, runs; sidebar toggle; details on the free side; settings apply |

## Order of work

Themes and settings file, frosted window, top bar, components, grid, details, search, palette, settings screen, cached views, measuring again, then glass.

## Second pass, 24 December

Status: implemented on `feat/interface`. Measured against the Linear app as installed on this day: its create panel, an issue page, its pickers and its board.

- **Properties without boxes.** Linear shows a property as an icon and a value, and only a hover or the focus shows that it can be changed. The editor does the same (`quiet_field`, `property`), its title is plain large text, and what is on or off is a pill (`pill`). The old form had eleven outlined boxes in view.
- **Set into the window.** Linear's canvas (`#151515`) is darker than its chrome (`#1f1f1f`). A dark theme whose base is light enough (OKLCH lightness over 0.2) now gets a surface below the base instead of above. takt Dark moved from `#0d0d0f` to `#1b1b1d` for this; the old one is kept as Black.
- **Round controls.** Buttons and segments are round at both ends; rows and fields keep small corners, so what is a button can be told from what is a place to type.
- **What is over steps back.** `past_event` takes most of the colour out and holds the text at 4.5:1, where an opacity would have broken the promise that every theme stays readable.
- **One menu, drawn by the main view.** The event elements live in cached panes and can go away while a menu is open, so the menu is not a child of what was clicked. Right presses stop at the event: a grid that heard them would take the focus and Escape would not reach the menu.
- **Zoom** keeps the time under the pointer, or in the middle, where it is. What an event shows is decided by its height in pixels, not its minutes.
- **Small windows.** With a panel open and less than 600 px left, the sidebar steps aside; under 72 px a column's weekday is one letter.
- **One list of keys.** The sheet (`?`) reads `keys::SHEET`, next to the bindings.

Not done: a card for the details that sits beside its event instead of in the corner, and dragging between the agenda's days.
