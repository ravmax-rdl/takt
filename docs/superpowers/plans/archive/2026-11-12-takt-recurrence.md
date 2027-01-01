# takt Recurrence Editing Implementation Plan

> Archived: the work shipped in 0.1.0. The steps below were never ticked. The spec's done criteria 3 and 4 (real calendar) are still unchecked.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let takt set a repeat rule and apply an edit, delete, drag or reply to "this event", "this and following events" or "all events" of a series, with the results the Google Calendar web UI produces.

**Architecture:** Two pure modules in the `takt` crate do the thinking: `rule.rs` (the rule model and its `RRULE` text) and `series.rs` (one draft plus a scope gives one `WriteOp`). `takt-sync` gains `WriteOp::Split`: under the calendar lock it inserts the new series, shortens the old one (undoing the insert if that fails) and re-creates the changed occurrences a title-only split keeps; it syncs the calendar after any write to a series. Google itself does the rest of what the web does to changed occurrences (`crates/takt/tests/fixtures/api/README.md`). The UI adds a Repeats field to the editor and one scope prompt shared by save, delete, drop and reply.

**Tech Stack:** Rust 2024, gpui-kit 0.7 (`gpui_kit::component` is gpui-component), chrono, chrono-tz, serde_json, tokio, wiremock (tests), takt-recur (occurrence counting).

**Spec:** `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md`. Read it first. Earlier specs it builds on: `2026-11-12-takt-editing-design.md` (the write path this extends).

## Global Constraints

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass at the end of every task.
- A write sends only the fields the user changed; the event's other JSON is never rebuilt from typed fields.
- The UI never writes the cache. Every change goes through `Command::Write` and is stored by sync.
- `rule.rs` and `series.rs` import no GPUI type.
- No store migration and no new Google endpoint. The store gains one read query, `Store::exception_raws` (Task 9), so a split can re-create a series' changed occurrences from the cache.
- A series takt could not expand stays locked ("takt cannot read this event's repeat rule. Change it in Google Calendar.").
- Commit messages: `type(scope): message`, no attribution lines.
- Shell commands in this plan are for Git Bash, except where a block is marked `powershell`.
- The recording is done (Tasks 1 and 2, and the API probe after them). Every expected value in this plan is a recorded one: `crates/takt/tests/fixtures/web/README.md` says what the web wrote, `crates/takt/tests/fixtures/api/README.md` what Google does by itself. A `// A<n>` comment names the row of the spec's §1 table a value comes from. Read exact values from the fixtures with `jq`, never from memory.
- `RRULE` text that takt reads and writes back unchanged must come out byte for byte as it went in when the web wrote it (spec §2): rule parts keep their order, `BYDAY` keeps the order of its days, and `WKST` is kept.

## Review Focus

1. **`UNTIL` on a day the clocks change.** An end date or a split on 25 Oct 2026 in `Europe/London` must still give the last second of the right local day in UTC. Pinned in Task 3 (`until_is_the_last_local_second_across_a_clock_change`).
2. **A split from an occurrence that was already moved.** The old series must end before the occurrence's original start, not before the time it was moved to. Pinned in Task 6 (`a_moved_occurrence_splits_at_its_original_start`).
3. **A start on the 29th to 31st or on a fifth weekday.** There is no "fourth Tue" for the fifth one; the presets must offer "last" only, and a monthly rule on day 31 must read back. Pinned in Task 4 (`a_fifth_weekday_offers_only_last`).
4. **The prompt dismissed after a drop.** The preview must go and nothing must be sent. Pinned in Task 9 (`escape_after_a_drop_sends_nothing_and_clears_the_preview`).
5. **A changed occurrence whose series is not in the cache.** It must behave as a single event (no prompt, no crash). Pinned in Task 9 (`an_exception_without_its_series_is_edited_alone`).
6. **Re-created occurrences.** A split that changes neither time, day nor rule must re-create exactly the changed occurrences after the split point, on the new series' instance IDs at the same original starts, a deleted one as a delete and a changed one with its own differences under the split's changes; any other split re-creates nothing. Pinned in Task 6 (`a_title_only_split_re_creates_the_changed_occurrences`, `a_split_that_changes_the_time_re_creates_nothing`) and Task 7 (`s04_rename_this_and_following`).
7. **"All events" on a later occurrence moved to another day.** It is a split (A9), not a shift of the whole series, and a guest is then offered "This event" only. Pinned in Task 6 (`all_events_moving_a_later_occurrence_to_another_day_splits`, `the_scopes_offered_depend_on_the_change`) and Task 7 (`s03_move_all_events_to_wednesday`).
8. **A re-creation that fails.** Sync must answer `Unfinished`, and sending the same request again must finish it with steps 1 to 3 as no-ops. Pinned in Task 8 (`a_re_creation_that_fails_is_unfinished_and_sending_again_finishes_it`).

## File Structure

| File | Change | Responsibility |
|---|---|---|
| `crates/takt-google/examples/capture.rs` | modify (done) | `--seed`, `--snapshot` and `--probe` modes for the recordings |
| `crates/takt/tests/fixtures/web/` | create (done) | `before.json`, `after.json`, `README.md`: what the web UI wrote |
| `crates/takt/tests/fixtures/api/` | create (done) | `before.json`, `after.json`, `README.md`: what Google does by itself with takt-style writes |
| `crates/takt/src/rule.rs` | create | `Rule`, `Repeat`, reading and writing `RRULE` text, presets, ending a rule |
| `crates/takt/src/draft.rs` | modify | `EventDraft.repeat`; `recurrence` in patches and insert bodies; `merge_patch`; `sides` |
| `crates/takt/src/series.rs` | create | `Scope`, `SeriesOf`, `scopes`, `write`: a draft and a scope to a `WriteOp`, re-created occurrences included |
| `crates/takt/tests/web.rs` | create | One test per recorded scenario, against both fixture sets |
| `crates/takt-sync/src/messages.rs` | modify | `WriteOp::Split`, `Recreate`, `WriteError::Unfinished` |
| `crates/takt-sync/src/lib.rs` | modify | Export `Recreate` |
| `crates/takt-sync/src/engine.rs` | modify | Run a split and its re-creations; sync the calendar after a series write |
| `crates/takt-sync/tests/writes.rs` | modify | The split and the follow-up sync against the fake Google |
| `crates/takt-store/src/events.rs` | modify | `Store::exception_raws`: a series' changed and deleted occurrences (a read query; no migration) |
| `crates/takt-store/tests/events.rs` | modify | Test for `exception_raws` |
| `crates/takt/src/keys.rs` | modify | Keys of the scope prompt |
| `crates/takt/src/ui/scope_prompt.rs` | create | The one dialog that asks the scope |
| `crates/takt/src/ui/editing.rs` | modify | `prepare` reads the series and its changed occurrences; delete, drop and reply ask the scope; Retry |
| `crates/takt/src/ui/main_view.rs` | modify | Holds an unfinished split; the Retry bar |
| `crates/takt/src/ui/repeat_fields.rs` | create | The Repeats select and the Custom rows |
| `crates/takt/src/ui/editor.rs` | modify | Holds the repeat state; save asks the scope |
| `crates/takt/src/ui/series_tests.rs` | create | Window tests for everything above |
| `crates/takt/examples/demo.rs` | modify | Answers the three scopes |
| `README.md`, the spec | modify | Document the feature; set the spec's status |

---

### Task 1: Seed and snapshot modes for the recording

Done in ffd6341.

**Files:**
- Modify: `crates/takt-google/examples/capture.rs`

**Interfaces:**
- Consumes: `GoogleClient::{insert_event, patch_event, delete_event, instances, events_page, calendar_list_page}`, `takt_google::{SendUpdates, new_event_id}`.
- Produces: `capture --seed <first Tuesday>` and `capture --snapshot <name>`; the file format `{"events": [<raw event>, ...]}` sorted by `id`, read by Task 7.

There is no automated test for this example: it talks to the real API. It is checked by building it and, in Task 2, by running it.

- [ ] **Step 1: Split `main` so the modes share the sign-in and the calendar lookup**

In `main`, after `let calendar_id = calendar_id.ok_or("calendar not found")?;`, insert the dispatch below. `--from`, `--to` and `--out` are only required by the modes that use them, so move the three `let (from, to) = ...; let out = ...; std::fs::create_dir_all(&out)?;` lines from the top of `main` down to after this block (the existing fixture capture below still needs them).

```rust
    if let Some(first) = args.get("seed") {
        let first = NaiveDate::parse_from_str(first, "%Y-%m-%d")?;
        let zone = calendar_tz.clone().ok_or("the calendar has no time zone")?;
        return seed(&client, &calendar_id, &zone, first).await;
    }
    if let Some(name) = args.get("snapshot") {
        let out = PathBuf::from(arg(&args, "out"));
        std::fs::create_dir_all(&out)?;
        return snapshot(&client, &calendar_id, name, &out).await;
    }
```

Update the file's doc comment at the top to list the three uses:

```rust
//! Captures fixtures from a real Google account.
//!
//! Recurring series and Google's expansion of them (for `takt-recur`):
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-fixtures \
//!         --from 2026-01-01 --to 2028-01-01 --out crates/takt-recur/tests/fixtures
//!
//! The series the web recording edits (see the recurrence spec, section 1):
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-web --seed 2027-01-05
//!
//! Every event of a calendar, cancelled ones included:
//!     cargo run -p takt-google --example capture -- \
//!         --config <config.toml> --email you@gmail.com --calendar takt-web \
//!         --snapshot before --out crates/takt/tests/fixtures/web
```

- [ ] **Step 2: Add `seed`**

Add below `main`. Extend the imports to `use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc};` and `use takt_google::{Auth, Endpoints, GoogleClient, KeyringTokenStore, OAuthClient, SendUpdates, TokenStore, new_event_id};`.

```rust
/// One series the recording edits: its title says which edit to make.
struct Seed {
    title: &'static str,
    all_day: bool,
    /// `None` never ends.
    count: Option<u32>,
}

const SEEDS: &[Seed] = &[
    Seed { title: "S01 rename, all events", all_day: false, count: Some(10) },
    Seed { title: "S02 move 3rd an hour later, all events", all_day: false, count: Some(10) },
    Seed { title: "S03 move 3rd to Wednesday, all events", all_day: false, count: Some(10) },
    Seed { title: "S04 rename 4th, this and following", all_day: false, count: Some(10) },
    Seed { title: "S05 move 4th an hour later, this and following", all_day: false, count: Some(10) },
    Seed { title: "S06 rule to Tue and Thu, all events", all_day: false, count: Some(10) },
    Seed { title: "S07 rule to Tue and Thu from 4th, this and following", all_day: false, count: Some(10) },
    Seed { title: "S08 delete 4th, this and following", all_day: false, count: Some(10) },
    Seed { title: "S09 rename 4th, this and following", all_day: false, count: None },
    Seed { title: "S10 move 4th a day later, this and following", all_day: true, count: Some(10) },
    Seed { title: "S11 4th does not repeat, all events", all_day: false, count: Some(10) },
];

/// The same side of an event an hour later, or a day later when all-day.
fn later(side: &Value) -> Value {
    if let Some(date) = side["date"].as_str().and_then(|d| d.parse::<NaiveDate>().ok()) {
        return json!({"date": (date + TimeDelta::days(1)).to_string()});
    }
    let at = DateTime::parse_from_rfc3339(side["dateTime"].as_str().unwrap_or_default())
        .expect("an instance has a start and an end");
    let mut side = side.clone();
    side["dateTime"] = (at + TimeDelta::hours(1)).to_rfc3339().into();
    side
}

/// Inserts one weekly series per scenario, starting on `first` (a Tuesday),
/// 12:00 to 13:00 in `zone`. In each, the 6th occurrence is moved, the 7th
/// deleted and the 8th retitled.
async fn seed(
    client: &GoogleClient,
    calendar_id: &str,
    zone: &str,
    first: NaiveDate,
) -> Result<(), Box<dyn std::error::Error>> {
    for seed in SEEDS {
        let rule = match seed.count {
            Some(count) => format!("RRULE:FREQ=WEEKLY;COUNT={count};BYDAY=TU"),
            None => "RRULE:FREQ=WEEKLY;BYDAY=TU".to_owned(),
        };
        let (start, end) = if seed.all_day {
            (
                json!({"date": first.to_string()}),
                json!({"date": (first + TimeDelta::days(1)).to_string()}),
            )
        } else {
            (
                json!({"dateTime": format!("{first}T12:00:00"), "timeZone": zone}),
                json!({"dateTime": format!("{first}T13:00:00"), "timeZone": zone}),
            )
        };
        let body = json!({
            "id": new_event_id(), "summary": seed.title,
            "start": start, "end": end, "recurrence": [rule],
        });
        let series = client
            .insert_event(calendar_id, &body, SendUpdates::None)
            .await?;
        let from = Utc.from_utc_datetime(&first.and_hms_opt(0, 0, 0).unwrap()) - TimeDelta::days(1);
        let mut instances = client
            .instances(calendar_id, &series.fields.id, from, from + TimeDelta::weeks(8))
            .await?;
        instances.sort_by(|a, b| a.fields.id.cmp(&b.fields.id));
        let [.., sixth, seventh, eighth] = instances.as_slice() else {
            return Err("Google returned fewer than eight occurrences".into());
        };
        let moved = json!({"start": later(&sixth.raw["start"]), "end": later(&sixth.raw["end"])});
        client
            .patch_event(calendar_id, &sixth.fields.id, &moved, None, SendUpdates::None)
            .await?;
        client
            .delete_event(calendar_id, &seventh.fields.id, None, SendUpdates::None)
            .await?;
        let retitled = json!({"summary": format!("{} (8th, retitled)", seed.title)});
        client
            .patch_event(calendar_id, &eighth.fields.id, &retitled, None, SendUpdates::None)
            .await?;
        println!("seeded {}", seed.title);
    }
    Ok(())
}
```

The window runs from the day before the first Tuesday to eight weeks later, which ends the day before the 9th Tuesday. Exactly eight occurrences come back, and the slice pattern takes the last three as the 6th, 7th and 8th.

- [ ] **Step 3: Add `snapshot`**

```rust
/// Writes every event of the calendar, cancelled ones included, to
/// `<out>/<name>.json`, sorted by ID, with email addresses replaced.
async fn snapshot(
    client: &GoogleClient,
    calendar_id: &str,
    name: &str,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut events: Vec<Value> = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let page = client
            .events_page(calendar_id, None, page_token.as_deref())
            .await?;
        events.extend(page.items.into_iter().map(|item| item.raw));
        match page.next_page_token {
            Some(next) => page_token = Some(next),
            None => break,
        }
    }
    events.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let mut scrubber = Scrubber::default();
    for event in &mut events {
        // The link encodes the calendar's address.
        if let Some(fields) = event.as_object_mut() {
            fields.remove("htmlLink");
        }
        scrubber.emails(event);
    }
    let file = out.join(format!("{name}.json"));
    std::fs::write(&file, serde_json::to_string_pretty(&json!({"events": events}))?)?;
    println!("wrote {} events to {}", events.len(), file.display());
    Ok(())
}
```

`events_page` already sends `showDeleted=true`, so cancelled occurrences are in the snapshot.

- [ ] **Step 4: Build and lint**

Run: `cargo build -p takt-google --examples && cargo clippy -p takt-google --all-targets -- -D warnings && cargo fmt --all --check`
Expected: all three succeed. If `fmt` complains about the `SEEDS` table, run `cargo fmt --all` and keep its layout.

- [ ] **Step 5: Commit**

```bash
git add crates/takt-google/examples/capture.rs
git commit -m "feat(capture): seed and snapshot a calendar for the web recording"
```

---

### Task 2: Record the web (needs the owner)

Done in 3167f76. The API probe that followed (`capture --probe`, `crates/takt/tests/fixtures/api`) is in 49e6a59 and 4a1545f, and the spec was revised to both recordings in 4d402a8.

**Files:**
- Create: `crates/takt/tests/fixtures/web/before.json`, `crates/takt/tests/fixtures/web/after.json`, `crates/takt/tests/fixtures/web/README.md`
- Modify: `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md` (the assumption table in section 1)

**Interfaces:**
- Consumes: Task 1's `--seed` and `--snapshot`.
- Produces: the two fixtures Task 7 reads, and `README.md`, the recorded facts every `// A<n>` expectation must agree with.

This task cannot be done without the owner's Google account and about 20 minutes of their time. Stop and ask them; do not skip it and do not invent the fixtures.

- [ ] **Step 1: Ask the owner to prepare**

Give them these steps verbatim:

1. In Google Calendar on the web, create a calendar named `takt-web`. Leave its time zone as your own.
2. Make sure takt has signed in to that account at least once (the capture tool reads its refresh token from the keychain).
3. Run, with your address (PowerShell):

```powershell
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email you@gmail.com --calendar takt-web --seed 2027-01-05
```

```powershell
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email you@gmail.com --calendar takt-web --snapshot before --out crates/takt/tests/fixtures/web
```

- [ ] **Step 2: Ask the owner to make the edits on the web**

Each seeded series is titled with its edit. In the web UI, go to January 2027 and, for S01 to S11, open the occurrence the title names (the 3rd is 19 Jan 2027, the 4th is 26 Jan 2027), make the edit and pick the scope the title names:

| Series | Open | Do | Choose |
|---|---|---|---|
| S01 | any occurrence | Rename to `S01 renamed` | All events |
| S02 | 19 Jan | Change the time to 13:00–14:00 | All events |
| S03 | 19 Jan | Change the date to Wed 20 Jan | All events |
| S04 | 26 Jan | Rename to `S04 renamed` | This and following events |
| S05 | 26 Jan | Change the time to 13:00–14:00 | This and following events |
| S06 | any occurrence | Repeat: Custom, weekly on Tuesday and Thursday | All events |
| S07 | 26 Jan | Repeat: Custom, weekly on Tuesday and Thursday | This and following events |
| S08 | 26 Jan | Delete | This and following events |
| S09 | 26 Jan | Rename to `S09 renamed` | This and following events |
| S10 | 26 Jan | Change the date to Wed 27 Jan | This and following events |
| S11 | 26 Jan | Repeat: Does not repeat | All events |

Then create these events on 2 Feb 2027 at 09:00 (S12), each titled as given, choosing the repeat option of the same name from the web's menu:

| Title | Repeat |
|---|---|
| `S12 daily` | Daily |
| `S12 weekly` | Weekly on Tuesday |
| `S12 monthly day` | Monthly on day 2 (if the menu offers it; else skip) |
| `S12 monthly nth` | Monthly on the first Tuesday |
| `S12 yearly` | Annually on February 2 |
| `S12 weekdays` | Every weekday (Monday to Friday) |
| `S12 custom until` | Custom: every 2 weeks on Monday and Wednesday, ends on 30 Jun 2027 |
| `S12 custom last` | Custom: monthly on the last Friday (create this one on Fri 26 Feb 2027) |
| `S12 custom count` | Custom: daily, ends after 5 occurrences |

Then:

```powershell
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email you@gmail.com --calendar takt-web --snapshot after --out crates/takt/tests/fixtures/web
```

- [ ] **Step 3: Read the facts out of the fixtures**

Run each and keep the output:

```bash
jq -r '.events[] | select(.recurrence) | [.summary, .id, (.recurrence | join(" ")), (.start.dateTime // .start.date)] | @tsv' crates/takt/tests/fixtures/web/before.json
```

```bash
jq -r '.events[] | select(.recurrence) | [.summary, .id, (.recurrence | join(" ")), (.start.dateTime // .start.date)] | @tsv' crates/takt/tests/fixtures/web/after.json
```

```bash
jq -r '.events[] | select(.recurringEventId) | [.recurringEventId, .id, .status, (.summary // "-"), (.start.dateTime // .start.date // "-")] | @tsv' crates/takt/tests/fixtures/web/after.json
```

```bash
jq -r '.events[] | select((.summary // "") | startswith("S04")) | keys | join(" ")' crates/takt/tests/fixtures/web/after.json
```

The first two give A1 to A4, A9 and A10 (rule text, `UNTIL` forms, `COUNT` after a split, the weekday after S03, what S11 left). The third gives A6 to A8: compare which exception rows each series has in `before` and `after`. The fourth, read beside the same query on `before`, gives A5: which keys the new series of a split carries.

- [ ] **Step 4: Write the recorded facts**

Create `crates/takt/tests/fixtures/web/README.md` with one line per assumption, quoting the recorded text. Use this shape, replacing each right-hand side with what Step 3 printed:

```markdown
# Recorded from the Google Calendar web UI

`before.json` and `after.json` are snapshots of the scratch calendar `takt-web`
around the edits listed in `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md`,
section 1. Recorded on <date>.

| # | Recorded |
|---|---|
| A1 | `S12 weekly` is `<line>`; `S12 custom until` is `<line>` (part order: <order>) |
| A2 | "Ends on 30 Jun 2027" is `UNTIL=<value>` |
| A3 | S04's old series ends with `UNTIL=<value>` |
| A4 | S04's old series has <COUNT kept or dropped>; the new one has `<line>` |
| A5 | The new series of S04 lacks these keys of the old one: <keys>; it shares <iCalUID or not> |
| A6 | After S01 the series still has exceptions: <ids and what they are> |
| A7 | After S02 and S06 the series has exceptions: <none, or which> |
| A8 | After S04 and S05 the exceptions after 26 Jan are: <gone, or where they are> |
| A9 | After S03 the rule is `<line>` and the start is <date> |
| A10 | After S11 the calendar has: <what is left of the series> |
```

- [ ] **Step 5: Amend the spec**

In the spec's section 1 table, rewrite every row whose assumption the recording contradicts so that it states what was recorded, and set the spec's sentence "The sections below are written against these" to "The rows below were recorded on <date>". If A7 or A8 turn out to need calls of their own (the web deleted exceptions explicitly and Google would not have), stop and tell the owner: section 4 of the spec then needs a design change before Task 8.

- [ ] **Step 6: Commit**

```bash
git add crates/takt/tests/fixtures/web docs/superpowers/specs/2026-11-12-takt-recurrence-design.md
git commit -m "test(takt): record the web's series edits as fixtures"
```

---

### Task 3: The rule model, read from and written to `RRULE` text

**Files:**
- Create: `crates/takt/src/rule.rs`
- Modify: `crates/takt/src/lib.rs` (add `pub mod rule;` after `pub mod model;`)

**Interfaces:**
- Consumes: `crate::draft::{DraftTime, local_instant}`.
- Produces:
  - `pub enum Freq { Daily, Weekly, Monthly, Yearly }`
  - `pub enum On { Start, Weekdays(Vec<Weekday>), Nth, Last }`
  - `pub enum End { Never, Until(NaiveDate), Count(u32) }`
  - `pub struct Rule { pub freq: Freq, pub interval: u32, pub on: On, pub end: End, pub week_start: Option<Weekday> }`
  - `pub enum Repeat { None, Simple(Rule), Other }`
  - `Repeat::read(recurrence: &Value, anchor: NaiveDate, zone: Option<Tz>) -> Repeat`
  - `Repeat::lines(&self, time: &DraftTime, old: &Value) -> Value`
  - `Rule::to_rrule(&self, time: &DraftTime) -> String`
  - `pub fn start_date(time: &DraftTime) -> NaiveDate`
  - `pub fn nth_in_month(date: NaiveDate) -> u32`, `pub fn is_last_in_month(date: NaiveDate) -> bool`
  - `pub(crate) fn last_second(day: NaiveDate, zone: Tz) -> String` (an `UNTIL` value; Task 4 uses it)

`On` is relative to the event's start. `Start` means the start's weekday (weekly), day of the month (monthly) or date (yearly). `Nth` and `Last` mean the start's weekday counted within its month. The text is worked out from the rule and the start it is written for, so moving an event to another day changes the text but not the rule.

