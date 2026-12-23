# takt recurrence editing: design

Date: 2026-11-12
Status: implemented on `feat/recurrence`, revised on 2026-11-13 after the recording; done criteria 3 and 4 (real calendar) not yet checked
Scope: sub-project 4 of 6. It builds on `2026-10-17-takt-foundation-design.md`, `2026-11-11-takt-views-design.md` and `2026-11-12-takt-editing-design.md`.

## Purpose

Sub-project 3 changes one event at a time: an occurrence of a repeating event is edited, moved, deleted and answered on its own, the rule is read-only, and a new event cannot repeat. This sub-project adds the rule editor and the two wider scopes, "this and following events" and "all events", to every action that already works on an occurrence.

The foundation spec set the target: the rule editor is limited to what the Google Calendar web UI can express, and a series edited in takt ends up as the web would have left it.

Google's API guide describes single-occurrence edits only. It gives no procedure for "this and following" and does not say what happens to individually changed occurrences when a series' time or rule changes. So the web's behaviour is recorded before the code that copies it is written (§1).

## Decisions

| Decision | Choice |
|---|---|
| When the scope is asked | On save, as the web does. `e` opens the editor on the occurrence at once. The prompt offers only the scopes that fit the change (§5). |
| Which actions ask | Save, delete, drop after a drag or resize, and a reply to an invitation. |
| Rule entry | A Repeats select with the web's presets, and a Custom form under it. Every state of the form is one rule the web also produces. |
| Rules outside that set | Shown in words, not editable, preserved. The event's other fields stay editable for "this event" and "all events". |
| What the web does | Recorded from the real web UI into fixtures (`fixtures/web`), and compared with what Google does by itself when the same edits arrive through the API (`fixtures/api`). §1 lists the result. |
| "All events" | Sub-project 3's `Update` and `Delete`, addressed to the series ID. No new operation. One exception, as on the web: moving a later occurrence to another day splits the series (A9). |
| "This and following" | A new `WriteOp::Split`, run by sync under the calendar's lock: insert the new series, shorten the old one, then re-create changed occurrences when the split keeps them (below). |
| Order of the calls | Insert first. If the shortening fails, the insert is undone. If the undo fails too, or a re-creation fails, two series are visible and no event is lost; sending the request again finishes it. |
| Changed occurrences | takt sends the series write and lets Google decide what happens to occurrences changed on their own; the API probe showed Google does what the web does in every case but one. A split that changes neither time, date nor rule keeps the changed occurrences after the split point on the web, and Google drops them: takt re-creates each on the new series (A8). Sync then syncs that calendar before answering, so the cache shows the result at once. |
| Replies | "This event" and "all events" only. A guest cannot split the organizer's series. |
| A series takt could not expand | Still cannot be changed in takt. |

## 1. Recording the web

### The tool

`crates/takt-google/examples/capture.rs` gains three modes. They work on a scratch calendar the owner creates on the web, named `takt-web` (`takt-api` for the probe).

- `--seed` inserts one series per scenario through the API. Each is titled with its scenario ID and the edit to make, for example `S03 move all to Wed`. The base series is weekly on Tuesday, 12:00 to 13:00, 10 times unless the scenario says otherwise (`RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU`). Three of its occurrences are changed on their own: the 6th is moved an hour later, the 7th is deleted, the 8th is retitled.
- `--snapshot <name>` writes every event of the calendar, cancelled ones included (`showDeleted=true`, `singleEvents=false`), to `crates/takt/tests/fixtures/web/<name>.json`, sorted by ID.

- `--probe` makes S01 to S11 through the API as the design before the recording would have: "all events" as one patch of the series, "this and following" as an insert followed by the patch that ends the old series. It sends nothing else, so a snapshot afterwards shows what Google does by itself.

The session: seed, snapshot `before`, make the edits below in the web UI, snapshot `after`. A series a split creates is found in `after` by its title. The probe session is the same on `takt-api` with `--probe` in place of the web edits, into `fixtures/api`.

Seeding is the first time takt's write functions meet the real API. Sub-project 3's done criteria 2 and 3 are still unchecked and can be checked in the same session.

### Scenarios

