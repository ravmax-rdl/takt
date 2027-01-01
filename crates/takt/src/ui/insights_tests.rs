//! The insights panel, driven through a headless window: opening it, how it
//! follows the calendar, hiding a calendar, and what its charts do when
//! pointed at.

use chrono::{Datelike as _, NaiveDate, TimeDelta};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, point, px};
use serde_json::{Value, json};
use takt_sync::SyncEvent;

use super::{Hover, InsightsPanel};
use crate::clock;
use crate::insights::{Kind, YearGrid};
use crate::ui::editing_tests::{Rig, item, lunch};
use crate::ui::insights_charts as charts;
use crate::view::ViewKind;

fn panel(rig: &Rig, cx: &mut TestAppContext) -> Entity<InsightsPanel> {
    cx.read(|cx| rig.view.read(cx).insights.clone())
}

fn visible(rig: &Rig, cx: &mut TestAppContext) -> bool {
    cx.read(|cx| rig.view.read(cx).insights_visible())
}

/// What the panel shows as the period's total, in minutes.
fn total(rig: &Rig, cx: &mut TestAppContext) -> Option<f64> {
    let panel = panel(rig, cx);
    cx.read(|cx| {
        panel
            .read(cx)
            .shown
            .as_ref()
            .map(|shown| shown.report.now.total)
    })
}

fn today() -> NaiveDate {
    clock::now().date_naive()
}

fn monday(rig: &Rig) -> NaiveDate {
    rig.today - TimeDelta::days(i64::from(rig.today.weekday().num_days_from_monday()))
}

/// An event of `minutes` from `hour` o'clock on `day`, in UTC.
fn timed(id: &str, title: &str, day: NaiveDate, hour: u32, minutes: i64) -> Value {
    let from = day.and_hms_opt(hour, 0, 0).unwrap().and_utc();
    json!({
        "id": id, "etag": "\"1\"", "summary": title,
        "start": {"dateTime": from.to_rfc3339()},
        "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339()}
    })
}

/// Puts events in the cache and says so, as sync does.
fn add(rig: &Rig, calendar: &str, events: &[Value], cx: &mut TestAppContext) {
    let items: Vec<_> = events.iter().cloned().map(item).collect();
    takt_store::Store::open(&rig.db)
        .unwrap()
        .apply_events_page("acc", calendar, &items, None)
        .unwrap();
    let model = cx.read(|cx| rig.view.read(cx).model().clone());
    model.update(cx, |model, cx| {
        model.handle_sync_event(
            SyncEvent::Changed {
                account_id: "acc".into(),
                changes: takt_store::ChangeSet {
                    everything: true,
                    ..Default::default()
                },
            },
            cx,
        )
    });
    cx.run_until_parked();
    rig.frame(cx);
}

fn year_minutes(rig: &Rig, date: NaiveDate, cx: &mut TestAppContext) -> Option<f64> {
    let panel = panel(rig, cx);
    cx.read(|cx| {
        let load = panel.read(cx).years.get(&date.year())?.load.clone()?;
        load.on(date)
    })
}

#[gpui_kit::test]
fn shift_i_opens_the_panel_with_the_weeks_numbers_and_closes_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    assert!(!visible(&rig, cx));
    assert_eq!(total(&rig, cx), None, "nothing is read while it is closed");
    rig.press("shift-i", cx);
    assert!(visible(&rig, cx));
    assert_eq!(total(&rig, cx), Some(60.));
    let panel = panel(&rig, cx);
    let (calendars, by_calendar) = cx.read(|cx| {
        let shown = panel.read(cx).shown.as_ref().unwrap();
        (shown.calendars.len(), shown.report.now.by_calendar.clone())
    });
    assert_eq!(calendars, 2);
    assert_eq!(by_calendar.iter().sum::<f64>(), 60.);
    // The calendar keeps the keys.
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
    rig.press("shift-i", cx);
    assert!(!visible(&rig, cx));
}

#[gpui_kit::test]
fn the_close_button_hides_the_panel(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    assert!(visible(&rig, cx));
    rig.click("insights-close", cx);
    assert!(!visible(&rig, cx));
    // It opens again with its numbers, and the calendar has the keys.
    rig.press("shift-i", cx);
    assert!(visible(&rig, cx));
    assert_eq!(total(&rig, cx), Some(60.));
}

#[gpui_kit::test]
fn the_panel_and_the_tasks_take_turns(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.act(cx, |window, cx| {
        rig.view
            .update(cx, |view, cx| view.toggle_insights(window, cx))
    });
    assert!(visible(&rig, cx));
    rig.act(cx, |window, cx| {
        rig.view
            .update(cx, |view, cx| view.toggle_tasks(window, cx))
    });
    assert!(!visible(&rig, cx));
    assert!(cx.read(|cx| rig.view.read(cx).tasks_visible()));
    // The tasks panel keeps the keys while it is used, so this is the bar's button.
    rig.act(cx, |window, cx| {
        rig.view
            .update(cx, |view, cx| view.toggle_insights(window, cx))
    });
    assert!(visible(&rig, cx));
    assert!(!cx.read(|cx| rig.view.read(cx).tasks_visible()));
}