The text is written as the web writes it (A1, recorded): `FREQ;WKST;UNTIL;INTERVAL;BYDAY`, with `COUNT` where `UNTIL` would be, for example `RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE` and `RRULE:FREQ=DAILY;WKST=SU;COUNT=5`. Every line the web wrote must read and write back byte for byte, so `On::Weekdays` keeps the order its days were read in (the web's "Every weekday" is `BYDAY=FR,MO,TH,TU,WE`) and `week_start` keeps a `WKST` (the web writes it on custom daily and weekly rules only).

- [ ] **Step 1: Write the failing tests**

Create `crates/takt/src/rule.rs` with only the tests and the imports they need:

```rust
//! A repeat rule as the editor shows it, and its `RRULE` text. Pure: no GPUI
//! types.

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, Weekday};
    use chrono_tz::Tz;
    use serde_json::json;

    use super::*;
    use crate::draft::DraftTime;

    const LONDON: Tz = chrono_tz::Europe::London;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 12:00 to 13:00 on `day` in `zone`.
    fn timed(day: NaiveDate, zone: Tz) -> DraftTime {
        DraftTime::Timed {
            start: day.and_hms_opt(12, 0, 0).unwrap(),
            end: day.and_hms_opt(13, 0, 0).unwrap(),
            zone,
        }
    }

    fn rule(freq: Freq, on: On) -> Rule {
        Rule { freq, interval: 1, on, end: End::Never, week_start: None }
    }

    /// 20 Oct 2026 is the third Tuesday; 27 Oct 2026 the fourth and last.
    const THIRD_TUE: (i32, u32, u32) = (2026, 10, 20);
    const LAST_TUE: (i32, u32, u32) = (2026, 10, 27);

    fn read(line: &str, (y, m, day): (i32, u32, u32)) -> Repeat {
        Repeat::read(&json!([line]), d(y, m, day), Some(chrono_tz::UTC))
    }

    #[test]
    fn no_lines_is_no_repeat() {
        assert_eq!(Repeat::read(&json!(null), d(2026, 10, 20), None), Repeat::None);
        assert_eq!(Repeat::read(&json!([]), d(2026, 10, 20), None), Repeat::None);
    }

    #[test]
    fn the_shapes_the_form_shows_are_read() {
        let cases = [
            ("RRULE:FREQ=DAILY", THIRD_TUE, rule(Freq::Daily, On::Start)),
            ("RRULE:FREQ=WEEKLY", THIRD_TUE, rule(Freq::Weekly, On::Start)),
            ("RRULE:FREQ=WEEKLY;BYDAY=TU", THIRD_TUE, rule(Freq::Weekly, On::Start)),
            // The days keep the order they were read in.
            (
                "RRULE:FREQ=WEEKLY;BYDAY=WE,MO",
                THIRD_TUE,
                rule(Freq::Weekly, On::Weekdays(vec![Weekday::Wed, Weekday::Mon])),
            ),
            ("RRULE:FREQ=MONTHLY", THIRD_TUE, rule(Freq::Monthly, On::Start)),
            ("RRULE:FREQ=MONTHLY;BYMONTHDAY=20", THIRD_TUE, rule(Freq::Monthly, On::Start)),
            ("RRULE:FREQ=MONTHLY;BYDAY=3TU", THIRD_TUE, rule(Freq::Monthly, On::Nth)),
            ("RRULE:FREQ=MONTHLY;BYDAY=-1TU", LAST_TUE, rule(Freq::Monthly, On::Last)),
            ("RRULE:FREQ=MONTHLY;BYDAY=4TU", LAST_TUE, rule(Freq::Monthly, On::Nth)),
            ("RRULE:FREQ=YEARLY", THIRD_TUE, rule(Freq::Yearly, On::Start)),
            (
                "rrule:freq=weekly;wkst=SU;byday=tu",
                THIRD_TUE,
                Rule { week_start: Some(Weekday::Sun), ..rule(Freq::Weekly, On::Start) },
            ),
        ];
        for (line, anchor, expected) in cases {
            assert_eq!(read(line, anchor), Repeat::Simple(expected), "{line}");
        }
    }

    #[test]
    fn interval_and_end_are_read() {
        assert_eq!(
            read("RRULE:FREQ=WEEKLY;COUNT=10;INTERVAL=2;BYDAY=TU", THIRD_TUE),
            Repeat::Simple(Rule {
                freq: Freq::Weekly,
                interval: 2,
                on: On::Start,
                end: End::Count(10),
                week_start: None,
            })
        );
        // The end of 19 Dec in New York is 04:59:59 UTC on the 20th.
        let ny = Repeat::read(
            &json!(["RRULE:FREQ=DAILY;UNTIL=20261220T045959Z"]),
            d(2026, 10, 20),
            Some(chrono_tz::America::New_York),
        );
        let Repeat::Simple(rule) = ny else { panic!("{ny:?}") };
        assert_eq!(rule.end, End::Until(d(2026, 12, 19)));
        let all_day = read("RRULE:FREQ=DAILY;UNTIL=20261220", THIRD_TUE);
        let Repeat::Simple(rule) = all_day else { panic!("{all_day:?}") };
        assert_eq!(rule.end, End::Until(d(2026, 12, 20)));
    }

    #[test]
    fn other_lines_do_not_hide_a_simple_rule() {
        let lines = json!(["EXDATE;TZID=UTC:20261103T120000", "RRULE:FREQ=WEEKLY;BYDAY=TU"]);
        assert_eq!(
            Repeat::read(&lines, d(2026, 10, 20), None),
            Repeat::Simple(rule(Freq::Weekly, On::Start))
        );
    }

    #[test]
    fn shapes_outside_the_form_are_other() {
        for line in [
            "RRULE:FREQ=HOURLY",
            "RRULE:FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR",
            "RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH",
            "RRULE:FREQ=MONTHLY;BYDAY=2TU",      // the anchor is the third
            "RRULE:FREQ=MONTHLY;BYDAY=3WE",      // the anchor is a Tuesday
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=15",  // the anchor is the 20th
            "RRULE:FREQ=MONTHLY;BYDAY=TU;BYMONTHDAY=20",
            "RRULE:FREQ=WEEKLY;BYDAY=1TU",
            "RRULE:FREQ=WEEKLY;BYDAY=TU,TU",
            "RRULE:FREQ=WEEKLY;WKST=XX;BYDAY=TU",
            "RRULE:FREQ=WEEKLY;BYDAY=",
            "RRULE:FREQ=WEEKLY;INTERVAL=0",
            "RRULE:FREQ=WEEKLY;COUNT=3;UNTIL=20261220",
            "RRULE:FREQ=WEEKLY;UNTIL=garbage",
            "RRULE:",
            "RRULE:FREQ=WEEKLY;BYDAY=\u{e9}x",
        ] {
            assert_eq!(read(line, THIRD_TUE), Repeat::Other, "{line}");
        }
        let two = json!(["RRULE:FREQ=DAILY", "RRULE:FREQ=WEEKLY"]);
        assert_eq!(Repeat::read(&two, d(2026, 10, 20), None), Repeat::Other);
        let extra = json!(["RRULE:FREQ=DAILY", "RDATE;VALUE=DATE:20261224"]);
        assert_eq!(Repeat::read(&extra, d(2026, 10, 20), None), Repeat::Other);
        let only_dates = json!(["EXDATE;VALUE=DATE:20261224"]);
        assert_eq!(Repeat::read(&only_dates, d(2026, 10, 20), None), Repeat::Other);
    }

    #[test]
    fn rules_are_written_as_the_web_writes_them() {
        // A1, recorded: `S12 daily`, `S12 weekly`, `S12 monthly nth`,
        // `S12 yearly` and `S12 weekdays`, made on Tue 2 Feb 2027.
        let start = timed(d(2027, 2, 2), chrono_tz::UTC);
        let weekdays = On::Weekdays(vec![
            Weekday::Fri,
            Weekday::Mon,
            Weekday::Thu,
            Weekday::Tue,
            Weekday::Wed,
        ]);
        let cases = [
            (rule(Freq::Daily, On::Start), "RRULE:FREQ=DAILY"),
            (rule(Freq::Weekly, On::Start), "RRULE:FREQ=WEEKLY;BYDAY=TU"),
            (rule(Freq::Monthly, On::Nth), "RRULE:FREQ=MONTHLY;BYDAY=1TU"),
            (rule(Freq::Yearly, On::Start), "RRULE:FREQ=YEARLY"),
            (rule(Freq::Weekly, weekdays), "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE"),
            // Not recorded: the web has no "monthly on day 2" preset, and the
            // custom form's "on day 2" was not made in the recording.
            (rule(Freq::Monthly, On::Start), "RRULE:FREQ=MONTHLY"),
        ];
        for (rule, expected) in cases {
            assert_eq!(rule.to_rrule(&start), expected);
        }
        // A1, recorded: `S12 custom last`, made on Fri 26 Feb 2027, the
        // month's last Friday. No `WKST` on a monthly rule.
        let last = rule(Freq::Monthly, On::Last).to_rrule(&timed(d(2027, 2, 26), chrono_tz::UTC));
        assert_eq!(last, "RRULE:FREQ=MONTHLY;BYDAY=-1FR");
    }

    #[test]
    fn week_start_end_and_interval_come_before_the_days() {
        // A1 and A2, recorded: `S12 custom until`, every 2 weeks on Monday
        // and Wednesday, ends on 30 Jan 2027, made on 2 Feb 2027 in UTC.
        let every_other = Rule {
            freq: Freq::Weekly,
            interval: 2,
            on: On::Weekdays(vec![Weekday::Mon, Weekday::Wed]),
            end: End::Until(d(2027, 1, 30)),
            week_start: Some(Weekday::Sun),
        };
        assert_eq!(
            every_other.to_rrule(&timed(d(2027, 2, 2), chrono_tz::UTC)),
            "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE"
        );
        // All-day: the end is the date (A3).
        let all_day = DraftTime::AllDay { first: d(2027, 2, 2), last: d(2027, 2, 2) };
        assert_eq!(
            every_other.to_rrule(&all_day),
            "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130;INTERVAL=2;BYDAY=MO,WE"
        );
        // A1, recorded: `S12 custom count`, daily, ends after 5 times.
        let five = Rule {
            end: End::Count(5),
            week_start: Some(Weekday::Sun),
            ..rule(Freq::Daily, On::Start)
        };
        assert_eq!(
            five.to_rrule(&timed(d(2027, 2, 2), chrono_tz::UTC)),
            "RRULE:FREQ=DAILY;WKST=SU;COUNT=5"
        );
        // A2, recorded in Asia/Colombo (UTC+5:30): the last second of 25 Jan
        // there is 18:29:59 UTC.
        let colombo = Rule { end: End::Until(d(2027, 1, 25)), ..rule(Freq::Weekly, On::Start) };
        assert_eq!(
            colombo.to_rrule(&timed(d(2027, 1, 5), chrono_tz::Asia::Colombo)),
            "RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU"
        );
    }

    #[test]
    fn the_recorded_lines_are_written_back_unchanged() {
        let (utc, colombo) = (chrono_tz::UTC, chrono_tz::Asia::Colombo);
        // Every rule line in `crates/takt/tests/fixtures/web` (the seed, the
        // S12 events, what the edits left) and in `fixtures/api`, with the
        // day its event starts on, its zone and whether it is all-day.
        let lines = [
            ("RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=WEEKLY;BYDAY=TU", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=DAILY", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=MONTHLY;BYDAY=1TU", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=YEARLY", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE", d(2027, 2, 2), utc, false),
            (
                "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE",
                d(2027, 2, 2),
                utc,
                false,
            ),
            ("RRULE:FREQ=DAILY;WKST=SU;COUNT=5", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=MONTHLY;BYDAY=-1FR", d(2027, 2, 26), utc, false),
            ("RRULE:FREQ=WEEKLY;UNTIL=20270125T235959Z;BYDAY=TU", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=WEEKLY;UNTIL=20270118T235959Z;BYDAY=TU", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU", d(2027, 1, 26), utc, false),
            ("RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE", d(2027, 1, 20), utc, false),
            ("RRULE:FREQ=WEEKLY;UNTIL=20270125;BYDAY=TU", d(2027, 1, 5), utc, true),
            ("RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE", d(2027, 1, 27), utc, true),
            (
                "RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU",
                d(2027, 1, 5),
                colombo,
                false,
            ),
        ];
        for (line, day, zone, all_day) in lines {
            let time = if all_day {
                DraftTime::AllDay { first: day, last: day }
            } else {
                timed(day, zone)
            };
            let read = Repeat::read(&json!([line]), day, (!all_day).then_some(zone));
            let Repeat::Simple(rule) = read else {
                panic!("{line} is not a rule the form shows: {read:?}")
            };
            assert_eq!(rule.to_rrule(&time), line);
        }
    }

    #[test]
    fn until_is_the_last_local_second_across_a_clock_change() {
        // London's clocks go back on 25 Oct 2026: the 24th ends in summer
        // time (UTC+1), the 25th in winter time (UTC).
        assert_eq!(last_second(d(2026, 10, 24), LONDON), "20261024T225959Z");
        assert_eq!(last_second(d(2026, 10, 25), LONDON), "20261025T235959Z");
    }

    #[test]
    fn what_is_written_reads_back() {
        let start = timed(d(2026, 10, 27), LONDON);
        let rules = [
            rule(Freq::Daily, On::Start),
            rule(Freq::Weekly, On::Start),
            rule(Freq::Weekly, On::Weekdays(vec![Weekday::Tue, Weekday::Thu])),
            rule(Freq::Weekly, On::Weekdays(vec![Weekday::Fri, Weekday::Mon])),
            rule(Freq::Monthly, On::Start),
            rule(Freq::Monthly, On::Nth),
            rule(Freq::Monthly, On::Last),
            rule(Freq::Yearly, On::Start),
            Rule { interval: 3, end: End::Until(d(2027, 3, 1)), ..rule(Freq::Weekly, On::Start) },
            Rule { end: End::Count(4), ..rule(Freq::Monthly, On::Nth) },
            Rule {
                interval: 2,
                end: End::Count(5),
                week_start: Some(Weekday::Sun),
                ..rule(Freq::Daily, On::Start)
            },
        ];
        for rule in rules {
            let line = rule.to_rrule(&start);
            let back = Repeat::read(&json!([line]), d(2026, 10, 27), Some(LONDON));
            assert_eq!(back, Repeat::Simple(rule), "{line}");
        }
    }

    #[test]
    fn lines_keep_what_is_not_the_rule() {
        let start = timed(d(2026, 10, 20), chrono_tz::UTC);
        let old = json!(["EXDATE;TZID=UTC:20261103T120000", "RRULE:FREQ=DAILY"]);
        let weekly = Repeat::Simple(rule(Freq::Weekly, On::Start));
        assert_eq!(
            weekly.lines(&start, &old),
            json!(["RRULE:FREQ=WEEKLY;BYDAY=TU", "EXDATE;TZID=UTC:20261103T120000"])
        );
        assert_eq!(Repeat::None.lines(&start, &old), json!(null));
        assert_eq!(Repeat::Other.lines(&start, &old), old);
    }
}
```

Add `pub mod rule;` to `crates/takt/src/lib.rs` after `pub mod model;`.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt --lib rule::`
Expected: does not compile, with "cannot find type `Repeat`" and similar.

- [ ] **Step 3: Write the model, the reader and the writer**

Insert above the `tests` module in `crates/takt/src/rule.rs`:

```rust
use std::collections::HashMap;

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, TimeDelta, TimeZone as _, Utc, Weekday};
use chrono_tz::Tz;
use serde_json::Value;

use crate::draft::{DraftTime, local_instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Freq {
    fn name(self) -> &'static str {
        match self {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        }
    }
}

/// Which days a rule falls on, relative to the event's start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    /// The start's weekday (weekly), day of the month (monthly) or date
    /// (yearly). Daily rules always have this.
    Start,
    /// Weekly on these days, in the order the rule lists them: the web
    /// writes its "Every weekday" preset alphabetically (`FR,MO,TH,TU,WE`)
    /// and its custom form in week order. No day twice.
    Weekdays(Vec<Weekday>),
    /// Monthly on the start's weekday, counted from the start of the month:
    /// "the third Tuesday".
    Nth,
    /// Monthly on the last such weekday of the month.
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Never,
    /// The last day an occurrence can start on.
    Until(NaiveDate),
    Count(u32),
}

/// A rule the web's own editor can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    /// Every `interval` days, weeks, months or years; at least 1.
    pub interval: u32,
    pub on: On,
    pub end: End,
    /// The `WKST` part, the day the week starts on. The web's custom form
    /// writes it on daily and weekly rules; its presets and its monthly
    /// rules have none (A1).
    pub week_start: Option<Weekday>,
}

/// Whether and how an event repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repeat {
    None,
    Simple(Rule),
    /// It repeats by a rule takt shows in words but cannot edit.
    Other,
}

const DAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "MO"),
    (Weekday::Tue, "TU"),
    (Weekday::Wed, "WE"),
    (Weekday::Thu, "TH"),
    (Weekday::Fri, "FR"),
    (Weekday::Sat, "SA"),
    (Weekday::Sun, "SU"),
];

fn day_code(day: Weekday) -> &'static str {
    DAYS.iter()
        .find(|(d, _)| *d == day)
        .map_or("MO", |(_, code)| code)
}

fn day_of(code: &str) -> Option<Weekday> {
    DAYS.iter()
        .find(|(_, c)| c.eq_ignore_ascii_case(code))
        .map(|(day, _)| *day)
}

/// The day an event starts on, in its own zone.
pub fn start_date(time: &DraftTime) -> NaiveDate {
    match time {
        DraftTime::AllDay { first, .. } => *first,
        DraftTime::Timed { start, .. } => start.date(),
    }
}

/// Which of its weekday in the month `date` is: 1 for the first.
pub fn nth_in_month(date: NaiveDate) -> u32 {
    (date.day() - 1) / 7 + 1
}

/// Whether `date` is the last of its weekday in the month.
pub fn is_last_in_month(date: NaiveDate) -> bool {
    (date + TimeDelta::days(7)).month() != date.month()
}