| ID | Series | Edit made on the web |
|---|---|---|
| S01 | base | Rename, all events |
| S02 | base | Move the 3rd occurrence an hour later, all events |
| S03 | base | Move the 3rd occurrence to Wednesday, all events |
| S04 | base | Rename the 4th occurrence, this and following |
| S05 | base | Move the 4th occurrence an hour later, this and following |
| S06 | base | Change the rule to Tuesday and Thursday, all events |
| S07 | base | Change the rule to Tuesday and Thursday from the 4th occurrence, this and following |
| S08 | base | Delete the 4th occurrence, this and following |
| S09 | base, never ending | Rename the 4th occurrence, this and following |
| S10 | all-day, weekly, 10 times | Move the 4th occurrence a day later, this and following |
| S11 | base | Set the 4th occurrence to "Does not repeat", all events |
| S12 | none seeded | Create one event per preset, and three custom ones: every 2 weeks on Monday and Wednesday ending on a date, monthly on the last Friday, daily 5 times |

### Assumptions the recording settles

The rows below were recorded on 2026-11-13; `crates/takt/tests/fixtures/web/README.md` quotes the recorded text. Sections 2 to 5 were written against the earlier assumptions; where a row now differs, the section is revised before the tasks that depend on it start.

| # | Recorded |
|---|---|
| A1 | Presets: `RRULE:FREQ=DAILY`, `RRULE:FREQ=WEEKLY;BYDAY=TU`, `RRULE:FREQ=MONTHLY;BYDAY=1TU`, `RRULE:FREQ=YEARLY`, and for weekdays `RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE` (alphabetical). No "monthly on day N" preset. Custom daily and weekly rules add `WKST=SU`; the custom monthly one does not. Part order `FREQ;WKST;UNTIL;INTERVAL;BYDAY`, with `COUNT` where `UNTIL` would be. |
| A2 | As assumed: "Ends on a date" is `UNTIL` at the last second of that day in the event's zone, written in UTC (`T182959Z` in `Asia/Colombo`). |
| A3 | As assumed: the old series ends at the last second of the day before the edited occurrence, or that day as a date when all-day. |
| A4 | `COUNT` is replaced by `UNTIL` on the old series. The new series gets the remaining count after a title or time change, the full original count after a date change, and the form's ending after a rule change. |
| A5 | The new series keeps every key of the old one and gets a new `iCalUID`. After a title-only change its ID is `<oldId>_R<YYYYMMDDTHHMMSS>`, which an API client cannot choose; otherwise a fresh ID. |
| A6 | "All events" with a new title keeps the changed occurrences but gives all of them the new title, own titles included. |
| A7 | "All events" with a new time discards the changed occurrences. With a new rule (opened on an unchanged occurrence) it keeps them. |
| A8 | A title-only split moves the changed occurrences after the split point to the new series, retitled, with their IDs kept. Any other split discards them. |
| A9 | Moving one occurrence to another weekday with "All events" splits the series at that occurrence: the new series starts on the new day with `BYDAY` of that day and the full original `COUNT`. |
| A10 | As assumed: the series keeps its ID and becomes one event at the edited occurrence's time; the rest goes. |

The probe (`crates/takt/tests/fixtures/api/README.md`) shows Google does A6, A7 and A10 by itself, and drops the changed occurrences after a split's end. Two web behaviours take calls of takt's own, and §3 and §4 include them: a split that changes neither time, date nor rule re-creates its changed occurrences on the new series (A8), and "all events" with a later occurrence moved to another day is a split (A9). The web's `_R` IDs (A5) cannot be chosen through the API; takt's new series and re-created occurrences have IDs of their own.

## 2. The rule (`takt/src/rule.rs`, no GPUI types)

```rust
pub struct Rule { pub freq: Freq, pub interval: u32, pub on: On, pub end: End, pub week_start: Option<Weekday> }
pub enum Freq { Daily, Weekly, Monthly, Yearly }
pub enum On { Start, Weekdays(Vec<Weekday>), Nth, Last }
pub enum End { Never, Until(NaiveDate), Count(u32) }
pub enum Repeat { None, Simple(Rule), Other }
```

`On` is relative to the event's start: `Start` is the start's weekday, day of the month or date; `Nth` and `Last` are the start's weekday counted within its month. So moving an occurrence to another day does not count as a change of the rule, and the `RRULE` text is worked out from the rule and the start it is written for.

