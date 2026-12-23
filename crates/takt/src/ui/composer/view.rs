//! How the quick-add card looks.

use super::*;
use crate::ui::theme::Tokens;

/// One pill's look: what it shows, and what clears it.
struct Chip {
    id: &'static str,
    glyph: IconName,
    /// Without one the pill is only its icon.
    label: Option<String>,
    /// A calendar's colour, before the label.
    dot: Option<u32>,
    set: bool,
    tip: String,
    /// The kind the pill's cross stops reading.
    clear: Option<Kind>,
}

impl Composer {
    fn chip(
        &self,
        spec: Chip,
        open: Option<PickKind>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = tokens(cx);
        let Chip {
            id,
            glyph,
            label,
            dot,
            set,
            tip,
            clear,
        } = spec;
        let ink = if set { t.text } else { t.text_tertiary };
        let tip: SharedString = tip.into();
        let picker = self
            .picker
            .as_ref()
            .filter(|picker| open == Some(picker.kind))
            .map(|picker| self.picker_view(picker, cx));
        let has_label = label.is_some();
        let body = h_flex()
            .id(id)
            .h_full()
            .items_center()
            .gap(px(6.))
            .pl(px(if has_label { 9. } else { 0. }))
            .pr(px(if has_label && clear.is_none() {
                10.
            } else {
                0.
            }))
            .when(!has_label, |d| d.w(px(26.)).justify_center())
            .when(has_label && clear.is_some(), |d| d.pr(px(4.)))
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover))
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(icon(glyph, ink).with_size(px(14.)))
            .children(dot.map(|color| div().flex_none().size(px(8.)).rounded_full().bg(rgb(color))))
            .children(label.map(|label| {
                div()
                    .max_w(px(200.))
                    .truncate()
                    .caption_medium()
                    .text_color(ink)
                    .child(label)
            }))
            .test_support();
        h_flex()
            .relative()
            .flex_none()
            .h(px(26.))
            .items_center()
            .rounded_full()
            .border_1()
            .map(|d| {
                if set {
                    d.bg(t.bg_selected).border_color(transparent_black())
                } else {
                    d.border_color(t.border)
                }
            })
            .child(body)
            .children(clear.map(|kind| {
                let clearing = SharedString::from(format!("{id}-clear"));
                div()
                    .id(clearing)
                    .flex_none()
                    .size(px(18.))
                    .mr(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .tooltip(|window, cx| Tooltip::new("Leave out of the event").build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.clear(kind, window, cx);
                    }))
                    .child(icon(IconName::X, t.text_tertiary).with_size(px(12.)))
                    .test_support()
            }))
            .children(picker)
    }

    fn picker_view(&self, picker: &Picker, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let kind = picker.kind.kind();
        let set = self.quick.has(kind) || (kind == Kind::Time && self.quick.has(Kind::AllDay));
        let rows = picker.items.iter().enumerate().map(|(ix, item)| {
            let selected = ix == picker.selected;
            let key: Option<SharedString> = match ix {
                0..=8 => Some(SharedString::from((ix + 1).to_string())),
                9 => Some("0".into()),
                _ => None,
            };
            h_flex()
                .id(("pick", ix))
                .flex_none()
                .w_full()
                .h(px(28.))
                .px(px(8.))
                .gap(px(8.))
                .items_center()
                .rounded(px(RADIUS_MD))
                .body()
                .text_color(t.text)
                .cursor_pointer()
                .when(selected, |d| d.bg(t.bg_selected))
                .hover(|s| s.bg(t.bg_hover))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(ix, window, cx)))
                .children(
                    item.color
                        .map(|color| div().flex_none().size(px(8.)).rounded_full().bg(rgb(color))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(item.pick.label.clone()),
                )
                .when(!item.pick.hint.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(item.pick.hint.clone()),
                    )
                })
                .when(item.chosen, |d| {
                    d.child(icon(IconName::Check, t.text_tertiary).with_size(px(14.)))
                })
                .children(key.map(|key| {
                    div()
                        .flex_none()
                        .min_w(px(18.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .bg(t.bg_hover)
                        .micro()
                        .text_color(t.text_tertiary)
                        .child(key)
                }))
                .test_support()
        });
        deferred(
            div().absolute().top(px(30.)).left_0().child(
                floating_card(cx)
                    .w(px(250.))
                    .p(px(4.))
                    .children(rows)
                    .when(set, |card| {
                        card.child(
                            h_flex()
                                .px(px(8.))
                                .pt(px(6.))
                                .pb(px(3.))
                                .gap(px(6.))
                                .items_center()
                                .caption()
                                .text_color(t.text_tertiary)
                                .child(key_hint("Del", cx))
                                .child("Leave it out"),
                        )
                    }),
            ),
        )
        .with_priority(2)
        .into_any_element()
    }

    /// What the line says about the day, for the pill.
    fn when_labels(&self, draft: &EventDraft) -> (String, String, Option<String>) {
        let today = self.today();
        let (day, time, length) = match draft.time {
            DraftTime::AllDay { first, last } => {
                (day_label(first, last, today), "All day".to_owned(), None)
            }
            DraftTime::Timed { start, end, .. } => {
                let day = day_label(start.date(), start.date(), today);
                let range = format!(
                    "{}–{}",
                    format_time(start.time(), self.setup.use_24h),
                    format_time(end.time(), self.setup.use_24h)
                );
                (
                    day,
                    range,
                    Some(format_minutes((end - start).num_minutes())),
                )
            }
        };
        (day, time, length)
    }

    fn repeat_label(&self) -> Option<String> {
        let rule = self.quick.repeat.as_ref()?;
        let mut label = quick::repeat_words(rule).unwrap_or_else(|| "Repeats".into());
        label = label[..1].to_uppercase() + &label[1..];
        match rule.end {
            End::Never => {}
            End::Until(day) => label.push_str(&format!(" until {}", day.format("%-d %b"))),
            End::Count(n) => label.push_str(&format!(" · {n} times")),
        }
        Some(label)
    }

    fn event_pills(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let q = &self.quick;
        let draft = quick_plan::plan_event(q, &self.defaults());
        let (day, time, length) = self.when_labels(&draft);
        let said = |kind| q.has(kind);
        let time_set = said(Kind::Time) || said(Kind::AllDay);
        let mut pills = Vec::new();
        pills.push(
            self.chip(
                Chip {
                    id: "chip-date",
                    glyph: IconName::CalendarDays,
                    label: Some(day),
                    dot: None,
                    set: said(Kind::Date),
                    tip: "Day (Alt D)".into(),
                    clear: said(Kind::Date).then_some(Kind::Date),
                },
                Some(PickKind::Date),
                |this, window, cx| this.open_picker(PickKind::Date, window, cx),
                cx,
            )
            .into_any_element(),
        );
        pills.push(
            self.chip(
                Chip {
                    id: "chip-time",
                    glyph: IconName::Clock,
                    label: Some(time),
                    dot: None,
                    set: time_set,
                    tip: "Time (Alt T)".into(),
                    clear: time_set.then_some(Kind::Time),
                },
                Some(PickKind::Time),
                |this, window, cx| this.open_picker(PickKind::Time, window, cx),
                cx,
            )
            .into_any_element(),
        );
        let length_set = said(Kind::Length) || matches!(q.clock, Some(Clock::Between(..)));
        pills.push(
            self.chip(
                Chip {
                    id: "chip-length",
                    glyph: IconName::Hourglass,
                    label: length.filter(|_| length_set),
                    dot: None,
                    set: length_set,
                    tip: "Length (Alt L)".into(),
                    clear: said(Kind::Length).then_some(Kind::Length),
                },
                Some(PickKind::Length),
                |this, window, cx| this.open_picker(PickKind::Length, window, cx),
                cx,
            )
            .into_any_element(),
        );
        pills.push(
            self.chip(
                Chip {
                    id: "chip-repeat",
                    glyph: IconName::Repeat,
                    label: self.repeat_label(),
                    dot: None,
                    set: said(Kind::Repeat),
                    tip: "Repeat (Alt R)".into(),
                    clear: said(Kind::Repeat).then_some(Kind::Repeat),
                },
                Some(PickKind::Repeat),
                |this, window, cx| this.open_picker(PickKind::Repeat, window, cx),
                cx,
            )
            .into_any_element(),
        );
        pills.push(self.calendar_chip(cx).into_any_element());
        pills.push(
            self.chip(
                Chip {
                    id: "chip-place",
                    glyph: IconName::MapPin,
                    label: q.place.clone(),
                    dot: None,
                    set: said(Kind::Place),
                    tip: "Place: type at, then the name".into(),
                    clear: said(Kind::Place).then_some(Kind::Place),
                },
                None,
                |this, window, cx| this.say_at_end("at ", Kind::Place, window, cx),
                cx,
            )
            .into_any_element(),
        );
        let guests = match q.guests.as_slice() {
            [] => None,
            [one] => Some(person_label(one)),
            [first, rest @ ..] => Some(format!("{} +{}", person_label(first), rest.len())),
        };
        pills.push(
            self.chip(
                Chip {
                    id: "chip-guests",
                    glyph: IconName::Users,
                    label: guests,
                    dot: None,
                    set: said(Kind::Guests),
                    tip: "Guests: type with and a name, or an address".into(),
                    clear: said(Kind::Guests).then_some(Kind::Guests),
                },
                None,
                |this, window, cx| this.say_at_end("with ", Kind::Guests, window, cx),
                cx,
            )
            .into_any_element(),
        );
        pills.push(
            self.chip(
                Chip {
                    id: "chip-reminder",
                    glyph: IconName::Bell,
                    label: q
                        .reminder
                        .map(|m| format!("{} before", format_minutes(i64::from(m)))),
                    dot: None,
                    set: said(Kind::Reminder),
                    tip: "Reminder (Alt M)".into(),
                    clear: said(Kind::Reminder).then_some(Kind::Reminder),
                },
                Some(PickKind::Reminder),
                |this, window, cx| this.open_picker(PickKind::Reminder, window, cx),
                cx,
            )
            .into_any_element(),
        );
        pills.push(
            self.chip(
                Chip {
                    id: "chip-meet",
                    glyph: IconName::Video,
                    label: q.meet.then(|| "Meet".to_owned()),
                    dot: None,
                    set: q.meet,
                    tip: if q.meet {
                        "Google Meet link".into()
                    } else {
                        "Add a Google Meet link".into()
                    },
                    clear: said(Kind::Meet).then_some(Kind::Meet),
                },
                None,
                |this, window, cx| {
                    if !this.quick.meet {
                        this.say_at_end("gmeet", Kind::Meet, window, cx);
                    }
                },
                cx,
            )
            .into_any_element(),
        );
        pills
    }

    fn task_pills(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let q = &self.quick;
        let today = self.today();
        let due = q.day.map(|day| day_label(day.first(), day.first(), today));
        vec![
            self.chip(
                Chip {
                    id: "chip-date",
                    glyph: IconName::CalendarDays,
                    label: Some(due.clone().unwrap_or_else(|| "No date".to_owned())),
                    dot: None,
                    set: due.is_some(),
                    tip: "Day (Alt D)".into(),
                    clear: due.is_some().then_some(Kind::Date),
                },
                Some(PickKind::Date),
                |this, window, cx| this.open_picker(PickKind::Date, window, cx),
                cx,
            )
            .into_any_element(),
            self.calendar_chip(cx).into_any_element(),
        ]
    }

    fn calendar_chip(&self, cx: &mut Context<Self>) -> Div {
        let (name, color) = match self.mode {
            Mode::Event => self
                .target()
                .and_then(|ix| self.setup.calendars.get(ix))
                .map(|c| (short_name(&c.label), Some(c.color)))
                .unwrap_or(("No calendar".into(), None)),
            Mode::Task => self
                .target()
                .and_then(|ix| self.setup.lists.get(ix))
                .map(|l| (l.title.clone(), None))
                .unwrap_or(("No list".into(), None)),
        };
        let what = if self.mode == Mode::Event {
            "Calendar"
        } else {
            "List"
        };
        self.chip(
            Chip {
                id: "chip-calendar",
                glyph: if self.mode == Mode::Event {
                    IconName::Calendar
                } else {
                    IconName::ListTodo
                },
                label: Some(name),
                dot: color,
                set: self.quick.has(Kind::Calendar),
                tip: format!("{what} (Alt C)"),
                clear: self.quick.has(Kind::Calendar).then_some(Kind::Calendar),
            },
            Some(PickKind::Calendar),
            |this, window, cx| this.open_picker(PickKind::Calendar, window, cx),
            cx,
        )
    }

    /// A pill that is typed rather than chosen: its words are started at the
    /// line's end, where the word finishes help.
    fn say_at_end(&mut self, start: &str, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick.has(kind) {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        let text = self.text(cx);
        let line = if text.trim().is_empty() {
            start.to_owned()
        } else {
            format!("{} {start}", text.trim_end())
        };
        let caret = line.len();
        self.set_text(line, caret, window, cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The marks over the words that were understood. Painted after the
    /// input, which only knows where its words are once it has been drawn.
    fn marks(&self, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
        let ranges: Vec<std::ops::Range<usize>> = self
            .quick
            .parts
            .iter()
            .map(|part| part.range.clone())
            .collect();
        let (state, tint) = (self.input.clone(), t.accent.opacity(0.35));
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for range in &ranges {
                        let Some(word) = state.read(cx).range_to_bounds(range) else {
                            continue;
                        };
                        let pad = point(px(2.), px(2.));
                        let rect = Bounds::new(word.origin - pad, word.size + size(px(4.), px(4.)));
                        window.paint_quad(fill(rect, tint).corner_radii(px(4.)));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn completion_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let completion = self.completion.as_ref()?;
        let t = tokens(cx);
        let rows = completion.choices.iter().enumerate().map(|(ix, choice)| {
            h_flex()
                .id(("choice", ix))
                .flex_none()
                .w_full()
                .h(px(28.))
                .px(px(8.))
                .gap(px(8.))
                .items_center()
                .rounded(px(RADIUS_MD))
                .body()
                .text_color(t.text)
                .cursor_pointer()
                .when(ix == completion.selected, |d| d.bg(t.bg_selected))
                .hover(|s| s.bg(t.bg_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(completion) = &mut this.completion {
                        completion.selected = ix;
                    }
                    this.accept_completion(window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(choice.label.clone()),
                )
                .when(!choice.detail.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(choice.detail.clone()),
                    )
                })
                .test_support()
        });
        Some(
            deferred(
                div().absolute().top(px(46.)).left(px(6.)).child(
                    floating_card(cx)
                        .w(px(300.))
                        .p(px(4.))
                        .children(rows)
                        .child(
                            h_flex()
                                .px(px(8.))
                                .pt(px(4.))
                                .pb(px(2.))
                                .gap(px(6.))
                                .items_center()
                                .caption()
                                .text_color(t.text_tertiary)
                                .child(key_hint("Tab", cx))
                                .child("to take it"),
                        ),
                ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// The line under the input: what the title will be, or what to do.
    fn hint(&self, raw: &str, t: &Tokens) -> Stateful<Div> {
        let (words, color) = match &self.phase {
            Phase::Failed(why) => (why.clone(), t.danger_text),
            _ if raw.trim().is_empty() => (
                match self.mode {
                    Mode::Event => "Say when, how long, where and with whom, in one line",
                    Mode::Task => "Say what, and when it is due",
                }
                .to_owned(),
                t.text_tertiary,
            ),
            _ if self.quick.title.is_empty() => {
                ("Add a title to create it".to_owned(), t.text_tertiary)
            }
            _ if self.quick.title != raw.trim() => {
                (format!("Saves as “{}”", self.quick.title), t.text_secondary)
            }
            _ => ("Press Enter to create it".to_owned(), t.text_tertiary),
        };
        div()
            .id("composer-hint")
            .h(px(18.))
            .px(px(20.))
            .truncate()
            .caption()
            .text_color(color)
            .child(words)
    }

    fn offers_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.offers.is_empty() {
            return None;
        }
        let t = tokens(cx);
        Some(
            h_flex()
                .px(px(16.))
                .pt(px(8.))
                .gap(px(8.))
                .items_center()
                .flex_wrap()
                .child(
                    h_flex()
                        .flex_none()
                        .gap(px(5.))
                        .items_center()
                        .child(icon(IconName::Zap, t.text_tertiary).with_size(px(14.)))
                        .child(
                            div()
                                .caption_medium()
                                .text_color(t.text_tertiary)
                                .child("Quick suggestions"),
                        ),
                )
                .children(self.offers.iter().enumerate().map(|(ix, offer)| {
                    h_flex()
                        .id(("offer", ix))
                        .flex_none()
                        .h(px(24.))
                        .px(px(9.))
                        .gap(px(6.))
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_dashed()
                        .border_color(t.border_strong)
                        .caption_medium()
                        .text_color(t.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.bg_hover).text_color(t.text))
                        .tooltip({
                            let line = offer.line.clone();
                            move |window, cx| Tooltip::new(line.clone()).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.take_offer(ix, window, cx);
                            this.input.update(cx, |input, cx| input.focus(window, cx));
                        }))
                        .child(div().max_w(px(300.)).truncate().child(offer.label.clone()))
                        .when(ix == 0, |d| d.child(key_hint("Tab", cx)))
                        .test_support()
                })),
        )
    }
}

fn person_label(person: &Person) -> String {
    match person.name.split_whitespace().next() {
        Some(first) => first.to_owned(),
        None => person.email.clone(),
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let raw = self.text(cx);
        let can = self.can_create();
        let saving = self.phase == Phase::Saving;
        let task = self.mode == Mode::Task;
        let pills = match self.mode {
            Mode::Event => self.event_pills(cx),
            Mode::Task => self.task_pills(cx),
        };
        let label = match (self.mode, saving) {
            (_, true) => "Creating…",
            (Mode::Event, false) => "Create event",
            (Mode::Task, false) => "Create task",
        };
        let head = h_flex()
            .flex_none()
            .w_full()
            .h(px(44.))
            .pl(px(12.))
            .pr(px(10.))
            .gap(px(4.))
            .items_center()
            .child(
                segmented()
                    .child(
                        segment("tab-event", "Event", !task, cx)
                            .tooltip("Event (Ctrl+Tab)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.switch_to(Mode::Event, window, cx)
                            })),
                    )
                    .child(
                        segment("tab-task", "Task", task, cx)
                            .tooltip("Task (Ctrl+Tab)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.switch_to(Mode::Task, window, cx)
                            })),
                    ),
            )
            .child(div().flex_1())
            .child(
                small_icon_button(
                    "composer-expand",
                    IconName::Maximize2,
                    "Open the full editor (Ctrl+E)",
                )
                .text_color(t.text_tertiary)
                .on_click(cx.listener(|this, _, window, cx| this.expand(window, cx))),
            )
            .child(
                small_icon_button("composer-close", IconName::X, "Close (Esc)")
                    .text_color(t.text_tertiary)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
            );
        // The input keeps 10 px beside its text, which starts where the line
        // under it does.
        let line = div().pl(px(10.)).pr(px(20.)).child(
            div()
                .relative()
                .w_full()
                .h(px(44.))
                .child(
                    Styled::h(Input::new(&self.input), px(44.))
                        .appearance(false)
                        .text_size(rems(18. / 15.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(self.marks(cx))
                .children(self.completion_view(cx)),
        );
        let foot = h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .mt(px(8.))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .flex_wrap()
                    .children(pills),
            )
            .child(
                primary_button("composer-create", label)
                    .disabled(!can)
                    .tooltip("Create (Enter)")
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
            );
        floating_card(cx)
            .id("composer")
            .key_context(COMPOSER_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| this.key_down(event, window, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &ComposerAccept, window, cx| this.accept(window, cx)))
            .on_action(cx.listener(|this, _: &ComposerNext, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &ComposerPrevious, _, cx| this.step(-1, cx)))
            .on_action(
                cx.listener(|this, _: &ComposerSwitch, window, cx| this.toggle_mode(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ComposerExpand, window, cx| this.expand(window, cx)))
            .on_action(cx.listener(|this, _: &ComposerDate, window, cx| {
                this.open_picker(PickKind::Date, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ComposerTime, window, cx| {
                if this.mode == Mode::Event {
                    this.open_picker(PickKind::Time, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ComposerLength, window, cx| {
                if this.mode == Mode::Event {
                    this.open_picker(PickKind::Length, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ComposerRepeat, window, cx| {
                if this.mode == Mode::Event {
                    this.open_picker(PickKind::Repeat, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ComposerCalendar, window, cx| {
                this.open_picker(PickKind::Calendar, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ComposerReminder, window, cx| {
                if this.mode == Mode::Event {
                    this.open_picker(PickKind::Reminder, window, cx)
                }
            }))
            .w(px(WIDTH))
            .max_w_full()
            .child(head)
            .child(line)
            .child(self.hint(&raw, &t))
            .children(self.offers_row(cx))
            .child(foot)
            .test_support()
            .with_animation(
                "composer-appears",
                Animation::new(std::time::Duration::from_millis(100)).with_easing(ease_out_quint()),
                |card, progress| card.opacity(progress),
            )
    }
}
