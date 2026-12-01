//! Reading plans on the desktop: a screen of the plans you follow and the
//! ones you could start, one plan's days, the start sheet, and following a
//! day's reading in the reader.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use oma_bible_core::bible::canon;
use oma_bible_core::plans::{self, ActivePlan, Date, Plan, PlanReading, Progress, reading_label};

use crate::app::{
    FocusPane, OmaBibleApp, Overlay, Screen, overlay_shell, sheet_footer, sheet_header, text_button,
};

/// A row of the plans screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanRow {
    /// A plan you follow, by id.
    Active(u64),
    /// A built-in plan you could start, by index into `plans::builtin()`.
    Start(usize),
}

/// What a second press of the same key will do on a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanArm {
    Restart(u64),
    Stop(u64),
}

/// The start sheet: which plan, and the date of its day 1.
pub struct PlanStart {
    pub plan: String,
    pub date: Date,
}

/// The reader's place in a followed reading, so reaching the end of the
/// page is only counted after the page was seen above its end.
#[derive(Default)]
pub struct PlanScrollWatch {
    chapter: Option<(usize, usize)>,
    seen_above_end: bool,
}

impl OmaBibleApp {
    fn save_plans(&mut self) {
        if let Err(error) = self.plans.save() {
            self.status = format!("Could not save reading plans: {error}").into();
        }
    }

    /// Plans you follow first, then the ones you could start.
    pub fn plan_rows(&self) -> Vec<PlanRow> {
        let mut rows: Vec<PlanRow> = self
            .plans
            .items()
            .iter()
            .filter(|plan| plan.built_in().is_some())
            .map(|plan| PlanRow::Active(plan.id))
            .collect();
        rows.extend(
            plans::builtin()
                .iter()
                .enumerate()
                .filter(|(_, plan)| self.plans.following(&plan.id).is_none())
                .map(|(index, _)| PlanRow::Start(index)),
        );
        rows
    }

    /// The name of a book in the open translation, else its English name.
    pub fn plan_book_name(&self, id: &str) -> String {
        self.translation()
            .and_then(|translation| {
                let index = translation.book_index_by_id(id)?;
                Some(translation.books[index].name.clone())
            })
            .unwrap_or_else(|| canon::english_name(id).to_string())
    }

    pub fn plan_day_label(&self, plan: &Plan, day: u32) -> String {
        plan.day(day)
            .map(|segments| reading_label(segments, |id| self.plan_book_name(id)))
            .unwrap_or_default()
    }

    pub fn open_plans(&mut self, cx: &mut Context<Self>) {
        self.overlay = Overlay::None;
        if !matches!(self.screen, Screen::Plans | Screen::Plan) {
            self.plans_return = self.screen;
        }
        self.plan_armed = None;
        self.plan_open = None;
        let count = self.plan_rows().len();
        self.plans_selected = self.plans_selected.min(count.saturating_sub(1));
        self.screen = Screen::Plans;
        self.screen_scroll.scroll_to_item(self.plans_selected);
        cx.notify();
    }

    pub fn close_plans(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Plan {
            self.open_plans(cx);
        } else {
            self.screen = self.plans_return;
            cx.notify();
        }
    }

