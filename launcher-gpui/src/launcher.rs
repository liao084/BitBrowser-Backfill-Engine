use crate::date_field::DateField;
use crate::deployment::{
    Catalog, Deployment, Mode, Period, Route, SaveOutcome, Task, leaf, parse_tasks, task_key,
};
use crate::env_file::EnvFile;
use crate::platforms::PlatformSettings;
use chrono::{NaiveDate, NaiveTime};
use gpui_kit::assets::IconName;
use gpui_kit::base::{
    AutoScroll, Button as BaseButton, Decrement, Increment, StepAction, step_value,
};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, ResizableState, Sizable, Size, StyleSized, StyledExt,
    ThemeStyled, WindowExt,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    checkbox::Checkbox,
    h_flex, h_resizable,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    resizable_panel,
    scroll::ScrollableElement,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
    time_field::{TimeField, TimeFieldState, TimePrecision},
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::{cell::RefCell, ops::RangeInclusive, path::PathBuf, rc::Rc, time::Duration};

pub struct Launcher {
    parent: PathBuf,
    route: Route,
    catalog: Rc<RefCell<Catalog>>,
    view: Option<Entity<RouteView>>,
    observation: Option<Subscription>,
    notice: Entity<HeaderNotice>,
    error: Option<String>,
}

impl Launcher {
    pub fn new(parent: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let route = Route {
            mode: Mode::Daily,
            period: Period::Day,
        };
        let mut catalog = Catalog::default();
        catalog.refresh(&parent);
        let mut view = Self {
            parent,
            route,
            catalog: Rc::new(RefCell::new(catalog)),
            view: None,
            observation: None,
            notice: cx.new(|_| HeaderNotice::default()),
            error: None,
        };
        view.select_route(route, window, cx);
        view
    }

    fn select_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.notice.update(cx, HeaderNotice::clear);
        self.route = route;
        self.error = None;
        self.view = None;
        self.observation = None;
        match route.load(&self.parent, self.catalog.clone()) {
            Ok(deployment) => {
                let view = cx.new(|cx| {
                    let mut view = RouteView::new(deployment, self.notice.clone(), window, cx);
                    view.open(view.deployment.selection(), window, cx);
                    view
                });
                self.observation = Some(cx.observe(&view, |this, child, cx| {
                    let route = child.read(cx).deployment.route;
                    if this.route != route {
                        this.route = route;
                        cx.notify();
                    }
                }));
                self.view = Some(view);
            }
            Err(err) => self.error = Some(err),
        }
        cx.notify();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self
            .view
            .as_ref()
            .map(|v| v.read(cx).active.clone())
            .unwrap_or_default();
        self.catalog.borrow_mut().refresh(&self.parent);
        let route = self
            .catalog
            .borrow()
            .route_for(&active)
            .unwrap_or(self.route);
        self.catalog.borrow_mut().remember(route, &active);
        self.select_route(route, window, cx);
    }

    fn show_issues(&self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.catalog.borrow().issues.join("\n");
        let details = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(message)
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("未归类的配置 · 修正后刷新客户")
                .w(px(620.))
                .centered()
                .child(
                    Textarea::new(&details)
                        .readonly(true)
                        .aria_label("配置问题")
                        .h(px(220.)),
                )
        });

        cx.notify();
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let modes = h_flex()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(theme.muted)
            .children(Mode::ALL.into_iter().map(|mode| {
                let route = Route { mode, ..self.route };
                nav_button(mode.label(), self.route.mode == mode).on_click(cx.listener(
                    move |view, _, window, cx| {
                        if view.route.mode != mode {
                            view.select_route(route, window, cx);
                        }
                    },
                ))
            }));
        let issues = self.catalog.borrow().issues.len();
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .gap_4()
                    .px_6()
                    .py_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .text_lg()
                            .font_semibold()
                            .child(
                                Icon::new(IconName::SlidersHorizontal)
                                    .small()
                                    .text_color(theme.primary),
                            )
                            .child("采集工作台"),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_center()
                            .child(self.notice.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .when(issues > 0, |bar| {
                                bar.child(
                                    Button::new("issues")
                                        .small()
                                        .outline()
                                        .label(format!("配置问题 {issues}"))
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.show_issues(window, cx)
                                        })),
                                )
                            })
                            .child(
                                Button::new("refresh")
                                    .small()
                                    .ghost()
                                    .label("刷新客户")
                                    .tooltip("重新扫描两棵目录树，请先保存修改")
                                    .on_click(
                                        cx.listener(|view, _, window, cx| view.refresh(window, cx)),
                                    ),
                            )
                            .child(modes),
                    ),
            )
            .when_some(self.view.clone(), |this, view| this.child(view))
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    v_flex()
                        .p_6()
                        .gap_3()
                        .child(div().font_semibold().child("无法加载入口"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(error),
                        )
                        .child(Button::new("retry").label("重新加载").on_click(
                            cx.listener(move |view, _, window, cx| view.refresh(window, cx)),
                        )),
                )
            })
    }
}

#[derive(Default)]
struct HeaderNotice {
    content: Option<(&'static str, bool)>,
    dismiss: Option<gpui_kit::Task<()>>,
}

impl HeaderNotice {
    fn clear(&mut self, cx: &mut Context<Self>) {
        self.dismiss = None;
        self.content = None;
        cx.notify();
    }

