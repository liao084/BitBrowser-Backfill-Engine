use chrono::{NaiveDate, Weekday};
use gpui_kit::base::{Align, CalendarView, ElementExt, POPUP_PRIORITY, Placement, Positioner};
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, Sizable, ThemeStyled,
    calendar::{Calendar, CalendarEvent, CalendarState},
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::*;
use gpui_kit::*;

pub struct DateField {
    label: &'static str,
    input: Entity<InputState>,
    calendar: Entity<CalendarState>,
    bounds: Bounds<Pixels>,
    open: bool,
    _subscriptions: Vec<Subscription>,
}

impl DateField {
    pub fn new(label: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let calendar = cx.new(|cx| CalendarState::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |field, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change if field.open => field.sync_calendar(window, cx),
                    InputEvent::PressEnter { .. } => {
                        if let Some(date) = field.value(cx) {
                            field.set(date, window, cx);
                        }
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &calendar,
                window,
                |field, _, event: &CalendarEvent, window, cx| {
                    let CalendarEvent::Selected(date) = event;
                    if let Some(date) = date.start() {
                        field.set(date, window, cx);
                        field.input.update(cx, |input, cx| input.focus(window, cx));
                    }
                },
            ),
        ];
        Self {
            label,
            input,
            calendar,
            bounds: Bounds::default(),
            open: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn value(&self, cx: &App) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(self.input.read(cx).value().trim(), "%Y-%m-%d").ok()
    }

    pub fn set(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let value = date.to_string();
        if self.input.read(cx).value().as_str() != value {
            self.input.update(cx, |input, cx| {
                input.set_value(value, window, cx);
            });
        }
    }

    fn sync_calendar(&self, window: &mut Window, cx: &mut App) {
        if let Some(date) = self.value(cx) {
            self.calendar.update(cx, |calendar, cx| {
                calendar.set_view(CalendarView::Day);
                calendar.set_date(date, window, cx);
            });
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }
}

impl Render for DateField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("date-field")
            .w_full()
            .relative()
            .on_click(cx.listener(|field, _, window, cx| {
                field.input.update(cx, |input, cx| input.focus(window, cx));
                if !field.open {
                    field.sync_calendar(window, cx);
                    field.open = true;
                    cx.notify();
                }
            }))
            .capture_key_down(cx.listener(|field, event: &KeyDownEvent, _, cx| {
                if field.open && matches!(event.keystroke.key.as_str(), "escape" | "tab") {
                    field.close(cx);
                }
            }))
            .on_prepaint({
                let field = cx.entity();
                move |bounds, _, cx| field.update(cx, |field, _| field.bounds = bounds)
            })
            .child(
                Input::new(&self.input).aria_label(self.label).suffix(
                    Icon::new(IconName::Calendar)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                ),
            )
            .when(self.open, |this| {
                this.child(
                    deferred(
                        Positioner::side(self.bounds)
                            .placement(Placement::Bottom)
                            .align(Align::Start)
                            .offset(px(6.))
                            .margin(px(8.))
                            .child(
                                div()
                                    .id("calendar-popup")
                                    .occlude()
                                    .popover_style(cx)
                                    .p_3()
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .on_mouse_down_out(cx.listener(
                                        |field, event: &MouseDownEvent, _, cx| {
                                            if !field.bounds.contains(&event.position) {
                                                field.close(cx);
                                            }
                                        },
                                    ))
                                    .child(
                                        Calendar::new(&self.calendar)
                                            .first_day_of_week(Weekday::Mon)
                                            .w(px(224.))
                                            .border_0()
                                            .rounded_none()
                                            .p_0(),
                                    ),
                            ),
                    )
                    .with_priority(POPUP_PRIORITY),
                )
            })
    }
}