    pub fn activate_plan_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.plans_selected = index;
        match self.plan_rows().get(index).copied() {
            Some(PlanRow::Active(id)) => self.open_plan(id, cx),
            Some(PlanRow::Start(index)) => {
                if let Some(plan) = plans::builtin().get(index) {
                    self.plan_start = Some(PlanStart {
                        plan: plan.id.clone(),
                        date: Date::today(),
                    });
                    self.overlay = Overlay::PlanStart;
                }
            }
            None => {}
        }
        cx.notify();
    }

    pub fn shift_plan_start(&mut self, days: i32, cx: &mut Context<Self>) {
        if let Some(start) = self.plan_start.as_mut() {
            start.date = if days == 0 {
                Date::today()
            } else {
                start.date.add_days(days)
            };
        }
        cx.notify();
    }

    pub fn confirm_plan_start(&mut self, cx: &mut Context<Self>) {
        let Some(start) = self.plan_start.take() else {
            return;
        };
        self.overlay = Overlay::None;
        let id = self.plans.start(&start.plan, start.date);
        self.save_plans();
        let title = self
            .plans
            .get(id)
            .map(ActivePlan::title)
            .unwrap_or_default();
        self.open_plan(id, cx);
        self.status = if start.date > Date::today() {
            format!("“{title}” starts on {}", start.date.label())
        } else {
            format!("Started “{title}” · Enter reads the selected day")
        }
        .into();
        cx.notify();
    }

    /// One plan's days, on the first day left (or today's).
    pub fn open_plan(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some((length, progress)) = self.plans.get(id).and_then(|active| {
            let plan = active.built_in()?;
            Some((
                plan.len() as u32,
                active.progress(plan.len() as u32, Date::today()),
            ))
        }) else {
            return;
        };
        let day = progress.next.or(progress.today).unwrap_or(1).min(length);
        self.plan_open = Some(id);
        self.plan_day_selected = (day as usize).saturating_sub(1);
        self.plan_armed = None;
        self.screen = Screen::Plan;
        self.screen_scroll.scroll_to_item(self.plan_day_selected);
        cx.notify();
    }

    pub fn open_plan_info(&self) -> Option<(&ActivePlan, &'static Plan)> {
        let active = self.plans.get(self.plan_open?)?;
        Some((active, active.built_in()?))
    }

    pub fn plan_day_count(&self) -> usize {
        self.open_plan_info().map_or(0, |(_, plan)| plan.len())
    }

    /// ` · 3 days behind` or ` · 12% · on track`, for messages.
    fn plan_summary_suffix(&self, id: u64) -> String {
        let Some((active, plan)) = self
            .plans
            .get(id)
            .and_then(|active| Some((active, active.built_in()?)))
        else {
            return String::new();
        };
        let progress = active.progress(plan.len() as u32, Date::today());
        if progress.finished {
            String::from(" · plan finished!")
        } else if progress.behind > 0 {
            format!(" · {} behind", days(progress.behind))
        } else {
            format!(" · {}% · on track", progress.percent)
        }
    }

    pub fn toggle_plan_day(&mut self, id: u64, day: u32, cx: &mut Context<Self>) {
        let done = self.plans.toggle(id, day, Date::today());
        self.save_plans();
        self.status = if done {
            format!("Day {day} done{}", self.plan_summary_suffix(id))
        } else {
            format!("Day {day} marked unread")
        }
        .into();
        cx.notify();
    }

    pub fn toggle_plan_pause(&mut self, id: u64, cx: &mut Context<Self>) {
        let today = Date::today();
        let paused = self.plans.get(id).is_some_and(|plan| plan.paused.is_some());
        self.status = if paused {
            self.plans.resume(id, today);
            "Resumed · the schedule moved on with you"
        } else {
            self.plans.pause(id, today);
            "Paused · no days fall behind until you resume (p)"
        }
        .into();
        self.save_plans();
        cx.notify();
    }

    /// Restart and stop ask first: the first press arms, a second confirms.
    pub fn arm_plan(&mut self, arm: PlanArm, cx: &mut Context<Self>) {
        let today = Date::today();
        if self.plan_armed != Some(arm) {
            self.plan_armed = Some(arm);
            self.status = match arm {
                PlanArm::Restart(_) => "Restart from day 1 and clear progress? Press again",
                PlanArm::Stop(_) => "Stop this plan and forget its progress? Press again",
            }
            .into();
            cx.notify();
            return;
        }
        self.plan_armed = None;
        match arm {
            PlanArm::Restart(id) => {
                self.plans.restart(id, today);
                self.save_plans();
                self.plan_day_selected = 0;
                self.screen_scroll.scroll_to_item(0);
                self.status = "Restarted from day 1 today".into();
            }
            PlanArm::Stop(id) => {
                let title = self
                    .plans
                    .get(id)
                    .map(ActivePlan::title)
                    .unwrap_or_default();
                self.plans.stop(id);
                self.save_plans();
                if self.plan_reading.as_ref().is_some_and(|r| r.plan_id == id) {
                    self.plan_reading = None;
                }
                self.open_plans(cx);
                self.status = format!("Stopped “{title}”").into();
            }
        }
        cx.notify();
    }

    /// Keys of the plans screens. Returns `true` when the key was used.
    pub fn handle_plans_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let armed = self.plan_armed.take();
        if self.screen == Screen::Plans {
            if key == "enter" {
                self.activate_plan_row(self.plans_selected, cx);
                return true;
            }
            if matches!(key, "escape" | "q") {
                self.close_plans(cx);
                return true;
            }
            return false;
        }
        let Some(id) = self.plan_open else {
            return false;
        };
        let day = self.plan_day_selected as u32 + 1;
        match key {
            "escape" | "q" => self.close_plans(cx),
            "enter" => self.read_plan_day(id, day, cx),
            "space" | " " | "x" if !shift => {
                self.toggle_plan_day(id, day, cx);
                if self.plans.get(id).is_some_and(|plan| plan.is_done(day))
                    && self.plan_day_selected + 1 < self.plan_day_count()
                {
                    self.plan_day_selected += 1;
                    self.screen_scroll.scroll_to_item(self.plan_day_selected);
                }
            }
            "p" if !shift => self.toggle_plan_pause(id, cx),
            "t" if !shift => {
                let today = self.open_plan_info().and_then(|(active, plan)| {
                    active.progress(plan.len() as u32, Date::today()).today
                });
                if let Some(day) = today {
                    self.plan_day_selected = day as usize - 1;
                    self.screen_scroll.scroll_to_item(self.plan_day_selected);
                    cx.notify();
                }
            }
            "r" | "R" if shift || key == "R" => {
                self.plan_armed = armed;
                self.arm_plan(PlanArm::Restart(id), cx);
            }
            "x" | "X" | "delete" if shift || key != "x" => {
                self.plan_armed = armed;
                self.arm_plan(PlanArm::Stop(id), cx);
            }
            _ => return false,
        }
        true
    }

    /// Opens a day's first chapter in the reader and follows the reading.
    pub fn read_plan_day(&mut self, id: u64, day: u32, cx: &mut Context<Self>) {
        let Some(segments) = self
            .plans
            .get(id)
            .and_then(ActivePlan::built_in)
            .and_then(|plan| plan.day(day))
        else {
            return;
        };
        let reading = PlanReading::new(id, day, segments);
        let Some((book, chapter)) = reading.first().map(|(b, c)| (b.to_string(), c)) else {
            return;
        };
        if !self.go_to_plan_chapter(&book, chapter) {
            self.status = format!(
                "{} {chapter} is not in this translation",
                self.plan_book_name(&book)
            )
            .into();
            cx.notify();
            return;
        }
        let label = self
            .plans
            .get(id)
            .and_then(ActivePlan::built_in)
            .map(|plan| self.plan_day_label(plan, day))
            .unwrap_or_default();
        self.plan_reading = Some(reading);
        self.plan_scroll_watch = PlanScrollWatch::default();
        self.overlay = Overlay::None;
        self.screen = Screen::Reader;
        self.status =
            format!("Day {day}: {label} · read to the end of each chapter to mark it done").into();
        cx.notify();
    }

    /// Opens a chapter of the current translation by book code.
    fn go_to_plan_chapter(&mut self, book: &str, chapter: u32) -> bool {
        let Some((book_index, chapter_index)) = self.translation().and_then(|translation| {
            translation.passage_indices(Some(book), canon::english_name(book), chapter)
        }) else {
            return false;
        };
        self.book_index = book_index;
        self.chapter_index = chapter_index;
        self.verse_index = 0;
        self.focus = FocusPane::Verses;
        self.clear_search();
        self.clear_visual();
        self.save_position();
        self.reading_scroll.scroll_to_item(0);
        true
    }

    /// The open chapter as `(book code, chapter number)`.
    fn current_chapter_code(&self) -> Option<(String, u32)> {
        let translation = self.translation()?;
        let id = translation.book_id(self.book_index)?;
        Some((id, self.chapter()?.number))
    }

    /// The open chapter was read to its end: note it on the followed
    /// reading and mark the day done once every chapter is read.
    fn finish_plan_chapter(&mut self) {
        let Some((book, chapter)) = self.current_chapter_code() else {
            return;
        };
        let Some(reading) = self.plan_reading.as_mut() else {
            return;
        };
        if !reading.finish_chapter(&book, chapter) {
            return;
        }
        let (id, day) = (reading.plan_id, reading.day);
        self.plan_reading = None;
        if self.plans.mark(id, day, Date::today()) {
            self.save_plans();
            self.status = format!("Day {day} done{}", self.plan_summary_suffix(id)).into();
        }
    }

    /// Called on every render of the reader: the last verse selected, or
    /// the page scrolled to its end after being seen above it, finishes the
    /// chapter.
    pub fn track_plan_reading(&mut self) {
        if self.plan_reading.is_none() || self.screen != Screen::Reader {
            return;
        }
        let place = (self.book_index, self.chapter_index);
        if self.plan_scroll_watch.chapter != Some(place) {
            // A new chapter: its scroll position settles on the next frame.
            self.plan_scroll_watch = PlanScrollWatch {
                chapter: Some(place),
                seen_above_end: false,
            };
            return;
        }
        let last = self.chapter().map_or(0, |chapter| chapter.verse_count());
        let selected_last = last > 0 && self.verse_index + 1 >= last;
        let max = self.reading_scroll.max_offset().y;
        let at_end = max > px(0.) && -self.reading_scroll.offset().y >= max - px(2.);
        if max > px(0.) && !at_end {
            self.plan_scroll_watch.seen_above_end = true;
        }
        if selected_last || (at_end && self.plan_scroll_watch.seen_above_end) {
            self.finish_plan_chapter();
        }
    }

    /// The next chapter while following a reading: finish this one, then go
    /// to the reading's next chapter even when it is in another book.
    /// Returns `false` when the plain next chapter should open instead.
    pub fn next_plan_chapter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((book, chapter)) = self.current_chapter_code() else {
            return false;
        };
        let next = match &self.plan_reading {
            Some(reading) if reading.contains(&book, chapter) => reading
                .after(&book, chapter)
                .map(|(book, chapter)| (book.to_string(), chapter)),
            _ => return false,
        };
        self.finish_plan_chapter();
        let moved = next.is_some_and(|(book, chapter)| self.go_to_plan_chapter(&book, chapter));
        if moved {
            cx.notify();
        }
        moved
    }

    /// `Day 12 · Genesis 34–36 · 1/3 read` while a reading is followed.
    pub fn plan_reading_label(&self) -> Option<String> {
        let reading = self.plan_reading.as_ref()?;
        let plan = self.plans.get(reading.plan_id)?.built_in()?;
        let (read, total) = reading.count();
        Some(format!(
            "Day {} · {} · {read}/{total} read",
            reading.day,
            self.plan_day_label(plan, reading.day)
        ))
    }
}

