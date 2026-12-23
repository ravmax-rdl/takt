//! Beside the calendar surface: new event, the mini calendar, the accounts
//! with their calendars, and how fresh everything is.

use async_channel::Sender;
use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::{AccountRow, AccountStatus, CalendarRow};
use takt_sync::{Command, SyncState};

use crate::agenda::{DEFAULT_COLOR, parse_hex};
use crate::model::CalendarModel;
use crate::ui::controls::{button, ghost_button, primary_button, small_icon_button};
use crate::ui::main_view::MainView;
use crate::ui::status::{last_sync, status_text};
use crate::ui::theme::{CONTROL_HEIGHT, RADIUS_MD, TextStyles as _, event_tint, tokens};

pub const SIDEBAR_WIDTH: f32 = 236.;

/// `mini` is the mini calendar, drawn above the accounts.
pub fn render(
    model: &CalendarModel,
    commands: &Sender<Command>,
    mini: AnyElement,
    this: &WeakEntity<MainView>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let (new, add) = (this.clone(), commands.clone());
    v_flex()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .flex_none()
        .child(
            div().flex_none().px_3().pt_1().pb_3().child(
                button("new-event", "New event")
                    .icon(IconName::Plus)
                    .w_full()
                    .tooltip("New event (C)")
                    .on_click(move |_, window, cx| {
                        let _ = new.update(cx, |view, cx| view.new_event(None, window, cx));
                    }),
            ),
        )
        .child(
            v_flex()
                .id("sidebar")
                .flex_1()
                .min_h_0()
                .px_3()
                .pb_3()
                .gap_4()
                .overflow_y_scroll()
                .child(mini)
                .when_some(model.last_error.clone(), |this, message| {
                    this.child(
                        div()
                            .px_2()
                            .caption()
                            .text_color(t.danger_text)
                            .child(message),
                    )
                })
                .children(
                    model
                        .snapshot
                        .accounts
                        .iter()
                        .map(|account| account_group(account, model, commands, cx)),
                )
                .child(
                    h_flex().child(
                        ghost_button("add-account", "Add account")
                            .icon(IconName::UserPlus)
                            .px_2()
                            .text_color(t.text_tertiary)
                            .on_click(move |_, _, _| {
                                let _ = add.try_send(Command::AddAccount);
                            }),
                    ),
                ),
        )
        .child(footer(model, commands, cx))
        .into_any_element()
}

/// When the calendar was last read from Google, and a way to read it now.
fn footer(model: &CalendarModel, commands: &Sender<Command>, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let sync = commands.clone();
    h_flex()
        .flex_none()
        .h(px(36.))
        .pl_5()
        .pr_3()
        .gap_2()
        .items_center()
        .caption()
        .text_color(t.text_tertiary)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(last_sync(model, Utc::now()).unwrap_or_default()),
        )
        .when(!model.snapshot.accounts.is_empty(), |row| {
            row.child(
                small_icon_button("sync-now", IconName::RefreshCw, "Sync now (Ctrl+R)")
                    .text_color(t.text_tertiary)
                    .on_click(move |_, _, _| {
                        let _ = sync.try_send(Command::SyncNow);
                    }),
            )
        })
        .into_any_element()
}