/// The last second of `day` in `zone`, in UTC, as an `UNTIL` value.
pub(crate) fn last_second(day: NaiveDate, zone: Tz) -> String {
    let end = day.and_hms_opt(23, 59, 59).unwrap_or_default();
    local_instant(end, zone)
        .with_timezone(&Utc)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// The upper-case name of a recurrence line: `RRULE`, `EXDATE`, ...
pub(crate) fn line_name(line: &str) -> String {
    line.split([':', ';'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
}

/// The day an `UNTIL` value falls on. A UTC value is read in `zone`.
fn until_date(until: &str, zone: Option<Tz>) -> Option<NaiveDate> {
    if let Some(utc) = until.strip_suffix(['Z', 'z']) {
        let at = Utc.from_utc_datetime(&NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?);
        return Some(match zone {
            Some(zone) => at.with_timezone(&zone).date_naive(),
            None => at.date_naive(),
        });
    }
    NaiveDateTime::parse_from_str(until, "%Y%m%dT%H%M%S")
        .map(|t| t.date())
        .or_else(|_| NaiveDate::parse_from_str(until, "%Y%m%d"))
        .ok()
}

const KNOWN_PARTS: [&str; 7] = [
    "FREQ",
    "INTERVAL",
    "BYDAY",
    "BYMONTHDAY",
    "COUNT",
    "UNTIL",
    "WKST",
];

fn read_rule(line: &str, anchor: NaiveDate, zone: Option<Tz>) -> Option<Rule> {
    let (_, value) = line.split_once(':')?;
    let mut parts: HashMap<String, &str> = HashMap::new();
    for piece in value.split(';').filter(|p| !p.trim().is_empty()) {
        let (key, value) = piece.split_once('=')?;
        let key = key.trim().to_ascii_uppercase();
        if !KNOWN_PARTS.contains(&key.as_str()) {
            return None;
        }
        parts.insert(key, value.trim());
    }
    let freq = match parts.get("FREQ")?.to_ascii_uppercase().as_str() {
        "DAILY" => Freq::Daily,
        "WEEKLY" => Freq::Weekly,
        "MONTHLY" => Freq::Monthly,
        "YEARLY" => Freq::Yearly,
        _ => return None,
    };
    let interval = match parts.get("INTERVAL") {
        Some(n) => n.parse::<u32>().ok().filter(|n| *n > 0)?,
        None => 1,
    };
    let end = match (parts.get("COUNT"), parts.get("UNTIL")) {
        (None, None) => End::Never,
        (Some(n), None) => End::Count(n.parse::<u32>().ok().filter(|n| *n > 0)?),
        (None, Some(until)) => End::Until(until_date(until, zone)?),
        (Some(_), Some(_)) => return None,
    };
    let week_start = match parts.get("WKST") {
        Some(code) => Some(day_of(code)?),
        None => None,
    };
    let (by_day, by_month_day) = (parts.get("BYDAY"), parts.get("BYMONTHDAY"));
    let on = match (freq, by_day, by_month_day) {
        (Freq::Daily | Freq::Yearly, None, None) => On::Start,
        (Freq::Weekly, None, None) => On::Start,
        (Freq::Weekly, Some(list), None) => {
            // The order is kept, so the line is written back as it was read.
            let days = list
                .split(',')
                .map(|code| day_of(code.trim()))
                .collect::<Option<Vec<_>>>()?;
            if (1..days.len()).any(|i| days[..i].contains(&days[i])) {
                return None;
            }
            if days == [anchor.weekday()] {
                On::Start
            } else {
                On::Weekdays(days)
            }
        }
        (Freq::Monthly, None, None) => On::Start,
        (Freq::Monthly, None, Some(day)) if day.parse::<u32>().ok()? == anchor.day() => On::Start,
        (Freq::Monthly, Some(token), None) => {
            let split = token.len().checked_sub(2)?;
            let (ordinal, day) = (token.get(..split)?, day_of(token.get(split..)?)?);
            if day != anchor.weekday() {
                return None;
            }
            match ordinal.trim_start_matches('+').parse::<i32>().ok()? {
                -1 if is_last_in_month(anchor) => On::Last,
                n if u32::try_from(n).ok() == Some(nth_in_month(anchor)) => On::Nth,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Rule {
        freq,
        interval,
        on,
        end,
        week_start,
    })
}

impl Repeat {
    /// Reads an event's `recurrence` lines. `anchor` is the day the rule
    /// placed the event on: an occurrence's original start, else its start.
    /// A UTC `UNTIL` is read as a day in `zone`.
    pub fn read(recurrence: &Value, anchor: NaiveDate, zone: Option<Tz>) -> Repeat {
        let lines: Vec<&str> = recurrence
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if lines.is_empty() {
            return Repeat::None;
        }
        let mut rules = lines.iter().filter(|line| line_name(line) == "RRULE");
        let (Some(rule), None) = (rules.next(), rules.next()) else {
            return Repeat::Other;
        };
        if lines
            .iter()
            .any(|line| matches!(line_name(line).as_str(), "RDATE" | "EXRULE"))
        {
            return Repeat::Other;
        }
        read_rule(rule, anchor, zone).map_or(Repeat::Other, Repeat::Simple)
    }

    /// The `recurrence` value for an event that starts at `time`. Lines of
    /// `old` other than the rule are kept; `null` clears the field.
    pub fn lines(&self, time: &DraftTime, old: &Value) -> Value {
        match self {
            Repeat::None => Value::Null,
            Repeat::Other => old.clone(),
            Repeat::Simple(rule) => {
                let kept = old
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|line| line.as_str().is_some_and(|l| line_name(l) != "RRULE"))
                    .cloned();
                Value::Array(
                    std::iter::once(Value::from(rule.to_rrule(time)))
                        .chain(kept)
                        .collect(),
                )
            }
        }
    }
}

impl Rule {
    /// The `RRULE` line for an event that starts at `time`, in the form the
    /// Google Calendar web UI writes (A1): `FREQ`, `WKST`, the end (`UNTIL`
    /// or `COUNT`), `INTERVAL`, `BYDAY`.
    pub fn to_rrule(&self, time: &DraftTime) -> String {
        let date = start_date(time);
        let mut parts = vec![format!("FREQ={}", self.freq.name())];
        if let Some(day) = self.week_start {
            parts.push(format!("WKST={}", day_code(day)));
        }
        match self.end {
            End::Never => {}
            End::Count(count) => parts.push(format!("COUNT={count}")),
            End::Until(day) => parts.push(format!(
                "UNTIL={}",
                match time {
                    DraftTime::AllDay { .. } => day.format("%Y%m%d").to_string(),
                    DraftTime::Timed { zone, .. } => last_second(day, *zone),
                }
            )),
        }
        if self.interval > 1 {
            parts.push(format!("INTERVAL={}", self.interval));
        }
        let today = day_code(date.weekday());
        match (self.freq, &self.on) {
            (Freq::Weekly, On::Weekdays(days)) => {
                let codes: Vec<&str> = days.iter().map(|day| day_code(*day)).collect();
                parts.push(format!("BYDAY={}", codes.join(",")));
            }
            (Freq::Weekly, _) => parts.push(format!("BYDAY={today}")),
            (Freq::Monthly, On::Nth) => {
                parts.push(format!("BYDAY={}{today}", nth_in_month(date)));
            }
            (Freq::Monthly, On::Last) => parts.push(format!("BYDAY=-1{today}")),
            _ => {}
        }
        format!("RRULE:{}", parts.join(";"))
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p takt --lib rule::`
Expected: 11 tests pass.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy -p takt --all-targets -- -D warnings && cargo fmt --all --check`
Expected: both succeed (run `cargo fmt --all` first if the second fails, then re-check).

```bash
git add crates/takt/src/rule.rs crates/takt/src/lib.rs
git commit -m "feat(takt): model repeat rules and read and write their RRULE text"
```

---

### Task 4: Presets, and ending a rule

**Files:**
- Modify: `crates/takt/src/rule.rs`

**Interfaces:**
- Consumes: Task 3's types, `line_name`, `last_second`; `takt_store::When`.
- Produces:
  - `pub fn presets(date: NaiveDate) -> Vec<(String, Rule)>`: label and rule, in menu order: Daily, Weekly on the start's weekday, Monthly on its nth weekday (and on the last when it is the month's last), Annually, Every weekday. No "monthly on day N" (A1, recorded); no `WKST` on any of them.
  - `pub fn shortened(lines: &[String], split: When, zone: Tz) -> Option<Vec<String>>`: the lines with the one rule ending before the occurrence that starts at `split`; `None` with several rules, an `RDATE` or an `EXRULE`. The end goes after `FREQ` and `WKST`, where the web writes it.
  - `pub fn count_of(lines: &[String]) -> Option<u32>`, `pub fn with_count(lines: &[String], count: u32) -> Vec<String>`
  - `pub fn moved_weekday(rule: &Rule, from: Weekday, to: Weekday) -> Rule`: a listed weekday is replaced in place, so the rest of `BYDAY` keeps its order.

- [ ] **Step 1: Write the failing tests**

Add inside `mod tests` in `crates/takt/src/rule.rs`:

```rust
    use chrono::{TimeZone as _, Utc};
    use takt_store::When;

    fn labels(date: NaiveDate) -> Vec<String> {
        presets(date).into_iter().map(|(label, _)| label).collect()
    }

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| (*l).to_owned()).collect()
    }

    fn at(y: i32, m: u32, day: u32, hour: u32) -> When {
        When::At(Utc.with_ymd_and_hms(y, m, day, hour, 0, 0).unwrap())
    }

    #[test]
    fn presets_follow_the_start_date() {
        // A1, recorded: the web offers no "monthly on day 20".
        assert_eq!(
            labels(d(2026, 10, 20)),
            [
                "Daily",
                "Weekly on Tue",
                "Monthly on the third Tue",
                "Annually on 20 Oct",
                "Every weekday (Mon to Fri)",
            ]
        );
        // The fourth Tuesday of October 2026 is also its last.
        assert_eq!(
            labels(d(2026, 10, 27))[2..4],
            ["Monthly on the fourth Tue", "Monthly on the last Tue"]
        );
    }

    #[test]
    fn the_presets_write_what_the_web_wrote() {
        // A1, recorded: the S12 events made from the web's menu on Tue
        // 2 Feb 2027, 09:00 UTC.
        let day = d(2027, 2, 2);
        let start = DraftTime::Timed {
            start: day.and_hms_opt(9, 0, 0).unwrap(),
            end: day.and_hms_opt(10, 0, 0).unwrap(),
            zone: chrono_tz::UTC,
        };
        let written: Vec<(String, String)> = presets(day)
            .into_iter()
            .map(|(label, rule)| (label, rule.to_rrule(&start)))
            .collect();
        let expected = [
            ("Daily", "RRULE:FREQ=DAILY"),
            ("Weekly on Tue", "RRULE:FREQ=WEEKLY;BYDAY=TU"),
            ("Monthly on the first Tue", "RRULE:FREQ=MONTHLY;BYDAY=1TU"),
            ("Annually on 2 Feb", "RRULE:FREQ=YEARLY"),
            ("Every weekday (Mon to Fri)", "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE"),
        ]
        .map(|(label, line)| (label.to_owned(), line.to_owned()));
        assert_eq!(written, expected);
    }

    #[test]
    fn a_fifth_weekday_offers_only_last() {
        // 29 Oct 2026 is the fifth Thursday.
        let offered = labels(d(2026, 10, 29));
        assert!(offered.contains(&"Monthly on the last Thu".to_owned()), "{offered:?}");
        assert!(!offered.iter().any(|l| l.contains("fifth")), "{offered:?}");
        // Day 31 reads back as the start's day.
        let start = timed(d(2026, 10, 31), chrono_tz::UTC);
        let line = rule(Freq::Monthly, On::Start).to_rrule(&start);
        assert_eq!(
            Repeat::read(&json!([line]), d(2026, 10, 31), None),
            Repeat::Simple(rule(Freq::Monthly, On::Start))
        );
    }

    #[test]
    fn every_preset_writes_a_rule_that_reads_back_as_itself() {
        let day = d(2026, 10, 27);
        let start = timed(day, chrono_tz::UTC);
        for (label, rule) in presets(day) {
            let line = rule.to_rrule(&start);
            assert_eq!(
                Repeat::read(&json!([line]), day, Some(chrono_tz::UTC)),
                Repeat::Simple(rule),
                "{label}"
            );
        }
    }

    #[test]
    fn a_rule_is_ended_the_day_before_the_split() {
        // A3 and A4, recorded (S04, S05, S07, S08, S09): split at the 26 Jan
        // 2027 occurrence, the old series ends at the last second of 25 Jan
        // in its zone, and its count goes.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU"]),
                at(2027, 1, 26, 12),
                chrono_tz::UTC
            ),
            Some(owned(&["RRULE:FREQ=WEEKLY;UNTIL=20270125T235959Z;BYDAY=TU"]))
        );
        // A3, recorded in Asia/Colombo (`fixtures/api`): 12:00 there is
        // 06:30 UTC, and 25 Jan ends there at 18:29:59 UTC.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU"]),
                When::At(Utc.with_ymd_and_hms(2027, 1, 26, 6, 30, 0).unwrap()),
                chrono_tz::Asia::Colombo
            ),
            Some(owned(&["RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU"]))
        );
        // 17:00 UTC on 10 Nov is 12:00 in New York; the 9th ends there at
        // 04:59:59 UTC on the 10th.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;BYDAY=TU"]),
                at(2026, 11, 10, 17),
                chrono_tz::America::New_York
            ),
            Some(owned(&["RRULE:FREQ=WEEKLY;UNTIL=20261110T045959Z;BYDAY=TU"]))
        );
        // A3, recorded (S10): all-day, the date. An earlier UNTIL is
        // replaced, other lines stay.
        assert_eq!(
            shortened(
                &owned(&["EXDATE;VALUE=DATE:20270119", "RRULE:FREQ=WEEKLY;UNTIL=20270301;BYDAY=TU"]),
                When::Date(d(2027, 1, 26)),
                chrono_tz::UTC
            ),
            Some(owned(&["EXDATE;VALUE=DATE:20270119", "RRULE:FREQ=WEEKLY;UNTIL=20270125;BYDAY=TU"]))
        );
        // A1: the end goes after `WKST`.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;WKST=SU;INTERVAL=2;BYDAY=MO,WE"]),
                at(2027, 1, 25, 9),
                chrono_tz::UTC
            ),
            Some(owned(&["RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270124T235959Z;INTERVAL=2;BYDAY=MO,WE"]))
        );
    }

    #[test]
    fn a_rule_the_form_cannot_show_can_still_be_ended() {
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR"]),
                When::Date(d(2026, 11, 10)),
                chrono_tz::UTC
            ),
            Some(owned(&["RRULE:FREQ=MONTHLY;UNTIL=20261109;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR"]))
        );
    }

    #[test]
    fn several_rules_or_extra_dates_cannot_be_ended() {
        let split = When::Date(d(2026, 11, 10));
        for lines in [
            owned(&["RRULE:FREQ=DAILY", "RRULE:FREQ=WEEKLY"]),
            owned(&["RRULE:FREQ=DAILY", "RDATE;VALUE=DATE:20261224"]),
            owned(&["EXDATE;VALUE=DATE:20261224"]),
            Vec::new(),
        ] {
            assert_eq!(shortened(&lines, split, chrono_tz::UTC), None, "{lines:?}");
        }
    }

    #[test]
    fn the_count_is_read_and_replaced() {
        let lines = owned(&["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU", "EXDATE;VALUE=DATE:20261103"]);
        assert_eq!(count_of(&lines), Some(10));
        assert_eq!(
            with_count(&lines, 7),
            owned(&["RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU", "EXDATE;VALUE=DATE:20261103"])
        );
        assert_eq!(count_of(&owned(&["RRULE:FREQ=WEEKLY"])), None);
        // The count goes where it was, after `WKST`.
        assert_eq!(
            with_count(&owned(&["RRULE:FREQ=DAILY;WKST=SU;COUNT=5"]), 3),
            owned(&["RRULE:FREQ=DAILY;WKST=SU;COUNT=3"])
        );
    }

    #[test]
    fn a_listed_weekday_moves_with_the_event() {
        use Weekday::{Fri, Mon, Sat, Thu, Tue, Wed};
        let days = |list: &[Weekday]| rule(Freq::Weekly, On::Weekdays(list.to_vec()));
        // A9: the weekday the event was on is replaced, in place, by the one
        // it moved to.
        assert_eq!(moved_weekday(&days(&[Mon, Wed]), Mon, Tue), days(&[Tue, Wed]));
        assert_eq!(moved_weekday(&days(&[Wed, Mon]), Mon, Tue), days(&[Wed, Tue]));
        assert_eq!(moved_weekday(&days(&[Mon, Wed]), Mon, Wed), days(&[Wed]));
        assert_eq!(
            moved_weekday(&days(&[Fri, Mon, Thu, Tue, Wed]), Tue, Sat),
            days(&[Fri, Mon, Thu, Sat, Wed])
        );
        // A rule that follows the start needs no change.
        let weekly = rule(Freq::Weekly, On::Start);
        assert_eq!(moved_weekday(&weekly, Mon, Tue), weekly);
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt --lib rule::`
Expected: does not compile: `presets`, `shortened`, `count_of`, `with_count` and `moved_weekday` are not found.

- [ ] **Step 3: Implement**

Add `use takt_store::When;` to the imports of `crates/takt/src/rule.rs`, and add below `impl Rule`:

```rust
/// The repeat choices the web offers for an event starting on `date`, with
/// their labels, in menu order (A1, recorded). There is no "monthly on day
/// N"; the custom form has it.
pub fn presets(date: NaiveDate) -> Vec<(String, Rule)> {
    let rule = |freq, on| Rule {
        freq,
        interval: 1,
        on,
        end: End::Never,
        week_start: None,
    };
    let day = date.weekday();
    let mut list = vec![
        ("Daily".to_owned(), rule(Freq::Daily, On::Start)),
        (format!("Weekly on {day}"), rule(Freq::Weekly, On::Start)),
    ];
    const ORDINALS: [&str; 4] = ["first", "second", "third", "fourth"];
    if let Some(ordinal) = ORDINALS.get(nth_in_month(date) as usize - 1) {
        list.push((
            format!("Monthly on the {ordinal} {day}"),
            rule(Freq::Monthly, On::Nth),
        ));
    }
    if is_last_in_month(date) {
        list.push((
            format!("Monthly on the last {day}"),
            rule(Freq::Monthly, On::Last),
        ));
    }
    list.push((
        format!("Annually on {}", date.format("%-d %b")),
        rule(Freq::Yearly, On::Start),
    ));
    // The web writes these days in alphabetical order (A1, recorded).
    list.push((
        "Every weekday (Mon to Fri)".to_owned(),
        rule(
            Freq::Weekly,
            On::Weekdays(vec![
                Weekday::Fri,
                Weekday::Mon,
                Weekday::Thu,
                Weekday::Tue,
                Weekday::Wed,
            ]),
        ),
    ));
    list
}

/// The index of the one `RRULE` line. `None` with no rule, several, an
/// `RDATE` or an `EXRULE`: such a series cannot be ended by editing a line.
fn only_rule(lines: &[String]) -> Option<usize> {
    let mut rules = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line_name(line) == "RRULE");
    let (Some((index, _)), None) = (rules.next(), rules.next()) else {
        return None;
    };
    let extra = lines
        .iter()
        .any(|line| matches!(line_name(line).as_str(), "RDATE" | "EXRULE"));
    (!extra).then_some(index)
}

/// The parts of a rule line after `RRULE:`, without those named in `drop`.
fn parts_without<'a>(line: &'a str, drop: &[&str]) -> Vec<&'a str> {
    line.split_once(':')
        .map_or("", |(_, value)| value)
        .split(';')
        .filter(|part| !part.trim().is_empty())
        .filter(|part| {
            let key = part.split('=').next().unwrap_or_default().trim();
            !drop.iter().any(|name| key.eq_ignore_ascii_case(name))
        })
        .collect()
}

/// Puts `part` after `FREQ` and `WKST`, where the web writes the end of a
/// rule (A1).
fn with_end(mut parts: Vec<&str>, part: &str) -> String {
    let after = parts
        .iter()
        .rposition(|p| {
            let key = p.split('=').next().unwrap_or_default().trim();
            key.eq_ignore_ascii_case("FREQ") || key.eq_ignore_ascii_case("WKST")
        })
        .map_or(parts.len(), |index| index + 1);
    parts.insert(after, part);
    format!("RRULE:{}", parts.join(";"))
}

/// The lines with the rule ending before the occurrence that starts at
/// `split`: on the last second of the day before in `zone`, or on the day
/// before for an all-day series. A `COUNT` is replaced by the `UNTIL`.
pub fn shortened(lines: &[String], split: When, zone: Tz) -> Option<Vec<String>> {
    let index = only_rule(lines)?;
    let until = match split {
        When::Date(day) => (day - TimeDelta::days(1)).format("%Y%m%d").to_string(),
        When::At(at) => last_second(
            at.with_timezone(&zone).date_naive() - TimeDelta::days(1),
            zone,
        ),
    };
    let mut out = lines.to_vec();
    out[index] = with_end(
        parts_without(&lines[index], &["COUNT", "UNTIL"]),
        &format!("UNTIL={until}"),
    );
    Some(out)
}

/// The rule's `COUNT`, if it ends after a number of occurrences.
pub fn count_of(lines: &[String]) -> Option<u32> {
    let rule = &lines[only_rule(lines)?];
    rule.split_once(':')?.1.split(';').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("COUNT")
            .then(|| value.trim().parse().ok())?
    })
}

/// The lines with the rule's `COUNT` set to `count`.
pub fn with_count(lines: &[String], count: u32) -> Vec<String> {
    let Some(index) = only_rule(lines) else {
        return lines.to_vec();
    };
    let mut out = lines.to_vec();
    out[index] = with_end(
        parts_without(&lines[index], &["COUNT", "UNTIL"]),
        &format!("COUNT={count}"),
    );
    out
}

/// The rule after its event moved from one weekday to another: a listed
/// weekday goes along, in its place in the list (A9). Rules that follow the
/// start need no change.
pub fn moved_weekday(rule: &Rule, from: Weekday, to: Weekday) -> Rule {
    let mut rule = rule.clone();
    if let On::Weekdays(days) = &mut rule.on
        && from != to
        && days.contains(&from)
    {
        let mut moved = Vec::with_capacity(days.len());
        for day in days.iter().map(|day| if *day == from { to } else { *day }) {
            if !moved.contains(&day) {
                moved.push(day);
            }
        }
        *days = moved;
    }
    rule
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p takt --lib rule::`
Expected: 20 tests pass.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy -p takt --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/rule.rs
git commit -m "feat(takt): offer the web's repeat presets and end a rule before an occurrence"
```

---

### Task 5: The draft carries the rule

**Files:**
- Modify: `crates/takt/src/draft.rs` (struct at 254–267, `new` at 293, `from_raw` at 310, `patch` at 520, `insert_body` at 586, `occurrence_raw` at 685, the test at 1188–1198)
- Modify: `crates/takt/src/ui/editor.rs:608` (the `EventDraft { ... }` literal in `read`)
- Modify: `crates/takt/src/ui/editing.rs:1347` (one assertion)
- Modify: `crates/takt/examples/demo.rs:197-212` (use the shared `merge_patch`)

**Interfaces:**
- Consumes: `crate::rule::{Repeat, start_date}`.
- Produces:
  - `EventDraft.repeat: Repeat`, read by `from_raw`, `Repeat::None` in `EventDraft::new`.
  - `EventDraft::patch` emits `recurrence` (and `start`/`end` with a zone when a rule is added to an event without one). It never emits `recurrence` for an occurrence, which is any JSON with `originalStartTime`.
  - `EventDraft::insert_body` emits `recurrence` for `Repeat::Simple`.
  - `EventDraft::sides(&self) -> (Value, Value)`: start and end as an insert body takes them.
  - `pub fn merge_patch(target: &mut Value, patch: &Value)`: JSON merge patch.
  - `occurrence_raw` now keeps the series' `recurrence` and adds `originalStartTime`.
  - `pub fn exception_raw(row: &Value, series: &Value) -> Value`: a changed occurrence's own row with the series' `recurrence`, so the editor can show the rule.

- [ ] **Step 1: Write the failing tests**

Add inside `mod tests` in `crates/takt/src/draft.rs`:

```rust
    use crate::rule::{End, Freq, On, Repeat, Rule};

    fn weekly() -> Repeat {
        Repeat::Simple(Rule {
            freq: Freq::Weekly,
            interval: 1,
            on: On::Start,
            end: End::Never,
            week_start: None,
        })
    }

    /// Lunch on Tue 20 Oct 2026, 12:00 to 13:00 UTC, weekly.
    fn weekly_lunch() -> Value {
        json!({
            "id": "s", "etag": "\"1\"", "summary": "Lunch",
            "start": {"dateTime": "2026-10-20T12:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-20T13:00:00Z", "timeZone": "UTC"},
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]
        })
    }

    #[test]
    fn the_rule_is_read_and_an_untouched_series_gives_no_patch() {
        let raw = weekly_lunch();
        let draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        assert_eq!(draft.repeat, weekly());
        assert_eq!(draft.patch(&raw, chrono_tz::UTC, "r"), json!({}));
        assert_eq!(EventDraft::new(draft.time).repeat, Repeat::None);
    }

    #[test]
    fn a_rule_the_web_wrote_is_left_alone_when_untouched() {
        // A1, recorded: `S12 custom until`.
        let raw = json!({
            "id": "c", "etag": "\"1\"", "summary": "Review",
            "start": {"dateTime": "2027-02-02T09:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2027-02-02T10:00:00Z", "timeZone": "UTC"},
            "recurrence": ["RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE"]
        });
        let mut draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        assert_eq!(draft.patch(&raw, chrono_tz::UTC, "r"), json!({}));
        // A title change does not rewrite the rule either.
        draft.summary = "Design review".into();
        assert_eq!(
            draft.patch(&raw, chrono_tz::UTC, "r"),
            json!({"summary": "Design review"})
        );
    }

    #[test]
    fn a_rule_added_to_a_single_event_is_sent_with_a_zone() {
        let raw = json!({
            "id": "e", "summary": "Lunch",
            "start": {"dateTime": "2026-10-20T12:00:00Z"},
            "end": {"dateTime": "2026-10-20T13:00:00Z"}
        });
        let mut draft = EventDraft::from_raw(&raw, LONDON).unwrap();
        draft.repeat = weekly();
        let patch = draft.patch(&raw, LONDON, "r");
        assert_eq!(patch["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]));
        // Google requires a zone on a repeating event.
        assert_eq!(patch["start"]["timeZone"], "Europe/London");
        assert_eq!(patch["end"]["timeZone"], "Europe/London");
    }

    #[test]
    fn a_rule_removed_is_sent_as_null() {
        let raw = weekly_lunch();
        let mut draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        draft.repeat = Repeat::None;
        assert_eq!(draft.patch(&raw, chrono_tz::UTC, "r"), json!({"recurrence": null}));
    }

    #[test]
    fn the_rule_follows_a_series_moved_to_another_weekday() {
        let raw = weekly_lunch();
        let mut draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        let DraftTime::Timed { start, end, zone } = draft.time else { panic!() };
        draft.time = DraftTime::Timed {
            start: start + TimeDelta::days(1),
            end: end + TimeDelta::days(1),
            zone,
        };
        let patch = draft.patch(&raw, chrono_tz::UTC, "r");
        // A9: moved from its own first day, the series takes the new weekday.
        assert_eq!(patch["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=WE"]));
        assert_eq!(patch["start"]["dateTime"], "2026-10-21T12:00:00Z");
    }

    #[test]
    fn a_new_repeating_event_carries_its_rule() {
        let series = EventDraft::from_raw(&weekly_lunch(), chrono_tz::UTC).unwrap();
        let mut draft = EventDraft::new(series.time);
        draft.repeat = weekly();
        let body = draft.insert_body("r");
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]));
        assert!(EventDraft::new(series.time).insert_body("r").get("recurrence").is_none());
    }

    #[test]
    fn an_occurrence_shows_the_rule_but_never_sends_one() {
        let series = weekly_lunch();
        let start = When::At(Utc.with_ymd_and_hms(2026, 10, 27, 12, 0, 0).unwrap());
        let end = When::At(Utc.with_ymd_and_hms(2026, 10, 27, 13, 0, 0).unwrap());
        let raw = occurrence_raw(&series, "s_20261027T120000Z", start, end);
        assert_eq!(raw["recurrence"], series["recurrence"]);
        assert_eq!(raw["originalStartTime"], raw["start"]);
        assert!(raw.get("etag").is_none());

        let mut draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        assert_eq!(draft.repeat, weekly());
        // Moved to Wednesday: the rule's text would differ, but an
        // occurrence takes no rule.
        let DraftTime::Timed { start, end, zone } = draft.time else { panic!() };
        draft.time = DraftTime::Timed {
            start: start + TimeDelta::days(1),
            end: end + TimeDelta::days(1),
            zone,
        };
        draft.repeat = Repeat::None;
        let patch = draft.patch(&raw, chrono_tz::UTC, "r");
        assert!(patch.get("recurrence").is_none(), "{patch}");
        assert!(patch.get("start").is_some());
    }

    #[test]
    fn a_changed_occurrence_reads_the_series_rule_from_its_original_day() {
        // The 27 Oct occurrence, moved to Wednesday the 28th.
        let row = json!({
            "id": "s_20261027T120000Z", "etag": "\"5\"", "recurringEventId": "s",
            "summary": "Lunch out",
            "originalStartTime": {"dateTime": "2026-10-27T12:00:00Z", "timeZone": "UTC"},
            "start": {"dateTime": "2026-10-28T12:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-28T13:00:00Z", "timeZone": "UTC"}
        });
        let raw = exception_raw(&row, &weekly_lunch());
        assert_eq!(raw["etag"], "\"5\"");
        let draft = EventDraft::from_raw(&raw, chrono_tz::UTC).unwrap();
        // BYDAY=TU is the original day's weekday, so the rule follows the start.
        assert_eq!(draft.repeat, weekly());
        assert_eq!(draft.patch(&raw, chrono_tz::UTC, "r"), json!({}));
    }

    #[test]
    fn merge_patch_removes_nulls_and_merges_objects() {
        let mut target = json!({"a": 1, "b": {"x": 1, "y": 2}, "c": [1]});
        merge_patch(&mut target, &json!({"a": null, "b": {"y": null, "z": 3}, "c": [2]}));
        assert_eq!(target, json!({"b": {"x": 1, "z": 3}, "c": [2]}));
    }

    #[test]
    fn sides_are_what_an_insert_takes() {
        let draft = EventDraft::from_raw(&weekly_lunch(), chrono_tz::UTC).unwrap();
        let (start, end) = draft.sides();
        assert_eq!(start, json!({"dateTime": "2026-10-20T12:00:00Z", "timeZone": "UTC"}));
        assert_eq!(end, json!({"dateTime": "2026-10-20T13:00:00Z", "timeZone": "UTC"}));
    }
```

If the test module does not already import them, add `use chrono::{TimeDelta, TimeZone as _, Utc};` and `use takt_store::When;` to its `use` lines.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt --lib draft::`
Expected: does not compile: `EventDraft` has no field `repeat`; `exception_raw`, `merge_patch` and `sides` are not found.

- [ ] **Step 3: Add the field and read it**

In `crates/takt/src/draft.rs`:

Add the import `use crate::rule::{Repeat, start_date};`.

Add to `struct EventDraft`, after `pub kind: Kind,`:

```rust
    /// Whether and how the event repeats.
    pub repeat: Repeat,
```

In `EventDraft::new`, add `repeat: Repeat::None,` after `kind: Kind::Event,`.

Add above `impl EventDraft`:

```rust
/// The day the rule placed an event on: an occurrence's original start in
/// the event's zone, else its own start.
fn anchor_of(raw: &Value, time: &DraftTime) -> chrono::NaiveDate {
    let original = &raw["originalStartTime"];
    if let Some(day) = parse_day(&original["date"]) {
        return day;
    }
    match (parse_instant(&original["dateTime"]), time) {
        (Some(at), DraftTime::Timed { zone, .. }) => at.with_timezone(zone).date_naive(),
        _ => start_date(time),
    }
}
```

In `from_raw`, before the final `Some(EventDraft {`, add:

```rust
        let rule_zone = match time {
            DraftTime::Timed { zone, .. } => Some(zone),
            DraftTime::AllDay { .. } => None,
        };
        let repeat = Repeat::read(&raw["recurrence"], anchor_of(raw, &time), rule_zone);
```

and add `repeat,` after `kind,` in that literal.

- [ ] **Step 4: Emit the rule from `patch` and `insert_body`**

In `patch`, after the `if self.time != before.time { ... }` block and before `if self.color_id != before.color_id`, insert:

```rust
        // An occurrence takes no rule of its own; its series does.
        let occurrence = original["originalStartTime"].is_object();
        let rule_text = |draft: &EventDraft| match &draft.repeat {
            Repeat::Simple(rule) => Some(rule.to_rrule(&draft.time)),
            _ => None,
        };
        if !occurrence && (self.repeat != before.repeat || rule_text(self) != rule_text(&before)) {
            patch.insert(
                "recurrence".into(),
                self.repeat.lines(&self.time, &original["recurrence"]),
            );
            // Google requires a zone on a repeating event.
            if self.repeat != Repeat::None
                && !self.time.is_all_day()
                && !original["start"]["timeZone"].is_string()
            {
                patch.insert("start".into(), self.start_json());
                patch.insert("end".into(), self.end_json(None));
            }
        }
```

The second condition, comparing the written text, is what rewrites `BYDAY` when a series whose rule follows its start moves to another weekday.

In `insert_body`, after the `if self.meet == Meet::Add { ... }` block, insert:

```rust
        if let Repeat::Simple(rule) = &self.repeat {
            body.insert("recurrence".into(), json!([rule.to_rrule(&self.time)]));
        }
```

Add to `impl EventDraft`, after `insert_body`:

```rust
    /// The start and end as an insert body takes them.
    pub fn sides(&self) -> (Value, Value) {
        (
            without_nulls(self.start_json()),
            without_nulls(self.end_json(None)),
        )
    }
```

- [ ] **Step 5: `merge_patch`, `occurrence_raw`, `exception_raw`**

Add below `without_nulls`:

```rust
/// JSON merge patch: `null` removes a member, objects merge, the rest replace.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let (Some(target_map), Some(patch_map)) = (target.as_object_mut(), patch.as_object()) else {
        *target = patch.clone();
        return;
    };
    for (key, value) in patch_map {
        if value.is_null() {
            target_map.remove(key);
        } else if value.is_object() && target_map.get(key).is_some_and(Value::is_object) {
            merge_patch(&mut target_map[key], value);
        } else {
            target_map.insert(key.clone(), value.clone());
        }
    }
}
```

In `occurrence_raw`, replace the doc comment's first sentence and the tail of the function (from `raw["id"] = instance_id.into();` to the end) with:

```rust
    raw["originalStartTime"] = raw["start"].clone();
    raw["id"] = instance_id.into();
    if let Some(fields) = raw.as_object_mut() {
        fields.remove("etag");
    }
    raw
}

/// A changed occurrence's own row with its series' rule, so that an edit of
/// it can show the rule and be applied to the series.
pub fn exception_raw(row: &Value, series: &Value) -> Value {
    let mut raw = row.clone();
    if series["recurrence"].is_array() {
        raw["recurrence"] = series["recurrence"].clone();
    }
    raw
}
```

and make the doc comment of `occurrence_raw` read:

```rust
/// One occurrence of a series as if it were an event of its own: the series'
/// JSON with this occurrence's times and `originalStartTime`. The rule stays,
/// so the editor can show it; a patch against this JSON never carries one.
/// Edits are compared with it, and the patch goes to the instance ID.
```

- [ ] **Step 6: Fix what the new field and the kept rule break**

- `crates/takt/src/draft.rs`, the existing occurrence test near line 1198: replace `assert!(raw.get("recurrence").is_none() && raw.get("etag").is_none());` with `assert!(raw.get("recurrence").is_some() && raw.get("etag").is_none());`.
- `crates/takt/src/ui/editing.rs:1347`: replace `assert!(existing.original.get("recurrence").is_none());` with `assert!(existing.original["originalStartTime"].is_object());`.
- `crates/takt/src/ui/editor.rs`, in `read`, add `repeat: self.initial.repeat.clone(),` after `kind: self.kind(cx),` (the editor has no Repeats field until Task 10; it keeps what it opened with).
- `crates/takt/examples/demo.rs`: delete the local `fn merge` (lines 197–212), add `use takt::draft::merge_patch;` and replace the call `merge(&mut raw, patch);` with `merge_patch(&mut raw, patch);`.

- [ ] **Step 7: Run everything**

Run: `cargo test --workspace`
Expected: all pass, including the ten new `draft::` tests. A failure in an existing `draft::` or `editing_tests` test that compares a whole `EventDraft` means a literal is missing `repeat`; add `repeat: Repeat::None` there.

- [ ] **Step 8: Lint and commit**

Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/draft.rs crates/takt/src/ui/editor.rs crates/takt/src/ui/editing.rs crates/takt/examples/demo.rs
git commit -m "feat(takt): carry the repeat rule in the draft and its patches"
```

---

### Task 6: From a draft and a scope to one write

**Files:**
- Create: `crates/takt/src/series.rs`
- Modify: `crates/takt/src/lib.rs` (add `pub mod series;` after `pub mod rule;`)
- Modify: `crates/takt/Cargo.toml` (add `takt-recur.workspace = true` under `[dependencies]`, after `takt-google.workspace = true`)
- Modify: `crates/takt-sync/src/messages.rs` (add the `Split` variant and `Recreate`; Task 8 makes sync run them)
- Modify: `crates/takt-sync/src/lib.rs` (export `Recreate`)
- Modify: `crates/takt-sync/src/engine.rs` (one placeholder arm so the workspace compiles; Task 8 replaces it)
- Modify: `crates/takt/examples/demo.rs` (one arm so the example compiles; Task 12 replaces it)

**Interfaces:**
- Consumes: `EventDraft::{from_raw, patch, sides}`, `base_of`, `merge_patch`, `occurrence_raw`, `rule::{Repeat, End, shortened, count_of, with_count, moved_weekday, start_date}`, `takt_recur::{Master, Range, expand, instance_id}`.
- Produces:
  - `WriteOp::Split { series_id: String, etag: Option<String>, shorten: Value, body: Value, recreate: Vec<Recreate> }` and `pub enum Recreate { Patch { id: String, patch: Value }, Delete { id: String } }` in `takt-sync`
  - `pub enum Scope { This, Following, All }`
  - `pub struct SeriesOf { pub id: String, pub raw: Value, pub original_start: When, pub exceptions: Vec<Value> }`: the series an occurrence belongs to, where the rule placed that occurrence, and the series' rows of occurrences changed or deleted on their own, as the cache held them (Task 9 reads them).
  - `pub struct Occurrence<'a> { pub id: &'a str, pub etag: Option<&'a str>, pub raw: &'a Value }`
  - `pub struct Facts { pub time_changed: bool, pub day_changed: bool, pub rule_changed: bool, pub no_repeat: bool, pub calendar_changed: bool, pub reply: bool }` with `Default`
  - `pub struct Edit<'a> { pub series: &'a SeriesOf, pub occurrence: Occurrence<'a>, pub draft: &'a EventDraft, pub display: Tz, pub request_id: &'a str, pub new_id: &'a str, pub move_to: Option<String> }`
  - `pub fn facts(occurrence: &Value, draft: &EventDraft, display: Tz) -> Facts`
  - `pub fn scopes(series: &SeriesOf, facts: Facts) -> Vec<Scope>`
  - `pub fn note(facts: Facts, offered: &[Scope]) -> Option<&'static str>`
  - `pub fn write(scope: Scope, edit: &Edit) -> Result<Option<WriteOp>, String>`: `None` when there is nothing to send.
  - `pub fn end_before(series: &SeriesOf, display: Tz) -> Option<WriteOp>` (delete this and following)
  - `pub fn delete_all(series: &SeriesOf) -> WriteOp`
  - `pub fn when_of(side: &Value) -> Option<When>`, `pub fn is_guest_copy(raw: &Value) -> bool`

What `write` gives for each edit, from the spec's §3 and the recordings. "Google" means Google does it by itself when the write arrives (`crates/takt/tests/fixtures/api/README.md`); takt sends nothing for it.

| Edit | Scope | Write | Changed occurrences |
|---|---|---|---|
| fields | All | `Update` of the series | Google gives them the new fields (A6) |
| time of day | All | `Update`: the series' start shifted by the same amount | Google resets them (A7) |
| day, from the first occurrence | All | `Update`: the shift, with the weekday replaced in `BYDAY` | Google resets them (A7) |
| day, from a later occurrence | All | `Split` at that occurrence: the old `COUNT` whole, the new weekday in `BYDAY` (A9) | Google resets those after the split (A8) |
| rule | All | `Update` of `recurrence` | Google keeps them (A7) |
| "Does not repeat" | All | `Update` with `recurrence: null` and the occurrence's times (A10) | Google resets them (A10) |
| fields only | Following | `Split` with the remaining `COUNT` (A4) | Google drops those after the split; `recreate` makes them again (A8) |
| time of day | Following | `Split` with the remaining `COUNT` (A4) | Google resets those after the split (A8) |
| day | Following | `Split` with the old `COUNT` whole (A4) | Google resets those after the split (A8) |
| rule | Following | `Split` with the rule as entered (A4) | Google resets those after the split (A8) |