    fn show(&mut self, label: &'static str, error: bool, cx: &mut Context<Self>) {
        self.content = Some((label, error));
        self.dismiss = Some(cx.spawn(async move |notice, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = notice.update(cx, |notice, cx| {
                notice.content = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for HeaderNotice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div().when_some(self.content, |this, (label, error)| {
            let (icon, color) = if error {
                (IconName::CircleAlert, theme.danger)
            } else {
                (IconName::CircleCheck, theme.success)
            };
            this.child(
                h_flex()
                    .id("action-result")
                    .role(if error { Role::Alert } else { Role::Status })
                    .aria_label(label)
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(color.opacity(0.10))
                    .border_1()
                    .border_color(color.opacity(0.24))
                    .text_sm()
                    .font_medium()
                    .child(Icon::new(icon).small().text_color(color))
                    .child(label),
            )
        })
    }
}

fn nav_button(label: &'static str, active: bool) -> Button {
    let button = Button::new(label).small().label(label).toggled(active);
    if active {
        button.primary()
    } else {
        button.ghost()
    }
}

fn tinted_button(cx: &App) -> ButtonCustomVariant {
    let theme = cx.theme();
    let blue = theme.primary;
    ButtonCustomVariant::new(cx)
        .color(theme.background.blend(blue.opacity(0.14)))
        .foreground(theme.foreground.blend(blue.opacity(0.72)))
        .hover(theme.background.blend(blue.opacity(0.20)))
        .active(theme.background.blend(blue.opacity(0.26)))
}

const COMMON_FIELDS: &[(&str, &str)] = &[
    ("BITE_ID", "浏览器 ID"),
    ("WORKER_HEARTBEAT_SILENCE_SECONDS", "Worker 静默秒数"),
    ("BUSINESS_HEARTBEAT_SILENCE_SECONDS", "业务页静默秒数"),
    ("MAX_ATTEMPTS", "最大尝试次数"),
];
const DAILY_FIELDS: &[(&str, &str)] = &[
    ("WORKER_COUNT", "Worker 数量"),
    ("KEEP_BROWSER_AFTER_RUN", "结束后保留浏览器"),
    ("TARGET_DATE_OFFSET_DAYS", "全局日期偏移"),
    ("COOKIE_DIR", "Cookie 目录"),
    ("TASK_URL", "任务地址"),
];
const BACKFILL_FIELDS: &[(&str, &str)] = &[
    ("BROWSER_TYPE", "浏览器来源"),
    ("CDP_ADDRESS", "CDP 地址"),
    ("BACKFILL_CDP_SESSION_LIFETIME_HOURS", "会话时长（小时）"),
    ("BACKFILL_MAX_CDP_REBUILDS", "最多重建次数"),
];
const DATE_LABELS: [&str; 2] = ["开始日期", "结束日期"];

struct RouteView {
    deployment: Deployment,
    period: Period,
    failed: bool,
    notice: Entity<HeaderNotice>,
    active: String,
    names: Entity<SelectState<SearchableVec<CustomerOption>>>,
    customer: Entity<InputState>,
    show_new_customer: bool,
    customer_name_error: Option<String>,
    fields: Vec<Field>,
    card: Entity<InputState>,
    amount: Entity<InputState>,
    dates: [Entity<DateField>; 2],
    platforms: PlatformSettings,
    custom_markers: Entity<InputState>,
    split: Entity<ResizableState>,
    report: Entity<TimeFieldState>,
    env: EnvFile,
    tasks: Vec<Task>,
    task_scroll: ScrollHandle,
    task_auto_scroll: AutoScroll,
    selected: Option<(usize, usize)>,
    deleted: Option<Vec<Task>>,
    load_failed: bool,
    dirty: bool,
    message: String,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone)]
struct CustomerOption {
    name: SharedString,
    active_name: SharedString,
}

impl SearchableListItem for CustomerOption {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.name
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.active_name.clone().into_any_element())
    }
}

struct Field {
    key: &'static str,
    label: &'static str,
    control: FieldControl,
}

enum FieldControl {
    Text(Entity<InputState>),
    Number(Entity<InputState>, (f64, f64)),
    Choice(Entity<SelectState<Vec<SharedString>>>),
}

impl FieldControl {
    fn new(key: &str, mode: Mode, window: &mut Window, cx: &mut App) -> Self {
        let options: &[&str] = match key {
            "BROWSER_TYPE" => &["bitbrowser", "external_cdp"],
            _ => &[],
        };
        if !options.is_empty() {
            let items = options
                .iter()
                .map(|&option| SharedString::from(option))
                .collect();
            return Self::Choice(
                cx.new(|cx| SelectState::new(items, None, window, cx).searchable(false)),
            );
        }
        let bounds = match key {
            "WORKER_COUNT" => (1., 20.),
            "MAX_ATTEMPTS" if mode == Mode::Daily => (1., 20.),
            "MAX_ATTEMPTS" => (1., 100.),
            "WORKER_HEARTBEAT_SILENCE_SECONDS" | "BUSINESS_HEARTBEAT_SILENCE_SECONDS" => {
                (1., 86400.)
            }
            "TARGET_DATE_OFFSET_DAYS" => (0., 365.),
            "BACKFILL_CDP_SESSION_LIFETIME_HOURS" => (0.1, 168.),
            "BACKFILL_MAX_CDP_REBUILDS" => (0., 100.),
            _ => return Self::Text(cx.new(|cx| InputState::new(window, cx))),
        };
        Self::Number(cx.new(|cx| InputState::new(window, cx)), bounds)
    }
}

#[derive(IntoElement)]
struct NumberField {
    input: Entity<InputState>,
    label: &'static str,
    bounds: (f64, f64),
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let border = theme.input;
        let foreground = theme.muted_foreground;
        let hover = theme.primary.opacity(0.10);
        let active = theme.primary.opacity(0.18);
        let radius = (theme.radius - px(1.)).max(px(0.));
        let step = {
            let input = self.input.clone();
            let (min, max) = self.bounds;
            move |action: StepAction, window: &mut Window, cx: &mut App| {
                input.update(cx, |input, cx| {
                    if let Some(value) =
                        step_value(input.value().as_str(), action, 1., Some(min), Some(max))
                    {
                        input.set_value(value, window, cx);
                    }
                    input.focus(window, cx);
                });
            }
        };
        let arrow = |action: StepAction, icon: IconName, label: &'static str| {
            BaseButton::new(label)
                .accessibility_label(label)
                .focusable(false)
                .w_full()
                .flex_1()
                .min_h_0()
                .text_color(foreground)
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(active))
                .when(action == StepAction::Increment, |button| {
                    button.rounded_tr(radius)
                })
                .when(action == StepAction::Decrement, |button| {
                    button.rounded_br(radius)
                })
                .child(Icon::new(icon).size(px(12.)))
                .on_click({
                    let step = step.clone();
                    move |_, window, cx| step(action, window, cx)
                })
        };

        // The editor owns focus. Giving the frame the same focus handle makes
        // GPUI register two focused accessibility nodes on macOS.
        h_flex()
            .id(("number-field", self.input.entity_id()))
            .key_context("NumberInput")
            .on_action({
                let step = step.clone();
                move |_: &Increment, window, cx| step(StepAction::Increment, window, cx)
            })
            .on_action({
                let step = step.clone();
                move |_: &Decrement, window, cx| step(StepAction::Decrement, window, cx)
            })
            .w_full()
            .input_h(Size::Medium)
            .rounded(theme.radius)
            .bg(theme.input_background())
            .border_1()
            .border_color(if focused { theme.ring } else { border })
            .child(
                div().flex_1().min_w_0().h_full().child(
                    Input::new(&self.input)
                        .appearance(false)
                        .size_full()
                        .aria_label(self.label),
                ),
            )
            .child(
                v_flex()
                    .h_full()
                    .w(px(22.))
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(border)
                    .child(arrow(StepAction::Increment, IconName::ChevronUp, "增加"))
                    .child(arrow(StepAction::Decrement, IconName::ChevronDown, "减少")),
            )
            .when(focused, |frame| frame.focus_ring_style(window, cx))
    }
}

const TASK_ROW_HEIGHT: f32 = 36.;

