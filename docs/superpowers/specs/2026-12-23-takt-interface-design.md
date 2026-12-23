# takt interface: Linear-style components, themes, frosted window

Date: 2026-12-23
Status: approved in conversation (option 1 of three, plus themes and fonts)
Branch: `feat/linear-ui`, from `main` at `cc7e2ba`

## Why

takt should feel as fast and as native as Zed, Waku and Zeron, and look as close to Linear as a calendar can. The colours are the user's to change, and so is the font.

Measured on `main` (release demo, week view, 1288×824, 165 Hz panel): scrolling costs 8.4 ms of CPU per wheel event. A frame has 6.1 ms. Every scroll rebuilds the whole window.

## Goals

1. A component set close to Linear's: dim navigation, few and small icons, soft separators, one accent.
2. Themes generated from three inputs, with built-in ones and the user's own.
3. The interface font, monospace font and text size can be changed in the app.
4. A frosted title bar and sidebar where the system supports it.
5. Under 3 ms of CPU per wheel event in the same measurement.

## Not goals

- Importing VS Code or Zed themes.
- A frosted calendar surface. Text over a moving desktop is harder to read.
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
font = "Geist"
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
- Only the chrome (title bar, sidebar) is translucent. The calendar surface is opaque.
- The tint over the blur gets denser until secondary text reads at 4.5:1 against both a white and a black desktop. The sum is done per theme, not by eye.
- GPUI turns ClearType off for a non-opaque window. That is the price of frost, and why `opaque` exists.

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
- No repeating animation. An idle window draws nothing between the 15-second ticks.

## 7. Tests

| Where | What |
|---|---|
| Colour | OKLCH round trips; every built-in theme and a sweep of odd custom ones reach their text ratios, on opaque and frosted chrome |
| Settings | Round trip, unreadable values, unknown theme names |
| Layout | Stacking: chains, equal starts, short gaps, independent clusters |
| Store | Title search: recurring events, hidden calendars, order, LIKE wildcards typed as text |
| Window | Palette opens, finds, runs; sidebar toggle; details on the free side; settings apply |

## Order of work

Themes and settings file, frosted window, top bar, components, grid, details, search, palette, settings screen, cached views, then measuring again.