- [ ] **Step 1: Add the `Split` variant and `Recreate` so the types exist**

In `crates/takt-sync/src/messages.rs`, add to `enum WriteOp` after the `Delete` variant:

```rust
    /// "This and following", and "all events" from a later occurrence moved
    /// to another day: a new series from one occurrence on, and the old
    /// series ended before it. Several calls to Google; see the engine.
    Split {
        series_id: String,
        /// The old series' etag when the edit started.
        etag: Option<String>,
        /// The old series' new `recurrence`, as `events.patch` takes it.
        shorten: Value,
        /// The new series for `events.insert`, with an `id` the sender chose,
        /// so that sending the same request again finds what the first
        /// attempt made.
        body: Value,
        /// Occurrences changed on their own to make again on the new series,
        /// in order. Empty unless the split changes neither time, day nor
        /// rule.
        recreate: Vec<Recreate>,
    },
```

and below `enum WriteOp`:

```rust
/// One occurrence a split makes again on its new series. Sending it twice
/// leaves the same result.
#[derive(Debug, Clone, PartialEq)]
pub enum Recreate {
    /// Patch the new series' instance `id` with `patch`.
    Patch { id: String, patch: Value },
    /// Delete the new series' instance `id`.
    Delete { id: String },
}
```

In `crates/takt-sync/src/lib.rs`, add `Recreate` to the `pub use messages::{...}` list, after `InstanceOf`.

In `crates/takt-sync/src/engine.rs`, add to the `match &request.op` in `write`, after the `Delete` arm:

```rust
            WriteOp::Split { .. } => Err(WriteError::Rejected(
                "splitting a series is not built yet".into(),
            )),
```

In `crates/takt/examples/demo.rs`, add to the `match &request.op` in `apply`, after the `Delete` arm:

```rust
        WriteOp::Split { .. } => Err("the demo cannot split a series yet".into()),
```

Run: `cargo build --workspace --all-targets`
Expected: builds.

- [ ] **Step 2: Write the failing tests**

Create `crates/takt/src/series.rs`:

```rust
//! One edit of a repeating event, applied to this occurrence, to it and the
//! following ones, or to the whole series. Pure: no GPUI types.

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _, Utc, Weekday};
    use serde_json::{Value, json};
    use takt_store::When;
    use takt_sync::{Recreate, WriteOp};

    use super::*;
    use crate::draft::{DraftTime, EventDraft, exception_raw, occurrence_raw};
    use crate::rule::{End, Freq, On, Repeat, Rule};

    const UTC: chrono_tz::Tz = chrono_tz::UTC;
    const RULE: &str = "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU";

    /// Lunch, Tuesdays 12:00 to 13:00 UTC, ten times from 6 Oct 2026.
    fn lunch() -> Value {
        json!({
            "id": "s", "etag": "\"1\"", "iCalUID": "s@google.com", "summary": "Lunch",
            "organizer": {"email": "me@example.com", "self": true},
            "start": {"dateTime": "2026-10-06T12:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-06T13:00:00Z", "timeZone": "UTC"},
            "recurrence": [RULE]
        })
    }

    /// The start of the `n`th occurrence, counting from 1.
    fn start_of(n: i64) -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 6, 12, 0, 0).unwrap() + TimeDelta::weeks(n - 1)
    }

    /// The `n`th occurrence of `raw` as the editor sees it. The series has
    /// no occurrences changed on their own.
    fn nth(raw: &Value, n: i64) -> (SeriesOf, String, Value) {
        let start = When::At(start_of(n));
        let end = When::At(start_of(n) + TimeDelta::hours(1));
        let id = takt_recur::instance_id("s", &start);
        let series = SeriesOf {
            id: "s".into(),
            raw: raw.clone(),
            original_start: start,
            exceptions: Vec::new(),
        };
        let occurrence = occurrence_raw(raw, &id, start, end);
        (series, id, occurrence)
    }

    /// Lunch's own row for its `n`th occurrence, as Google keeps one once the
    /// occurrence is changed on its own; `change` makes the change.
    fn exception(n: i64, change: impl FnOnce(&mut Value)) -> Value {
        let start = When::At(start_of(n));
        let end = When::At(start_of(n) + TimeDelta::hours(1));
        let mut row = occurrence_raw(&lunch(), &takt_recur::instance_id("s", &start), start, end);
        row["recurringEventId"] = "s".into();
        row["etag"] = "\"9\"".into();
        if let Some(fields) = row.as_object_mut() {
            fields.remove("recurrence");
        }
        change(&mut row);
        row
    }

    /// The recording's seed (`fixtures/web/README.md`): the 6th occurrence
    /// moved an hour later, the 7th deleted, the 8th retitled. And the 2nd
    /// retitled, which a split at the 4th leaves with the old series.
    fn changed_rows() -> Vec<Value> {
        vec![
            exception(2, |row| row["summary"] = "Lunch (2nd)".into()),
            exception(6, |row| {
                row["start"]["dateTime"] = "2026-11-10T13:00:00Z".into();
                row["end"]["dateTime"] = "2026-11-10T14:00:00Z".into();
            }),
            exception(7, |row| row["status"] = "cancelled".into()),
            exception(8, |row| row["summary"] = "Lunch (8th)".into()),
        ]
    }

    fn draft_of(occurrence: &Value) -> EventDraft {
        EventDraft::from_raw(occurrence, UTC).unwrap()
    }

    fn later(draft: &mut EventDraft, by: TimeDelta) {
        let DraftTime::Timed { start, end, zone } = draft.time else {
            panic!("a timed event")
        };
        draft.time = DraftTime::Timed {
            start: start + by,
            end: end + by,
            zone,
        };
    }

    fn edit<'a>(
        series: &'a SeriesOf,
        id: &'a str,
        occurrence: &'a Value,
        draft: &'a EventDraft,
    ) -> Edit<'a> {
        Edit {
            series,
            occurrence: Occurrence {
                id,
                etag: None,
                raw: occurrence,
            },
            draft,
            display: UTC,
            request_id: "r",
            new_id: "new1",
            move_to: None,
        }
    }

    fn run(
        scope: Scope,
        series: &SeriesOf,
        id: &str,
        occurrence: &Value,
        draft: &EventDraft,
    ) -> Option<WriteOp> {
        write(scope, &edit(series, id, occurrence, draft)).unwrap()
    }

    fn update(op: Option<WriteOp>) -> (String, Option<String>, Value, Value) {
        match op {
            Some(WriteOp::Update {
                event_id,
                etag,
                patch,
                base,
                move_to: None,
            }) => (event_id, etag, patch, base),
            other => panic!("expected an update, got {other:?}"),
        }
    }

    fn split(op: Option<WriteOp>) -> (Value, Value, Vec<Recreate>) {
        match op {
            Some(WriteOp::Split {
                series_id,
                etag,
                shorten,
                body,
                recreate,
            }) => {
                assert_eq!((series_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
                (shorten, body, recreate)
            }
            other => panic!("expected a split, got {other:?}"),
        }
    }

    #[test]
    fn the_scopes_offered_depend_on_the_change() {
        use Scope::{All, Following, This};
        let (fourth, ..) = nth(&lunch(), 4);
        let offered = |facts: Facts| scopes(&fourth, facts);
        assert_eq!(offered(Facts::default()), [This, Following, All]);
        assert_eq!(
            offered(Facts { rule_changed: true, ..Facts::default() }),
            [Following, All]
        );
        assert_eq!(
            offered(Facts { calendar_changed: true, ..Facts::default() }),
            [All]
        );
        assert_eq!(offered(Facts { reply: true, ..Facts::default() }), [This, All]);
        let moved = Facts {
            time_changed: true,
            day_changed: true,
            ..Facts::default()
        };
        assert_eq!(offered(moved), [This, Following, All]);

        let (first, ..) = nth(&lunch(), 1);
        assert_eq!(scopes(&first, Facts::default()), [This, All]);
        assert_eq!(scopes(&first, moved), [This, All]);

        let mut extra = lunch();
        extra["recurrence"] = json!([RULE, "RDATE;VALUE=DATE:20261224"]);
        assert_eq!(scopes(&nth(&extra, 4).0, Facts::default()), [This, All]);
        // "All events" from a later occurrence moved to another day is a
        // split (A9), which needs a rule that can be ended...
        assert_eq!(scopes(&nth(&extra, 4).0, moved), [This]);

        let mut invited = lunch();
        invited["organizer"] = json!({"email": "sam@example.com"});
        invited["attendees"] = json!([{"email": "me@example.com", "self": true}]);
        assert_eq!(scopes(&nth(&invited, 4).0, Facts::default()), [This, All]);
        // ... and the account to organize the event.
        assert_eq!(scopes(&nth(&invited, 4).0, moved), [This]);
        assert_eq!(scopes(&nth(&invited, 1).0, moved), [This, All]);
    }

    #[test]
    fn the_facts_are_read_off_the_draft() {
        let (_, _, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        assert_eq!(facts(&occurrence, &draft, UTC), Facts::default());
        later(&mut draft, TimeDelta::hours(1));
        assert_eq!(
            facts(&occurrence, &draft, UTC),
            Facts { time_changed: true, ..Facts::default() }
        );
        later(&mut draft, TimeDelta::days(1));
        // Another day is a change of time and day, not of the rule.
        assert_eq!(
            facts(&occurrence, &draft, UTC),
            Facts {
                time_changed: true,
                day_changed: true,
                ..Facts::default()
            }
        );
        draft.repeat = Repeat::None;
        let ended = facts(&occurrence, &draft, UTC);
        assert!(ended.rule_changed && ended.no_repeat, "{ended:?}");
    }

    #[test]
    fn nothing_changed_sends_nothing() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let draft = draft_of(&occurrence);
        for scope in [Scope::This, Scope::Following, Scope::All] {
            assert_eq!(run(scope, &series, &id, &occurrence, &draft), None);
        }
    }

    #[test]
    fn this_event_patches_the_occurrence() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (event_id, etag, patch, base) =
            update(run(Scope::This, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s_20261027T120000Z");
        assert_eq!(etag, None);
        assert_eq!(patch, json!({"summary": "Brunch"}));
        assert_eq!(base, json!({"summary": "Lunch"}));
    }

    #[test]
    fn all_events_renames_the_series() {
        // Google gives the new title to the changed occurrences itself (A6).
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (event_id, etag, patch, base) =
            update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!((event_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
        assert_eq!(patch, json!({"summary": "Brunch"}));
        assert_eq!(base, json!({"summary": "Lunch"}));
    }

    #[test]
    fn all_events_shifts_the_series_by_what_the_occurrence_moved() {
        let (series, id, occurrence) = nth(&lunch(), 3);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        // A7: the series still starts on its first day, an hour later.
        assert_eq!(patch["start"]["dateTime"], "2026-10-06T13:00:00Z");
        assert_eq!(patch["end"]["dateTime"], "2026-10-06T14:00:00Z");
        assert!(patch.get("recurrence").is_none(), "{patch}");
    }

    #[test]
    fn all_events_from_the_first_occurrence_on_another_weekday_moves_the_rule() {
        let (series, id, occurrence) = nth(&lunch(), 1);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (_, _, patch, base) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(patch["start"]["dateTime"], "2026-10-07T12:00:00Z");
        assert_eq!(patch["recurrence"], json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"]));
        assert_eq!(base["recurrence"], json!([RULE]));
    }

    #[test]
    fn all_events_with_a_listed_weekday_replaces_that_day() {
        let mut raw = lunch();
        raw["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU,TH"]);
        let (series, id, occurrence) = nth(&raw, 1);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(patch["start"]["dateTime"], "2026-10-07T12:00:00Z");
        assert_eq!(patch["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=WE,TH"]));
    }

    #[test]
    fn all_events_moving_a_later_occurrence_to_another_day_splits() {
        // A9, recorded (S03): the third occurrence moved from Tuesday to
        // Wednesday with "All events".
        let (series, id, occurrence) = nth(&lunch(), 3);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (shorten, body, recreate) =
            split(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261019T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["id"], "new1");
        assert_eq!(body["summary"], "Lunch");
        assert_eq!(body["start"]["dateTime"], "2026-10-21T12:00:00Z");
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"]));
        assert!(recreate.is_empty());

        // A split cannot also move the series to another calendar.
        let mut moving = edit(&series, &id, &occurrence, &draft);
        moving.move_to = Some("work".into());
        assert!(write(Scope::All, &moving).is_err());
    }

    #[test]
    fn all_events_takes_a_new_rule() {
        // A7, recorded (S06): the custom form's Tuesday and Thursday.
        let (series, id, occurrence) = nth(&lunch(), 2);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Weekly,
            interval: 1,
            on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
            end: End::Never,
            week_start: Some(Weekday::Sun),
        });
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(
            patch,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH"]})
        );
    }

    #[test]
    fn does_not_repeat_for_all_events_leaves_the_edited_occurrence() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::None;
        let (event_id, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s");
        // A10
        assert_eq!(patch["recurrence"], json!(null));
        assert_eq!(patch["start"]["dateTime"], "2026-10-27T12:00:00Z");
        assert_eq!(patch["end"]["dateTime"], "2026-10-27T13:00:00Z");
    }

    #[test]
    fn this_and_following_splits_the_series() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (shorten, body, recreate) =
            split(run(Scope::Following, &series, &id, &occurrence, &draft));
        // A3, A4: the old series ends the day before, without its count.
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["id"], "new1");
        assert_eq!(body["summary"], "Brunch");
        assert_eq!(
            body["start"],
            json!({"dateTime": "2026-10-27T12:00:00Z", "timeZone": "UTC"})
        );
        // A4: three occurrences stay with the old series.
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU"]));
        // A5: the new series has no identity of the old one.
        for key in ["etag", "iCalUID", "organizer", "originalStartTime"] {
            assert!(body.get(key).is_none(), "{key} is left out");
        }
        // The series has no changed occurrences to make again.
        assert!(recreate.is_empty());
    }

    #[test]
    fn this_and_following_takes_the_new_time_and_rule() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Daily,
            interval: 1,
            on: On::Start,
            end: End::Never,
            week_start: None,
        });
        let (_, body, _) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert_eq!(body["start"]["dateTime"], "2026-10-27T13:00:00Z");
        assert_eq!(body["end"]["dateTime"], "2026-10-27T14:00:00Z");
        // A4: the rule as entered, its end included.
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=DAILY"]));
    }

    #[test]
    fn this_and_following_on_another_day_keeps_the_whole_count() {
        // A4, recorded (S10): moved a day later, the new series has the old
        // count whole and the new weekday.
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (shorten, body, recreate) =
            split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["start"]["dateTime"], "2026-10-28T12:00:00Z");
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"]));
        assert!(recreate.is_empty());
    }

    #[test]
    fn this_and_following_without_a_rule_leaves_one_event() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::None;
        let (_, body, _) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(body.get("recurrence").is_none(), "{body}");
    }

    #[test]
    fn a_title_only_split_re_creates_the_changed_occurrences() {
        let (mut series, id, occurrence) = nth(&lunch(), 4);
        series.exceptions = changed_rows();
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        // A8: the 6th, 7th and 8th, in that order, on the new series'
        // instances at the same original starts. The 2nd is before the split
        // and stays with the old series.
        assert_eq!(
            recreate,
            [
                Recreate::Patch {
                    id: "new1_20261110T120000Z".into(),
                    patch: json!({
                        "start": {"dateTime": "2026-11-10T13:00:00Z", "timeZone": "UTC"},
                        "end": {"dateTime": "2026-11-10T14:00:00Z", "timeZone": "UTC"},
                        "summary": "Brunch"
                    }),
                },
                Recreate::Delete {
                    id: "new1_20261117T120000Z".into(),
                },
                // The new title replaces the occurrence's own.
                Recreate::Patch {
                    id: "new1_20261124T120000Z".into(),
                    patch: json!({"summary": "Brunch"}),
                },
            ]
        );
    }

    #[test]
    fn a_split_that_changes_the_time_re_creates_nothing() {
        // A8: Google discards them, and so does the web.
        let (mut series, id, occurrence) = nth(&lunch(), 4);
        series.exceptions = changed_rows();
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(recreate.is_empty(), "{recreate:?}");

        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Weekly,
            interval: 1,
            on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
            end: End::Never,
            week_start: Some(Weekday::Sun),
        });
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(recreate.is_empty(), "{recreate:?}");
    }

    #[test]
    fn a_moved_occurrence_splits_at_its_original_start() {
        // The fourth occurrence, already moved to Wednesday at 15:00.
        let row = json!({
            "id": "s_20261027T120000Z", "etag": "\"5\"", "recurringEventId": "s",
            "summary": "Lunch",
            "originalStartTime": {"dateTime": "2026-10-27T12:00:00Z", "timeZone": "UTC"},
            "start": {"dateTime": "2026-10-28T15:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-28T16:00:00Z", "timeZone": "UTC"}
        });
        let mut exceptions = changed_rows();
        exceptions.push(row.clone());
        let series = SeriesOf {
            id: "s".into(),
            raw: lunch(),
            original_start: When::At(start_of(4)),
            exceptions,
        };
        let occurrence = exception_raw(&row, &series.raw);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (shorten, body, recreate) = split(run(
            Scope::Following,
            &series,
            "s_20261027T120000Z",
            &occurrence,
            &draft,
        ));
        // Before the day the rule placed it on, not the day it was moved to.
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["start"]["dateTime"], "2026-10-28T15:00:00Z");
        assert!(body.get("recurringEventId").is_none());
        // The new series starts where the occurrence was moved to, so its
        // occurrences are not at the old ones' starts: nothing is made again.
        assert!(recreate.is_empty(), "{recreate:?}");
    }

    #[test]
    fn an_all_day_series_splits_on_dates() {
        let raw = json!({
            "id": "s", "etag": "\"1\"", "summary": "Bins",
            "start": {"date": "2026-10-06"}, "end": {"date": "2026-10-07"},
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]
        });
        let day = |d: u32| When::Date(chrono::NaiveDate::from_ymd_opt(2026, 10, d).unwrap());
        let series = SeriesOf {
            id: "s".into(),
            raw: raw.clone(),
            original_start: day(27),
            exceptions: Vec::new(),
        };
        let occurrence = occurrence_raw(&raw, "s_20261027", day(27), day(28));
        let mut draft = draft_of(&occurrence);
        draft.summary = "Recycling".into();
        let (shorten, body, _) =
            split(run(Scope::Following, &series, "s_20261027", &occurrence, &draft));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026;BYDAY=TU"]}) // A3
        );
        assert_eq!(body["start"], json!({"date": "2026-10-27"}));
        assert_eq!(body["end"], json!({"date": "2026-10-28"}));
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]));
    }

    #[test]
    fn deleting_this_and_following_ends_the_series() {
        let (series, ..) = nth(&lunch(), 4);
        let (event_id, etag, patch, base) = update(end_before(&series, UTC));
        assert_eq!((event_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
        assert_eq!(
            patch,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(base, json!({"recurrence": [RULE]}));
        assert_eq!(
            delete_all(&series),
            WriteOp::Delete {
                event_id: "s".into(),
                instance: None
            }
        );
    }

    #[test]
    fn a_reply_for_all_events_changes_only_the_reply() {
        let mut raw = lunch();
        raw["organizer"] = json!({"email": "sam@example.com"});
        raw["attendees"] = json!([
            {"email": "me@example.com", "self": true, "responseStatus": "needsAction"},
            {"email": "sam@example.com", "responseStatus": "accepted", "comment": "see you"}
        ]);
        let (series, id, occurrence) = nth(&raw, 4);
        let mut draft = draft_of(&occurrence);
        draft.guests.iter_mut().find(|g| g.is_self).unwrap().response = "accepted".into();
        let (event_id, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s");
        assert_eq!(
            patch,
            json!({"attendees": [
                {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
                {"email": "sam@example.com", "responseStatus": "accepted", "comment": "see you"}
            ]})
        );
    }

    #[test]
    fn the_note_says_which_choices_reset_changed_occurrences() {
        use Scope::{All, Following, This};
        let every = [This, Following, All];
        // A title: "all events" and a split both keep them (A6, A8).
        assert_eq!(note(Facts::default(), &every), None);
        // A time or a day: both reset them (A7, A8, A9).
        let moved = Facts { time_changed: true, ..Facts::default() };
        assert_eq!(note(moved, &every), Some(BOTH_RESET));
        assert_eq!(note(moved, &[This, All]), Some(ALL_RESETS));
        // A rule: a split resets them, "all events" keeps them (A7, A8).
        let rule = Facts { rule_changed: true, ..Facts::default() };
        assert_eq!(note(rule, &[Following, All]), Some(FOLLOWING_RESETS));
        // "Does not repeat": both reset them (A8, A10).
        let single = Facts {
            rule_changed: true,
            no_repeat: true,
            ..Facts::default()
        };
        assert_eq!(note(single, &[Following, All]), Some(BOTH_RESET));
        assert_eq!(note(Facts { reply: true, ..Facts::default() }, &[This, All]), None);
    }
}
```

Add `pub mod series;` to `crates/takt/src/lib.rs` and `takt-recur.workspace = true` to `crates/takt/Cargo.toml`.

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p takt --lib series::`
Expected: does not compile: `SeriesOf`, `Scope`, `Edit`, `write` and the rest are not found.

- [ ] **Step 4: Implement**

Insert above the `tests` module in `crates/takt/src/series.rs`:

```rust
use chrono::{DateTime, Datelike as _, TimeDelta, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use takt_recur::{Master, Range};
use takt_store::When;
use takt_sync::{Recreate, WriteOp};

use crate::draft::{DraftTime, EventDraft, base_of, merge_patch, occurrence_raw};
use crate::rule::{self, End, Repeat, start_date};

/// Which events of a series a change applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    Following,
    All,
}

/// The series an occurrence belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesOf {
    pub id: String,
    /// The series' own JSON, with its etag and rule.
    pub raw: Value,
    /// Where the rule placed the occurrence, which is not where it is now
    /// if it was moved on its own.
    pub original_start: When,
    /// The series' rows of occurrences changed or deleted on their own, as
    /// the cache held them when the edit started. A split that keeps them
    /// makes them again from these (A8).
    pub exceptions: Vec<Value>,
}

/// The occurrence an edit started from: the ID writes to it go to, its etag
/// if it has a row of its own, and the JSON the draft was read from.
#[derive(Debug, Clone, Copy)]
pub struct Occurrence<'a> {
    pub id: &'a str,
    pub etag: Option<&'a str>,
    pub raw: &'a Value,
}

/// What kind of change is being made, for deciding which scopes fit and
/// what each writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// The start or the end moved.
    pub time_changed: bool,
    /// The start moved to another day.
    pub day_changed: bool,
    pub rule_changed: bool,
    /// The rule was set to "Does not repeat".
    pub no_repeat: bool,
    pub calendar_changed: bool,
    pub reply: bool,
}

/// One edit of an occurrence, before a scope is chosen.
#[derive(Debug, Clone)]
pub struct Edit<'a> {
    pub series: &'a SeriesOf,
    pub occurrence: Occurrence<'a>,
    /// The occurrence as edited.
    pub draft: &'a EventDraft,
    pub display: Tz,
    /// Names a new Meet link request, if the edit makes one.
    pub request_id: &'a str,
    /// The ID of the series a split creates.
    pub new_id: &'a str,
    /// Move the series to this calendar; only with [`Scope::All`].
    pub move_to: Option<String>,
}

const NO_TIME: &str = "This event has no time takt can read.";
const CANNOT_END: &str = "takt cannot end this repeat rule. Change it in Google Calendar.";
const MOVE_AND_SPLIT: &str = "takt cannot move a repeating event to another day and to another calendar at once. Save one change, then the other.";

const BOTH_RESET: &str =
    "\"This and following\" and \"All events\" reset the occurrences you changed on their own.";
const FOLLOWING_RESETS: &str =
    "\"This and following\" resets the later occurrences you changed on their own.";
const ALL_RESETS: &str = "\"All events\" resets the occurrences you changed on their own.";

/// What a new series does not take over from the one it was split from.
const IDENTITY: [&str; 13] = [
    "id",
    "etag",
    "kind",
    "iCalUID",
    "htmlLink",
    "created",
    "updated",
    "creator",
    "organizer",
    "sequence",
    "hangoutLink",
    "recurringEventId",
    "originalStartTime",
];

/// Keys of an occurrence's own row that are not changes made to it.
const NOT_CHANGES: [&str; 4] = ["status", "recurrence", "start", "end"];

/// A `start`, `end` or `originalStartTime` object as a [`When`].
pub fn when_of(side: &Value) -> Option<When> {
    if let Some(day) = side["date"].as_str().and_then(|d| d.parse().ok()) {
        return Some(When::Date(day));
    }
    DateTime::parse_from_rfc3339(side["dateTime"].as_str()?)
        .ok()
        .map(|at| When::At(at.with_timezone(&Utc)))
}

/// The account is a guest of this event: changes other than its reply stay
/// in its own copy.
pub fn is_guest_copy(raw: &Value) -> bool {
    raw["attendees"].is_array() && raw["organizer"]["self"].as_bool() != Some(true)
}

fn lines_of(raw: &Value) -> Vec<String> {
    raw["recurrence"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect()
}

fn zone_of(raw: &Value, display: Tz) -> Tz {
    raw["start"]["timeZone"]
        .as_str()
        .and_then(|zone| zone.parse().ok())
        .unwrap_or(display)
}

fn etag_of(raw: &Value) -> Option<String> {
    raw["etag"].as_str().map(str::to_owned)
}

fn is_empty(patch: &Value) -> bool {
    patch.as_object().is_none_or(Map::is_empty)
}

/// The occurrence is the series' first, so "this and following" would be
/// "all events".
fn is_first(series: &SeriesOf) -> bool {
    when_of(&series.raw["start"]) == Some(series.original_start)
}

/// "All events" from a later occurrence moved to another day splits the
/// series at that occurrence, as the web does (A9). "Does not repeat" does
/// not: it leaves one event (A10).
fn all_splits(series: &SeriesOf, facts: Facts) -> bool {
    facts.day_changed && !facts.no_repeat && !is_first(series)
}

/// What changed between the occurrence as it was and as edited.
pub fn facts(occurrence: &Value, draft: &EventDraft, display: Tz) -> Facts {
    let Some(before) = EventDraft::from_raw(occurrence, display) else {
        return Facts::default();
    };
    Facts {
        time_changed: before.time != draft.time,
        day_changed: start_date(&before.time) != start_date(&draft.time),
        rule_changed: before.repeat != draft.repeat,
        no_repeat: before.repeat != Repeat::None && draft.repeat == Repeat::None,
        ..Facts::default()
    }
}

/// The scopes that fit a change, in the order they are listed.
pub fn scopes(series: &SeriesOf, facts: Facts) -> Vec<Scope> {
    let can_end =
        rule::shortened(&lines_of(&series.raw), series.original_start, chrono_tz::UTC).is_some();
    let guest = is_guest_copy(&series.raw);
    let this = !facts.rule_changed && !facts.calendar_changed;
    let following =
        !facts.calendar_changed && !facts.reply && !is_first(series) && can_end && !guest;
    // A split for "all events" needs what "this and following" needs.
    let all = !all_splits(series, facts) || (can_end && !guest);
    [
        (this, Scope::This),
        (following, Scope::Following),
        (all, Scope::All),
    ]
    .into_iter()
    .filter_map(|(offered, scope)| offered.then_some(scope))
    .collect()
}

/// What to tell the user the offered scopes do to occurrences they changed
/// on their own: a split resets them unless it changes neither time, day
/// nor rule (A8); "all events" resets them when it changes the time or the
/// day or ends the repeat (A7, A9, A10).
pub fn note(facts: Facts, offered: &[Scope]) -> Option<&'static str> {
    if facts.reply {
        return None;
    }
    let following =
        offered.contains(&Scope::Following) && (facts.time_changed || facts.rule_changed);
    let all = offered.contains(&Scope::All) && (facts.time_changed || facts.no_repeat);
    match (following, all) {
        (true, true) => Some(BOTH_RESET),
        (true, false) => Some(FOLLOWING_RESETS),
        (false, true) => Some(ALL_RESETS),
        (false, false) => None,
    }
}