fn task_scroll_step(position: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<Pixels> {
    if !bounds.contains(&position) {
        return None;
    }
    // Keep the middle of even a short list available for precise placement.
    let edge = px(32.).min(bounds.size.height * 0.25);
    let from_top = position.y - bounds.top();
    let from_bottom = bounds.bottom() - position.y;
    let distance = from_top.min(from_bottom);
    if distance >= edge {
        return None;
    }
    let strength = 1. - distance / edge;
    let speed = px(1. + 17. * strength * strength);
    Some(if from_top < from_bottom {
        -speed
    } else {
        speed
    })
}

fn task_insertion_slot(
    position: Point<Pixels>,
    scroll: &ScrollHandle,
    count: usize,
) -> Option<usize> {
    let bounds = scroll.bounds();
    if !bounds.contains(&position) {
        return None;
    }
    let content_y = position.y - bounds.top() - scroll.offset().y;
    Some(((content_y / px(TASK_ROW_HEIGHT)).round() as usize).min(count))
}

#[derive(Clone)]
struct DraggedRow(usize, u32);

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .child(format!("卡片 {}", self.1))
    }
}

impl RouteView {
    fn new(
        deployment: Deployment,
        notice: Entity<HeaderNotice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = deployment.route.mode;
        let mode_period = deployment.route.period;
        let fields: Vec<Field> = COMMON_FIELDS
            .iter()
            .chain(if mode == Mode::Daily {
                DAILY_FIELDS
            } else {
                BACKFILL_FIELDS
            })
            .map(|&(key, label)| Field {
                key,
                label,
                control: FieldControl::new(key, mode, window, cx),
            })
            .collect();
        let names = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        let customer = cx.new(|cx| InputState::new(window, cx).placeholder("输入客户目录名"));
        let card = cx.new(|cx| InputState::new(window, cx).placeholder("例如 101"));
        let amount = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let dates = DATE_LABELS.map(|label| cx.new(|cx| DateField::new(label, window, cx)));
        let custom_markers =
            cx.new(|cx| InputState::new(window, cx).placeholder("多个标识以逗号分隔"));
        let report = cx.new(|cx| TimeFieldState::new(window, cx).precision(TimePrecision::Minute));
        let mut subscriptions = vec![
            cx.subscribe_in(
                &customer,
                window,
                |view, _, event: &InputEvent, window, cx| {
                    if !view.show_new_customer {
                        return;
                    }
                    match event {
                        InputEvent::Change => {
                            view.customer_name_error = None;
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => view.create_customer(window, cx),
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(
                &names,
                window,
                |view, _, event: &SelectEvent<SearchableVec<CustomerOption>>, window, cx| {
                    if let SelectEvent::Confirm(Some(name)) = event {
                        view.open(name.to_string(), window, cx);
                    }
                },
            ),
        ];
        for field in &fields {
            if let FieldControl::Choice(select) = &field.control {
                subscriptions.push(
                    cx.subscribe(select, |_, _, _: &SelectEvent<Vec<SharedString>>, cx| {
                        cx.notify()
                    }),
                );
            }
        }
        Self {
            deployment,
            period: mode_period,
            failed: false,
            notice,
            active: String::new(),
            names,
            customer,
            show_new_customer: false,
            customer_name_error: None,
            fields,
            card,
            amount,
            dates,
            platforms: PlatformSettings::default(),
            custom_markers,
            split: cx.new(|_| ResizableState::default()),
            report,
            env: EnvFile::default(),
            tasks: Vec::new(),
            task_scroll: ScrollHandle::new(),
            task_auto_scroll: AutoScroll::default(),
            selected: None,
            deleted: None,
            load_failed: false,
            dirty: false,
            message: String::new(),
            _subscriptions: subscriptions,
        }
    }

    fn open(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.notice.update(cx, HeaderNotice::clear);
        self.active = name;
        self.deployment.remember(&self.active);
        self.period = self.deployment.route.period;
        self.sync_customer_picker(window, cx);
        self.show_new_customer = false;
        self.customer_name_error = None;
        self.customer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.selected = None;
        self.deleted = None;
        self.dirty = false;
        self.load_failed = false;
        self.failed = false;
        let loaded = self
            .deployment
            .load_customer(&self.active)
            .and_then(|(env, tasks)| {
                let platforms = PlatformSettings::read(
                    self.deployment.route.mode,
                    self.deployment.platforms(),
                    &env,
                )?;
                Ok((self.deployment.route.period, env, tasks, platforms))
            });
        match loaded {
            Ok((period, env, tasks, platforms)) => {
                self.period = period;
                self.env = env;
                self.tasks = tasks;
                self.platforms = platforms;
                self.message = if self.active.is_empty() {
                    format!(
                        "{} · {} 暂无客户，可新建客户或刷新",
                        self.deployment.route.mode.label(),
                        self.period.label()
                    )
                } else {
                    format!("已载入 · {}", self.active)
                };
            }
            Err(error) => {
                self.env = EnvFile::default();
                self.tasks.clear();
                self.platforms = PlatformSettings::default();
                self.message = error;
                self.load_failed = true;
            }
        }
        self.sync_settings(window, cx);
        self.reset_task_editor(window, cx);
        cx.notify();
    }

    fn create_customer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.customer.read(cx).value().trim().to_owned();
        match self.deployment.new_customer(&name) {
            Ok(id) => {
                self.open(id, window, cx);
                if !self.load_failed {
                    self.message = format!("新客户待保存 · {}", self.active);
                }
            }
            Err(error) => self.customer_name_error = Some(error),
        }
        cx.notify();
    }

    fn sync_customer_picker(&self, window: &mut Window, cx: &mut App) {
        let active = SharedString::from(self.active.clone());
        let names: Vec<_> = self
            .deployment
            .names()
            .into_iter()
            .map(|name| CustomerOption {
                name: SharedString::from(name),
                // GPUI renders the highlighted item's display title while the menu is open.
                active_name: active.clone(),
            })
            .collect();
        self.names.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(names), window, cx);
            state.set_selected_value(&active, window, cx);
        });
    }

