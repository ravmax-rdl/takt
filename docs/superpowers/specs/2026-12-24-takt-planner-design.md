# Planner: tasks become time, free time becomes words

Three features that share one piece of logic: the free time of a working day.

## What it does

- **Drag a task onto the hours.** A press on a task in the panel or on a task chip above the grid becomes a drag after 4 px. Over the day or week hours a ghost block of the task's length follows the pointer, snapped to 15 minutes. Dropping creates an event in the account's calendar that the last block went to, else its primary one. The event carries `extendedProperties.private.takt_task` and `takt_list`, so the panel can show "Thu 14:00" under the task. Clicking that goes to the event.
- **`b` on a task** puts it into the earliest free slot (14 days ahead) that holds it whole, and says where in a notification.
- **Plan my day** (`Shift+P`). It starts on the first day with working time left: today, or after hours the next working day. Proposals are drawn dashed in the accent; a bar at the bottom of the calendar says "4 tasks · 3h 15m. Tax return did not fit." Add sends one `events.insert` per proposal, a failed one is named and stays, and the rest are kept.
- **Share free time** (`f`). Free slots light up; a click takes or leaves one, a drag adds a stretch. A card shows the text that Enter copies.

## How it is built

- `free.rs`, `plan.rs`, `share.rs` are pure (no GPUI): busy time, free slots, the planner, and the text. The rules are in each file's comment. All times are instants; working hours become instants in the display zone, so a day with a clock change has its real length.
- `ui/planner.rs` holds the state (`Mode::{Off, Plan, Share}`, a task being carried) on `MainView`. `ui/planner_view.rs` draws: day columns get a `Paint` through `GridState`, the bar and card float over the calendar's surface.
- One mode at a time. While one is on, `MainView::press`, `select_event`, the menus and `drag_to` / `end_drag` hand the pointer to the mode first. Enter and Escape are bound in a `Planning` key context that the main view and the grid also have.
- Busy time is read on the background executor from `Store::occurrences`, which now says whether an event is free (`transparency`) or out of office. Planned tasks come from `Store::task_links`, a scan for the two private properties.
- A press on a task only records itself in the panel (`pressed`); the main view looks at it when the pointer moves, so a click stays a click and no event has to travel in between.

- By key, in the `Planning` context: Tab and Shift+Tab walk the proposals or free slots, Alt+Up/Down move a proposal by 15 minutes, Space takes or leaves a slot, Delete drops a proposal or leaves a slot. The cursor scrolls the hours to the item.

## Limits

- Estimates are read from the title or notes only; a task's notes are not on the grid's chips.
- A task is planned once: while an event for it exists from now on it is left out of plans. Deleting that event in Google makes it plannable again at the next read.
- A split task's parts are placed together; dragging one part pins that part and re-plans the remainder.
- Proposals are not offered over a declined event or one marked free, by the rule for busy time, so they can lie on top of one.
- Share mode lights only the shown days. "Next 5 working days" may include days outside the shown week: they are in the text but cannot be toggled.
- The calendar is not scrolled while dragging near its edge. Drawing your own stretch in share mode has no key.
- The planner reads the clock only when it starts a plan and when a plan is worked out again.
- While a plan is open, a reload (an event that syncs in, a task changed elsewhere) reads busy time again and works the plan out again, keeping pins and dropped tasks. After a partly failed Add the events just made count as busy. Add never sends a start that has passed: it works the plan out again and says so.