fn account_group(
    account: &AccountRow,
    model: &CalendarModel,
    commands: &Sender<Command>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let state = model.statuses.get(&account.account_id);
    let dot = match state {
        Some(SyncState::Synced(_)) => t.success,
        Some(SyncState::Syncing) => t.info,
        Some(SyncState::Error(_) | SyncState::NeedsReauth) => t.danger,
        Some(SyncState::Offline(_)) => t.warning,
        None => t.border_strong,
    };
    // A healthy account needs no words beside its dot.
    let problem = state
        .filter(|state| !matches!(state, SyncState::Synced(_) | SyncState::Syncing))
        .map(|state| status_text(state, Utc::now(), model.tz));
    let needs_sign_in = account.status == AccountStatus::NeedsReauth
        || matches!(state, Some(SyncState::NeedsReauth));
    let reauth = commands.clone();
    let group = SharedString::from(format!("account-{}", account.account_id));
    v_flex()
        .group(group.clone())
        .child(
            h_flex()
                .h(px(CONTROL_HEIGHT))
                .px_2()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .body()
                        .text_color(t.text_tertiary)
                        .child(account.email.clone()),
                )
                // Shown while the pointer is over the account.
                .child(
                    div()
                        .flex_none()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .child(remove_button(account, commands)),
                )
                .child(div().flex_none().size(px(6.)).rounded_full().bg(dot)),
        )
        .when_some(problem.filter(|_| !needs_sign_in), |this, problem| {
            this.child(
                div()
                    .px_2()
                    .pb_1()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(problem),
            )
        })
        .when(needs_sign_in, |this| {
            this.child(
                div().px_2().pb_2().child(
                    primary_button(
                        SharedString::from(format!("reauth-{}", account.account_id)),
                        "Sign in again",
                    )
                    .on_click(move |_, _, _| {
                        let _ = reauth.try_send(Command::AddAccount);
                    }),
                ),
            )
        })
        .children(
            model
                .snapshot
                .calendars
                .iter()
                .filter(|c| c.account_id == account.account_id)
                .map(|c| calendar_row(c, commands, cx)),
        )
        .into_any_element()
}

fn remove_button(account: &AccountRow, commands: &Sender<Command>) -> impl IntoElement {
    let remove = commands.clone();
    let (account_id, email) = (account.account_id.clone(), account.email.clone());
    small_icon_button(
        SharedString::from(format!("remove-{account_id}")),
        IconName::X,
        "Remove account",
    )
    .on_click(move |_, window, cx| {
        let (remove, account_id, email) = (remove.clone(), account_id.clone(), email.clone());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (remove, account_id) = (remove.clone(), account_id.clone());
            dialog
                .title(format!("Remove {email}?"))
                .description(
                    "takt deletes this account's cached data and its saved sign-in. \
                     Nothing changes in Google.",
                )
                .confirm()
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, _| {
                    let _ = remove.try_send(Command::RemoveAccount {
                        account_id: account_id.clone(),
                    });
                    true
                })
        });
    })
}

/// A click shows or hides the calendar in takt; a calendar hidden in Google's
/// own settings is not synced and cannot be shown.
fn calendar_row(c: &CalendarRow, commands: &Sender<Command>, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let color = c
        .background_color
        .as_deref()
        .and_then(parse_hex)
        .unwrap_or(DEFAULT_COLOR);
    let color = rgb(event_tint(color, t.dark).bar);
    let toggle = commands.clone();
    let (account_id, calendar_id) = (c.account_id.clone(), c.calendar_id.clone());
    let (visible, hidden) = (c.visible, c.hidden);
    h_flex()
        .id(SharedString::from(format!(
            "calendar-{}-{}",
            c.account_id, c.calendar_id
        )))
        .h(px(CONTROL_HEIGHT))
        .px_2()
        .gap_2()
        .items_center()
        .rounded(px(RADIUS_MD))
        .body()
        .when(!visible, |row| row.text_color(t.text_tertiary))
        .when(!hidden, |row| {
            row.cursor_pointer().hover(|s| s.bg(t.bg_hover))
        })
        .on_click(move |_, _, _| {
            if !hidden {
                let _ = toggle.try_send(Command::SetCalendarVisible {
                    account_id: account_id.clone(),
                    calendar_id: calendar_id.clone(),
                    visible: !visible,
                });
            }
        })
        .child(
            div()
                .flex_none()
                .size(px(12.))
                .rounded(px(4.))
                .border_2()
                .border_color(color)
                .when(visible, |d| d.bg(color)),
        )
        .child(div().min_w_0().truncate().child(c.summary.clone()))
        .test_support()
        .into_any_element()
}