pub fn days(count: u32) -> String {
    match count {
        1 => String::from("1 day"),
        count => format!("{count} days"),
    }
}

/// `Day 12 of 365 · 2 days behind · 4-day streak · paused`.
pub fn status_line(progress: &Progress) -> String {
    let mut parts = Vec::new();
    if progress.finished {
        parts.push(String::from("Finished"));
    } else if progress.starts_in > 0 {
        parts.push(format!("Starts in {}", days(progress.starts_in)));
    } else if let Some(day) = progress.today {
        parts.push(format!("Day {day} of {}", progress.length));
    } else {
        parts.push(format!("Past day {}", progress.length));
    }
    if progress.behind > 0 {
        parts.push(format!("{} behind", days(progress.behind)));
    }
    if progress.streak > 0 {
        parts.push(format!("{}-day streak", progress.streak));
    }
    if progress.paused {
        parts.push(String::from("paused"));
    }
    parts.join(" · ")
}

/// A thin track with the done part in the accent colour.
fn progress_bar(percent: u32, cx: &App) -> Div {
    let fraction = (percent as f32 / 100.).clamp(0., 1.);
    div()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(cx.theme().muted)
        .child(
            div()
                .h_full()
                .w(relative(fraction))
                .rounded_full()
                .bg(cx.theme().accent),
        )
}