/// The write for one edit with the chosen scope. `None` when nothing changed.
pub fn write(scope: Scope, edit: &Edit) -> Result<Option<WriteOp>, String> {
    let (series, occurrence) = (edit.series, edit.occurrence);
    let own = edit
        .draft
        .patch(occurrence.raw, edit.display, edit.request_id);
    let facts = facts(occurrence.raw, edit.draft, edit.display);
    match scope {
        Scope::This => Ok((!is_empty(&own)).then(|| WriteOp::Update {
            event_id: occurrence.id.to_owned(),
            etag: occurrence.etag.map(str::to_owned),
            base: base_of(occurrence.raw, &own),
            patch: own,
            move_to: None,
        })),
        Scope::All if all_splits(series, facts) => {
            if edit.move_to.is_some() {
                return Err(MOVE_AND_SPLIT.into());
            }
            split(edit, own, facts).map(Some)
        }
        Scope::All => {
            let patch = all_patch(edit, own)?;
            if is_empty(&patch) && edit.move_to.is_none() {
                return Ok(None);
            }
            Ok(Some(WriteOp::Update {
                event_id: series.id.clone(),
                etag: etag_of(&series.raw),
                base: base_of(&series.raw, &patch),
                patch,
                move_to: edit.move_to.clone(),
            }))
        }
        Scope::Following => {
            if is_empty(&own) && !facts.rule_changed {
                return Ok(None);
            }
            split(edit, own, facts).map(Some)
        }
    }
}

/// The series' time after its occurrence moved from `before` to `after`:
/// its first day moves by as many days, and it takes the new time of day,
/// zone and length.
fn shifted(series: DraftTime, before: DraftTime, after: DraftTime) -> DraftTime {
    let first = start_date(&series) + (start_date(&after) - start_date(&before));
    match after {
        DraftTime::AllDay { first: from, last } => DraftTime::AllDay {
            first,
            last: first + (last - from),
        },
        DraftTime::Timed { start, end, zone } => {
            let moved = first.and_time(start.time());
            DraftTime::Timed {
                start: moved,
                end: moved + (end - start),
                zone,
            }
        }
    }
}

/// The patch for the whole series: the fields changed on the occurrence,
/// and the series' own time and rule changed the same way.
fn all_patch(edit: &Edit, own: Value) -> Result<Value, String> {
    let (series, draft) = (edit.series, edit.draft);
    let before = EventDraft::from_raw(edit.occurrence.raw, edit.display).ok_or(NO_TIME)?;
    let mut whole = EventDraft::from_raw(&series.raw, edit.display).ok_or(NO_TIME)?;
    if draft.repeat == Repeat::None && before.repeat != Repeat::None {
        // One event is left, where the edited occurrence is.
        whole.time = draft.time;
        whole.repeat = Repeat::None;
    } else {
        if draft.time != before.time {
            whole.time = shifted(whole.time, before.time, draft.time);
        }
        if draft.repeat != before.repeat {
            whole.repeat = draft.repeat.clone();
        } else if let Repeat::Simple(rule) = &whole.repeat {
            whole.repeat = Repeat::Simple(rule::moved_weekday(
                rule,
                start_date(&before.time).weekday(),
                start_date(&draft.time).weekday(),
            ));
        }
    }
    let mut patch = match own {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    // The occurrence's own times are not the series'.
    patch.remove("start");
    patch.remove("end");
    if let Value::Object(when) = whole.patch(&series.raw, edit.display, "") {
        patch.extend(when);
    }
    Ok(Value::Object(patch))
}

/// The series as `takt_recur` takes it.
fn master_of(series: &SeriesOf, display: Tz) -> Result<Master, String> {
    let raw = &series.raw;
    let (Some(start), Some(end)) = (when_of(&raw["start"]), when_of(&raw["end"])) else {
        return Err(NO_TIME.into());
    };
    Ok(Master {
        id: series.id.clone(),
        start,
        end,
        tz: zone_of(raw, display),
        recurrence: lines_of(raw),
    })
}

/// The original starts the series' rule gives, from its first up to and
/// including `last`.
fn starts_until(series: &SeriesOf, display: Tz, last: When) -> Result<Vec<When>, String> {
    let master = master_of(series, display)?;
    let range = Range {
        start: master.start.as_utc(),
        end: last.as_utc() + TimeDelta::seconds(1),
    };
    let given = takt_recur::expand(&master, &[], &range).map_err(|error| error.to_string())?;
    Ok(given
        .into_iter()
        .map(|o| o.original_start)
        .filter(|start| start.as_utc() <= last.as_utc())
        .collect())
}

/// How many occurrences the rule places before this one.
fn occurrences_before(series: &SeriesOf, display: Tz) -> Result<u32, String> {
    let before = starts_until(series, display, series.original_start)?
        .into_iter()
        .filter(|start| start.as_utc() < series.original_start.as_utc())
        .count();
    Ok(u32::try_from(before).unwrap_or(u32::MAX))
}

/// The `recurrence` of the series a split creates; `null` for none (A4): a
/// changed rule as entered; otherwise the old rule, with the old `COUNT`
/// whole when the day changed, and what is left of it when not.
fn rule_after_split(edit: &Edit, before: &EventDraft, facts: Facts) -> Result<Value, String> {
    let (series, draft) = (edit.series, edit.draft);
    let old = &series.raw["recurrence"];
    match &draft.repeat {
        Repeat::None => Ok(Value::Null),
        Repeat::Simple(rule) if facts.rule_changed => {
            Ok(Repeat::Simple(rule.clone()).lines(&draft.time, old))
        }
        Repeat::Simple(rule) => {
            let mut rule = rule::moved_weekday(
                rule,
                start_date(&before.time).weekday(),
                start_date(&draft.time).weekday(),
            );
            if !facts.day_changed
                && let End::Count(total) = rule.end
            {
                let left = total.saturating_sub(occurrences_before(series, edit.display)?);
                rule.end = End::Count(left.max(1));
            }
            Ok(Repeat::Simple(rule).lines(&draft.time, old))
        }
        Repeat::Other => {
            let lines = lines_of(&series.raw);
            Ok(match rule::count_of(&lines) {
                Some(total) if !facts.day_changed => {
                    let left = total.saturating_sub(occurrences_before(series, edit.display)?);
                    json!(rule::with_count(&lines, left.max(1)))
                }
                _ => old.clone(),
            })
        }
    }
}

/// What an occurrence's own `row` has other than what its series gives it
/// at that `slot`, as a patch: its own values, `null` where it dropped one,
/// and both times when either moved.
fn differences(slot: &Value, row: &Value) -> Map<String, Value> {
    let mut patch = Map::new();
    let (Some(given), Some(own)) = (slot.as_object(), row.as_object()) else {
        return patch;
    };
    for key in given.keys().chain(own.keys()) {
        if IDENTITY.contains(&key.as_str()) || NOT_CHANGES.contains(&key.as_str()) {
            continue;
        }
        let value = own.get(key).unwrap_or(&Value::Null);
        if given.get(key).unwrap_or(&Value::Null) != value {
            patch.insert(key.clone(), value.clone());
        }
    }
    if when_of(&slot["start"]) != when_of(&row["start"])
        || when_of(&slot["end"]) != when_of(&row["end"])
    {
        patch.insert("start".into(), row["start"].clone());
        patch.insert("end".into(), row["end"].clone());
    }
    patch
}

/// The occurrences changed on their own after the split point, made again
/// on the new series (A8), in the order of their original starts: a deleted
/// one is deleted there; a changed one gets what it differs from its series
/// in, with the split's own `changes` over that, so a new title replaces an
/// occurrence's own. A row whose original start the old rule no longer
/// gives has no instance to make again and is left out.
fn recreated(edit: &Edit, changes: &Value) -> Result<Vec<Recreate>, String> {
    let series = edit.series;
    let split_at = series.original_start.as_utc();
    let mut rows: Vec<(When, &Value)> = series
        .exceptions
        .iter()
        .filter_map(|row| Some((when_of(&row["originalStartTime"])?, row)))
        .filter(|(original, _)| original.as_utc() > split_at)
        .collect();
    rows.sort_by_key(|(original, _)| original.as_utc());
    let Some(&(last, _)) = rows.last() else {
        return Ok(Vec::new());
    };
    let given = starts_until(series, edit.display, last)?;
    let master = master_of(series, edit.display)?;
    let length = master.end.as_utc() - master.start.as_utc();
    let mut out = Vec::new();
    for (original, row) in rows {
        if !given.contains(&original) {
            continue;
        }
        let id = takt_recur::instance_id(edit.new_id, &original);
        if row["status"] == "cancelled" {
            out.push(Recreate::Delete { id });
            continue;
        }
        let end = match original {
            When::At(at) => When::At(at + length),
            When::Date(day) => When::Date(day + length),
        };
        let slot = occurrence_raw(&series.raw, &id, original, end);
        let mut patch = differences(&slot, row);
        if let Some(changes) = changes.as_object() {
            patch.extend(changes.iter().map(|(key, value)| (key.clone(), value.clone())));
        }
        if !patch.is_empty() {
            out.push(Recreate::Patch {
                id,
                patch: Value::Object(patch),
            });
        }
    }
    Ok(out)
}

fn split(edit: &Edit, own: Value, facts: Facts) -> Result<WriteOp, String> {
    let (series, draft) = (edit.series, edit.draft);
    let before = EventDraft::from_raw(edit.occurrence.raw, edit.display).ok_or(NO_TIME)?;
    let shortened = rule::shortened(
        &lines_of(&series.raw),
        series.original_start,
        zone_of(&series.raw, edit.display),
    )
    .ok_or(CANNOT_END)?;

    let mut fields = match own {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    // The new series starts at the occurrence's time, set below.
    fields.remove("start");
    fields.remove("end");
    let changes = Value::Object(fields);
    let mut body = series.raw.clone();
    merge_patch(&mut body, &changes);
    let (start, end) = draft.sides();
    let recurrence = rule_after_split(edit, &before, facts)?;
    // With the same time, day and rule, the new series' occurrences fall on
    // the old series' original starts, and the web keeps the changed ones
    // there (A8). Google drops them, so they are made again.
    let recreate = if facts.time_changed
        || facts.rule_changed
        || when_of(&start) != Some(series.original_start)
    {
        Vec::new()
    } else {
        recreated(edit, &changes)?
    };
    if let Some(fields) = body.as_object_mut() {
        for key in IDENTITY {
            fields.remove(key);
        }
        fields.insert("id".into(), edit.new_id.into());
        fields.insert("start".into(), start);
        fields.insert("end".into(), end);
        if recurrence.is_null() {
            fields.remove("recurrence");
        } else {
            fields.insert("recurrence".into(), recurrence);
        }
    }
    Ok(WriteOp::Split {
        series_id: series.id.clone(),
        etag: etag_of(&series.raw),
        shorten: json!({"recurrence": shortened}),
        body,
        recreate,
    })
}

/// "Delete this and following events": the series ends before this
/// occurrence. `None` when the rule cannot be ended by editing its line.
pub fn end_before(series: &SeriesOf, display: Tz) -> Option<WriteOp> {
    let shortened = rule::shortened(
        &lines_of(&series.raw),
        series.original_start,
        zone_of(&series.raw, display),
    )?;
    let patch = json!({"recurrence": shortened});
    Some(WriteOp::Update {
        event_id: series.id.clone(),
        etag: etag_of(&series.raw),
        base: base_of(&series.raw, &patch),
        patch,
        move_to: None,
    })
}

/// "Delete all events".
pub fn delete_all(series: &SeriesOf) -> WriteOp {
    WriteOp::Delete {
        event_id: series.id.clone(),
        instance: None,
    }
}
```

- [ ] **Step 5: Run the tests**

Run: `cargo test -p takt --lib series::`
Expected: 22 tests pass.

If `the_scopes_offered_depend_on_the_change` fails on the first occurrence, check `occurrence_raw`'s start against the series' start: both must parse to the same `When::At`. If `a_title_only_split_re_creates_the_changed_occurrences` has an extra key in a patch, it is a bookkeeping key of the row that belongs in `IDENTITY` or `NOT_CHANGES`.

- [ ] **Step 6: Lint and commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/series.rs crates/takt/src/lib.rs crates/takt/Cargo.toml Cargo.lock crates/takt-sync/src/messages.rs crates/takt-sync/src/lib.rs crates/takt-sync/src/engine.rs crates/takt/examples/demo.rs
git commit -m "feat(takt): turn an edit and a scope into one series write"
```

---

### Task 7: Check the writes against the recording

**Files:**
- Create: `crates/takt/tests/web.rs`

**Interfaces:**
- Consumes: `takt::series::{Edit, Occurrence, Scope, SeriesOf, end_before, when_of, write}`, `takt::draft::{DraftTime, EventDraft, merge_patch, occurrence_raw}`, `takt::rule::{End, Freq, On, Repeat, Rule}`, `takt_recur::{Master, Range, expand}`, the fixtures of Task 2.
- Produces: one test per scenario S01 to S12. Nothing later depends on this task.

Each test rebuilds the web's edit as a draft, takes the write takt builds for it, and compares the result with what the web left in `after.json`. Times are compared as instants, because Google and takt may print the same instant with different offsets.

- [ ] **Step 1: Write the harness and the tests**

Create `crates/takt/tests/web.rs`:

```rust
//! takt's series writes against what the Google Calendar web UI wrote for
//! the same edits. The fixtures are described in
//! `tests/fixtures/web/README.md`.

use chrono::{TimeDelta, Weekday};
use chrono_tz::Tz;
use serde_json::Value;
use takt::draft::{DraftTime, EventDraft, merge_patch, occurrence_raw};
use takt::rule::{End, Freq, On, Repeat, Rule};
use takt::series::{Edit, Occurrence, Scope, SeriesOf, end_before, when_of, write};
use takt_recur::{Master, Range};
use takt_sync::WriteOp;

fn load(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/web/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap();
    value["events"].as_array().unwrap().clone()
}

fn title(event: &Value) -> &str {
    event["summary"].as_str().unwrap_or_default()
}

fn zone(event: &Value) -> Tz {
    event["start"]["timeZone"]
        .as_str()
        .and_then(|z| z.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// The seeded series whose title starts with `prefix`, as it was before.
fn seeded(prefix: &str) -> Value {
    load("before")
        .into_iter()
        .find(|e| e["recurrence"].is_array() && title(e).starts_with(prefix))
        .unwrap_or_else(|| panic!("no series {prefix} in before.json"))
}

fn by_id(events: &[Value], id: &str) -> Value {
    events
        .iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no event {id} in after.json"))
        .clone()
}

/// The `n`th occurrence the rule places (from 1), as the editor sees it.
fn nth(series: &Value, n: usize) -> (SeriesOf, String, Value) {
    let (start, end) = (
        when_of(&series["start"]).unwrap(),
        when_of(&series["end"]).unwrap(),
    );
    let id = series["id"].as_str().unwrap();
    let master = Master {
        id: id.to_owned(),
        start,
        end,
        tz: zone(series),
        recurrence: series["recurrence"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect(),
    };
    let range = Range {
        start: start.as_utc(),
        end: start.as_utc() + TimeDelta::weeks(20),
    };
    let occurrence = takt_recur::expand(&master, &[], &range).unwrap()[n - 1].clone();
    let raw = occurrence_raw(series, &occurrence.instance_id, occurrence.start, occurrence.end);
    let of = SeriesOf {
        id: id.to_owned(),
        raw: series.clone(),
        original_start: occurrence.original_start,
    };
    (of, occurrence.instance_id, raw)
}

fn later(draft: &mut EventDraft, by: TimeDelta) {
    draft.time = match draft.time {
        DraftTime::Timed { start, end, zone } => DraftTime::Timed {
            start: start + by,
            end: end + by,
            zone,
        },
        DraftTime::AllDay { first, last } => DraftTime::AllDay {
            first: first + by,
            last: last + by,
        },
    };
}

/// The write takt builds for an edit of the `n`th occurrence of `prefix`.
fn takt_writes(prefix: &str, n: usize, scope: Scope, change: impl Fn(&mut EventDraft)) -> (Value, WriteOp) {
    let series = seeded(prefix);
    let (of, id, raw) = nth(&series, n);
    let display = zone(&series);
    let mut draft = EventDraft::from_raw(&raw, display).unwrap();
    change(&mut draft);
    let edit = Edit {
        series: &of,
        occurrence: Occurrence {
            id: &id,
            etag: None,
            raw: &raw,
        },
        draft: &draft,
        display,
        request_id: "r",
        new_id: "new1",
        move_to: None,
    };
    let op = write(scope, &edit).unwrap().expect("the edit changes something");
    (series, op)
}

/// The series as Google would hold it after an `Update` to it.
fn updated(series: &Value, op: WriteOp) -> Value {
    let WriteOp::Update { event_id, patch, .. } = op else {
        panic!("expected an update, got {op:?}")
    };
    assert_eq!(series["id"], event_id.as_str(), "the write goes to the series");
    let mut merged = series.clone();
    merge_patch(&mut merged, &patch);
    merged
}

fn same_time(ours: &Value, theirs: &Value, what: &str) {
    for side in ["start", "end"] {
        assert_eq!(
            when_of(&ours[side]),
            when_of(&theirs[side]),
            "{what}: {side}"
        );
    }
}

/// A rule line without its end, for edits whose end the web chose.
fn without_end(recurrence: &Value) -> Vec<String> {
    recurrence
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|line| {
            line.split(';')
                .filter(|part| !part.starts_with("COUNT=") && !part.starts_with("UNTIL="))
                .collect::<Vec<_>>()
                .join(";")
        })
        .collect()
}

/// Checks an "all events" edit: the series in `after.json` has the title,
/// times and rule takt's patch gives it.
fn all_events_match(prefix: &str, n: usize, change: impl Fn(&mut EventDraft)) {
    let (series, op) = takt_writes(prefix, n, Scope::All, change);
    let ours = updated(&series, op);
    let theirs = by_id(&load("after"), series["id"].as_str().unwrap());
    assert_eq!(ours["summary"], theirs["summary"], "{prefix}: title");
    same_time(&ours, &theirs, prefix);
    assert_eq!(ours["recurrence"], theirs["recurrence"], "{prefix}: rule");
}

/// Checks a "this and following" edit: the old series ends as the web ended
/// it, and the web's new series has the title, times and rule of takt's.
/// `new_title` is the title of the series the web created.
fn split_matches(prefix: &str, n: usize, new_title: &str, exact_end: bool, change: impl Fn(&mut EventDraft)) {
    let (series, op) = takt_writes(prefix, n, Scope::Following, change);
    let WriteOp::Split { series_id, shorten, body, .. } = op else {
        panic!("expected a split, got {op:?}")
    };
    let after = load("after");
    let old = by_id(&after, &series_id);
    assert_eq!(shorten["recurrence"], old["recurrence"], "{prefix}: the old series' rule");
    let new = after
        .iter()
        .find(|e| e["id"] != series["id"] && e["recurrence"].is_array() && title(e) == new_title)
        .unwrap_or_else(|| panic!("{prefix}: no new series titled {new_title:?}"));
    assert_eq!(body["summary"], new["summary"], "{prefix}: title");
    same_time(&body, new, prefix);
    if exact_end {
        assert_eq!(body["recurrence"], new["recurrence"], "{prefix}: the new series' rule");
    } else {
        assert_eq!(
            without_end(&body["recurrence"]),
            without_end(&new["recurrence"]),
            "{prefix}: the new series' rule"
        );
    }
    // A5: the web's new series is an event of its own.
    assert_ne!(new["iCalUID"], series["iCalUID"], "{prefix}: a new iCalUID");
}

fn tue_and_thu(end: End) -> Repeat {
    Repeat::Simple(Rule {
        freq: Freq::Weekly,
        interval: 1,
        on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
        end,
    })
}

#[test]
fn s01_rename_all_events() {
    all_events_match("S01", 1, |draft| draft.summary = "S01 renamed".into());
}

#[test]
fn s02_move_all_events_an_hour_later() {
    all_events_match("S02", 3, |draft| later(draft, TimeDelta::hours(1)));
}

#[test]
fn s03_move_all_events_to_wednesday() {
    all_events_match("S03", 3, |draft| later(draft, TimeDelta::days(1)));
}

#[test]
fn s04_rename_this_and_following() {
    split_matches("S04", 4, "S04 renamed", true, |draft| {
        draft.summary = "S04 renamed".into()
    });
}

#[test]
fn s05_move_this_and_following_an_hour_later() {
    let title = seeded("S05")["summary"].as_str().unwrap().to_owned();
    split_matches("S05", 4, &title, true, |draft| later(draft, TimeDelta::hours(1)));
}

#[test]
fn s06_change_the_rule_for_all_events() {
    all_events_match("S06", 1, |draft| draft.repeat = tue_and_thu(End::Count(10)));
}

#[test]
fn s07_change_the_rule_from_the_fourth_on() {
    let title = seeded("S07")["summary"].as_str().unwrap().to_owned();
    // The end of the new rule is whatever the web's form held.
    split_matches("S07", 4, &title, false, |draft| {
        draft.repeat = tue_and_thu(End::Count(10))
    });
}

#[test]
fn s08_delete_this_and_following() {
    let series = seeded("S08");
    let (of, ..) = nth(&series, 4);
    let op = end_before(&of, zone(&series)).expect("the rule can be ended");
    let ours = updated(&series, op);
    let theirs = by_id(&load("after"), series["id"].as_str().unwrap());
    assert_eq!(ours["recurrence"], theirs["recurrence"]);
}

#[test]
fn s09_rename_this_and_following_of_a_series_that_never_ends() {
    split_matches("S09", 4, "S09 renamed", true, |draft| {
        draft.summary = "S09 renamed".into()
    });
}

#[test]
fn s10_move_an_all_day_series_a_day_later_from_the_fourth_on() {
    let title = seeded("S10")["summary"].as_str().unwrap().to_owned();
    split_matches("S10", 4, &title, true, |draft| later(draft, TimeDelta::days(1)));
}

#[test]
fn s11_does_not_repeat_for_all_events() {
    let (series, op) = takt_writes("S11", 4, Scope::All, |draft| draft.repeat = Repeat::None);
    let ours = updated(&series, op);
    let theirs = by_id(&load("after"), series["id"].as_str().unwrap());
    assert!(ours.get("recurrence").is_none());
    assert!(theirs.get("recurrence").is_none(), "A10: the web left one event");
    same_time(&ours, &theirs, "S11");
}

#[test]
fn s12_every_rule_the_web_wrote_reads_and_writes_back() {
    let after = load("after");
    let made: Vec<&Value> = after
        .iter()
        .filter(|e| title(e).starts_with("S12") && e["recurrence"].is_array())
        .collect();
    assert!(made.len() >= 8, "the S12 events are in after.json");
    for event in made {
        let draft = EventDraft::from_raw(event, zone(event)).unwrap();
        let Repeat::Simple(rule) = &draft.repeat else {
            panic!("{}: {} is not a rule the form shows", title(event), event["recurrence"])
        };
        assert_eq!(
            Value::from(rule.to_rrule(&draft.time)),
            event["recurrence"][0],
            "{}",
            title(event)
        );
    }
}
```

- [ ] **Step 2: Run them**

Run: `cargo test -p takt --test web`
Expected: 12 tests run. Each that fails names the scenario and the field.

- [ ] **Step 3: Make every failure agree with the recording**

For each failing test, find the assumption it pins in `crates/takt/tests/fixtures/web/README.md` and change the code so that it writes what was recorded. Where each assumption lives:

| Assumption | Code |
|---|---|
| A1 part order, redundant parts | `Rule::to_rrule` in `rule.rs`; `KNOWN_PARTS` if the web writes a part takt does not know (keep it by adding a field to `Rule`, not by dropping it) |
| A2 `UNTIL` for an end date | `Rule::to_rrule`, `last_second` |
| A3 `UNTIL` of a shortened series | `shortened` in `rule.rs` |
| A4 `COUNT` after a split | `shortened`, `rule_after_split` in `series.rs` |
| A5 what the new series carries | `IDENTITY` in `series.rs`; if the web keeps the `iCalUID`, drop the last assertion of `split_matches` and remove `iCalUID` from `IDENTITY` |
| A9 the weekday after a move | `moved_weekday` in `rule.rs`, `all_patch` in `series.rs` |
| A10 what "Does not repeat" leaves | the first branch of `all_patch` |

After each change, update the unit test in `rule.rs` or `series.rs` that carries the same `// A<n>` tag, so the unit tests and the recording say the same thing.

If a scenario fails because the owner made a different edit than the table in Task 2 asks for (another title, another occurrence), change the test's edit to the one that was made; do not change code for that.

- [ ] **Step 4: Run everything, lint, commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`
Expected: all pass.

```bash
git add crates/takt/tests/web.rs crates/takt/src/rule.rs crates/takt/src/series.rs
git commit -m "test(takt): check series writes against the recorded web edits"
```

---

### Task 8: Sync runs a split and syncs after a series write

**Files:**
- Modify: `crates/takt-sync/src/messages.rs` (`WriteError`)
- Modify: `crates/takt-sync/src/engine.rs` (`sync_calendar` at 256, `write` at 382)
- Modify: `crates/takt-sync/tests/writes.rs` (append tests)

**Interfaces:**
- Consumes: `WriteOp::Split` (Task 6), `GoogleClient::{insert_event, patch_event, get_event, delete_event, events_page}`.
- Produces:
  - `WriteError::Unfinished(String)`: both series exist in Google; sending the same request again finishes the split.
  - `AccountEngine::write` runs `WriteOp::Split` and answers with the new series' ID.
  - After a successful `Split`, and after an `Update` or `Delete` of a row that has a `recurrence`, the engine runs that calendar's incremental sync before answering.

- [ ] **Step 1: Write the failing tests**

Append to `crates/takt-sync/tests/writes.rs`:

```rust
// ---- Series ----

const SHORT: &str = "RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU";

/// A weekly series "s1" at this etag, with this rule.
fn series(etag: &str, rule: &str) -> Value {
    let mut value = versioned("s1", etag, "Lunch");
    value["recurrence"] = json!([rule]);
    value
}

fn split_request() -> WriteRequest {
    let mut body = versioned("new1", "", "Brunch");
    body.as_object_mut().unwrap().remove("etag");
    body["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]);
    request(WriteOp::Split {
        series_id: "s1".into(),
        etag: Some("\"1\"".into()),
        shorten: json!({"recurrence": [SHORT]}),
        body,
    })
}

async fn mount_insert(f: &Fake) {
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .and(body_partial_json(json!({"id": "new1", "summary": "Brunch"})))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .mount(&f.server)
        .await;
}

fn series_named(id: &str, etag: &str, summary: &str) -> Value {
    let mut value = versioned(id, etag, summary);
    value["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]);
    value
}

/// The calendar's event list, as the sync after a series write asks for it.
async fn mount_list(f: &Fake, items: Value, times: u64) {
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ok(json!({"items": items, "nextSyncToken": "t2"})))
        .expect(times)
        .mount(&f.server)
        .await;
}

async fn methods(f: &Fake) -> Vec<String> {
    f.server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.method.to_string())
        .collect()
}

#[tokio::test]
async fn a_split_inserts_then_shortens_then_syncs() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .and(header("if-match", "\"1\""))
        .and(body_json(json!({"recurrence": [SHORT]})))
        .respond_with(ok(series("\"2\"", SHORT)))
        .expect(1)
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    let outcome = f.engine.write(&split_request()).await.unwrap();
    assert_eq!(
        outcome,
        WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "new1".into()
        }
    );
    assert_eq!(methods(&f).await, ["POST", "PATCH", "GET"]);
    assert_eq!(raw(&f, "cal", "s1").unwrap()["recurrence"], json!([SHORT]));
    assert_eq!(raw(&f, "cal", "new1").unwrap()["summary"], "Brunch");
}