#[gpui_kit::test]
fn the_editor_takes_the_place_of_the_panel_and_gives_it_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("shift-i", cx);
    rig.press("shift-c", cx);
    assert!(rig.editor(cx).is_some());
    assert!(!visible(&rig, cx));
    rig.press("escape", cx);
    assert!(rig.editor(cx).is_none());
    assert!(visible(&rig, cx), "the panel is back");
}

#[gpui_kit::test]
fn it_follows_the_calendar_with_j_and_k_and_knows_the_usual(cx: &mut TestAppContext) {
    let this_monday =
        today() - TimeDelta::days(i64::from(today().weekday().num_days_from_monday()));
    let last_week = timed(
        "earlier",
        "Workshop",
        this_monday - TimeDelta::days(3),
        10,
        120,
    );
    let rig = Rig::open(ViewKind::Week, &[lunch(today()), last_week], cx);
    rig.press("shift-i", cx);
    assert_eq!(total(&rig, cx), Some(60.));
    let usual = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .report
            .usual
    });
    assert_eq!(usual.map(|u| u.total), Some(120.), "last week is the usual");

    rig.press("k", cx);
    assert_eq!(total(&rig, cx), Some(120.));
    let period = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .report
            .now
            .period
    });
    assert_eq!(period.from, monday(&rig) - TimeDelta::days(7));
    // Nothing before that week: no usual.
    let usual = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .report
            .usual
    });
    assert!(usual.is_none());

    rig.press("j", cx);
    assert_eq!(total(&rig, cx), Some(60.));
    // The month and the day are what the calendar shows, too.
    rig.press("d", cx);
    let kind = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .report
            .now
            .period
            .kind
    });
    assert_eq!(kind, Kind::Day);
    assert_eq!(total(&rig, cx), Some(60.));
    rig.press("m", cx);
    let kind = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .report
            .now
            .period
            .kind
    });
    assert_eq!(kind, Kind::Month);
}

#[gpui_kit::test]
fn a_new_event_from_sync_changes_the_numbers_and_the_year(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    assert_eq!(total(&rig, cx), Some(60.));
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(60.));
    add(&rig, "cal", &[timed("tea", "Tea", rig.today, 15, 30)], cx);
    assert_eq!(total(&rig, cx), Some(90.));
    // The year is read again for the new version of the cache.
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(90.));
}

#[gpui_kit::test]
fn a_hidden_calendar_leaves_the_charts_but_not_the_calendar(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    add(
        &rig,
        "feed",
        &[timed("feed1", "Match", rig.today, 14, 60)],
        cx,
    );
    rig.press("shift-i", cx);
    assert_eq!(total(&rig, cx), Some(120.));
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(120.));

    // Calendars are listed by their hours, "Me" first on a tie by name.
    let feed = cx.read(|cx| {
        let shown = rig.view.read(cx).insights.read(cx);
        let shown = shown.shown.as_ref().unwrap();
        shown
            .calendars
            .iter()
            .position(|c| c.calendar_id == "feed")
            .unwrap()
    });
    rig.click(format!("insights-calendar-{feed}"), cx);
    assert_eq!(total(&rig, cx), Some(60.));
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(60.));
    let hidden = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .hidden
            .clone()
    });
    assert_eq!(hidden.iter().filter(|h| **h).count(), 1);
    // The calendar still has the event.
    let blocks = cx.read(|cx| rig.view.read(cx).model().read(cx).snapshot.grid.order.len());
    assert_eq!(blocks, 2);

    rig.click(format!("insights-calendar-{feed}"), cx);
    assert_eq!(total(&rig, cx), Some(120.));
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(120.));
}

#[gpui_kit::test]
fn hiding_every_calendar_still_leaves_a_way_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    let ix = cx.read(|cx| {
        let shown = rig.view.read(cx).insights.read(cx);
        let shown = shown.shown.as_ref().unwrap();
        shown
            .calendars
            .iter()
            .position(|c| c.calendar_id == "cal")
            .unwrap()
    });
    rig.click(format!("insights-calendar-{ix}"), cx);
    let all_hidden = cx.read(|cx| {
        rig.view
            .read(cx)
            .insights
            .read(cx)
            .shown
            .as_ref()
            .unwrap()
            .all_hidden()
    });
    assert!(all_hidden);
    // Its row is still there to click.
    rig.click(format!("insights-calendar-{ix}"), cx);
    assert_eq!(total(&rig, cx), Some(60.));
}