fn section_label(text: &'static str, cx: &App) -> Div {
    div()
        .pt(px(10.))
        .pb(px(6.))
        .px(px(4.))
        .text_size(px(11.))
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// The back button, title and hint line shared by both plan screens.
fn screen_header(
    title: String,
    subtitle: String,
    cx: &mut Context<OmaBibleApp>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id("plans-back")
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .cursor_pointer()
                .text_color(cx.theme().muted_foreground)
                .hover(|style| {
                    style
                        .bg(cx.theme().selection)
                        .text_color(cx.theme().foreground)
                })
                .on_click(cx.listener(|this, _, _, cx| this.close_plans(cx)))
                .child(Icon::new(IconName::ArrowLeft).size(px(18.))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(div().text_size(px(22.)).truncate().child(title))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .child("Esc"),
        )
}

fn screen_column(header: impl IntoElement, body: impl IntoElement) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .child(
            v_flex()
                .w_full()
                .max_w(px(860.))
                .flex_1()
                .min_h_0()
                .px(px(32.))
                .pt(px(30.))
                .pb(px(12.))
                .gap(px(18.))
                .child(header)
                .child(body),
        )
        .into_any_element()
}

pub fn render_screen(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    if app.screen == Screen::Plan {
        render_plan(app, cx)
    } else {
        render_plans(app, cx)
    }
}