- `Repeat::read(recurrence, anchor)` reads an event's `recurrence` lines. `anchor` is the date the rule placed the occurrence on (its `originalStartTime`, else its start). `Simple` needs exactly one `RRULE` line that fits `Rule`: weekly on listed weekdays or, with no `BYDAY`, on the start's weekday; monthly on the start's day or on its nth or last weekday; daily and yearly on the start. `EXDATE` lines do not make a rule `Other`. Anything else does: two rules, `RDATE`, `BYSETPOS`, `BYMONTH`, a frequency below daily.
- `rule.to_rrule(start)` writes the line as the web writes it (A1, A2): parts in the order `FREQ;WKST;UNTIL;INTERVAL;BYDAY` (`COUNT` where `UNTIL` would be), `INTERVAL` only when above 1. Reading a line the web wrote and writing it again gives the same text, so `Weekdays` keeps the order it was read in and `week_start` keeps a `WKST` that was there.
- `presets(start_date)` gives the select's entries for a start date, as the web's menu does: Daily, Weekly on Tue, Monthly on the fourth Tue (and on the last Tue when it is the month's last), Annually on 27 Oct, Every weekday. There is no "monthly on the 27th" preset (A1). Presets have no `WKST`, and Every weekday is written `BYDAY=FR,MO,TH,TU,WE`.
- The Custom form gives `week_start` the `[view]` setting's first day for daily and weekly rules, and none for monthly and yearly ones (A1 records `WKST=SU` on custom daily and weekly rules only). It lists weekdays in week order.
- `shortened(recurrence, split, zone)` gives the lines with the rule ending before an occurrence (A3), and `with_count(recurrence, n)` the lines with the count a split's new series gets (A4). Both work on the text of any single `RRULE`, so an end can be set on a rule the form cannot show; with more than one rule or an `RDATE`, `shortened` returns nothing.

Lines other than the `RRULE` are kept as they are when the rule is rewritten. The words under the form and in the detail panel still come from `describe_recurrence_line`.

## 3. From a draft to a series write (`takt/src/series.rs`, no GPUI types)

`EventDraft` gains `repeat: Repeat`. For an occurrence the editor still compares the draft with `occurrence_raw`, which now also yields the series' rule, so an untouched draft still gives no changes.

```rust
pub enum Scope { This, Following, All }
pub struct Target<'a> { pub series: &'a Value, pub original_start: When, pub start: When, pub end: When }
pub fn scopes(target: &Target, change: &Change, organizer: bool) -> Vec<Scope>
pub fn write(target: &Target, change: &Change, scope: Scope, new_id: &str) -> WriteOp
```

`Change` is the patch against the occurrence, plus whether the rule changed, whether the calendar changed and whether it is a reply. An occurrence that already has a row of its own (`recurringEventId` set) is handled the same way: its series is read from the cache, and the shift below is counted from the occurrence's current time.

### Which scopes are offered

A scope is offered when every row that applies allows it. An event that does not repeat yet is never asked.

| Case | This event | This and following | All events |
|---|---|---|---|
| Fields or time changed | yes | yes | yes |
| Rule changed, or set to "Does not repeat" | no | yes | yes |
| Calendar changed | no | no | yes |
| The series' first occurrence | yes | no (it is "all events") | yes |
| A later occurrence moved to another day, and the account does not organize the event | yes | no | no (it would be a split) |
| Rule is `Other` with more than one rule or an `RDATE` | yes | no | yes |
| The account does not organize the event | yes | no | yes |
| A reply | yes | no | yes |

### What each scope writes

- **This event.** Sub-project 3's patch to the instance ID.
- **All events.** `WriteOp::Update` on the series ID with the series' etag. Changed fields other than the time are copied into the patch; Google gives them to the changed occurrences too (A6). A changed time of day becomes the same shift of the series: its start moves by the wall-clock difference between the occurrence's old and new start, and its end follows the new length. A changed rule replaces the `RRULE` line. A switch between all-day and timed changes the form of the series' start, end and `UNTIL`. "Does not repeat" sends `recurrence: null` with the occurrence's own times (A10). A calendar change is the existing `move_to`.
- **All events, moved to another day.** On the series' first occurrence, the shift above, with that weekday replaced in `BYDAY`. On a later occurrence, the web splits (A9), and so does takt: the `Split` below, whose new series keeps the old `COUNT` whole and has the new weekday in place of the old one in `BYDAY`.
- **This and following.** `WriteOp::Split`. The new series is the old JSON without its identity (A5), with the changes applied, starting at the occurrence's new time. Its rule is the changed rule when the rule changed; otherwise the old rule with the remaining `COUNT` (`with_count`) when only fields or the time of day changed, and with the old `COUNT` whole when the day changed (A4). The old series gets `shortened` lines. With "Does not repeat" the new event has no rule.
- **Re-created occurrences.** When a split changes neither time, day nor rule, the new series generates its occurrences at the same original starts as the old one, and the web keeps the old series' changed occurrences after the split point (A8). The split then carries one entry per such occurrence, read from the cache before the write: a deleted one becomes a delete of the new series' instance at that original start (`<newId>_<originalStart>`), and a changed one a patch of that instance with the fields it differs from its series in, its times included, overlaid with the split's own changes (the new title replaces an occurrence's own, A8).