#[gpui_kit::test]
fn an_empty_week_has_no_numbers_and_all_its_working_time_free(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("shift-i", cx);
    let (empty, free, work, long) = cx.read(|cx| {
        let shown = rig.view.read(cx).insights.read(cx).shown.as_ref().unwrap();
        let now = &shown.report.now;
        (now.is_empty(), now.free, now.work, now.focus.long_stretches)
    });
    assert!(empty);
    assert_eq!(free, work);
    assert_eq!(work, 5. * 510.);
    assert_eq!(long, 5);
}

#[gpui_kit::test]
fn a_click_on_a_bar_goes_to_that_day(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    let panel = panel(&rig, cx);
    let area = cx
        .read(|cx| panel.read(cx).bars_area.get())
        .expect("the bars were drawn");
    let slot = f32::from(area.size.width) / 7.;

    rig.act(cx, |window, cx| {
        window.hover("insights-bars", cx);
    });
    let hover = cx.read(|cx| panel.read(cx).hover);
    assert_eq!(
        hover,
        Hover::Bar(3),
        "the pointer is over the middle of the bars"
    );

    rig.act(cx, |window, cx| {
        window.click_at("insights-bars", point(px(slot * 1.5), px(20.)), cx);
    });
    let anchor = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    assert_eq!(anchor, monday(&rig) + TimeDelta::days(1));
    // The same week is still shown.
    assert_eq!(rig.shown_view(cx), ViewKind::Week);
    assert_eq!(total(&rig, cx), Some(60.));
}

#[gpui_kit::test]
fn the_year_shades_busy_days_and_a_click_goes_there(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    assert_eq!(year_minutes(&rig, rig.today, cx), Some(60.));
    let panel = panel(&rig, cx);
    let area = cx
        .read(|cx| panel.read(cx).year_area.get())
        .expect("the year was drawn");
    let grid = YearGrid::new(rig.today.year(), chrono::Weekday::Mon);
    let pitch = charts::pitch(area.size.width, grid.columns);
    // Click a day of January.
    let target = NaiveDate::from_ymd_opt(rig.today.year(), 1, 14).unwrap();
    let cell = grid.cell(target).unwrap();
    rig.act(cx, |window, cx| {
        let offset = point(
            px(pitch * (cell.column as f32 + 0.5)),
            px(pitch * (cell.row as f32 + 0.5)),
        );
        window.click_at("insights-year", offset, cx);
    });
    let anchor = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    assert_eq!(anchor, target);
}

#[gpui_kit::test]
fn the_year_arrows_and_brackets_change_the_year_until_the_calendar_moves(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    let year = rig.today.year();
    let shown = |rig: &Rig, cx: &mut TestAppContext| {
        cx.read(|cx| rig.view.read(cx).insights.read(cx).year(cx))
    };
    assert_eq!(shown(&rig, cx), year);
    rig.press("[", cx);
    assert_eq!(shown(&rig, cx), year - 1);
    // The year before was read, and the one shown is kept.
    let loaded = cx.read(|cx| {
        let panel = rig.view.read(cx).insights.clone();
        let years = &panel.read(cx).years;
        (years.contains_key(&(year - 1)), years.contains_key(&year))
    });
    assert_eq!(loaded, (true, true));
    rig.press("]", cx);
    rig.press("]", cx);
    assert_eq!(shown(&rig, cx), year + 1);
    // Moving the calendar goes back to its own year, which in the first week
    // of January is no longer this one.
    rig.press("k", cx);
    let anchor = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    assert_eq!(shown(&rig, cx), anchor.year());
}

#[gpui_kit::test]
fn a_title_opens_the_palette_searching_for_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("shift-i", cx);
    rig.click("insights-title-0", cx);
    assert_eq!(
        cx.read(|cx| rig.view.read(cx).palette_query(cx)).as_deref(),
        Some("Lunch")
    );
    // The first escape clears the search, the second closes the palette.
    rig.press("escape", cx);
    rig.press("escape", cx);
    assert_eq!(cx.read(|cx| rig.view.read(cx).palette_query(cx)), None);
    // A title the search cannot use does nothing.
    add(
        &rig,
        "cal",
        &[timed("odd", "\u{2014}", rig.today, 16, 120)],
        cx,
    );
    rig.click("insights-title-0", cx);
    assert_eq!(cx.read(|cx| rig.view.read(cx).palette_query(cx)), None);
}

#[gpui_kit::test]
fn the_longest_stretch_goes_to_its_day(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("shift-i", cx);
    // An empty week has no insights rows; add a meeting so there is one.
    add(&rig, "cal", &[timed("busy", "Busy", rig.today, 10, 60)], cx);
    rig.click("insights-longest", cx);
    let anchor = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    // The earliest whole working day of the week.
    assert_eq!(anchor, monday(&rig));
}
