# Recorded from the Google Calendar web UI

`before.json` and `after.json` are snapshots of the scratch calendar `takt-web`
around the edits listed in `docs/superpowers/specs/2026-11-12-takt-recurrence-design.md`,
section 1. Recorded on 2026-11-13. The calendar's zone was UTC, so local and UTC
times coincide in these files. Email addresses are scrubbed.

To record again (PowerShell, on a new empty `takt-web` calendar):

```powershell
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email <you> --calendar takt-web --seed 2027-01-05
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email <you> --calendar takt-web --snapshot before --out crates/takt/tests/fixtures/web
# make the edits, then
cargo run -p takt-google --example capture -- --config "$env:APPDATA\takt\config\config.toml" --email <you> --calendar takt-web --snapshot after --out crates/takt/tests/fixtures/web
```

"Any occurrence" in the scenario table was 12 Jan, the 2nd occurrence, which has no
change of its own. Every seeded series has three changed occurrences: the 6th
(9 Feb) moved to 13:00, the 7th (16 Feb) deleted, the 8th (23 Feb) retitled.

A "tombstone" below is a row with `status: cancelled` and no `recurringEventId` or
`originalStartTime`: the changed occurrence's record is gone and the occurrence is
whatever the series now generates. A deleted occurrence, by contrast, is
`cancelled` and keeps `recurringEventId` and `originalStartTime`.

| # | Recorded |
|---|---|
| A1 | Presets: `S12 daily` is `RRULE:FREQ=DAILY`; `S12 weekly` is `RRULE:FREQ=WEEKLY;BYDAY=TU`; `S12 monthly nth` is `RRULE:FREQ=MONTHLY;BYDAY=1TU`; `S12 yearly` is `RRULE:FREQ=YEARLY`; `S12 weekdays` is `RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE` (days in alphabetical order). The menu offers no "monthly on day 2" preset. Custom rules: `S12 custom until` is `RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE`; `S12 custom count` is `RRULE:FREQ=DAILY;WKST=SU;COUNT=5`; `S12 custom last` is `RRULE:FREQ=MONTHLY;BYDAY=-1FR` (no `WKST`). Part order: `FREQ;WKST;UNTIL;INTERVAL;BYDAY`, with `COUNT` where `UNTIL` would be. `WKST=SU` appears on custom daily and weekly rules, not on presets or the custom monthly one. |
| A2 | "Ends on 30 Jan 2027" (the date entered for `S12 custom until`) is `UNTIL=20270130T235959Z`. An earlier recording on an `Asia/Colombo` calendar wrote the same last second as `T182959Z`, so it is the last second of the day in the event's zone, written in UTC. All-day: see A3. |
| A3 | Splits end the old series at the last second of the day before the edited occurrence: `UNTIL=20270125T235959Z` for S04, S05, S07, S08, S09; `UNTIL=20270125` for the all-day S10. |
| A4 | The old series' `COUNT` is replaced by `UNTIL`. The new series has the remaining count when only the title or time changed (S04, S05: `COUNT=7`), the full original count when the date changed (S10, and S03 below: `COUNT=10`), and whatever the Custom form said when the rule changed (S07: no `COUNT`). S09 had none and the new series has none. |
| A5 | The new series has the same set of keys as the old one (`created creator end etag eventType iCalUID id kind organizer recurrence reminders sequence start status summary updated`; the seed has no guests, Meet link or description) and a new `iCalUID` equal to `<id>@google.com`. Its `id` is `<oldId>_R<YYYYMMDDTHHMMSS>` (the edited occurrence's original start in UTC, no `Z`) when only the title changed (S04, S09), and a fresh random ID otherwise (S03, S05, S07, S10). |
| A6 | S01 (rename, all events): the series keeps all three changed occurrences, and all three take the new title, including the 8th, which had a title of its own. The 6th stays at 13:00 and the 7th stays deleted. |
| A7 | S02 (time, all events): all three changed occurrences become tombstones (moved and retitled occurrences return to the series, the deleted one comes back). S06 (rule to Tue and Thu, all events, from 12 Jan): all three are kept as they were, retitled 8th included; the rule became `RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH` and the start stayed 5 Jan. |
| A8 | Title-only splits (S04, S09): the changed occurrences after the split keep their IDs, move to the new series (`recurringEventId` is the `_R` ID) and take the new title; the 6th stays moved, the 7th stays deleted. Every other split (S05 time, S07 rule, S08 delete, S10 date): the changed occurrences after the split become tombstones and the new series has none. |
| A9 | S03 (move the 19 Jan occurrence to Wed 20 Jan, "All events" picked): the web split the series. The old series ends `UNTIL=20270118T235959Z` and keeps 5 and 12 Jan; a new random-ID series starts Wed 20 Jan with `RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE`; the old series' changed occurrences become tombstones. |
| A10 | S11 ("Does not repeat", all events, from 26 Jan): the series' ID stays, `recurrence` is removed and it becomes one event on 26 Jan 12:00–13:00; 5, 12 and 19 Jan are gone and the changed occurrences become tombstones. |

What the recording cannot tell: which of A6–A10 Google does by itself when a client
patches the series, and which the web does with calls of its own. The `_R` IDs of
A5 and A8 cannot be chosen by an API client (event IDs allow only `a-v` and `0-9`).