/// The first attempt inserted the series and then lost the connection.
#[tokio::test]
async fn a_repeated_split_goes_on_from_the_series_it_already_made() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(409))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/new1")))
        .respond_with(ok(series_named("new1", "\"1\"", "Brunch")))
        .expect(1)
        .mount(&f.server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .expect(1)
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    let outcome = f.engine.write(&split_request()).await.unwrap();
    assert_eq!(outcome.event_id, "new1");
    assert!(raw(&f, "cal", "new1").is_some());
}

/// The series changed in Google after the edit started: the new series was
/// built from an old version, so it is taken back.
#[tokio::test]
async fn a_split_of_a_series_changed_elsewhere_is_undone() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", "RRULE:FREQ=WEEKLY;BYDAY=WE")))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/new1")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert_eq!(result, Err(WriteError::Conflict));
    assert!(raw(&f, "cal", "new1").is_none(), "the new series is not kept");
    assert_eq!(
        raw(&f, "cal", "s1").unwrap()["etag"],
        "\"2\"",
        "the cache holds Google's version"
    );
}

/// The shortening landed on an earlier attempt whose answer was lost.
#[tokio::test]
async fn a_split_whose_shortening_already_landed_is_done() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(412))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", SHORT)))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([]), 1).await;

    f.engine.write(&split_request()).await.unwrap();
    assert!(!methods(&f).await.contains(&"DELETE".to_owned()));
    assert!(raw(&f, "cal", "new1").is_some());
}

#[tokio::test]
async fn a_split_that_cannot_be_undone_is_unfinished() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert!(matches!(result, Err(WriteError::Unfinished(_))), "{result:?}");
}

/// A failed shortening whose undo works reports the failure itself.
#[tokio::test]
async fn a_split_that_fails_and_is_undone_reports_why() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    mount_insert(&f).await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&f.server)
        .await;

    let result = f.engine.write(&split_request()).await;
    assert!(matches!(result, Err(WriteError::Rejected(_))), "{result:?}");
    assert!(raw(&f, "cal", "new1").is_none());
}

/// Google resets occurrences changed on their own when a series changes;
/// the sync that follows the write brings that into the cache.
#[tokio::test]
async fn a_series_update_is_followed_by_a_sync_of_the_calendar() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("PATCH"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ok(series("\"2\"", "RRULE:FREQ=WEEKLY;BYDAY=WE")))
        .mount(&f.server)
        .await;
    mount_list(&f, json!([versioned("other", "\"1\"", "From the sync")]), 1).await;

    let op = WriteOp::Update {
        event_id: "s1".into(),
        etag: Some("\"1\"".into()),
        patch: json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=WE"]}),
        base: json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]}),
        move_to: None,
    };
    f.engine.write(&request(op)).await.unwrap();
    assert_eq!(methods(&f).await, ["PATCH", "GET"]);
    assert!(raw(&f, "cal", "other").is_some(), "the sync's page is stored");
}

#[tokio::test]
async fn a_single_event_update_is_not_followed_by_a_sync() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", versioned("e1", "\"1\"", "Lunch"));
    Mock::given(method("PATCH"))
        .respond_with(ok(versioned("e1", "\"2\"", "Late lunch")))
        .mount(&f.server)
        .await;
    f.engine
        .write(&request(update(
            json!({"summary": "Late lunch"}),
            json!({"summary": "Lunch"}),
            "\"1\"",
        )))
        .await
        .unwrap();
    assert_eq!(methods(&f).await, ["PATCH"]);
}