    fn sync_settings(&self, window: &mut Window, cx: &mut App) {
        for field in &self.fields {
            let value = self.env.get(field.key).unwrap_or_default();
            match &field.control {
                FieldControl::Text(input) | FieldControl::Number(input, _) => {
                    input.update(cx, |input, cx| input.set_value(value, window, cx));
                }
                FieldControl::Choice(select) => {
                    let value = value.trim();
                    select.update(cx, |select, cx| {
                        select.set_selected_value(
                            &SharedString::from(value.to_owned()),
                            window,
                            cx,
                        );
                    });
                }
            }
        }
        self.custom_markers.update(cx, |input, cx| {
            input.set_value(self.platforms.custom_text(), window, cx)
        });
        let time = self
            .env
            .get("REPORT_READY_TIME")
            .and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok())
            .unwrap_or_else(|| NaiveTime::from_hms_opt(9, 30, 0).unwrap());
        self.report
            .update(cx, |state, cx| state.set_time(time, window, cx));
    }

    fn select_period(&mut self, period: Period, window: &mut Window, cx: &mut Context<Self>) {
        if self.deployment.route.period != period {
            self.deployment.route.period = period;
            self.open(self.deployment.selection(), window, cx);
        }
    }

    fn reset_task_editor(&self, window: &mut Window, cx: &mut App) {
        self.card
            .update(cx, |input, cx| input.set_value("", window, cx));
        let value = self.env.get("TARGET_DATE_OFFSET_DAYS").unwrap_or("1");
        self.amount
            .update(cx, |input, cx| input.set_value(value, window, cx));
        self.set_dates(self.period.complete_range(), window, cx);
    }

    fn set_dates(&self, (start, end): (NaiveDate, NaiveDate), window: &mut Window, cx: &mut App) {
        for (field, date) in self.dates.iter().zip([start, end]) {
            field.update(cx, |field, cx| field.set(date, window, cx));
        }
    }

    fn date_range(&self, cx: &App) -> Result<(NaiveDate, NaiveDate), String> {
        let [start, end] = self.dates.each_ref().map(|date| date.read(cx).value(cx));
        Ok((
            start.ok_or_else(|| "请输入有效的开始日期（YYYY-MM-DD）".to_owned())?,
            end.ok_or_else(|| "请输入有效的结束日期（YYYY-MM-DD）".to_owned())?,
        ))
    }

    fn chosen(&self) -> Option<RangeInclusive<usize>> {
        self.selected
            .map(|(anchor, current)| anchor.min(current)..=anchor.max(current))
    }

    fn select_task(
        &mut self,
        index: usize,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shift && let Some((anchor, _)) = self.selected {
            self.selected = Some((anchor, index));
        } else {
            self.selected = Some((index, index));
            let task = &self.tasks[index];
            self.card.update(cx, |input, cx| {
                input.set_value(task.card().to_string(), window, cx)
            });
            match task {
                Task::Daily {
                    target_date_offset_days,
                    ..
                } => {
                    let value = target_date_offset_days
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| {
                            self.env
                                .get("TARGET_DATE_OFFSET_DAYS")
                                .unwrap_or("1")
                                .to_owned()
                        });
                    self.amount
                        .update(cx, |input, cx| input.set_value(value, window, cx));
                }
                Task::Backfill {
                    start,
                    end,
                    chunk_days,
                    ..
                } => {
                    self.set_dates((*start, *end), window, cx);
                    self.amount.update(cx, |input, cx| {
                        input.set_value(chunk_days.to_string(), window, cx)
                    });
                }
            }
        }
        cx.notify();
    }

    fn edit_tasks(&mut self, update: bool, cx: &mut Context<Self>) -> Result<(), String> {
        let chosen = self.chosen().filter(|_| update);
        let batch = chosen
            .as_ref()
            .is_some_and(|range| range.start() != range.end());
        let route = self.deployment.route;
        let card = if batch {
            0
        } else {
            self.card
                .read(cx)
                .value()
                .trim()
                .parse()
                .map_err(|_| "请填写有效的卡片 ID".to_owned())?
        };
        let amount = if self.period == Period::Day && !(batch && route.mode == Mode::Backfill) {
            self.amount
                .read(cx)
                .value()
                .trim()
                .parse::<u32>()
                .map_err(|_| "请填写有效的天数".to_owned())?
        } else {
            1
        };
        let dates = if route.mode == Mode::Backfill {
            Some(self.date_range(cx)?)
        } else {
            None
        };
        let build_task = |old: Option<&Task>| -> Result<Task, String> {
            let card = if batch { old.unwrap().card() } else { card };
            let task = if let Some((start, end)) = dates {
                let chunk_days = match old {
                    Some(Task::Backfill { chunk_days, .. })
                        if batch || self.period != Period::Day =>
                    {
                        *chunk_days
                    }
                    _ => amount,
                };
                Task::Backfill {
                    card,
                    start,
                    end,
                    chunk_days,
                }
            } else {
                let previous = match old {
                    Some(Task::Daily {
                        date,
                        target_date_offset_days,
                        ..
                    }) => (date.clone(), *target_date_offset_days),
                    _ => (None, Some(amount)),
                };
                Task::Daily {
                    card_id: card,
                    target_date_offset_days: if self.period == Period::Day {
                        Some(amount)
                    } else {
                        previous.1
                    },
                    date: previous.0,
                }
            };
            task.validate(route.mode)?;
            Ok(task)
        };
        let mut next = self.tasks.clone();
        if let Some(range) = chosen {
            for index in range {
                next[index] = build_task(Some(&next[index]))?;
            }
        } else {
            next.push(build_task(None)?);
        }
        for (index, task) in next.iter().enumerate() {
            if next[..index]
                .iter()
                .any(|existing| task.same_slot(existing))
            {
                return Err(format!("卡片 {} 出现重复任务", task.card()));
            }
        }
        self.notice.update(cx, HeaderNotice::clear);
        self.tasks = next;
        self.deleted = None;
        self.dirty = true;
        Ok(())
    }

    fn delete_tasks(&mut self) {
        if let Some(range) = self.chosen() {
            self.deleted = Some(self.tasks.clone());
            self.tasks.drain(range);
            self.selected = None;
            self.dirty = true;
        }
    }

    fn scroll_tasks(delta: Pixels, view: &mut Self, cx: &mut Context<Self>) {
        let mut offset = view.task_scroll.offset();
        let next = (offset.y - delta).clamp(-view.task_scroll.max_offset().y, px(0.));
        if !cx.has_active_drag() || next == offset.y {
            view.task_auto_scroll.set(None, cx, Self::scroll_tasks);
            return;
        }
        offset.y = next;
        view.task_scroll.set_offset(offset);
        cx.notify();
    }

    fn move_task(&mut self, from: usize, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Removing the source shifts insertion slots after it one place left.
        let to = slot - usize::from(from < slot);
        if from != to && from < self.tasks.len() && to < self.tasks.len() {
            let task = self.tasks.remove(from);
            self.tasks.insert(to, task);
            self.deleted = None;
            self.dirty = true;
            self.select_task(to, false, window, cx);
        }
    }

    fn draft_env(&self, cx: &App) -> Result<EnvFile, String> {
        if self.active.is_empty() || self.load_failed {
            return Err("请先载入有效客户或创建新配置".to_owned());
        }
        let route = self.deployment.route;
        let mut env = self.env.clone();
        for field in &self.fields {
            match &field.control {
                FieldControl::Text(input) | FieldControl::Number(input, _) => {
                    env.set(field.key, input.read(cx).value().trim());
                }
                FieldControl::Choice(select) => {
                    if let Some(value) = select.read(cx).selected_value() {
                        env.set(field.key, value.as_str());
                    }
                }
            }
        }
        if route.mode == Mode::Daily {
            env.set(
                "REPORT_READY_TIME",
                &self.report.read(cx).time().format("%H:%M").to_string(),
            );
        }
        Route {
            period: self.period,
            ..route
        }
        .configure(&mut env);
        if env.get("CUSTOMER_NAME").is_none_or(str::is_empty) {
            env.set("CUSTOMER_NAME", leaf(&self.active));
        }
        if self.dirty || env.get(task_key(route.mode)).is_none() {
            let json = serde_json::to_string_pretty(&self.tasks).map_err(|err| err.to_string())?;
            env.set(task_key(route.mode), &json);
        }
        let custom_markers = self.custom_markers.read(cx).value();
        self.platforms
            .write(route.mode, &custom_markers, &mut env)?;
        if route.mode == Mode::Daily {
            env.order_daily();
        }
        Ok(env)
    }

    fn validate_before_save(&self, env: &EnvFile) -> Result<(), String> {
        if self.tasks.is_empty() {
            return Err("请至少添加一条任务".to_owned());
        }
        let route = self.deployment.route;
        let browser = env.get("BROWSER_TYPE").unwrap_or("bitbrowser");
        if route.mode == Mode::Backfill && !matches!(browser, "bitbrowser" | "external_cdp") {
            return Err("浏览器来源应为 bitbrowser 或 external_cdp".to_owned());
        }
        let endpoint = if route.mode == Mode::Backfill && browser == "external_cdp" {
            "CDP_ADDRESS"
        } else {
            "BITE_ID"
        };
        if env.get(endpoint).is_none_or(str::is_empty) {
            return Err(format!("请填写 {endpoint}"));
        }
        let number = |key| env.get(key).and_then(|value| value.parse::<u32>().ok());
        let worker = number("WORKER_HEARTBEAT_SILENCE_SECONDS");
        let business = number("BUSINESS_HEARTBEAT_SILENCE_SECONDS");
        if !matches!((worker, business), (Some(worker), Some(business)) if worker > 0 && worker < business && business <= 86400)
        {
            return Err("静默秒数应在 1 至 86400 之间，业务页必须大于 Worker".to_owned());
        }
        if route.mode == Mode::Daily {
            if !number("WORKER_COUNT").is_some_and(|value| (1..=20).contains(&value))
                || !number("MAX_ATTEMPTS").is_some_and(|value| (1..=20).contains(&value))
                || !number("TARGET_DATE_OFFSET_DAYS").is_some_and(|value| value <= 365)
            {
                return Err(
                    "Worker 和尝试次数应在 1 至 20 之间，全局日期偏移应在 0 至 365 天之间"
                        .to_owned(),
                );
            }
        } else {
            let hours = env
                .get("BACKFILL_CDP_SESSION_LIFETIME_HOURS")
                .and_then(|value| value.parse::<f64>().ok());
            if !number("MAX_ATTEMPTS").is_some_and(|value| (1..=100).contains(&value))
                || !number("BACKFILL_MAX_CDP_REBUILDS").is_some_and(|value| value <= 100)
                || !hours.is_some_and(|value| (0.1..=168.0).contains(&value))
            {
                return Err(
                    "请检查尝试次数（1 至 100）、重建次数（0 至 100）及会话时长（0.1 至 168 小时）"
                        .to_owned(),
                );
            }
        }
        Ok(())
    }

    fn preview_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let env = match self.draft_env(cx) {
            Ok(env) => env,
            Err(error) => {
                self.show_result("无法预览", true, error, cx);
                return;
            }
        };
        let preview = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(env.render())
        });
        let error = cx.new(|_| None::<String>);
        let route = cx.weak_entity();
        let daily = self.deployment.route.mode == Mode::Daily;
        window.open_dialog(cx, move |dialog, _, cx| {
            let apply = {
                let route = route.clone();
                let preview = preview.clone();
                let error = error.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let text = preview.read(cx).value();
                    let result = route.update(cx, |view, cx| view.apply_env(&text, window, cx));
                    match result {
                        Ok(Ok(())) => window.close_dialog(cx),
                        Ok(Err(message)) => {
                            error.update(cx, |error, cx| {
                                *error = Some(message);
                                cx.notify();
                            });
                            window.refresh();
                        }
                        Err(_) => window.close_dialog(cx),
                    }
                }
            };
            dialog
                .title("编辑 .env")
                .w(px(800.))
                .centered()
                .overlay_closable(false)
                .when(daily, |dialog| {
                    dialog.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("主动登录的账号、密码和店铺名可在 PLATFORMS 的 auth_params 中填写。"),
                    )
                })
                .child(
                    Textarea::new(&preview)
                        .aria_label(".env 内容")
                        .h(px(376.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .line_height(px(22.)),
                )
                .when_some(error.read(cx).clone(), |dialog, message| {
                    dialog.child(div().text_sm().text_color(cx.theme().danger).child(message))
                })
                .footer(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("close-preview")
                                .outline()
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("apply-env").primary().label("应用修改").on_click(apply)),
                )
        });
    }

    fn apply_env(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut env = EnvFile::parse(text)?;
        let route = Route::classify(&env)?;
        let mode = route.mode;
        let tasks = parse_tasks(mode, &env)?;
        let deployment = route.load(self.deployment.parent(), self.deployment.catalog.clone())?;
        let platforms = PlatformSettings::read(mode, deployment.platforms(), &env)?;
        let mode_changed = mode != self.deployment.route.mode;
        if mode_changed {
            let active = if self
                .deployment
                .catalog
                .borrow()
                .route_for(&self.active)
                .is_some()
            {
                self.active.clone()
            } else {
                deployment.new_customer(leaf(&self.active))?
            };
            let mut next = Self::new(deployment, self.notice.clone(), window, cx);
            next.active = active;
            next.sync_customer_picker(window, cx);
            *self = next;
        }
        route.configure(&mut env);
        self.period = route.period;
        self.failed = false;
        self.env = env;
        self.platforms = platforms;
        self.dirty = false;
        self.sync_settings(window, cx);
        if mode_changed || self.tasks != tasks {
            self.tasks = tasks;
            self.selected = None;
            self.deleted = None;
            self.reset_task_editor(window, cx);
        }
        self.notice.update(cx, HeaderNotice::clear);
        self.message = format!(
            "已应用 .env 修改 · {} · {} · 待保存",
            mode.label(),
            self.period.label()
        );
        cx.notify();
        Ok(())
    }

    fn save(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.draft_env(cx).and_then(|env| {
            self.validate_before_save(&env)?;
            let outcome = self.deployment.save(&self.active, &env, start)?;
            self.env = env;
            self.platforms
                .mark_saved(&self.custom_markers.read(cx).value());
            self.dirty = false;
            self.sync_customer_picker(window, cx);
            Ok(outcome)
        });
        let (label, error, detail) = match result {
            Ok(SaveOutcome::Saved(detail)) => ("配置已保存", false, detail),
            Ok(SaveOutcome::Started(detail)) => ("配置已保存，引擎已启动", false, detail),
            Ok(SaveOutcome::StartFailed(detail)) => ("配置已保存，启动失败", true, detail),
            Err(detail) if start => ("保存并启动失败", true, detail),
            Err(detail) => ("保存失败", true, detail),
        };
        self.show_result(label, error, detail, cx);
    }

    fn show_result(
        &mut self,
        label: &'static str,
        error: bool,
        detail: String,
        cx: &mut Context<Self>,
    ) {
        self.failed = error;
        self.message = detail;
        self.notice
            .update(cx, |notice, cx| notice.show(label, error, cx));
        cx.notify();
    }

    fn show_config_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = format!("Launcher JSON\n{}", self.deployment.path.display());
        if !self.active.is_empty() {
            match self.deployment.customer_config_path(&self.active) {
                Ok(path) => paths.push_str(&format!("\n\n客户 .env\n{}", path.display())),
                Err(error) => {
                    self.show_result("无法读取配置路径", true, error, cx);
                    return;
                }
            }
        }
        let paths = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(paths)
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog.title("配置路径").w(px(620.)).centered().child(
                Textarea::new(&paths)
                    .readonly(true)
                    .aria_label("配置路径")
                    .h(px(152.))
                    .font_family(cx.theme().mono_font_family.clone()),
            )
        });
    }

    fn setting(&self, key: &str) -> &Field {
        self.fields.iter().find(|item| item.key == key).unwrap()
    }

    fn setting_control(&self, key: &str, cx: &App) -> impl IntoElement {
        let item = self.setting(key);
        let control = match &item.control {
            FieldControl::Text(input) => {
                Input::new(input).aria_label(item.label).into_any_element()
            }
            FieldControl::Number(input, bounds) => NumberField {
                input: input.clone(),
                label: item.label,
                bounds: *bounds,
            }
            .into_any_element(),
            FieldControl::Choice(select) => {
                let existing = self.env.get(key).unwrap_or_default().trim();
                let placeholder = match (key, existing) {
                    (_, "") => "请选择".to_owned(),
                    (_, value) => value.to_owned(),
                };
                Select::new(select)
                    .w_full()
                    .accessibility_label(item.label)
                    .placeholder(placeholder)
                    .into_any_element()
            }
        };
        field(item.label, control, cx)
    }

    fn setting_pair(&self, keys: [&str; 2], cx: &App) -> impl IntoElement {
        h_flex().gap_3().children(keys.map(|key| {
            div()
                .flex_1()
                .min_w_0()
                .child(self.setting_control(key, cx))
        }))
    }

    fn customer_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let can_create = !self.customer.read(cx).value().trim().is_empty();
        let title = if self.active.is_empty() {
            "此分类暂无客户，可新建"
        } else {
            &self.active
        };
        v_flex()
            .flex_shrink_0()
            .gap_2()
            .px_5()
            .py_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_lg().font_semibold().child("客户配置"))
                    .child(
                        Button::new("new-customer")
                            .ghost()
                            .small()
                            .when(!self.show_new_customer, |button| {
                                button.icon(IconName::Plus)
                            })
                            .label(if self.show_new_customer {
                                "取消新建"
                            } else {
                                "新建客户"
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.show_new_customer = !view.show_new_customer;
                                view.customer_name_error = None;
                                if view.show_new_customer {
                                    view.customer
                                        .update(cx, |input, cx| input.focus(window, cx));
                                } else {
                                    view.customer
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                Select::new(&self.names)
                    .icon(IconName::Search)
                    .placeholder(title.to_owned())
                    .search_placeholder("搜索客户目录")
                    .accessibility_label("选择现有客户")
                    .menu_max_h(px(252.))
                    .empty(|_, cx| {
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("没有匹配的客户")
                    }),
            )
            .when(self.show_new_customer, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.customer).aria_label("新客户目录名")),
                        )
                        .child(
                            Button::new("create-customer")
                                .custom(tinted_button(cx))
                                .label("继续配置")
                                .disabled(!can_create)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.create_customer(window, cx)
                                })),
                        ),
                )
                .when_some(self.customer_name_error.clone(), |this, error| {
                    this.child(div().text_sm().text_color(theme.danger).child(error))
                })
            })
    }

    fn customer_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let daily = self.deployment.route.mode == Mode::Daily;
        let external = !daily
            && matches!(&self.setting("BROWSER_TYPE").control, FieldControl::Choice(select) if select.read(cx).selected_value().is_some_and(|s| s.as_str()=="external_cdp"));
        v_flex()
            .size_full()
            .min_h_0()
            .bg(theme.sidebar)
            .child(self.customer_picker(cx))
            .child(
                v_flex()
                    .id("customer-settings")
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .px_5()
                    .py_4()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().font_semibold().child("浏览器"))
                            .when(!daily, |this| {
                                this.child(self.setting_pair(
                                    [
                                        "BROWSER_TYPE",
                                        if external { "CDP_ADDRESS" } else { "BITE_ID" },
                                    ],
                                    cx,
                                ))
                            })
                            .when(daily, |this| {
                                this.child(self.setting_control("BITE_ID", cx))
                            })
                            .when(daily, |this| {
                                let item = self.setting("KEEP_BROWSER_AFTER_RUN");
                                let FieldControl::Text(input) = &item.control else {
                                    unreachable!("keep-browser setting must store a text value")
                                };
                                let value = input.read(cx).value().trim().to_ascii_lowercase();
                                let input = input.clone();
                                this.child(
                                    h_flex()
                                        .gap_2()
                                        .child(div().text_sm().child(item.label))
                                        .child(
                                            Switch::new("keep-browser")
                                                .small()
                                                .color(theme.primary)
                                                .accessibility_label(item.label)
                                                .checked(matches!(
                                                    value.as_str(),
                                                    "" | "1" | "yes" | "true"
                                                ))
                                                .on_change(cx.listener(
                                                    move |_, checked: &bool, window, cx| {
                                                        input.update(cx, |input, cx| {
                                                            input.set_value(
                                                                checked.to_string(),
                                                                window,
                                                                cx,
                                                            )
                                                        });
                                                        cx.notify();
                                                    },
                                                )),
                                        ),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().font_semibold().child("运行参数"))
                            .when(daily, |this| {
                                this.child(field("报告准备时间", TimeField::new(&self.report), cx))
                                    .child(self.setting_pair(["WORKER_COUNT", "MAX_ATTEMPTS"], cx))
                            })
                            .when(!daily, |this| {
                                this.child(self.setting_control("MAX_ATTEMPTS", cx)).child(
                                    self.setting_pair(
                                        [
                                            "BACKFILL_CDP_SESSION_LIFETIME_HOURS",
                                            "BACKFILL_MAX_CDP_REBUILDS",
                                        ],
                                        cx,
                                    ),
                                )
                            })
                            .child(self.setting_pair(
                                [
                                    "WORKER_HEARTBEAT_SILENCE_SECONDS",
                                    "BUSINESS_HEARTBEAT_SILENCE_SECONDS",
                                ],
                                cx,
                            ))
                            .when(daily && self.period == Period::Day, |this| {
                                this.child(self.setting_control("TARGET_DATE_OFFSET_DAYS", cx))
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_3()
                            .child(div().font_semibold().child("业务平台"))
                            .child(div().grid().grid_cols(2).gap_x_3().gap_y_2().children(
                                self.platforms.choices.iter().enumerate().map(
                                    |(index, platform)| {
                                        Checkbox::new(("platform", index))
                                            .label(platform.name.clone())
                                            .checked(platform.checked)
                                            .on_change(cx.listener(
                                                move |view, checked: &bool, _, cx| {
                                                    view.platforms.choices[index].checked =
                                                        *checked;
                                                    cx.notify();
                                                },
                                            ))
                                    },
                                ),
                            ))
                            .child(field("其他 URL 标识", Input::new(&self.custom_markers), cx))
                            .when(daily, |this| {
                                this.child(self.setting_control("COOKIE_DIR", cx))
                                    .child(self.setting_control("TASK_URL", cx))
                            }),
                    )
                    .overflow_y_scrollbar(),
            )
            .child(
                div()
                    .px_5()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(format!(
                        "{}   /   {}   ·   {}",
                        self.deployment.route.mode.folder(),
                        self.period.label(),
                        self.deployment.engine
                    )),
            )
    }

    fn date_editor(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .children(
                        DATE_LABELS
                            .into_iter()
                            .zip(&self.dates)
                            .map(|(label, date)| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(field(label, date.clone(), cx))
                            }),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new("latest-range")
                        .outline()
                        .small()
                        .label(match self.period {
                            Period::Last7 => "填入上周",
                            Period::Last30 => "填入上月",
                            _ => "最近完整区间",
                        })
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.set_dates(view.period.complete_range(), window, cx);
                            cx.notify();
                        })),
                ),
            )
    }

    fn task_row(
        &self,
        index: usize,
        task: &Task,
        slot: Option<usize>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected = self.chosen().is_some_and(|range| range.contains(&index));
        let (detail, chunk) = match task {
            Task::Daily {
                date,
                target_date_offset_days,
                ..
            } if self.period == Period::Day => (
                date.clone().unwrap_or_else(|| {
                    target_date_offset_days.map_or("使用全局日期".to_owned(), |days| {
                        format!("偏移 {days} 天")
                    })
                }),
                None,
            ),
            Task::Daily { .. } => (self.period.range_text(), None),
            Task::Backfill {
                start,
                end,
                chunk_days,
                ..
            } => (
                format!("{start} 至 {end}"),
                (self.period == Period::Day).then(|| format!("{chunk_days} 天")),
            ),
        };
        let owner = cx.weak_entity();
        let handle = div()
            .id(("handle", index))
            .cursor_grab()
            .text_color(theme.muted_foreground)
            .on_drag(DraggedRow(index, task.card()), move |row, _, _, cx| {
                let owner = owner.clone();
                cx.new(|cx| {
                    cx.on_release(move |_, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            view.task_auto_scroll.stop();
                            cx.notify();
                        });
                    })
                    .detach();
                    row.clone()
                })
            })
            .child("⠿");
        task_columns(
            handle,
            div().font_medium().child(task.card().to_string()),
            detail,
            chunk,
        )
        .id(("task", index))
        .relative()
        .h(px(TASK_ROW_HEIGHT))
        .border_b_1()
        .border_color(theme.table_row_border)
        .when(selected, |row| {
            row.bg(theme.background.blend(theme.primary.opacity(0.14)))
        })
        .when(!selected, |row| row.hover(|row| row.bg(theme.table_hover)))
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            view.select_task(index, event.modifiers().shift, window, cx);
        }))
        .when(
            slot == Some(index)
                || (slot == Some(self.tasks.len()) && index + 1 == self.tasks.len()),
            |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(theme.primary)
                        .when(slot == Some(index), |line| line.top_0())
                        .when(slot != Some(index), |line| line.bottom_0()),
                )
            },
        )
    }
}