Delete, drag and reply go through the same functions:

- **Delete.** This event: as today. This and following: an `Update` on the series with `shortened` lines. All events: `Delete` on the series ID.
- **Drag and resize.** A time-only change.
- **Reply.** A patch of the account's own `responseStatus`, to the instance or to the series.

A single event that is given a rule in the editor is patched with `recurrence`, and with `start.timeZone` and `end.timeZone` when it has none, since Google requires a zone on a repeating event. A new event carries the rule in its insert body.

## 4. Sync (`takt-sync`)

```rust
WriteOp::Split {
    series_id: String,
    etag: Option<String>,
    /// The old series' new `recurrence`, as a patch.
    shorten: Value,
    /// The new series, with an `id` the UI chose.
    body: Value,
    /// Changed occurrences to re-create on the new series, in order.
    recreate: Vec<Recreate>,
}
pub enum Recreate {
    /// Patch the new series' instance `id` with `patch`.
    Patch { id: String, patch: Value },
    /// Delete the new series' instance `id`.
    Delete { id: String },
}
WriteError::Unfinished(String)
```

Under the calendar's lock:

1. `events.insert` with `body`. A 409 means an earlier attempt of this request landed; the event is read and the split goes on.
2. `events.patch` on the old series with `shorten` and `If-Match`.
3. On 412, `events.get` and store it. If Google's copy already has the shortened rule, the split goes on to step 5. Otherwise the inserted series is deleted again and the answer is `Conflict`: the body was built from a version of the series that is no longer current, so it is not sent against the new one.
4. Any other failure of step 2 also deletes the inserted series and reports the failure. If that delete fails too, the answer is `Unfinished` with the reason: both series exist in Google.
5. Each `recreate` entry in order: `events.patch` or `events.delete` on the new series' instance, without `If-Match`. A delete answered 404 or 410 is already done. A failure stops here with `Unfinished`: both series are right and some occurrences are not yet re-created. Sending the request again repeats steps 1 to 3 as no-ops (409, then 412 with the rule already shortened) and redoes step 5, whose calls are safe to repeat.

`WriteOutcome` names the new series.

### After a write to a series

After a successful `Split`, and after an `Update` or `Delete` whose target is a series row, sync runs that calendar's incremental sync before it answers, still holding the lock. Occurrences Google dropped or reset leave the cache then, and `Changed` covers them. If that sync fails, the write is still reported as done and the next round catches up.

The store and the Google client need no change: no migration and no new endpoint.

## 5. UI

New code goes into new files. `ui/editor.rs` and `ui/editing.rs` are 1,370 and 1,451 lines; the form's rows live in `ui/repeat_fields.rs` and the prompt in `ui/scope_prompt.rs`.

### The Repeats field

```
Repeats  [ Custom…                v ]
  Every  [2 ] [ weeks v ]
  On     [M] T [W] T  F  S  S
  Ends   ( ) Never
         (o) On     [ 20 Dec    ]
         ( ) After  [ 10 ] times
  Every 2 weeks on Mon, Wed, until 20 Dec 2026
```

- Under the time rows, on new and existing events. The select holds "Does not repeat", the presets for the start date, and "Custom…".
- Custom shows the rows above. The weekday row appears for weeks, a select between "on day 27" and "on the fourth Tue" for months. The end date is typed like the other dates. The week starts on the day the `[view]` settings name.
- Changing the start date keeps a preset in step: "Weekly on Tue" becomes "Weekly on Wed".
- An `Other` rule shows its words and the note "This rule can only be changed in Google Calendar".
- For an occurrence the editor's note reads "Part of a repeating event. Saving asks which events to change." The calendar select is enabled again; changing it leaves only "All events".