#[tokio::test]
async fn a_failed_sync_after_a_series_write_does_not_fail_the_write() {
    let f = fake_with_calendars().await;
    seed(&f, "cal", series("\"1\"", "RRULE:FREQ=WEEKLY;BYDAY=TU"));
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/s1")))
        .respond_with(ResponseTemplate::new(204))
        .mount(&f.server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(500))
        .mount(&f.server)
        .await;
    let op = WriteOp::Delete {
        event_id: "s1".into(),
        instance: None,
    };
    f.engine.write(&request(op)).await.unwrap();
    assert!(raw(&f, "cal", "s1").is_none());
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt-sync --test writes`
Expected: does not compile: `WriteError::Unfinished` is not found.

- [ ] **Step 3: Add the error**

In `crates/takt-sync/src/messages.rs`, add to `enum WriteError` after `NotSignedIn`:

```rust
    /// A split created the new series but could neither end the old one nor
    /// take the new one back: both exist in Google. Sending the same request
    /// again finishes it. The text is why the old series was not ended.
    #[error("the new series was created, but the old one was not shortened ({0})")]
    Unfinished(String),
```

- [ ] **Step 4: Let a sync run under a lock the caller holds**

In `crates/takt-sync/src/engine.rs`, rename `sync_calendar` to `sync_calendar_with`, give it a second parameter, and keep the old name as a wrapper. Replace the head of the function and its lock lines:

```rust
    async fn sync_calendar(&self, calendar_id: &str) -> Result<(), SyncError> {
        self.sync_calendar_with(calendar_id, true).await
    }

    /// `take_lock` is false when the caller already holds the calendar's
    /// lock, as a write does.
    async fn sync_calendar_with(&self, calendar_id: &str, take_lock: bool) -> Result<(), SyncError> {
        let mut reset = false;
        'restart: loop {
            let token = self.with_store(|s| s.events_sync_token(&self.account_id, calendar_id))?;
            let mut page_token: Option<String> = None;
            loop {
                let lock = self.calendar_lock(calendar_id);
                let _held = if take_lock {
                    Some(lock.lock().await)
                } else {
                    None
                };
```

The rest of the body is unchanged.

Add next to `store_written`:

```rust
    /// Whether the cache holds this event as a series.
    fn is_series(&self, calendar_id: &str, event_id: &str) -> bool {
        self.with_store(|s| s.event_raw(&self.account_id, calendar_id, event_id))
            .ok()
            .flatten()
            .is_some_and(|raw| raw["recurrence"].as_array().is_some_and(|l| !l.is_empty()))
    }

    /// Brings the calendar up to date after a write to a series, whose
    /// occurrences Google may have reset. The caller holds the lock. A
    /// failure is left to the next round.
    async fn catch_up(&self, calendar_id: &str) {
        if let Err(error) = self.sync_calendar_with(calendar_id, false).await {
            tracing::warn!(account = %self.account_id, calendar = %calendar_id, %error, "sync after a series write failed");
        }
    }
```

- [ ] **Step 5: Run the split and the follow-up sync**

In `write`, move the whole `match &request.op { ... }` into a new method and call it. `write` ends like this after the locks are taken:

```rust
        let series_write = match &request.op {
            WriteOp::Update { event_id, .. } | WriteOp::Delete { event_id, .. } => {
                self.is_series(calendar_id, event_id)
            }
            WriteOp::Split { .. } => true,
            WriteOp::Create { .. } => false,
        };
        let outcome = self.apply(request, send).await?;
        if series_write {
            for calendar in &calendars {
                self.catch_up(calendar).await;
            }
        }
        Ok(outcome)
    }

    async fn apply(
        &self,
        request: &WriteRequest,
        send: SendUpdates,
    ) -> Result<WriteOutcome, WriteError> {
        let calendar_id = request.calendar_id.as_str();
        match &request.op {
            // The Create, Update and Delete arms, unchanged.
            WriteOp::Split {
                series_id,
                etag,
                shorten,
                body,
            } => {
                let Some(new_id) = body.get("id").and_then(Value::as_str) else {
                    return Err(WriteError::Rejected("the new series has no id".into()));
                };
                let created = match self.client.insert_event(calendar_id, body, send).await {
                    Ok(created) => created,
                    // The ID is ours, so an earlier attempt of this request
                    // made it: go on from there.
                    Err(GoogleError::Conflict) => self
                        .client
                        .get_event(calendar_id, new_id)
                        .await
                        .map_err(write_error)?,
                    Err(error) => return Err(write_error(error)),
                };
                if let Err(error) = self
                    .shorten(calendar_id, series_id, shorten, etag.as_deref(), send)
                    .await
                {
                    // Take the new series back, so the calendar is as it was.
                    let undone = self
                        .client
                        .delete_event(calendar_id, new_id, None, SendUpdates::None)
                        .await;
                    return Err(match undone {
                        Ok(()) | Err(GoogleError::Gone | GoogleError::NotFound) => error,
                        Err(_) => WriteError::Unfinished(error.to_string()),
                    });
                }
                self.store_written(calendar_id, &created)?;
                Ok(WriteOutcome {
                    calendar_id: calendar_id.to_owned(),
                    event_id: new_id.to_owned(),
                })
            }
        }
    }

    /// Ends the old series of a split. A series that changed since the edit
    /// started is a conflict, unless it already ends where this would end it.
    async fn shorten(
        &self,
        calendar_id: &str,
        series_id: &str,
        patch: &Value,
        etag: Option<&str>,
        send: SendUpdates,
    ) -> Result<(), WriteError> {
        let stored = |event: &Item<EventFields>| {
            // Google has the change; a cache that could not take it is
            // repaired by the sync that follows.
            if let Err(error) = self.store_written(calendar_id, event) {
                tracing::warn!(account = %self.account_id, %error, "cannot store a shortened series");
            }
        };
        match self
            .client
            .patch_event(calendar_id, series_id, patch, etag, send)
            .await
        {
            Ok(updated) => {
                stored(&updated);
                Ok(())
            }
            Err(GoogleError::PreconditionFailed) => {
                let remote = self
                    .client
                    .get_event(calendar_id, series_id)
                    .await
                    .map_err(|error| self.failed(error, calendar_id, series_id))?;
                stored(&remote);
                if remote.fields.is_cancelled() {
                    Err(WriteError::Gone)
                } else if includes(&remote.raw, patch) {
                    Ok(())
                } else {
                    Err(WriteError::Conflict)
                }
            }
            Err(error) => Err(self.failed(error, calendar_id, series_id)),
        }
    }
```

Replace the comment line `// The Create, Update and Delete arms, unchanged.` with the three existing arms moved from `write` as they are, and delete the placeholder `WriteOp::Split { .. } => Err(...)` arm from Task 6. The `calendars` vector `write` builds for the locks holds `&str`; the loop over it needs it alive after the locks are taken, which it is.

- [ ] **Step 6: Run the tests**

Run: `cargo test -p takt-sync`
Expected: all pass, the nine new ones included.

If `a_split_that_cannot_be_undone_is_unfinished` gets `Rejected`, the undo's error arm is matching too much: only `Ok`, `Gone` and `NotFound` count as undone.

- [ ] **Step 7: Lint and commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt-sync
git commit -m "feat(sync): split a series in two calls and sync after a series write"
```

---

### Task 9: The scope prompt, for delete, drop and reply

**Files:**
- Create: `crates/takt/src/ui/scope_prompt.rs`, `crates/takt/src/ui/series_tests.rs`
- Modify: `crates/takt/src/keys.rs`
- Modify: `crates/takt/src/ui/mod.rs` (add `mod scope_prompt;` and `#[cfg(test)] mod series_tests;`)
- Modify: `crates/takt/src/ui/editor.rs` (`Existing` at 48–57)
- Modify: `crates/takt/src/ui/editing.rs` (`Read`/`read_for_edit` at 233–254, `prepare` at 259, `delete_event` at 799, `reply` at 863, `move_event` at 916, the `prepare` tests at 1322–1366)
- Modify: `crates/takt/src/ui/editing_tests.rs` (visibility of the rig; one existing test)

**Interfaces:**
- Consumes: `series::{Scope, SeriesOf, Facts, Edit, Occurrence, facts, scopes, note, write, end_before, delete_all, when_of}`, `draft::exception_raw`, `takt_google::new_event_id`.
- Produces:
  - `Existing.series: Option<SeriesOf>`: set for an occurrence whose series is in the cache.
  - `prepare(raw: Option<Value>, series: Option<Value>, event: &EventRef) -> Result<Existing, String>`
  - `scope_prompt::{PromptSetup, Picked, Dismissed, ask}`:
    - `pub struct PromptSetup { pub title: String, pub scopes: Vec<Scope>, pub note: Option<&'static str>, pub guests: bool, pub notify: bool }`
    - `pub type Picked = Rc<dyn Fn(Scope, bool, &mut Window, &mut App)>` (the scope, and whether to email guests)
    - `pub type Dismissed = Rc<dyn Fn(&mut Window, &mut App)>`
    - `pub fn ask(setup: PromptSetup, picked: Picked, dismissed: Dismissed, window: &mut Window, cx: &mut App)`
  - Element IDs `scope-this`, `scope-following`, `scope-all`, `scope-notify`; keys `1`, `2`, `3`, `enter`, `up`, `down`, `escape`.
  - `editing_tests::{Rig, item, lunch, with_guests, patch_of}` visible to `series_tests`.

- [ ] **Step 1: Let the new test file use the rig**

In `crates/takt/src/ui/editing_tests.rs`, change `struct Rig` to `pub(super) struct Rig`, its fields `db`, `view` and `today` to `pub(super)`, every `fn` in `impl Rig` to `pub(super) fn`, and the free functions `item`, `lunch`, `with_guests` and `patch_of` to `pub(super) fn`.

In `crates/takt/src/ui/mod.rs`, add `mod scope_prompt;` after `mod mini_calendar;` and, after the `editing_tests` lines:

```rust
#[cfg(test)]
mod series_tests;
```

- [ ] **Step 2: Write the failing tests**

Create `crates/takt/src/ui/series_tests.rs`:

```rust
//! Repeating events through a headless window: the scope prompt from delete,
//! drop, reply and save, and the Repeats field.

use chrono::{NaiveDate, TimeDelta, Utc};
use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use takt_store::When;
use takt_sync::{InstanceOf, WriteOp};

use super::editing_tests::{Rig, lunch, patch_of, with_guests};
use crate::view::ViewKind;

/// "Lunch" every day at 12:00 UTC since the day before yesterday, so that
/// today's occurrence is the third.
fn daily(today: NaiveDate) -> Value {
    let mut series = lunch(today - TimeDelta::days(2));
    series["id"] = "daily".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
    series
}

fn instance(today: NaiveDate) -> String {
    format!("daily_{}T120000Z", today.format("%Y%m%d"))
}

/// The rule of `daily` ended before today's occurrence.
fn ended(today: NaiveDate) -> Value {
    let yesterday = (today - TimeDelta::days(1)).format("%Y%m%d");
    json!({"recurrence": [format!("RRULE:FREQ=DAILY;UNTIL={yesterday}T235959Z")]})
}

fn open(events: &[Value], cx: &mut TestAppContext) -> (Rig, NaiveDate) {
    let today = Utc::now().date_naive();
    (Rig::open(ViewKind::Day, events, cx), today)
}

// ---- Delete ----

#[gpui_kit::test]
fn delete_asks_which_events_and_each_key_picks_one(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.no_write();
    rig.press("1", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: instance(today),
            instance: Some(InstanceOf {
                series_id: "daily".into(),
                original_start: When::At(today.and_hms_opt(12, 0, 0).unwrap().and_utc()),
            }),
        }
    );

    rig.press("delete", cx);
    rig.press("3", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "daily".into(),
            instance: None
        }
    );

    rig.press("delete", cx);
    rig.press("2", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert_eq!(patch, &ended(today));
}

#[gpui_kit::test]
fn enter_takes_the_focused_choice_and_the_arrows_move_it(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.press("enter", cx);
    assert!(matches!(rig.write().op, WriteOp::Delete { instance: Some(_), .. }));

    rig.press("delete", cx);
    rig.press("down", cx);
    rig.press("down", cx);
    rig.press("enter", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "daily".into(),
            instance: None
        }
    );

    rig.press("delete", cx);
    rig.click("scope-following", cx);
    assert!(matches!(rig.write().op, WriteOp::Update { .. }));
}

#[gpui_kit::test]
fn the_first_occurrence_is_not_offered_this_and_following(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let mut series = lunch(today);
    series["id"] = "daily".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
    let (rig, _) = open(&[series], cx);
    rig.click(rig.block(&instance(today)), cx);
    rig.press("delete", cx);
    rig.press("2", cx);
    rig.no_write();
    rig.press("3", cx);
    assert!(matches!(rig.write().op, WriteOp::Delete { instance: None, .. }));
}

#[gpui_kit::test]
fn a_series_with_guests_has_the_email_tick_box(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[with_guests(daily(today), true)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.press("3", cx);
    assert!(rig.write().notify_guests, "ticked to begin with");

    rig.press("delete", cx);
    rig.click("scope-notify", cx);
    rig.press("3", cx);
    assert!(!rig.write().notify_guests);
}

#[gpui_kit::test]
fn a_single_event_still_gets_the_yes_or_no_question(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[lunch(today)], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("delete", cx);
    rig.no_write();
    rig.click("ok", cx);
    assert!(matches!(rig.write().op, WriteOp::Delete { instance: None, .. }));
}

// ---- Drop ----

#[gpui_kit::test]
fn a_drop_asks_and_all_events_goes_to_the_series(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert!(patch.get("start").is_some() && patch.get("end").is_some(), "{patch}");
    // The series keeps its first day and takes the new time of day.
    let first = today - TimeDelta::days(2);
    assert_eq!(patch["start"]["dateTime"], format!("{first}T15:00:00Z"));
    assert_eq!(patch["end"]["dateTime"], format!("{first}T16:00:00Z"));
}

#[gpui_kit::test]
fn a_drop_for_this_event_goes_to_the_occurrence(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("1", cx);
    let request = rig.write();
    let (event_id, etag, _) = patch_of(&request);
    assert_eq!(event_id, instance(today));
    assert_eq!(etag, None);
}

#[gpui_kit::test]
fn escape_after_a_drop_sends_nothing_and_clears_the_preview(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    assert!(cx.read(|cx| rig.view.read(cx).drag.is_some()), "the preview waits");
    rig.press("escape", cx);
    rig.no_write();
    assert!(cx.read(|cx| rig.view.read(cx).drag.is_none()), "the preview is gone");
}

// ---- Reply ----

#[gpui_kit::test]
fn a_reply_is_for_this_event_or_all_events(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[with_guests(daily(today), false)], cx);
    rig.click(rig.block(&instance(today)), cx);
    rig.click("detail-reply-accepted", cx);
    rig.no_write();
    rig.press("2", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    assert!(!request.notify_guests, "a reply never emails");
    let (event_id, _, patch) = patch_of(&request);
    assert_eq!(event_id, "daily");
    assert_eq!(patch["attendees"][0]["responseStatus"], "accepted");
    assert_eq!(patch.as_object().unwrap().len(), 1, "only the reply: {patch}");
}
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p takt --lib ui::series_tests`
Expected: the tests compile (the rig is visible) and fail: `delete` on an occurrence still shows the yes/no dialog, so `press("1")` sends nothing and `rig.write()` panics with "expected a write".

- [ ] **Step 4: Bind the prompt's keys**

In `crates/takt/src/keys.rs`, add to the `actions!` list after `CancelEdit`:

```rust
        CancelEdit,
        ScopeThis,
        ScopeFollowing,
        ScopeAll,
        ScopeConfirm,
        ScopeNext,
        ScopePrevious
```

add below `EDITOR_CONTEXT`:

```rust
/// Key context of the prompt that asks which events of a series to change.
pub const SCOPE_CONTEXT: &str = "ScopePrompt";
```

and add to `bind`, after the editor's three bindings:

```rust
        // The scope prompt. The digits always mean the same scope, whether
        // or not all three are listed.
        KeyBinding::new("1", ScopeThis, Some(SCOPE_CONTEXT)),
        KeyBinding::new("2", ScopeFollowing, Some(SCOPE_CONTEXT)),
        KeyBinding::new("3", ScopeAll, Some(SCOPE_CONTEXT)),
        KeyBinding::new("enter", ScopeConfirm, Some(SCOPE_CONTEXT)),
        KeyBinding::new("down", ScopeNext, Some(SCOPE_CONTEXT)),
        KeyBinding::new("up", ScopePrevious, Some(SCOPE_CONTEXT)),
```

- [ ] **Step 5: Write the prompt**

Create `crates/takt/src/ui/scope_prompt.rs`:

```rust
//! The question asked before a change to a repeating event: this event,
//! this and the following ones, or all of them.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::keys::{
    SCOPE_CONTEXT, ScopeAll, ScopeConfirm, ScopeFollowing, ScopeNext, ScopePrevious, ScopeThis,
};
use crate::series::Scope;

pub struct PromptSetup {
    /// The dialog's title, naming the action: "Delete repeating event".
    pub title: String,
    /// The scopes that fit the change, in the order to list them.
    pub scopes: Vec<Scope>,
    /// A line under the choices, about what a wider scope resets.
    pub note: Option<&'static str>,
    /// Show the "Email guests" tick box.
    pub guests: bool,
    /// Whether that box starts ticked.
    pub notify: bool,
}

/// Called with the scope, and whether to email the guests.
pub type Picked = Rc<dyn Fn(Scope, bool, &mut Window, &mut App)>;
/// Called when the prompt goes away without an answer.
pub type Dismissed = Rc<dyn Fn(&mut Window, &mut App)>;

struct ScopePrompt {
    scopes: Vec<Scope>,
    /// The choice `Enter` takes, as an index into `scopes`.
    focused: usize,
    note: Option<&'static str>,
    guests: bool,
    notify: bool,
    picked: Picked,
    /// Set once an answer was given, so closing the dialog is not a dismissal.
    answered: Rc<Cell<bool>>,
    focus: FocusHandle,
    took_focus: bool,
}

fn parts(scope: Scope) -> (&'static str, &'static str, &'static str) {
    match scope {
        Scope::This => ("scope-this", "1", "This event"),
        Scope::Following => ("scope-following", "2", "This and following events"),
        Scope::All => ("scope-all", "3", "All events"),
    }
}

impl ScopePrompt {
    fn pick(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if !self.scopes.contains(&scope) || self.answered.replace(true) {
            return;
        }
        (self.picked)(scope, self.guests && self.notify, window, cx);
        window.close_dialog(cx);
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.scopes.len() as isize;
        self.focused = (self.focused as isize + by).rem_euclid(count) as usize;
        cx.notify();
    }
}

impl Render for ScopePrompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The dialog takes the focus when it opens; the prompt needs it for
        // its keys.
        if !self.took_focus {
            self.took_focus = true;
            window.focus(&self.focus, cx);
        }
        let theme = cx.theme().clone();
        let mut rows = Vec::with_capacity(self.scopes.len());
        for (index, scope) in self.scopes.clone().into_iter().enumerate() {
            let (id, key, label) = parts(scope);
            rows.push(
                h_flex()
                    .id(id)
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(index == self.focused, |row| row.bg(theme.accent))
                    .child(
                        div()
                            .w(px(16.))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(key),
                    )
                    .child(div().text_sm().child(label))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(scope, window, cx))),
            );
        }
        v_flex()
            .key_context(SCOPE_CONTEXT)
            .track_focus(&self.focus)
            .gap_1()
            .on_action(cx.listener(|this, _: &ScopeThis, window, cx| {
                this.pick(Scope::This, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ScopeFollowing, window, cx| {
                this.pick(Scope::Following, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ScopeAll, window, cx| {
                this.pick(Scope::All, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ScopeConfirm, window, cx| {
                if let Some(scope) = this.scopes.get(this.focused).copied() {
                    this.pick(scope, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ScopeNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ScopePrevious, _, cx| this.step(-1, cx)))
            .children(rows)
            .when(self.guests, |column| {
                column.child(
                    div().pt_2().child(
                        Checkbox::new("scope-notify")
                            .label("Email guests")
                            .checked(self.notify)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.notify = *checked;
                                cx.notify();
                            })),
                    ),
                )
            })
            .when_some(self.note, |column, note| {
                column.child(
                    div()
                        .pt_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(note),
                )
            })
    }
}

/// Asks which events of a series a change applies to. Exactly one of
/// `picked` and `dismissed` is called, once.
pub fn ask(
    setup: PromptSetup,
    picked: Picked,
    dismissed: Dismissed,
    window: &mut Window,
    cx: &mut App,
) {
    let answered = Rc::new(Cell::new(false));
    let title = setup.title.clone();
    let prompt = cx.new(|cx| ScopePrompt {
        scopes: setup.scopes,
        focused: 0,
        note: setup.note,
        guests: setup.guests,
        notify: setup.notify,
        picked,
        answered: answered.clone(),
        focus: cx.focus_handle(),
        took_focus: false,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (answered, dismissed) = (answered.clone(), dismissed.clone());
        dialog
            .title(title.clone())
            .child(prompt.clone())
            .on_close(move |_, window, cx| {
                if !answered.replace(true) {
                    dismissed(window, cx);
                }
            })
    });
}
```

`Dialog` implements `ParentElement`, so `.child(prompt)` puts the prompt in its body; `Escape` and the close button are the dialog's own and end in `on_close`.

- [ ] **Step 6: `Existing` knows its series, and `prepare` fills it**

In `crates/takt/src/ui/editor.rs`, add `use crate::series::SeriesOf;` and, in `struct Existing` after `instance`:

```rust
    /// Set for an occurrence whose series is in the cache: the change can
    /// then also be made to the following or to all events.
    pub series: Option<SeriesOf>,
```

In `crates/takt/src/ui/editing.rs`:

Extend the imports: `exception_raw` in the `crate::draft` list, and

```rust
use crate::series::{self, Edit, Facts, Occurrence, Scope, SeriesOf};
use crate::ui::scope_prompt::{self, Dismissed, Picked, PromptSetup};
```

Give `struct Read` a field `series: Option<Value>,` after `raw`, and make `read_for_edit` fill it. Replace its `let raw = match event { ... };` block with:

```rust
    let mut series = None;
    let raw = match event {
        Some((account, calendar, id)) => {
            let raw = store.event_raw(&account, &calendar, &id)?;
            // A changed occurrence has a row of its own; its series is
            // read too, so the change can reach the other occurrences.
            if let Some(series_id) = raw.as_ref().and_then(|r| r["recurringEventId"].as_str()) {
                series = store.event_raw(&account, &calendar, series_id)?;
            }
            raw
        }
        None => None,
    };
```

and `Ok(Read { raw, palettes })` with `Ok(Read { raw, series, palettes })`.

Replace `prepare` with:

```rust
/// The event as writes see it. An occurrence the series generates has no
/// row of its own: it is read as the series with that occurrence's times and
/// written through its instance ID. `series` is the series of a changed
/// occurrence, which has a row of its own.
pub(super) fn prepare(
    raw: Option<Value>,
    series: Option<Value>,
    event: &EventRef,
) -> Result<Existing, String> {
    let raw = raw.ok_or("This event is no longer in takt's cache.")?;
    let repeats = raw["recurrence"]
        .as_array()
        .is_some_and(|rules| !rules.is_empty());
    if repeats && event.instance_id == event.event_id {
        return Err(
            "takt cannot read this event's repeat rule. Change it in Google Calendar.".into(),
        );
    }
    if repeats {
        return Ok(Existing {
            event_id: event.instance_id.clone(),
            etag: None,
            original: occurrence_raw(&raw, &event.instance_id, event.start, event.end),
            instance: Some(InstanceOf {
                series_id: event.event_id.clone(),
                original_start: event.start,
            }),
            series: Some(SeriesOf {
                id: event.event_id.clone(),
                raw,
                original_start: event.start,
            }),
        });
    }
    // Without its series in the cache, a changed occurrence is edited as
    // the single event it also is.
    let of = series
        .filter(|series| series["recurrence"].is_array())
        .and_then(|series| {
            Some(SeriesOf {
                id: raw["recurringEventId"].as_str()?.to_owned(),
                original_start: series::when_of(&raw["originalStartTime"])?,
                raw: series,
            })
        });
    let original = match &of {
        Some(of) => exception_raw(&raw, &of.raw),
        None => raw,
    };
    Ok(Existing {
        event_id: event.event_id.clone(),
        etag: original["etag"].as_str().map(str::to_owned),
        original,
        instance: None,
        series: of,
    })
}
```

Update the four callers: `prepare(read.raw, &event)` becomes `prepare(read.raw, read.series, &event)` in `edit_event`, `delete_event`, `reply` and `move_event`. In `edit_event` the closure uses `read.palettes` after `read.raw` and `read.series` are moved out; that is a partial move of a local and compiles.

In the tests at the bottom of `editing.rs`, change every `prepare(Some(x), &e)` to `prepare(Some(x), None, &e)` and add:

```rust
    #[test]
    fn an_exception_without_its_series_is_edited_alone() {
        let row = json!({
            "id": "m_20261027T120000Z", "etag": "\"5\"", "recurringEventId": "m",
            "originalStartTime": {"dateTime": "2026-10-27T12:00:00Z"},
            "start": {"dateTime": "2026-10-28T12:00:00Z"},
            "end": {"dateTime": "2026-10-28T13:00:00Z"}
        });
        let event = event("m_20261027T120000Z", "m_20261027T120000Z");
        let alone = prepare(Some(row.clone()), None, &event).unwrap();
        assert!(alone.series.is_none() && alone.instance.is_none());
        assert_eq!(alone.etag.as_deref(), Some("\"5\""));
        assert!(alone.original.get("recurrence").is_none());

        let series = json!({
            "id": "m", "etag": "\"1\"",
            "start": {"dateTime": "2026-10-06T12:00:00Z"},
            "end": {"dateTime": "2026-10-06T13:00:00Z"},
            "recurrence": ["RRULE:FREQ=WEEKLY"]
        });
        let with = prepare(Some(row), Some(series.clone()), &event).unwrap();
        let of = with.series.expect("the series is known");
        assert_eq!(of.id, "m");
        assert_eq!(
            of.original_start,
            When::At("2026-10-27T12:00:00Z".parse().unwrap()),
            "where the rule placed it, not where it was moved to"
        );
        assert_eq!(with.original["recurrence"], series["recurrence"]);
        assert_eq!(with.etag.as_deref(), Some("\"5\""), "its own etag");
    }
```

- [ ] **Step 7: Ask the scope for delete, drop and reply**

In `crates/takt/src/ui/editing.rs`, add above `impl MainView`:

```rust
/// A change to an occurrence of a series made without the editor, kept
/// while the scope is asked.
struct Quick {
    event: EventRef,
    existing: Existing,
    /// The occurrence as changed. `None` deletes.
    draft: Option<EventDraft>,
    reply: bool,
    title: String,
    /// What to say when it fails, e.g. "The event was not moved".
    failed: &'static str,
    closes_editor: bool,
}
```

and inside `impl MainView`, before `delete_event`:

```rust
    /// Asks which events of the series a quick change applies to, then
    /// sends it. A dismissed prompt removes a drag's preview.
    fn ask_scope(&mut self, quick: Quick, window: &mut Window, cx: &mut Context<Self>) {
        let Some(of) = quick.existing.series.clone() else {
            return;
        };
        let tz = self.model.read(cx).tz;
        let facts = match &quick.draft {
            Some(draft) => Facts {
                reply: quick.reply,
                ..series::facts(&quick.existing.original, draft, tz)
            },
            None => Facts::default(),
        };
        let offered = series::scopes(&of, facts);
        let setup = PromptSetup {
            title: quick.title.clone(),
            note: quick
                .draft
                .as_ref()
                .and_then(|_| series::note(facts, &offered)),
            scopes: offered,
            guests: !quick.reply && has_guests_to_notify(&quick.existing.original),
            notify: true,
        };
        let this = cx.entity().downgrade();
        let picked: Picked = {
            let this = this.clone();
            Rc::new(move |scope, notify, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.send_quick(&quick, &of, scope, notify, window, cx)
                });
            })
        };
        let dismissed: Dismissed = Rc::new(move |_, cx| {
            let _ = this.update(cx, |view, cx| {
                view.drag = None;
                cx.notify();
            });
        });
        scope_prompt::ask(setup, picked, dismissed, window, cx);
    }

    fn send_quick(
        &mut self,
        quick: &Quick,
        of: &SeriesOf,
        scope: Scope,
        notify: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tz = self.model.read(cx).tz;
        let existing = &quick.existing;
        let new_id = takt_google::new_event_id();
        let op = match &quick.draft {
            None => match scope {
                Scope::This => Ok(Some(WriteOp::Delete {
                    event_id: existing.event_id.clone(),
                    instance: existing.instance.clone(),
                })),
                Scope::Following => series::end_before(of, tz).map(Some).ok_or_else(|| {
                    "takt cannot end this repeat rule. Change it in Google Calendar.".to_owned()
                }),
                Scope::All => Ok(Some(series::delete_all(of))),
            },
            Some(draft) => series::write(
                scope,
                &Edit {
                    series: of,
                    occurrence: Occurrence {
                        id: &existing.event_id,
                        etag: existing.etag.as_deref(),
                        raw: &existing.original,
                    },
                    draft,
                    display: tz,
                    request_id: "",
                    new_id: &new_id,
                    move_to: None,
                },
            ),
        };
        match op {
            Ok(Some(op)) => self.send_write(
                quick.event.account_id.clone(),
                quick.event.calendar_id.clone(),
                op,
                notify,
                Pending::Quick {
                    failed: quick.failed,
                    closes_editor: quick.closes_editor,
                },
            ),
            Ok(None) => {
                self.drag = None;
                cx.notify();
            }
            Err(message) => {
                self.drag = None;
                self.notice(message, window, cx);
            }
        }
    }
```

Then branch into it from the three actions.

In `delete_event`, directly after `let existing = match prepare(...) { ... };`:

```rust
                let closes_editor = view.editing.as_ref() == Some(&event);
                if existing.series.is_some() {
                    return view.ask_scope(
                        Quick {
                            title: format!("Delete repeating event \"{}\"", event.title),
                            event,
                            existing,
                            draft: None,
                            reply: false,
                            failed: "The event was not deleted",
                            closes_editor,
                        },
                        window,
                        cx,
                    );
                }
```

and delete the later, now duplicate `let closes_editor = ...;` line.

In `reply`, directly after `let (existing, draft) = match prepared { ... };`:

```rust
                if existing.series.is_some() {
                    return view.ask_scope(
                        Quick {
                            title: format!("Reply to repeating event \"{}\"", event.title),
                            event,
                            existing,
                            draft: Some(draft),
                            reply: true,
                            failed: "Your reply was not saved",
                            closes_editor: false,
                        },
                        window,
                        cx,
                    );
                }
```

In `move_event`, after the block that returns when the patch is empty (`if patch.as_object().is_none_or(...) { view.drag = None; cx.notify(); return; }`):

```rust
                if existing.series.is_some() {
                    return view.ask_scope(
                        Quick {
                            title: format!("Move repeating event \"{}\"", event.title),
                            event,
                            existing,
                            draft: Some(draft),
                            reply: false,
                            failed: "The event was not moved",
                            closes_editor: false,
                        },
                        window,
                        cx,
                    );
                }
```

- [ ] **Step 8: Update the one existing test the prompt changes**

In `crates/takt/src/ui/editing_tests.rs`, in `an_occurrence_is_edited_and_deleted_on_its_own`, the delete now asks the scope. Replace

```rust
    rig.click("editor-delete", cx);
    rig.click("ok", cx);
```

with

```rust
    rig.click("editor-delete", cx);
    rig.press("1", cx);
```

The series in that test starts today, so its only choices are "this event" and "all events".

- [ ] **Step 9: Run the tests**

Run: `cargo test -p takt --lib`
Expected: all pass, including the nine in `ui::series_tests` and `an_exception_without_its_series_is_edited_alone`.

If the digit keys do nothing in the tests, the prompt did not get the focus: check that `ScopePrompt::render` runs (the dialog shows the child) and that `window.focus` is reached.

- [ ] **Step 10: Lint and commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/keys.rs crates/takt/src/ui
git commit -m "feat(takt): ask which events of a series a delete, drop or reply applies to"
```

---

### Task 10: The Repeats field, and saving through the prompt

**Files:**
- Create: `crates/takt/src/ui/repeat_fields.rs`
- Modify: `crates/takt/src/ui/mod.rs` (add `mod repeat_fields;` after `mod month_grid;`)
- Modify: `crates/takt/src/ui/editor.rs` (struct at 112, `new` at 214, `align_end` at 429, `read` near 608, `save` at 633, `rebase` at 707, `header`/`remarks` at 757–786, the render at 1296; make `choice` and `section` `pub(crate)`)
- Modify: `crates/takt/src/ui/editing.rs` (`on_editor_event` at 631, `on_write_done` at 720, `rebase_editor` at 774)
- Modify: `crates/takt/src/ui/editing_tests.rs` (one existing test)
- Modify: `crates/takt/src/ui/series_tests.rs` (append tests)

**Interfaces:**
- Consumes: `rule::{Repeat, Rule, Freq, On, End, presets, nth_in_month, is_last_in_month}`, `scope_prompt::ask`, `series::{facts, scopes, note, write, Edit, Occurrence, Facts}`, `detail::describe_recurrence_line`.
- Produces:
  - `EventEditor.repeat: RepeatFields`, `EventEditor::set_repeat(&mut self, repeat: Repeat, custom: bool, window, cx)`, `EventEditor::repeat_label(&self, cx: &App) -> String`
  - `EventEditor::rebase(&mut self, current: Existing, cx)` (was `current: Value`)
  - Saving an occurrence whose series is known opens the scope prompt titled "Save repeating event".
  - Element IDs `editor-repeat`, `editor-repeat-unit-<days|weeks|months|years>`, `editor-repeat-day-<Mon..Sun>`, `editor-repeat-monthly-<day|nth|last>`, `editor-repeat-end-<never|on|after>`.

- [ ] **Step 1: Write the failing tests**

Append to `crates/takt/src/ui/series_tests.rs`:

```rust
// ---- The editor ----

use chrono::{DateTime, Datelike as _, Weekday};
use takt_sync::WriteError;

use crate::rule::{End, Freq, On, Repeat, Rule};

fn rule(freq: Freq, on: On) -> Repeat {
    Repeat::Simple(Rule {
        freq,
        interval: 1,
        on,
        end: End::Never,
    })
}

fn code(day: Weekday) -> &'static str {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][day.num_days_from_monday() as usize]
}

/// Sets the editor's repeat as choosing from the select or filling the
/// Custom rows would.
fn set_repeat(rig: &Rig, repeat: Repeat, custom: bool, cx: &mut TestAppContext) {
    let editor = rig.editor(cx).expect("the editor is open");
    rig.act(cx, |window, cx| {
        editor.update(cx, |editor, cx| editor.set_repeat(repeat, custom, window, cx));
    });
}

#[gpui_kit::test]
fn a_new_event_can_repeat(cx: &mut TestAppContext) {
    let (rig, _) = open(&[], cx);
    rig.press("c", cx);
    rig.input("Standup", cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    rig.press("enter", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    let start = DateTime::parse_from_rfc3339(body["start"]["dateTime"].as_str().unwrap()).unwrap();
    assert_eq!(
        body["recurrence"],
        json!([format!("RRULE:FREQ=WEEKLY;BYDAY={}", code(start.weekday()))])
    );
}

#[gpui_kit::test]
fn the_custom_rows_are_read_into_the_rule(cx: &mut TestAppContext) {
    let (rig, _) = open(&[], cx);
    rig.press("c", cx);
    rig.input("Review", cx);
    let custom = Repeat::Simple(Rule {
        freq: Freq::Weekly,
        interval: 2,
        on: On::Weekdays(vec![Weekday::Mon, Weekday::Wed]),
        end: End::Count(6),
    });
    set_repeat(&rig, custom, true, cx);
    // The interval and the count are what their inputs hold.
    rig.set(cx, |e| e.repeat.interval.clone(), "3");
    rig.set(cx, |e| e.repeat.count.clone(), "4");
    rig.click("editor-save", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    assert_eq!(
        body["recurrence"],
        json!(["RRULE:FREQ=WEEKLY;COUNT=4;INTERVAL=3;BYDAY=MO,WE"])
    );

    // A count that is not a number is a problem, not a write.
    rig.answer(request.id, None, Err(WriteError::Offline), cx);
    rig.set(cx, |e| e.repeat.count.clone(), "many");
    rig.click("editor-save", cx);
    rig.no_write();
    let editor = rig.editor(cx).unwrap();
    assert!(cx.read(|cx| editor.read(cx).problem.is_some()));
}

#[gpui_kit::test]
fn a_preset_follows_the_start_date(cx: &mut TestAppContext) {
    let (rig, today) = open(&[], cx);
    rig.press("c", cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    let editor = rig.editor(cx).unwrap();
    let label = |cx: &mut TestAppContext| cx.read(|cx| editor.read(cx).repeat_label(cx));
    let shown = label(cx);
    assert!(shown.starts_with("Weekly on "), "{shown}");

    let moved = today + TimeDelta::days(3);
    rig.set(cx, |e| e.start_date.clone(), &crate::entry::format_date(moved));
    rig.press("enter", cx);
    rig.write();
    assert_eq!(label(cx), format!("Weekly on {}", moved.weekday()));
}

#[gpui_kit::test]
fn saving_an_occurrence_asks_which_events(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");

    rig.click("editor-save", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert_eq!(patch, &json!({"summary": "Lunch out"}));
    rig.answer(request.id, None, Err(WriteError::Offline), cx);

    rig.click("editor-save", cx);
    rig.press("1", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!(event_id, instance(today));
    assert_eq!(etag, None);
    assert_eq!(patch, &json!({"summary": "Lunch out"}));
    rig.answer(request.id, None, Err(WriteError::Offline), cx);

    rig.click("editor-save", cx);
    rig.press("2", cx);
    let request = rig.write();
    let WriteOp::Split {
        series_id,
        etag,
        shorten,
        body,
    } = &request.op
    else {
        panic!("this and following is a split, got {:?}", request.op)
    };
    assert_eq!((series_id.as_str(), etag.as_deref()), ("daily", Some("\"1\"")));
    assert_eq!(shorten, &ended(today));
    assert_eq!(body["summary"], "Lunch out");
    assert_eq!(body["id"].as_str().unwrap().len(), 26);
    assert_eq!(body["recurrence"], json!(["RRULE:FREQ=DAILY"]));
}

#[gpui_kit::test]
fn a_changed_rule_cannot_be_saved_for_this_event_alone(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    rig.click("editor-save", cx);
    rig.press("1", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, _, patch) = patch_of(&request);
    assert_eq!(event_id, "daily");
    let first = today - TimeDelta::days(2);
    assert_eq!(
        patch,
        &json!({"recurrence": [format!("RRULE:FREQ=WEEKLY;BYDAY={}", code(first.weekday()))]})
    );
}

#[gpui_kit::test]
fn an_untouched_occurrence_closes_without_asking(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.click("editor-save", cx);
    rig.no_write();
    assert!(rig.editor(cx).is_none());
}

#[gpui_kit::test]
fn escape_in_the_prompt_keeps_the_editor_and_what_was_typed(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");
    rig.click("editor-save", cx);
    rig.press("escape", cx);
    rig.no_write();
    let editor = rig.editor(cx).expect("the editor stays open");
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert!(!editor.saving);
        assert_eq!(editor.title.read(cx).value().as_ref(), "Lunch out");
    });
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt --lib ui::series_tests`
Expected: does not compile: `EventEditor` has no `set_repeat`, `repeat` or `repeat_label`.

- [ ] **Step 3: Write the Repeats field's state**

Create `crates/takt/src/ui/repeat_fields.rs`:

```rust
//! The editor's Repeats field: the web's presets in a select, and the rows
//! of a custom rule under it.

use chrono::{Datelike as _, NaiveDate, Weekday};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::{format_date, parse_date};
use crate::rule::{End, Freq, On, Repeat, Rule, is_last_in_month, nth_in_month, presets};
use crate::ui::editor::{EventEditor, choice, section};

const NONE: &str = "Does not repeat";
const CUSTOM: &str = "Custom…";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndTag {
    Never,
    On,
    After,
}

pub(crate) struct RepeatFields {
    /// The rule as chosen. The interval and the end's date or count are in
    /// their inputs until the editor is read.
    pub(crate) repeat: Repeat,
    /// The Custom rows are shown.
    pub(crate) custom: bool,
    pub(crate) select: Entity<SelectState<Vec<SharedString>>>,
    pub(crate) interval: Entity<InputState>,
    pub(crate) end: EndTag,
    pub(crate) until: Entity<InputState>,
    pub(crate) count: Entity<InputState>,
    /// The event's rule in words, for one the form cannot show.
    words: String,
}

fn default_rule() -> Rule {
    Rule {
        freq: Freq::Weekly,
        interval: 1,
        on: On::Start,
        end: End::Never,
    }
}

impl RepeatFields {
    pub(crate) fn new(
        repeat: Repeat,
        words: String,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) -> Self {
        let input = |value: &str, window: &mut Window, cx: &mut Context<EventEditor>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()))
        };
        let select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let mut fields = Self {
            repeat: Repeat::None,
            custom: false,
            select,
            interval: input("1", window, cx),
            end: EndTag::Never,
            until: input("", window, cx),
            count: input("10", window, cx),
            words,
        };
        // A rule that is not one of the presets opens as Custom.
        let custom = matches!(&repeat, Repeat::Simple(rule)
            if !presets(date).iter().any(|(_, preset)| preset == rule));
        fields.set(repeat, custom, date, window, cx);
        fields
    }

    fn labels(&self, date: NaiveDate) -> Vec<SharedString> {
        if self.repeat == Repeat::Other {
            return vec![SharedString::from(self.words.clone())];
        }
        std::iter::once(NONE.to_owned())
            .chain(presets(date).into_iter().map(|(label, _)| label))
            .chain(std::iter::once(CUSTOM.to_owned()))
            .map(SharedString::from)
            .collect()
    }

    /// What the select shows for the current rule on `date`.
    pub(crate) fn label(&self, date: NaiveDate) -> String {
        match &self.repeat {
            Repeat::None => NONE.to_owned(),
            Repeat::Other => self.words.clone(),
            Repeat::Simple(_) if self.custom => CUSTOM.to_owned(),
            Repeat::Simple(rule) => presets(date)
                .into_iter()
                .find(|(_, preset)| preset == rule)
                .map_or_else(|| CUSTOM.to_owned(), |(label, _)| label),
        }
    }

    /// Rebuilds the select for `date`: the presets are named after it.
    pub(crate) fn refresh(
        &mut self,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        let labels = self.labels(date);
        let shown = self.label(date);
        let index = labels.iter().position(|label| label.as_ref() == shown);
        self.select.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(index.map(IndexPath::new), window, cx);
        });
    }

    /// Sets the rule and fills the Custom rows' inputs from it.
    pub(crate) fn set(
        &mut self,
        repeat: Repeat,
        custom: bool,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        if let Repeat::Simple(rule) = &repeat {
            let interval = rule.interval.to_string();
            self.interval
                .update(cx, |input, cx| input.set_value(interval, window, cx));
            match rule.end {
                End::Never => self.end = EndTag::Never,
                End::Until(day) => {
                    self.end = EndTag::On;
                    self.until
                        .update(cx, |input, cx| input.set_value(format_date(day), window, cx));
                }
                End::Count(count) => {
                    self.end = EndTag::After;
                    self.count.update(cx, |input, cx| {
                        input.set_value(count.to_string(), window, cx)
                    });
                }
            }
        }
        self.custom = custom && matches!(repeat, Repeat::Simple(_));
        self.repeat = repeat;
        self.refresh(date, window, cx);
    }

    /// The select's choice was made.
    pub(crate) fn choose(
        &mut self,
        label: &str,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        if label == NONE {
            self.set(Repeat::None, false, date, window, cx);
        } else if label == CUSTOM {
            let rule = match &self.repeat {
                Repeat::Simple(rule) => rule.clone(),
                _ => default_rule(),
            };
            self.set(Repeat::Simple(rule), true, date, window, cx);
        } else if let Some((_, rule)) = presets(date).into_iter().find(|(l, _)| l == label) {
            self.set(Repeat::Simple(rule), false, date, window, cx);
        }
    }

    fn rule_mut(&mut self) -> Option<&mut Rule> {
        match &mut self.repeat {
            Repeat::Simple(rule) => Some(rule),
            _ => None,
        }
    }

    fn set_freq(&mut self, freq: Freq) {
        if let Some(rule) = self.rule_mut() {
            rule.freq = freq;
            rule.on = On::Start;
        }
    }

    /// Adds or removes a weekday of a weekly rule. The last one stays.
    fn toggle_day(&mut self, day: Weekday, date: NaiveDate) {
        let Some(rule) = self.rule_mut() else {
            return;
        };
        let mut days = match &rule.on {
            On::Weekdays(days) => days.clone(),
            _ => vec![date.weekday()],
        };
        if days.contains(&day) {
            if days.len() == 1 {
                return;
            }
            days.retain(|d| *d != day);
        } else {
            days.push(day);
            days.sort_by_key(Weekday::num_days_from_monday);
        }
        rule.on = if days == [date.weekday()] {
            On::Start
        } else {
            On::Weekdays(days)
        };
    }

    /// The repeat as the fields hold it, or why they cannot be read.
    pub(crate) fn current(&self, today: NaiveDate, cx: &App) -> Result<Repeat, String> {
        let Repeat::Simple(rule) = &self.repeat else {
            return Ok(self.repeat.clone());
        };
        if !self.custom {
            return Ok(self.repeat.clone());
        }
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut rule = rule.clone();
        let interval = text(&self.interval);
        rule.interval = interval
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("\"{interval}\" is not a number to repeat every."))?;
        rule.end = match self.end {
            EndTag::Never => End::Never,
            EndTag::On => {
                let until = text(&self.until);
                End::Until(parse_date(&until, today).ok_or_else(|| {
                    format!("\"{until}\" is not a date takt can read (the repeat's end).")
                })?)
            }
            EndTag::After => {
                let count = text(&self.count);
                End::Count(
                    count
                        .parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("\"{count}\" is not a number of times."))?,
                )
            }
        };
        Ok(Repeat::Simple(rule))
    }
}

const WEEK: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

/// The week's days starting on `first`.
fn week_from(first: Weekday) -> impl Iterator<Item = Weekday> {
    let start = first.num_days_from_monday() as usize;
    (0..7).map(move |n| WEEK[(start + n) % 7])
}

fn ordinal(n: u32) -> &'static str {
    ["first", "second", "third", "fourth", "fifth"]
        .get(n as usize - 1)
        .copied()
        .unwrap_or("last")
}

/// The Repeats section of the editor, for an event starting on `date`.
pub(crate) fn render(
    editor: &EventEditor,
    date: NaiveDate,
    week_start: Weekday,
    cx: &mut Context<EventEditor>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let fields = &editor.repeat;
    let other = fields.repeat == Repeat::Other;
    let mut column = section("Repeats", cx).child(
        Select::new(&fields.select)
            .id("editor-repeat")
            .small()
            .disabled(other),
    );
    if other {
        return column.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("This rule can only be changed in Google Calendar."),
        );
    }
    let Repeat::Simple(rule) = &fields.repeat else {
        return column;
    };
    if !fields.custom {
        return column;
    }

    let units = [
        (Freq::Daily, "days"),
        (Freq::Weekly, "weeks"),
        (Freq::Monthly, "months"),
        (Freq::Yearly, "years"),
    ];
    column = column.child(
        h_flex()
            .gap_2()
            .items_center()
            .child(div().w(px(36.)).text_sm().child("Every"))
            .child(div().w(px(48.)).child(Input::new(&fields.interval).small()))
            .children(units.map(|(freq, name)| {
                choice(
                    SharedString::from(format!("editor-repeat-unit-{name}")),
                    name,
                    rule.freq == freq,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.repeat.set_freq(freq);
                    cx.notify();
                }))
            })),
    );
    match rule.freq {
        Freq::Weekly => {
            let chosen: Vec<Weekday> = match &rule.on {
                On::Weekdays(days) => days.clone(),
                _ => vec![date.weekday()],
            };
            column = column.child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().w(px(36.)).text_sm().child("On"))
                    .children(week_from(week_start).map(|day| {
                        choice(
                            SharedString::from(format!("editor-repeat-day-{day}")),
                            day.to_string(),
                            chosen.contains(&day),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.repeat.toggle_day(day, date);
                            cx.notify();
                        }))
                    })),
            );
        }
        Freq::Monthly => {
            let day = date.weekday();
            let mut ways = vec![(On::Start, "day", format!("On day {}", date.day()))];
            ways.push((
                On::Nth,
                "nth",
                format!("On the {} {day}", ordinal(nth_in_month(date))),
            ));
            if is_last_in_month(date) {
                ways.push((On::Last, "last", format!("On the last {day}")));
            }
            column = column.child(h_flex().gap_1().items_center().children(
                ways.into_iter().map(|(on, name, text)| {
                    let chosen = rule.on == on;
                    choice(
                        SharedString::from(format!("editor-repeat-monthly-{name}")),
                        text,
                        chosen,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(rule) = this.repeat.rule_mut() {
                            rule.on = on.clone();
                        }
                        cx.notify();
                    }))
                }),
            ));
        }
        Freq::Daily | Freq::Yearly => {}
    }
    let ends = [
        (EndTag::Never, "never", "Never"),
        (EndTag::On, "on", "On"),
        (EndTag::After, "after", "After"),
    ];
    column
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(div().w(px(36.)).text_sm().child("Ends"))
                .children(ends.map(|(tag, name, text)| {
                    choice(
                        SharedString::from(format!("editor-repeat-end-{name}")),
                        text,
                        fields.end == tag,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.repeat.end = tag;
                        cx.notify();
                    }))
                }))
                .when(fields.end == EndTag::On, |row| {
                    row.child(div().w(px(110.)).child(Input::new(&fields.until).small()))
                })
                .when(fields.end == EndTag::After, |row| {
                    row.child(div().w(px(48.)).child(Input::new(&fields.count).small()))
                        .child(div().text_sm().child("times"))
                }),
        )
}
```

`render` returns the same type on every path because `section` returns a `Div` and each early return is that `Div`; change the return type to `Div` if the compiler asks.

In `crates/takt/src/ui/editor.rs`, change `fn section` and `fn choice` to `pub(crate) fn`. Add `mod repeat_fields;` to `crates/takt/src/ui/mod.rs`.

- [ ] **Step 4: Put the field in the editor**

In `crates/takt/src/ui/editor.rs`:

Imports: add `use std::rc::Rc;` and

```rust
use crate::detail::describe_recurrence_line;
use crate::rule::{Repeat, start_date};
use crate::series::{self, Edit, Facts, Occurrence, Scope};
use crate::ui::repeat_fields::{self, RepeatFields};
use crate::ui::scope_prompt::{self, Picked, PromptSetup};
```

`EditorSetup` gains the week's first day, for the weekday row:

```rust
    /// The day the week starts on, for the weekday row of a custom rule.
    pub week_start: chrono::Weekday,