fn render_plans(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let today = Date::today();
    let rows = app.plan_rows();
    let first_start = rows.iter().position(|row| matches!(row, PlanRow::Start(_)));
    let following = first_start.unwrap_or(rows.len());

    let list = v_flex()
        .id("plans-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&app.screen_scroll)
        .gap(px(4.))
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            let selected = index == app.plans_selected;
            let label = if index == 0 && following > 0 {
                Some(section_label("FOLLOWING", cx))
            } else if Some(index) == first_start {
                Some(section_label("START A PLAN", cx))
            } else {
                None
            };
            let body = match row {
                PlanRow::Active(id) => active_card(app, id, today, selected, cx),
                PlanRow::Start(plan) => start_row(plan, selected, cx),
            };
            let row = div()
                .id(SharedString::from(format!("plan-row-{index}")))
                .w_full()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.activate_plan_row(index, cx)))
                .child(body);
            v_flex().w_full().children(label).child(row)
        }));

    let subtitle = if following == 0 {
        "Pick a plan to read through Scripture a day at a time. j/k move · Enter start · Esc back"
    } else {
        "Today's reading and your progress. j/k move · Enter open or start · Esc back"
    };
    screen_column(
        screen_header("Reading plans".into(), subtitle.into(), cx),
        list,
    )
}