### The scope prompt

```
┌ Save repeating event ──────────────┐
│ 1  This event                      │
│ 2  This and following events       │
│ 3  All events                      │
│ ☑ Email guests                     │
└────────────────────────────────────┘
```

- One dialog for save, delete, drop and reply, titled by the action. It lists the scopes `scopes` returned, also when only one is left, so a write to a series is never silent.
- `1`, `2` and `3` always mean this event, this and following, and all events; the key of a scope that is not listed does nothing. `Enter` takes the focused choice, which starts on the first one listed. `Esc` cancels: the editor stays open with what was typed, a drag's preview is removed.
- When the account organizes the event and it has other guests, the prompt carries the "Email guests" tick box. For delete and drag it replaces sub-project 3's separate question. For a save it starts from the editor's tick box.
- When the choice would discard occurrences changed on their own, a line under it says so: "all events" with a changed time or day or "Does not repeat" (A7, A9, A10), and a split that changes time, day or rule (A8).
- Delete on a repeating event shows this prompt in place of the yes/no question. A single event keeps the yes/no question.

### When a split is left unfinished

The UI keeps the request. A bar above the status bar says that both series exist and offers Retry, which sends the same request again; step 1 then finds the inserted series and goes on. "Leave both" drops the request. An open editor shows "Finish saving" in place of Save, which does the same as Retry; anything typed after the failure is not part of it, and the editor says so. Cancel leaves both series.

### Demo

`cargo run -p takt --example demo` answers all three scopes from its temporary cache, including the change of one occurrence it could not do in sub-project 3. It does not discard changed occurrences the way Google does.

## 6. Tests

| Where | Tests |
|---|---|
| `takt` `rule.rs` | Each preset and custom shape read and written back unchanged; every `RRULE` in the S12 fixture; `Other` for the shapes outside the form; `shortened` and `remaining` for never-ending, `UNTIL`, `COUNT` and all-day rules |
| `takt` `series.rs` | One test per scenario S01 to S11: the write takt builds for that edit, applied to the web's `before` fixture, gives the web's `after` fixture's rule, times and copied fields for the old and the new series, and for S04 and S09 the re-created occurrences. Where Google does the rest by itself, the API fixtures show the write is all takt needs. The scopes offered for each row of the table in §3 |
| `takt-sync` | `Split` against the fake Google: the calls and their order, the repeated insert, the stale etag with and without the shortened rule already there, the undo, `Unfinished` when the undo fails, the re-created occurrences, `Unfinished` when one fails and the retry that finishes it, and the sync that follows a series write |
| `takt` window | The Repeats field on a new event and the body it sends; a preset following the start date; the prompt from save, delete, drop and reply; the scopes listed per case; `1` `2` `3`, `Enter` and `Esc`; the guests tick box; Retry after `Unfinished` |
| `takt-google` example | `capture --seed`, `--snapshot` and `--probe` are run by hand against the real API |

## Done criteria for sub-project 4

1. `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
2. The `before` and `after` fixtures are recorded and committed, and A1 to A10 are replaced by what they show.
3. Every scenario S01 to S11, made in takt on a freshly seeded calendar, leaves the calendar reading the same on the web as the recorded edit did.
4. Every preset and custom rule set in takt shows as the same choice in the web's own editor.

## Known limits

- A split is two or more calls and can stop between them. takt then shows both series and offers Retry; it does not repair this on its own at the next start.
- Occurrences changed on their own are lost when "all events" changes the time or day, and when a split changes time, day or rule, as on the web. The prompt says so; there is no undo.
- After a split that keeps changed occurrences, they have new IDs in takt and `_R` IDs on the web. Both read the same.
- A rule the form cannot show can be ended by a split or a delete but not otherwise changed.
- A reply cannot be given for "this and following".
- A guest's copy of a series cannot be split.
- A series takt could not expand still cannot be changed.

## Out of scope for sub-project 4

Tasks (5); notifications (6); the offline outbox; editing `EXDATE` and `RDATE` lines; hourly and shorter frequencies; moving a series between accounts; undo.
