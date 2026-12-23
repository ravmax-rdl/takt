//! The question asked before a change to a repeating event: this event,
//! this and the following ones, or all of them.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::keys::{
    SCOPE_CONTEXT, ScopeAll, ScopeConfirm, ScopeFollowing, ScopeNext, ScopePrevious, ScopeThis,
};
use crate::series::Scope;
use crate::ui::controls::key_hint;
use crate::ui::theme::{RADIUS_MD, TextStyles as _, tokens};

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
        let t = tokens(cx);
        let mut rows = Vec::with_capacity(self.scopes.len());
        for (index, scope) in self.scopes.clone().into_iter().enumerate() {
            let (id, key, label) = parts(scope);
            rows.push(
                h_flex()
                    .id(id)
                    .h(px(36.))
                    .px(px(12.))
                    .gap(px(8.))
                    .items_center()
                    .rounded(px(RADIUS_MD))
                    .cursor_pointer()
                    .hover(|row| row.bg(t.bg_hover))
                    .when(index == self.focused, |row| row.bg(t.bg_selected))
                    .child(div().flex_1().body_medium().child(label))
                    .child(key_hint(key, cx))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick(scope, window, cx)))
                    .test_support(),
            );
        }
        v_flex()
            .key_context(SCOPE_CONTEXT)
            .track_focus(&self.focus)
            .gap(px(2.))
            // The rows' text lines up with the title.
            .mx(px(-12.))
            .pt(px(4.))
            .on_action(
                cx.listener(|this, _: &ScopeThis, window, cx| this.pick(Scope::This, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ScopeFollowing, window, cx| {
                this.pick(Scope::Following, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ScopeAll, window, cx| this.pick(Scope::All, window, cx)),
            )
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
                    div().pt(px(12.)).px(px(12.)).child(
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
                        .pt(px(8.))
                        .px(px(12.))
                        .caption()
                        .text_color(t.text_tertiary)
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
    window.open_dialog(cx, move |dialog, _, cx| {
        let (answered, dismissed) = (answered.clone(), dismissed.clone());
        dialog
            .bg(tokens(cx).popover)
            .title(title.clone())
            .w(px(400.))
            .child(prompt.clone())
            .on_close(move |_, window, cx| {
                if !answered.replace(true) {
                    dismissed(window, cx);
                }
            })
    });
}