fn active_card(
    app: &OmaBibleApp,
    id: u64,
    today: Date,
    selected: bool,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let Some((active, plan)) = app
        .plans
        .get(id)
        .and_then(|active| Some((active, active.built_in()?)))
    else {
        return div().into_any_element();
    };
    let progress = active.progress(plan.len() as u32, today);
    let up_next = progress
        .next
        .map(|day| {
            let when = if Some(day) == progress.today {
                "Today"
            } else if progress.today.is_some_and(|today| day < today) || progress.today.is_none() {
                "Catch up"
            } else {
                "Up next"
            };
            format!("{when} · Day {day} · {}", app.plan_day_label(plan, day))
        })
        .unwrap_or_else(|| "Every day read. Well done.".to_string());
    let behind = progress.behind > 0;
    v_flex()
        .w_full()
        .gap(px(10.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(if selected {
            cx.theme().selection
        } else {
            cx.theme().popover
        })
        .hover(|style| style.bg(cx.theme().selection))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(10.))
                .child(
                    Icon::new(IconName::CalendarDays)
                        .size(px(16.))
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(15.))
                        .child(plan.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{}%", progress.percent)),
                ),
        )
        .child(progress_bar(progress.percent, cx))
        .child(
            h_flex()
                .w_full()
                .gap(px(10.))
                .text_size(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(cx.theme().foreground)
                        .child(up_next),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(if behind {
                            cx.theme().accent
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(status_line(&progress)),
                ),
        )
        .into_any_element()
}

fn start_row(index: usize, selected: bool, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let plan = &plans::builtin()[index];
    h_flex()
        .w_full()
        .items_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(10.))
        .when(selected, |row| row.bg(cx.theme().selection))
        .hover(|style| style.bg(cx.theme().muted))
        .child(
            Icon::new(IconName::Plus)
                .size(px(14.))
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(div().text_size(px(14.)).child(plan.title.clone()))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(plan.summary.clone()),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .child(format!("{} days", plan.len())),
        )
        .into_any_element()
}

fn render_plan(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some((active, plan)) = app.open_plan_info() else {
        return render_plans(app, cx);
    };
    let id = active.id;
    let today = Date::today();
    let progress = active.progress(plan.len() as u32, today);
    let paused = progress.paused;

    let summary = format!(
        "{}% · {} of {} days read · started {}",
        progress.percent,
        progress.done,
        plan.len(),
        active.start.label()
    );
    let catch_up = (progress.behind > 0).then(|| {
        let first = progress.next.unwrap_or(1);
        format!(
            "{} behind · catch up from Day {first}: {}",
            days(progress.behind),
            app.plan_day_label(plan, first)
        )
    });

    let actions = h_flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .flex_wrap()
        .child(text_button(
            "plan-read",
            IconName::BookOpen,
            "Read next",
            true,
            cx,
            move |this, _, cx| {
                let next = this.plans.get(id).and_then(|active| {
                    let plan = active.built_in()?;
                    active.progress(plan.len() as u32, Date::today()).next
                });
                if let Some(day) = next {
                    this.read_plan_day(id, day, cx);
                }
            },
        ))
        .child(text_button(
            "plan-pause",
            if paused {
                IconName::Play
            } else {
                IconName::Pause
            },
            if paused { "Resume" } else { "Pause" },
            false,
            cx,
            move |this, _, cx| this.toggle_plan_pause(id, cx),
        ))
        .child(text_button(
            "plan-restart",
            IconName::RotateCcw,
            if app.plan_armed == Some(PlanArm::Restart(id)) {
                "Restart?"
            } else {
                "Restart"
            },
            false,
            cx,
            move |this, _, cx| this.arm_plan(PlanArm::Restart(id), cx),
        ))
        .child(text_button(
            "plan-stop",
            IconName::X,
            if app.plan_armed == Some(PlanArm::Stop(id)) {
                "Stop?"
            } else {
                "Stop"
            },
            false,
            cx,
            move |this, _, cx| this.arm_plan(PlanArm::Stop(id), cx),
        ));

    let overview = v_flex()
        .w_full()
        .gap(px(10.))
        .child(progress_bar(progress.percent, cx))
        .child(
            div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(summary),
        )
        .children(catch_up.map(|text| {
            div()
                .text_size(px(12.))
                .text_color(cx.theme().accent)
                .child(text)
        }))
        .child(actions);

    let days_list = v_flex()
        .id("plan-days")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&app.screen_scroll)
        .gap(px(2.))
        .children((1..=plan.len() as u32).map(|day| {
            let done = active.is_done(day);
            let is_today = progress.today == Some(day);
            let late = !done
                && match progress.today {
                    Some(today) => day < today,
                    None => progress.starts_in == 0,
                };
            let selected = day as usize == app.plan_day_selected + 1;
            let date = active.date_of(day).label();
            let date = date
                .rsplit_once(' ')
                .map_or(date.clone(), |(day_month, _)| day_month.to_string());
            h_flex()
                .id(SharedString::from(format!("plan-day-{day}")))
                .w_full()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .cursor_pointer()
                .when(selected, |row| row.bg(cx.theme().selection))
                .hover(|style| style.bg(cx.theme().muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.plan_day_selected = day as usize - 1;
                    this.read_plan_day(id, day, cx);
                }))
                .child(
                    div()
                        .id(SharedString::from(format!("plan-check-{day}")))
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .hover(|style| style.bg(cx.theme().border))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.plan_day_selected = day as usize - 1;
                            this.toggle_plan_day(id, day, cx);
                        }))
                        .child(
                            Icon::new(if done {
                                IconName::CircleCheck
                            } else {
                                IconName::Circle
                            })
                            .size(px(16.))
                            .text_color(if done {
                                cx.theme().accent
                            } else {
                                cx.theme().muted_foreground
                            }),
                        ),
                )
                .child(
                    div()
                        .w(px(56.))
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Day {day}")),
                )
                .child(
                    div()
                        .w(px(52.))
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(date),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .text_color(if done {
                            cx.theme().muted_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .child(app.plan_day_label(plan, day)),
                )
                .when(is_today, |row| {
                    row.child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(cx.theme().muted)
                            .text_size(px(11.))
                            .text_color(cx.theme().accent)
                            .child("Today"),
                    )
                })
                .when(late && !is_today, |row| {
                    row.child(
                        div()
                            .text_size(px(11.))
                            .text_color(cx.theme().accent)
                            .child("behind"),
                    )
                })
        }));

    let subtitle = format!(
        "{} · Enter read · Space done · t today · p pause · R restart · X stop",
        status_line(&progress)
    );
    screen_column(
        screen_header(plan.title.clone(), subtitle, cx),
        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(14.))
            .child(overview)
            .child(days_list),
    )
}

