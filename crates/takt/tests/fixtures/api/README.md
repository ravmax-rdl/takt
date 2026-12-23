# What Google does with series edits made through the API

`before.json` and `after.json` are snapshots of the scratch calendar `takt-api`
(zone `Asia/Colombo`) around `capture --probe`, recorded on 2026-11-13. The
probe sent only these calls, so everything else in `after.json` is Google's own
doing:

- "All events" (S01, S02, S03, S06, S11): one patch of the series.
- "This and following" (S04, S05, S07, S09, S10): insert the new series, then
  patch the old one's `recurrence` to end with `UNTIL` the day before the 4th
  occurrence. S08: only that patch.

Seeding is as in `../web/README.md`: the 6th occurrence moved to 13:00, the 7th
deleted, the 8th retitled. A tombstone is a `cancelled` row with no
`recurringEventId`.

| Scenario | Sent | Google's result | Same as the web? |
|---|---|---|---|
| S01 | `summary` | Changed occurrences kept; all three take the new title, the 8th's own title included | Yes (A6) |
| S02 | `start`, `end` an hour later | Changed occurrences become tombstones | Yes (A7) |
| S03 | `start`, `end` a day later, `BYDAY=WE` | Series starts Wed 6 Jan; changed occurrences become tombstones | No: the web splits at the edited occurrence instead (A9) |
| S06 | `recurrence` Tue and Thu | Changed occurrences kept as they were | Yes (A7) |
| S11 | `recurrence: null`, `start`, `end` on 26 Jan | One event on 26 Jan, same ID; changed occurrences become tombstones | Yes (A10) |
| S04, S09 | new series retitled; old series `UNTIL=20270125T182959Z` | Old series' changed occurrences after the split become tombstones; the new series has none | No: the web moves them to the new series, retitled (A8) |
| S05, S07, S10 | new series moved / new rule / a day later; old series ends | Changed occurrences after the split become tombstones | Yes (A8) |
| S08 | old series ends | Changed occurrences after the end become tombstones | Yes (A8) |

`UNTIL=20270125T182959Z` is 25 Jan 23:59:59 in `Asia/Colombo`, the form the web
writes (A2, A3).

So Google itself applies every effect of A6, A7, A10 and the discarding half of A8.
Two web behaviours take calls of their own: a title-only split keeps the changed
occurrences (A8), and "All events" with a weekday move is a split (A9).