```

Both places that build an `EditorSetup` in `editing.rs` (`new_event` and `edit_event`) add `week_start: model.snapshot.week_start.unwrap_or(chrono::Weekday::Mon),` beside `use_24h`; read it into a local next to `use_24h` where the model is borrowed.

`struct EventEditor` gains, after `pub(crate) notify: bool,`:

```rust
    pub(crate) repeat: RepeatFields,
    week_start: chrono::Weekday,
    /// The ID a split's new series gets. One per editor, so that a save
    /// sent again finds what the first attempt made.
    split_id: String,
```

In `EventEditor::new`, destructure `week_start` from the setup, and before the `Self { ... }` literal build the fields:

```rust
        let words = existing
            .as_ref()
            .and_then(|e| e.series.as_ref().map(|s| &s.raw).or(Some(&e.original)))
            .and_then(|raw| raw["recurrence"].as_array())
            .map(|lines| {
                lines
                    .iter()
                    .filter_map(Value::as_str)
                    .map(describe_recurrence_line)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        let repeat = RepeatFields::new(
            draft.repeat.clone(),
            words,
            start_date(&draft.time),
            window,
            cx,
        );
```

add to `subscriptions`:

```rust
            cx.subscribe_in(
                &repeat.select,
                window,
                |this, _, event: &SelectEvent<Vec<SharedString>>, window, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let date = this.start_day(cx);
                    this.repeat.choose(label.as_ref(), date, window, cx);
                    cx.notify();
                },
            ),
```

and add to the literal `repeat,`, `week_start,` and `split_id: takt_google::new_event_id(),`.

Add these methods to `impl EventEditor`:

```rust
    /// The day the event starts on as typed, else as the editor opened.
    pub(crate) fn start_day(&self, cx: &App) -> NaiveDate {
        self.date(&self.start_date, "start", cx)
            .unwrap_or_else(|_| start_date(&self.initial.time))
    }

    /// Sets the repeat, as choosing from the select or filling the Custom
    /// rows does.
    pub(crate) fn set_repeat(
        &mut self,
        repeat: Repeat,
        custom: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let date = self.start_day(cx);
        self.repeat.set(repeat, custom, date, window, cx);
        cx.notify();
    }

    /// What the Repeats select shows.
    pub(crate) fn repeat_label(&self, cx: &App) -> String {
        self.repeat.label(self.start_day(cx))
    }
```

At the end of `align_end`, whatever path it took, the presets must be renamed for the start date. Rename the existing function body into `fn align_end_time(&mut self, window, cx)` and make `align_end`:

```rust
    /// Moves the end by as much as the start moved since the last call, and
    /// names the repeat presets after the start date.
    fn align_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.align_end_time(window, cx);
        let date = self.start_day(cx);
        self.repeat.refresh(date, window, cx);
    }
```

In `read`, replace the line added in Task 5, `repeat: self.initial.repeat.clone(),`, with `repeat: self.repeat.current(self.today, cx)?,`.

In the render, after `.child(when)`, add:

```rust
                .child(repeat_fields::render(self, self.start_day(cx), self.week_start, cx))
```

If the borrow checker rejects `self` and `cx` together there, compute `let repeats = repeat_fields::render(self, date, self.week_start, cx).into_any_element();` at the top of `render`, next to `let theme = ...`, and add `.child(repeats)`.

- [ ] **Step 5: Save an occurrence through the prompt**

In `save`, the `match &self.existing` gains an arm before `Some(existing) =>`:

```rust
            Some(existing) if existing.series.is_some() => {
                return self.ask_scope(draft, request_id, window, cx);
            }
```

Add to `impl EventEditor`:

```rust
    /// Asks which events of the series the edit applies to. With nothing
    /// changed, just closes.
    fn ask_scope(
        &mut self,
        draft: EventDraft,
        request_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(existing) = &self.existing else {
            return;
        };
        let Some(of) = &existing.series else {
            return;
        };
        let calendar_changed = self.calendar != self.home;
        let facts = Facts {
            calendar_changed,
            ..series::facts(&existing.original, &draft, self.tz)
        };
        let own = draft.patch(&existing.original, self.tz, &request_id);
        let untouched = own.as_object().is_none_or(|fields| fields.is_empty());
        if untouched && !facts.rule_changed && !calendar_changed {
            cx.emit(EditorEvent::Close);
            return;
        }
        let offered = series::scopes(of, facts);
        let setup = PromptSetup {
            title: "Save repeating event".into(),
            note: series::note(facts, &offered),
            scopes: offered,
            guests: draft.guests.iter().any(|g| !g.is_self),
            notify: self.notify,
        };
        self.problem = None;
        let this = cx.entity().downgrade();
        let picked: Picked = Rc::new(move |scope, notify, _, cx| {
            let _ = this.update(cx, |editor, cx| {
                editor.save_scoped(scope, notify, &draft, &request_id, cx)
            });
        });
        scope_prompt::ask(setup, picked, Rc::new(|_, _| {}), window, cx);
        cx.notify();
    }

    fn save_scoped(
        &mut self,
        scope: Scope,
        notify_guests: bool,
        draft: &EventDraft,
        request_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(existing) = &self.existing else {
            return;
        };
        let Some(of) = &existing.series else {
            return;
        };
        let home = &self.calendars[self.home];
        let move_to =
            (self.calendar != self.home).then(|| self.calendars[self.calendar].calendar_id.clone());
        let edit = Edit {
            series: of,
            occurrence: Occurrence {
                id: &existing.event_id,
                etag: existing.etag.as_deref(),
                raw: &existing.original,
            },
            draft,
            display: self.tz,
            request_id,
            new_id: &self.split_id,
            move_to,
        };
        match series::write(scope, &edit) {
            Ok(Some(op)) => {
                let request = SaveRequest {
                    account_id: home.account_id.clone(),
                    calendar_id: home.calendar_id.clone(),
                    op,
                    notify_guests,
                };
                self.saving = true;
                cx.emit(EditorEvent::Save(Box::new(request)));
            }
            Ok(None) => cx.emit(EditorEvent::Close),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }
```

`header` and `remarks`: an occurrence whose series is known is no longer "this occurrence only". Replace the `header` arm `Some(existing) if existing.instance.is_some() => "Edit this occurrence",` with

```rust
            Some(existing) if existing.series.is_none() && existing.instance.is_some() => {
                "Edit this occurrence"
            }
```

and in `remarks` replace the first `if` with:

```rust
        if existing.series.is_some() {
            remarks.push("Part of a repeating event. Saving asks which events to change.".into());
        } else if existing.instance.is_some() || raw["recurringEventId"].is_string() {
            remarks
                .push("Part of a repeating event. Changes apply to this occurrence only.".into());
        }
```

In the render, the calendar select is enabled again for an occurrence whose series is known. Replace `.disabled(occurrence || self.calendars.len() < 2)` with:

```rust
                            .disabled(
                                self.calendars.len() < 2
                                    || (occurrence
                                        && self.existing.as_ref().is_some_and(|e| e.series.is_none())),
                            ),
```

- [ ] **Step 6: A conflict reads the event again through `prepare`**

A save for all events is answered about the series, so the editor cannot be rebased onto one row's JSON any more.

In `crates/takt/src/ui/editor.rs`, change `rebase` to take the prepared event:

```rust
    /// The event changed in Google in a field this edit also changes. The
    /// inputs stay; the next save is compared with `current`, Google's
    /// version, and so puts the typed values over it.
    pub fn rebase(&mut self, current: Existing, cx: &mut Context<Self>) {
        self.saving = false;
        let Some(existing) = &self.existing else {
            return;
        };
        let parts = changed_parts(&existing.original, &current.original, self.tz);
        self.notice = Some(if parts.is_empty() {
            "This event changed in Google while you were editing. Save again to keep your version."
                .into()
        } else {
            format!(
                "Changed in Google while you were editing: {}. Save again to put your version over it, or cancel to keep Google's.",
                parts.join(", ")
            )
        });
        self.existing = Some(current);
        cx.notify();
    }
```

In `crates/takt/src/ui/editing.rs`:

`on_editor_event` records the event a save was for; a split is for its series:

```rust
                let event_id = match &request.op {
                    WriteOp::Update { event_id, .. } => Some(event_id.clone()),
                    WriteOp::Split { series_id, .. } => Some(series_id.clone()),
                    _ => None,
                };
```

In `on_write_done`, the conflict arm becomes:

```rust
                    (Err(WriteError::Conflict), Some(_)) => {
                        self.rebase_editor(editor, window, cx);
                    }
```

and `rebase_editor` becomes:

```rust
    /// After a conflict the cache holds Google's version; the editor's next
    /// save is made against it.
    fn rebase_editor(
        &mut self,
        editor: Entity<EventEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = self.editing.clone() else {
            editor.update(cx, |editor, cx| {
                editor.write_failed(WriteError::Conflict.to_string(), cx)
            });
            return;
        };
        self.read_then(
            Some(&event.clone()),
            window,
            cx,
            move |_, read, _, cx| {
                editor.update(cx, |editor, cx| {
                    match prepare(read.raw, read.series, &event) {
                        Ok(current) => editor.rebase(current, cx),
                        Err(_) => editor.write_failed(WriteError::Conflict.to_string(), cx),
                    }
                });
            },
        );
    }
```

The `account_id` and `calendar_id` of `Pending::Editor` are still used for the selection after a save; if the compiler now reports `event_id` as only matched for being `Some`, leave the field as it is.

- [ ] **Step 7: Update the one existing test the prompt changes**

In `crates/takt/src/ui/editing_tests.rs`, `an_occurrence_is_edited_and_deleted_on_its_own` saves an occurrence of a series that starts today, so the prompt lists "this event" and "all events". After `rig.click("editor-save", cx);` and before `let request = rig.write();`, add:

```rust
    rig.press("1", cx);
```

- [ ] **Step 8: Run the tests**

Run: `cargo test -p takt --lib`
Expected: all pass, the seven new ones in `ui::series_tests` included.

If `a_preset_follows_the_start_date` fails on the label, `align_end` did not run for the typed date: the start date's subscription fires on `Blur` and `PressEnter`, and `save` calls `align_end` first, which is why the test saves before it reads the label.

- [ ] **Step 9: Look at it**

Run: `cargo run -p takt --example demo -- week`
Check by hand: `c` opens the editor with a Repeats select under the times; choosing "Custom…" shows the Every, On and Ends rows; double-clicking a Standup occurrence and saving a new title opens the prompt (the demo refuses the write until Task 12; the prompt and its keys are what to check here).

- [ ] **Step 10: Lint and commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/ui
git commit -m "feat(takt): add the Repeats field and save an occurrence for this, following or all events"
```

---

### Task 11: Finish a split that stopped half way

**Files:**
- Modify: `crates/takt/src/ui/main_view.rs` (fields near 66–70, their initial values near 235, the render near 850)
- Modify: `crates/takt/src/ui/editing.rs` (`send_write` at 664, `on_write_done` at 691, `on_editor_event` at 631)
- Modify: `crates/takt/src/ui/editor.rs` (`EditorEvent`, `save`, the Save button)
- Modify: `crates/takt/src/ui/series_tests.rs` (append tests)

**Interfaces:**
- Consumes: `WriteError::Unfinished` (Task 8), `SaveRequest` (already `Clone`).
- Produces:
  - `pub(super) struct Unfinished { pub request: SaveRequest, pub from_editor: bool, pub retry: Option<u64> }` in `editing.rs`
  - `MainView.unfinished: Option<Unfinished>`, `MainView.splits: HashMap<u64, SaveRequest>`
  - `MainView::send_write(...) -> u64` (the write's ID)
  - `MainView::retry_unfinished(&mut self, cx: &mut Context<Self>)`, `MainView::drop_unfinished(&mut self, cx: &mut Context<Self>)`
  - `EditorEvent::Retry`, `EventEditor::unfinished(&mut self, message: String, cx)`, `EventEditor::keep_editing(&mut self, cx)`
  - Element IDs `unfinished-retry`, `unfinished-dismiss`; the Save button reads "Finish saving" while a split from the editor is unfinished.

Sending the same request again is what finishes the job: the new series' ID is in the request, so sync's insert answers 409, reads the series the first attempt made and goes on to end the old one.

- [ ] **Step 1: Write the failing tests**

Append to `crates/takt/src/ui/series_tests.rs`:

```rust
// ---- A split that stopped half way ----

use takt_sync::WriteOutcome;

fn unfinished() -> Result<WriteOutcome, WriteError> {
    Err(WriteError::Unfinished("no connection to Google".into()))
}

fn done() -> Result<WriteOutcome, WriteError> {
    Ok(WriteOutcome {
        calendar_id: "cal".into(),
        event_id: "new".into(),
    })
}

#[gpui_kit::test]
fn an_unfinished_split_is_finished_from_the_editor(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");
    rig.click("editor-save", cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);

    let editor = rig.editor(cx).expect("the editor stays open");
    assert!(!cx.read(|cx| editor.read(cx).saving));
    assert!(rig.notice(cx).unwrap().contains("Both"), "{:?}", rig.notice(cx));

    // What is typed now is not part of the retry.
    rig.set(cx, |e| e.title.clone(), "Something else");
    rig.click("editor-save", cx);
    // No prompt this time: the click sends at once.
    let again = rig.write();
    assert_eq!(again.op, first.op, "the same request, with the same new ID");
    assert_ne!(again.id, first.id);

    rig.answer(again.id, None, done(), cx);
    assert!(rig.editor(cx).is_none(), "a finished save closes the editor");
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}

#[gpui_kit::test]
fn an_unfinished_drop_is_retried_or_left_from_the_bar(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);
    assert!(cx.read(|cx| rig.view.read(cx).drag.is_none()), "the preview is gone");
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_some()));

    rig.click("unfinished-retry", cx);
    let again = rig.write();
    assert_eq!(again.op, first.op);
    rig.answer(again.id, None, unfinished(), cx);
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_some()), "still unfinished");

    rig.click("unfinished-dismiss", cx);
    rig.no_write();
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}
```

Add a third test for a retry that fails for another reason, which must keep the request:

```rust
#[gpui_kit::test]
fn a_retry_that_fails_can_be_tried_again(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);

    rig.click("unfinished-retry", cx);
    let second = rig.write();
    rig.answer(second.id, None, Err(WriteError::Offline), cx);
    assert!(
        cx.read(|cx| rig.view.read(cx).unfinished.is_some()),
        "the request is kept"
    );

    rig.click("unfinished-retry", cx);
    let third = rig.write();
    assert_eq!(third.op, first.op);
    rig.answer(third.id, None, done(), cx);
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p takt --lib ui::series_tests::an_unfinished`
Expected: does not compile: `MainView` has no field `unfinished`.

- [ ] **Step 3: Keep a split until it is answered**

In `crates/takt/src/ui/editing.rs`, add next to `enum Pending`:

```rust
/// A split that created the new series but did not end the old one. The
/// request is kept so it can be sent again as it was.
pub(super) struct Unfinished {
    pub request: SaveRequest,
    /// It was a save from the editor, which waits for it.
    pub from_editor: bool,
    /// The write that is retrying it, while one runs.
    pub retry: Option<u64>,
}
```

and import `SaveRequest` from `crate::ui::editor`.

`send_write` must tell its caller the write's ID. Change its signature to end in `-> u64` and add `id` as its last expression, after the `if self.commands.try_send(...)` block. Its existing callers ignore the value.

In `crates/takt/src/ui/main_view.rs`, add to the struct after `pub(super) next_write: u64,`:

```rust
    /// Splits on their way to sync, by write ID.
    pub(super) splits: HashMap<u64, SaveRequest>,
    /// A split that stopped half way; see [`Unfinished`].
    pub(super) unfinished: Option<Unfinished>,
```

with `splits: HashMap::new(),` and `unfinished: None,` where the struct is built, and the imports `use crate::ui::editing::Unfinished;` and `use crate::ui::editor::SaveRequest;`.

In `send_write`, after `self.pending.insert(id, pending);`:

```rust
        if matches!(op, WriteOp::Split { .. }) {
            self.splits.insert(
                id,
                SaveRequest {
                    account_id: account_id.clone(),
                    calendar_id: calendar_id.clone(),
                    op: op.clone(),
                    notify_guests,
                },
            );
        }
```

In `on_write_done`, replace the first three lines (`let Some(pending) = ... else { return; };`) with:

```rust
        let split = self.splits.remove(&id);
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        if let (Err(WriteError::Unfinished(_)), Some(request)) = (result, split) {
            return self.hold_unfinished(request, &pending, window, cx);
        }
        // A retry that worked ends the matter. One that failed for another
        // reason leaves the request to be tried again.
        if self.unfinished.as_ref().is_some_and(|u| u.retry == Some(id)) {
            if result.is_ok() {
                self.unfinished = None;
            } else if let Some(unfinished) = &mut self.unfinished {
                unfinished.retry = None;
            }
        }
```

The rest of `on_write_done` is unchanged: the editor or the notice reports the outcome of a retry as of any write.

Add to `impl MainView`:

```rust
    fn hold_unfinished(
        &mut self,
        request: SaveRequest,
        pending: &Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const BOTH: &str = "Both the old and the new series are in Google Calendar: the new one was created, but the old one was not shortened.";
        let from_editor = matches!(pending, Pending::Editor { .. });
        self.drag = None;
        self.unfinished = Some(Unfinished {
            request,
            from_editor,
            retry: None,
        });
        if from_editor && let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.unfinished(BOTH.into(), cx));
        }
        self.notice(format!("{BOTH} Retry finishes the change."), window, cx);
    }

    /// Sends an unfinished split again, unchanged. The request is kept until
    /// a retry succeeds or the user drops it.
    pub(super) fn retry_unfinished(&mut self, cx: &mut Context<Self>) {
        let Some(unfinished) = &self.unfinished else {
            return;
        };
        if unfinished.retry.is_some() {
            // One is already on its way.
            return;
        }
        let (request, from_editor) = (unfinished.request.clone(), unfinished.from_editor);
        let pending = if from_editor && self.editor.is_some() {
            Pending::Editor {
                account_id: request.account_id.clone(),
                calendar_id: request.calendar_id.clone(),
                event_id: None,
            }
        } else {
            Pending::Quick {
                failed: "The series was not split",
                closes_editor: false,
            }
        };
        let id = self.send_write(
            request.account_id,
            request.calendar_id,
            request.op,
            request.notify_guests,
            pending,
        );
        if let Some(unfinished) = &mut self.unfinished {
            unfinished.retry = Some(id);
        }
        cx.notify();
    }

    /// "Leave both": the request is dropped and both series stay.
    pub(super) fn drop_unfinished(&mut self, cx: &mut Context<Self>) {
        self.unfinished = None;
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.keep_editing(cx));
        }
        cx.notify();
    }
```

In `on_editor_event`, add the arm:

```rust
            EditorEvent::Retry => self.retry_unfinished(cx),
```

- [ ] **Step 4: The editor offers "Finish saving"**

In `crates/takt/src/ui/editor.rs`:

Add to `enum EditorEvent`:

```rust
    /// Send the split that stopped half way again.
    Retry,
```

Add the field `finish: bool,` to `EventEditor` (initial value `false`), and the method:

```rust
    /// A split from this editor stopped half way. Save now sends the same
    /// request again; what is typed after this is not part of it.
    pub fn unfinished(&mut self, message: String, cx: &mut Context<Self>) {
        self.saving = false;
        self.finish = true;
        self.problem = Some(format!(
            "{message} \"Finish saving\" sends the same change again; anything typed since is not part of it."
        ));
        cx.notify();
    }

    /// The unfinished split was dropped: Save builds a new request again.
    pub fn keep_editing(&mut self, cx: &mut Context<Self>) {
        self.finish = false;
        self.problem = None;
        cx.notify();
    }
```

At the top of `save`, after the `if self.saving { return; }` guard:

```rust
        if self.finish {
            self.saving = true;
            cx.emit(EditorEvent::Retry);
            cx.notify();
            return;
        }
```

In the Save button, replace the label expression with:

```rust
                    .label(if self.saving {
                        "Saving…"
                    } else if self.finish {
                        "Finish saving"
                    } else {
                        "Save"
                    })
```

A retry that fails for another reason ends in `write_failed`, which shows the reason and leaves `finish` set: the main view still holds the request, so Save keeps sending it.

- [ ] **Step 5: The bar**

In `crates/takt/src/ui/main_view.rs`, at the top of `render`, before the model is borrowed:

```rust
        let unfinished_bar = self.unfinished.is_some().then(|| {
            h_flex()
                .id("unfinished")
                .px_3()
                .py_1()
                .gap_2()
                .items_center()
                .text_sm()
                .child(div().flex_1().child(
                    "A change to a repeating event stopped half way: both the old and the new series exist.",
                ))
                .child(
                    Button::new("unfinished-retry")
                        .small()
                        .primary()
                        .label("Retry")
                        .on_click(cx.listener(|this, _, _, cx| this.retry_unfinished(cx))),
                )
                .child(
                    Button::new("unfinished-dismiss")
                        .small()
                        .ghost()
                        .label("Leave both")
                        .on_click(cx.listener(|this, _, _, cx| this.drop_unfinished(cx))),
                )
                .into_any_element()
        });
```

and add `.children(unfinished_bar)` directly before `.child(status_bar::render(model, cx))`. Import `Button`, `ButtonVariants as _`, `Sizable as _` and `h_flex` from `gpui_kit::component` if `main_view.rs` does not have them yet.

- [ ] **Step 6: Run the tests**

Run: `cargo test -p takt --lib`
Expected: all pass, the three new ones included.

- [ ] **Step 7: Lint and commit**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`

```bash
git add crates/takt/src/ui
git commit -m "feat(takt): offer to finish a series split that stopped half way"
```

---

### Task 12: The demo answers all three scopes; docs

**Files:**
- Modify: `crates/takt/examples/demo.rs` (`apply` at 215–277)
- Modify: `README.md`
- Modify: `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md` (status line)

**Interfaces:**
- Consumes: `takt::draft::{merge_patch, occurrence_raw}`, `takt::series::when_of`, `WriteOp::Split`.
- Produces: a demo in which every choice of the scope prompt works. Nothing depends on this task.

- [ ] **Step 1: One occurrence**

In `crates/takt/examples/demo.rs`, add the imports `use chrono::{NaiveDate, NaiveDateTime};`, `use takt::draft::occurrence_raw;`, `use takt::series::when_of;` and `use takt_store::When;` (keep the existing `chrono` imports), and add above `apply`:

```rust
/// The series and the original start an instance ID names.
fn instance_parts(instance_id: &str) -> Option<(&str, When)> {
    let (series, stamp) = instance_id.rsplit_once('_')?;
    let start = match NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%SZ") {
        Ok(at) => When::At(at.and_utc()),
        Err(_) => When::Date(NaiveDate::parse_from_str(stamp, "%Y%m%d").ok()?),
    };
    Some((series, start))
}

/// The row Google makes for an occurrence when it is first changed.
fn new_exception(
    store: &Store,
    account: &str,
    calendar: &str,
    instance_id: &str,
) -> Result<Value, String> {
    const UNKNOWN: &str = "the demo does not know this event";
    let (series_id, start) = instance_parts(instance_id).ok_or(UNKNOWN)?;
    let series = store
        .event_raw(account, calendar, series_id)
        .map_err(|e| e.to_string())?
        .ok_or(UNKNOWN)?;
    let length = match (when_of(&series["start"]), when_of(&series["end"])) {
        (Some(from), Some(to)) => to.as_utc() - from.as_utc(),
        _ => TimeDelta::hours(1),
    };
    let end = match start {
        When::At(at) => When::At(at + length),
        When::Date(day) => When::Date(day + length),
    };
    let mut raw = occurrence_raw(&series, instance_id, start, end);
    raw["recurringEventId"] = series_id.into();
    if let Some(fields) = raw.as_object_mut() {
        fields.remove("recurrence");
    }
    Ok(raw)
}
```

In the `WriteOp::Update` arm of `apply`, replace

```rust
            let mut raw = store
                .event_raw(account, calendar, event_id)
                .map_err(|e| e.to_string())?
                .ok_or("the demo cannot change one occurrence of a repeating event")?;
```

with

```rust
            let mut raw = match store
                .event_raw(account, calendar, event_id)
                .map_err(|e| e.to_string())?
            {
                Some(raw) => raw,
                None => new_exception(store, account, calendar, event_id)?,
            };
```

- [ ] **Step 2: A split**

Replace the placeholder `WriteOp::Split { .. } => Err(...)` arm from Task 6 with:

```rust
        WriteOp::Split {
            series_id,
            shorten,
            body,
            ..
        } => {
            let mut old = store
                .event_raw(account, calendar, series_id)
                .map_err(|e| e.to_string())?
                .ok_or("the demo does not know this series")?;
            merge_patch(&mut old, shorten);
            let new_id = body["id"]
                .as_str()
                .ok_or("the new series has no id")?
                .to_owned();
            let mut changes = put(store, calendar, body.clone())?;
            changes.merge(put(store, calendar, old)?);
            Ok((changes, done(calendar, &new_id)))
        }
```

- [ ] **Step 3: Try every scope by hand**

Run: `cargo run -p takt --example demo -- week`

Check each of these on the Standup series (weekdays at 09:00) and say in the commit message that they were checked:

1. Double-click an occurrence, change the title, save, `1`: only that day's title changes.
2. The same with `3`: every day's title changes.
3. The same on a Wednesday with `2`: Wednesday and later change, Monday and Tuesday keep the old title.
4. Drag an occurrence an hour later, `3`: every day moves.
5. Select an occurrence, `Delete`, `2`: that day and later ones are gone, earlier ones stay.
6. `c`, a title, Repeats "Daily", save: the event shows on every day of the week from its start.
7. `Esc` in the prompt after a drag: the event is back where it was.

The demo does not reset occurrences changed on their own when the series changes; Google does.

- [ ] **Step 4: README**

Find the lines that describe repeating events today:

```bash
rg -n -i "occurrence|repeat|recurr|sub-project 4" README.md
```

Replace the statements that an occurrence can only be changed on its own and that the rule cannot be edited with this section, placed after the section on editing:

```markdown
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
- Occurrences changed on their own are reset when the time or the rule of their series changes, as in Google Calendar.
- A series whose rule takt cannot read cannot be changed in takt.
```

Add the three keys to the README's key table if it lists keys per context.

- [ ] **Step 5: Spec status**

In `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md`, change `Status: design approved, not implemented` to `Status: implemented on \`feat/recurrence\``.

- [ ] **Step 6: Full check**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check && typos`
Expected: all succeed.

- [ ] **Step 7: Commit**

```bash
git add crates/takt/examples/demo.rs README.md docs/superpowers/specs/2026-11-12-takt-recurrence-design.md
git commit -m "feat(takt): let the demo answer all three scopes; document repeating events"
```

- [ ] **Step 8: Hand the last two done criteria to the owner**

The spec's done criteria 3 and 4 need the owner's account: seed a fresh `takt-web` calendar (Task 2, Step 1), make the edits of S01 to S11 in takt, and compare the calendar on the web with what the recording shows; then set each preset and a custom rule in takt and open the event in the web's editor. Report which were checked and which were not. Do not mark them done on the strength of the tests.