fn task_columns(
    handle: impl IntoElement,
    card: impl IntoElement,
    date: impl Into<SharedString>,
    chunk: Option<impl Into<SharedString>>,
) -> Div {
    let has_chunk = chunk.is_some();
    h_flex()
        .w_full()
        .flex_shrink_0()
        .gap_3()
        .px_3()
        .text_sm()
        .text_center()
        .child(div().w(px(14.)).flex_shrink_0().child(handle))
        .child(div().flex_1().min_w(px(60.)).child(card))
        .child(
            div()
                .flex_1()
                .when(has_chunk, |column| column.flex_grow(2.))
                .min_w(px(168.))
                .truncate()
                .child(date.into()),
        )
        .when_some(chunk, |row, chunk| {
            row.child(div().flex_1().min_w(px(74.)).child(chunk.into()))
        })
}

fn field(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label.into()),
        )
        .child(control)
}

impl Render for RouteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let route = self.deployment.route;
        let can_save = !self.active.is_empty() && !self.load_failed;
        let selected = self.chosen();
        let can_update = selected.as_ref().is_some_and(|range| {
            range.start() == range.end()
                || route.mode == Mode::Backfill
                || self.period == Period::Day
        });
        let amount_label = if route.mode == Mode::Daily {
            "偏移天数"
        } else {
            "区块天数"
        };
        let slot = self
            .task_auto_scroll
            .last_drag_position
            .and_then(|position| {
                task_insertion_slot(position, &self.task_scroll, self.tasks.len())
            });
        let periods = h_flex()
            .gap_1()
            .p_1()
            .rounded_md()
            .bg(theme.muted)
            // Avoid a large temporary [Button; 5] on the Windows UI thread.
            .children(Period::ALL.into_iter().map(|period| {
                nav_button(period.label(), self.period == period).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.select_period(period, window, cx);
                    },
                ))
            }));
        let hint = match (route.mode, self.period) {
            (Mode::Daily, Period::Day) => self
                .env
                .get("TARGET_DATE")
                .filter(|d| !d.is_empty())
                .map(|d| format!("全局指定日期 {d} · 单项指定日期优先"))
                .unwrap_or_else(|| "按卡片设置日期偏移，0 为今天，1 为昨天".into()),
            (Mode::Daily, Period::Week | Period::Month) => format!(
                "上个完整自然{}   {}",
                self.period.label(),
                self.period.range_text()
            ),
            (Mode::Daily, _) => format!(
                "{}   ·   由平台向前计算{}",
                self.period.range_text(),
                self.period.label()
            ),
            (Mode::Backfill, Period::Day) => "按区块天数切分，包含起止日期".into(),
            (Mode::Backfill, Period::Week | Period::Month) => format!(
                "仅采区间内已结束的完整自然{}，最近优先",
                self.period.label()
            ),
            (Mode::Backfill, Period::Last7 | Period::Last30) => format!(
                "含首尾，每张卡每天一个任务，最近优先。平台按当天向前计算{}。",
                self.period.label()
            ),
        };
        let editor = v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .gap_3()
            .p_5()
            .child(
                h_flex()
                    .justify_between()
                    .child(div().text_sm().font_medium().child("日期维度"))
                    .child(periods),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            )
            .child(
                h_flex()
                    .border_t_1()
                    .border_color(theme.border)
                    .pt_3()
                    .justify_between()
                    .child(div().text_base().font_semibold().child("任务清单"))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        match &selected {
                            Some(range) => {
                                format!("已选 {} / {}", range.clone().count(), self.tasks.len())
                            }
                            None if route.mode == Mode::Backfill
                                && matches!(self.period, Period::Last7 | Period::Last30) =>
                            {
                                format!("{} 条配置", self.tasks.len())
                            }
                            None => format!("{} 条任务", self.tasks.len()),
                        },
                    )),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_end()
                    .child(div().flex_1().min_w_0().child(field(
                        "卡片 ID",
                        NumberField {
                            input: self.card.clone(),
                            label: "卡片 ID",
                            bounds: (1., route.mode.max_card_id().into()),
                        },
                        cx,
                    )))
                    .when(self.period == Period::Day, |this| {
                        this.child(div().flex_1().min_w_0().child(field(
                            amount_label,
                            NumberField {
                                input: self.amount.clone(),
                                label: amount_label,
                                bounds: if route.mode == Mode::Daily {
                                    (0., 365.)
                                } else {
                                    (1., 366.)
                                },
                            },
                            cx,
                        )))
                    }),
            )
            .when(route.mode == Mode::Backfill, |this| {
                this.child(self.date_editor(cx))
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("add")
                            .custom(tinted_button(cx))
                            .small()
                            .icon(IconName::Plus)
                            .label("添加任务")
                            .on_click(cx.listener(|view, _, _, cx| {
                                let result = view.edit_tasks(false, cx);
                                view.failed = result.is_err();
                                view.message = result
                                    .err()
                                    .unwrap_or_else(|| "已添加任务 · 待保存".to_owned());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("update")
                            .outline()
                            .small()
                            .label("更新选中")
                            .disabled(!can_update)
                            .on_click(cx.listener(|view, _, _, cx| {
                                let result = view.edit_tasks(true, cx);
                                view.failed = result.is_err();
                                view.message = result
                                    .err()
                                    .unwrap_or_else(|| "已更新任务 · 待保存".to_owned());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("delete")
                            .outline()
                            .small()
                            .icon(IconName::Trash)
                            .label("删除选中")
                            .disabled(selected.is_none())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.delete_tasks();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("undo")
                            .ghost()
                            .small()
                            .label("撤销删除")
                            .disabled(self.deleted.is_none())
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(tasks) = view.deleted.take() {
                                    view.tasks = tasks;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .rounded_lg()
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        task_columns(
                            Empty,
                            div().child("卡片 ID"),
                            if route.mode == Mode::Daily {
                                "采集日期"
                            } else {
                                "补采区间"
                            },
                            (route.mode == Mode::Backfill && self.period == Period::Day)
                                .then_some("区块天数"),
                        )
                        .h(px(30.))
                        .bg(theme.table_head)
                        .border_b_1()
                        .border_color(theme.border)
                        .font_medium()
                        .text_color(theme.table_head_foreground),
                    )
                    .child(
                        v_flex()
                            .id("task-list")
                            .track_scroll(&self.task_scroll)
                            .on_drag_move(cx.listener(
                                |view, event: &DragMoveEvent<DraggedRow>, _, cx| {
                                    let position = event.event.position;
                                    view.task_auto_scroll.last_drag_position = Some(position);
                                    let delta = task_scroll_step(position, event.bounds);
                                    view.task_auto_scroll.set(delta, cx, Self::scroll_tasks);
                                    cx.notify();
                                },
                            ))
                            .on_drop(cx.listener(|view, row: &DraggedRow, window, cx| {
                                if let Some(slot) = task_insertion_slot(
                                    window.mouse_position(),
                                    &view.task_scroll,
                                    view.tasks.len(),
                                ) {
                                    view.move_task(row.0, slot, window, cx);
                                }
                            }))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(self.tasks.is_empty(), |this| {
                                this.child(
                                    div()
                                        .p_4()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child("填写上方的卡片 ID 后添加任务。"),
                                )
                            })
                            .children(
                                self.tasks
                                    .iter()
                                    .enumerate()
                                    .map(|(index, task)| self.task_row(index, task, slot, cx)),
                            ),
                    ),
            )
            .when(!self.tasks.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("拖动排序 · 边缘自动滚动 · Shift + 点击连续选中"),
                )
            });

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("workspace")
                        .with_state(&self.split)
                        .child(
                            resizable_panel()
                                .size(px(400.))
                                .size_range(px(330.)..px(490.))
                                .child(self.customer_panel(cx)),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(490.)..Pixels::MAX)
                                .child(editor),
                        ),
                ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .px_6()
                    .py_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .min_w_0()
                            .flex_1()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .id("launcher-status")
                                    .text_color(if self.failed || self.load_failed {
                                        theme.danger
                                    } else {
                                        theme.foreground
                                    })
                                    .text_sm()
                                    .truncate()
                                    .child(self.message.clone())
                                    .tooltip({
                                        let message = self.message.clone();
                                        move |window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                message.clone(),
                                            )
                                            .build(window, cx)
                                        }
                                    }),
                            )
                            .child(
                                Button::new("config-paths")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Folder)
                                    .tooltip("查看配置路径")
                                    .accessibility_label("查看配置路径")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.show_config_paths(window, cx)
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Button::new("preview")
                                    .outline()
                                    .icon(IconName::FileText)
                                    .label("预览 / 编辑 .env")
                                    .disabled(!can_save)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.preview_env(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("save")
                                    .when(cfg!(windows), |button| button.outline())
                                    .when(!cfg!(windows), |button| button.primary())
                                    .icon(IconName::Save)
                                    .label("保存配置")
                                    .disabled(!can_save)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.save(false, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("start")
                                    .when(cfg!(windows), |button| button.primary())
                                    .when(!cfg!(windows), |button| {
                                        button.outline().tooltip("采集引擎仅支持 Windows")
                                    })
                                    .icon(IconName::Play)
                                    .label("保存并启动")
                                    .disabled(!cfg!(windows) || !can_save)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.save(true, window, cx);
                                    })),
                            ),
                    ),
            )
    }
}