/// The sheet that starts a plan: its summary and the date of day 1.
pub fn render_plan_start(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some((plan, date)) = app
        .plan_start
        .as_ref()
        .and_then(|start| Some((plans::find(&start.plan)?, start.date)))
    else {
        return overlay_shell(cx, 520., div());
    };
    let today = Date::today();
    let when = match date.days_since(today) {
        0 => String::from("Today"),
        1 => String::from("Tomorrow"),
        -1 => String::from("Yesterday"),
        n if n > 0 => format!("In {}", days(n as u32)),
        n => format!("{} ago", days((-n) as u32)),
    };
    let ends = date.add_days(plan.len() as i32 - 1).label();
    let step = |id: &'static str, icon: IconName, delta: i32, cx: &mut Context<OmaBibleApp>| {
        div()
            .id(id)
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(cx.theme().muted_foreground)
            .hover(|style| style.bg(cx.theme().muted).text_color(cx.theme().foreground))
            .on_click(cx.listener(move |this, _, _, cx| this.shift_plan_start(delta, cx)))
            .child(Icon::new(icon).size(px(16.)))
    };
    let body = v_flex()
        .w_full()
        .px(px(24.))
        .pb(px(18.))
        .gap(px(14.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} {} days · {} chapters.",
                    plan.summary,
                    plan.len(),
                    plan.chapter_count()
                )),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .bg(cx.theme().muted)
                .child(
                    Icon::new(IconName::CalendarDays)
                        .size(px(16.))
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .child(format!("Day 1 · {}", date.label())),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{when} · last day {ends}")),
                        ),
                )
                .child(step("plan-start-earlier", IconName::ChevronLeft, -1, cx))
                .child(step("plan-start-today", IconName::CalendarCheck, 0, cx))
                .child(step("plan-start-later", IconName::ChevronRight, 1, cx)),
        );
    let card = v_flex()
        .w_full()
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(sheet_header(
            "START A PLAN",
            plan.title.clone(),
            String::new(),
            cx,
        ))
        .child(body)
        .child(sheet_footer(
            "h/l day earlier or later · t today · Enter start · Esc cancel",
            text_button(
                "plan-start-confirm",
                IconName::Play,
                "Start plan",
                true,
                cx,
                |this, _, cx| this.confirm_plan_start(cx),
            ),
            cx,
        ));
    overlay_shell(cx, 520., card)
}
