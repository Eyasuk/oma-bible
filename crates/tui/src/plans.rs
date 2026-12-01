//! Reading plans in the terminal: the plans screen, one plan's days, and
//! following a day's reading in the reader.

use crossterm::event::{KeyCode, KeyEvent};
use oma_bible_core::bible::canon;
use oma_bible_core::plans::{self, ActivePlan, Date, Plan, PlanReading, reading_label};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{ListItem, Paragraph},
};

use crate::app::{App, Focus, InputKind, Screen};
use crate::render::{color, render_list};

/// A row of the plans screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlanRow {
    /// A plan you follow, by id.
    Active(u64),
    /// A built-in plan you could start, by index into `plans::builtin()`.
    Start(usize),
}

/// What a second press of the same key will do on the plan screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlanArm {
    Restart(u64),
    Stop(u64),
}

impl App {
    pub(crate) fn today(&self) -> Date {
        self.today_override.unwrap_or_else(Date::today)
    }

    fn save_plans(&mut self) {
        // Tests must never overwrite the reader's own plans file.
        if cfg!(test) {
            return;
        }
        if let Err(error) = self.plans.save() {
            self.message = Some(format!("Could not save reading plans: {error}"));
        }
    }

    /// Plans you follow first, then the ones you could start.
    pub(crate) fn plan_rows(&self) -> Vec<PlanRow> {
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
    pub(crate) fn book_name(&self, id: &str) -> String {
        self.translation()
            .and_then(|translation| {
                let index = translation.book_index_by_id(id)?;
                Some(translation.books[index].name.clone())
            })
            .unwrap_or_else(|| canon::english_name(id).to_string())
    }

    pub(crate) fn day_label(&self, plan: &Plan, day: u32) -> String {
        plan.day(day)
            .map(|segments| reading_label(segments, |id| self.book_name(id)))
            .unwrap_or_default()
    }

    pub(crate) fn open_plans(&mut self, from: Screen) {
        if self.screen != Screen::Plan {
            self.plans_return = from;
        }
        self.plan_armed = None;
        let count = self.plan_rows().len();
        self.plans_selected = self.plans_selected.min(count.saturating_sub(1));
        self.screen = Screen::Plans;
    }

    pub(crate) fn activate_plan_row(&mut self) {
        match self.plan_rows().get(self.plans_selected).copied() {
            Some(PlanRow::Active(id)) => self.open_plan(id),
            Some(PlanRow::Start(index)) => {
                let Some(plan) = plans::builtin().get(index) else {
                    return;
                };
                self.plan_start_pick = Some(plan.id.clone());
                let today = self.today().to_string();
                self.open_input(
                    InputKind::PlanStart,
                    format!("Start “{}” on (YYYY-MM-DD, today, tomorrow)", plan.title),
                    today,
                );
            }
            None => {}
        }
    }

    /// `today`, `tomorrow`, `yesterday` or `YYYY-MM-DD`.
    pub(crate) fn parse_start(&self, text: &str) -> Option<Date> {
        let today = self.today();
        match text.trim().to_lowercase().as_str() {
            "" | "today" => Some(today),
            "tomorrow" => Some(today.add_days(1)),
            "yesterday" => Some(today.add_days(-1)),
            other => Date::parse(other),
        }
    }

    pub(crate) fn commit_plan_start(&mut self, value: &str) {
        let Some(plan_id) = self.plan_start_pick.take() else {
            return;
        };
        let Some(start) = self.parse_start(value) else {
            self.message = Some(format!("“{}” is not a date like 2026-11-28", value.trim()));
            return;
        };
        let id = self.plans.start(&plan_id, start);
        self.save_plans();
        let title = self
            .plans
            .get(id)
            .map(ActivePlan::title)
            .unwrap_or_default();
        self.open_plan(id);
        self.message = Some(if start > self.today() {
            format!("“{title}” starts on {}", start.label())
        } else {
            format!("Started “{title}” · Enter opens a day's reading")
        });
    }

    /// One plan's days, on today's day (or the first one left).
    pub(crate) fn open_plan(&mut self, id: u64) {
        let today = self.today();
        let Some((plan, active)) = self.plans.get(id).and_then(|active| {
            active
                .built_in()
                .map(|plan| (plan, active.progress(plan.len() as u32, today)))
        }) else {
            return;
        };
        let day = active
            .next
            .or(active.today)
            .unwrap_or(1)
            .min(plan.len() as u32);
        self.plan_open = Some(id);
        self.plan_day_selected = (day as usize).saturating_sub(1);
        self.plan_armed = None;
        self.screen = Screen::Plan;
    }

    pub(crate) fn open_plan_info(&self) -> Option<(&ActivePlan, &'static Plan)> {
        let active = self.plans.get(self.plan_open?)?;
        Some((active, active.built_in()?))
    }

    pub(crate) fn plan_day_count(&self) -> usize {
        self.open_plan_info().map_or(0, |(_, plan)| plan.len())
    }

    pub(crate) fn handle_plan_key(&mut self, key: KeyEvent) -> bool {
        let Some(id) = self.plan_open else {
            return false;
        };
        let day = self.plan_day_selected as u32 + 1;
        let armed = self.plan_armed.take();
        let today = self.today();
        match key.code {
            KeyCode::Char(' ') | KeyCode::Char('x') => {
                let done = self.plans.toggle(id, day, today);
                self.save_plans();
                self.message = Some(if done {
                    format!("Day {day} done{}", self.plan_summary_suffix(id))
                } else {
                    format!("Day {day} marked unread")
                });
                if done && self.plan_day_selected + 1 < self.plan_day_count() {
                    self.plan_day_selected += 1;
                }
            }
            KeyCode::Char('p') => {
                let paused = self.plans.get(id).is_some_and(|plan| plan.paused.is_some());
                if paused {
                    self.plans.resume(id, today);
                    self.message = Some(String::from("Resumed · the schedule moved on with you"));
                } else {
                    self.plans.pause(id, today);
                    self.message = Some(String::from(
                        "Paused · no days fall behind until you resume (p)",
                    ));
                }
                self.save_plans();
            }
            KeyCode::Char('R') => {
                if armed == Some(PlanArm::Restart(id)) {
                    self.plans.restart(id, today);
                    self.save_plans();
                    self.plan_day_selected = 0;
                    self.message = Some(String::from("Restarted from day 1 today"));
                } else {
                    self.plan_armed = Some(PlanArm::Restart(id));
                    self.message = Some(String::from(
                        "Restart from day 1 and clear progress? Press R again",
                    ));
                }
            }
            KeyCode::Char('X') | KeyCode::Delete => {
                if armed == Some(PlanArm::Stop(id)) {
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
                    self.plan_open = None;
                    self.open_plans(self.plans_return);
                    self.message = Some(format!("Stopped “{title}”"));
                } else {
                    self.plan_armed = Some(PlanArm::Stop(id));
                    self.message = Some(String::from(
                        "Stop this plan and forget its progress? Press X again",
                    ));
                }
            }
            KeyCode::Char('t') => {
                let today_day = self
                    .open_plan_info()
                    .and_then(|(active, plan)| active.progress(plan.len() as u32, today).today);
                if let Some(day) = today_day {
                    self.plan_day_selected = day as usize - 1;
                }
            }
            KeyCode::Enter => self.read_plan_day(id, day),
            _ => return false,
        }
        true
    }

    /// ` · 3 days behind` or ` · on track`, for messages.
    fn plan_summary_suffix(&self, id: u64) -> String {
        let Some(active) = self.plans.get(id) else {
            return String::new();
        };
        let Some(plan) = active.built_in() else {
            return String::new();
        };
        let progress = active.progress(plan.len() as u32, self.today());
        if progress.finished {
            String::from(" · plan finished!")
        } else if progress.behind > 0 {
            format!(" · {} behind", days(progress.behind))
        } else {
            format!(" · {}% · on track", progress.percent)
        }
    }

    /// Opens a day's first chapter in the reader and follows the reading.
    pub(crate) fn read_plan_day(&mut self, id: u64, day: u32) {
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
        if !self.go_to_chapter(&book, chapter) {
            self.message = Some(format!(
                "{} {chapter} is not in this translation",
                self.book_name(&book)
            ));
            return;
        }
        let label = self
            .plans
            .get(id)
            .and_then(ActivePlan::built_in)
            .map(|plan| self.day_label(plan, day))
            .unwrap_or_default();
        self.plan_reading = Some(reading);
        self.screen = Screen::Reader;
        self.message = Some(format!(
            "Day {day}: {label} · read to the last verse (or press ]) to mark it done"
        ));
    }

    /// Opens a chapter of the current translation by book code.
    pub(crate) fn go_to_chapter(&mut self, book: &str, chapter: u32) -> bool {
        let Some((book_index, chapter_index)) = self.translation().and_then(|translation| {
            translation.passage_indices(Some(book), canon::english_name(book), chapter)
        }) else {
            return false;
        };
        self.book_index = book_index;
        self.chapter_index = chapter_index;
        self.verse_index = 0;
        self.scroll = 0;
        self.focus = Focus::Verses;
        self.clear_search();
        true
    }

    /// The open chapter as `(book code, chapter number)`.
    fn current_chapter_code(&self) -> Option<(String, u32)> {
        let translation = self.translation()?;
        let id = translation.book_id(self.book_index)?;
        Some((id, self.chapter()?.number))
    }

    /// The open chapter has been read to its end: note it on the plan
    /// reading and mark the day done once every chapter is read.
    pub(crate) fn finish_plan_chapter(&mut self) {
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
        if self.plans.mark(id, day, self.today()) {
            self.save_plans();
            self.message = Some(format!("Day {day} done{}", self.plan_summary_suffix(id)));
        }
    }

    /// After a key in the reader: reaching a reading chapter's last verse
    /// finishes that chapter.
    pub(crate) fn track_plan_reading(&mut self) {
        if self.plan_reading.is_none() || self.focus != Focus::Verses {
            return;
        }
        let last = self.chapter().map_or(0, |chapter| chapter.verse_count());
        if last > 0 && self.verse_index + 1 >= last {
            self.finish_plan_chapter();
        }
    }

    /// `]` while following a reading: finish the chapter, then go to the
    /// reading's next chapter even when it is in another book. Returns
    /// `false` when the plain next chapter should open instead.
    pub(crate) fn next_plan_chapter(&mut self) -> bool {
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
        match next {
            Some((book, chapter)) => self.go_to_chapter(&book, chapter),
            None => false,
        }
    }

    /// `Day 12 · Genesis 34–36 · 1/3` while a reading is followed.
    pub(crate) fn plan_reading_label(&self) -> Option<String> {
        let reading = self.plan_reading.as_ref()?;
        let plan = self.plans.get(reading.plan_id)?.built_in()?;
        let (read, total) = reading.count();
        Some(format!(
            "Day {} · {} · {read}/{total}",
            reading.day,
            self.day_label(plan, reading.day)
        ))
    }
}

pub(crate) fn days(count: u32) -> String {
    match count {
        1 => String::from("1 day"),
        count => format!("{count} days"),
    }
}

/// `▰▰▰▱▱▱▱▱▱▱` for a percentage.
fn bar(percent: u32, width: usize) -> String {
    let filled = (percent as usize * width).div_ceil(100).min(width);
    format!("{}{}", "▰".repeat(filled), "▱".repeat(width - filled))
}

/// `Day 12 of 365 · 3% · 2 days behind · 4-day streak`.
pub(crate) fn status_line(active: &ActivePlan, plan: &Plan, today: Date) -> String {
    let progress = active.progress(plan.len() as u32, today);
    let mut parts = Vec::new();
    if progress.finished {
        parts.push(String::from("Finished"));
    } else if progress.starts_in > 0 {
        parts.push(format!("Starts in {}", days(progress.starts_in)));
    } else if let Some(day) = progress.today {
        parts.push(format!("Day {day} of {}", plan.len()));
    } else {
        parts.push(format!("Past day {}", plan.len()));
    }
    parts.push(format!("{}%", progress.percent));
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

pub(crate) fn render_plans(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let today = app.today();
    let items = app
        .plan_rows()
        .into_iter()
        .map(|row| match row {
            PlanRow::Active(id) => {
                let Some((active, plan)) = app
                    .plans
                    .get(id)
                    .and_then(|active| Some((active, active.built_in()?)))
                else {
                    return ListItem::new("");
                };
                let progress = active.progress(plan.len() as u32, today);
                let behind = progress.behind > 0;
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:<30}", plan.title),
                        Style::new()
                            .fg(color(theme.foreground))
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{} ", bar(progress.percent, 10)),
                        Style::new().fg(color(theme.accent)),
                    ),
                    Span::styled(
                        status_line(active, plan, today),
                        Style::new().fg(color(if behind { theme.accent } else { theme.muted })),
                    ),
                ]))
            }
            PlanRow::Start(index) => {
                let plan = &plans::builtin()[index];
                ListItem::new(Line::from(vec![
                    Span::styled("+ ", Style::new().fg(color(theme.accent))),
                    Span::styled(
                        format!("{:<28}", plan.title),
                        Style::new().fg(color(theme.foreground)),
                    ),
                    Span::styled(
                        format!("{} days · {}", plan.len(), plan.summary),
                        Style::new().fg(color(theme.muted)),
                    ),
                ]))
            }
        })
        .collect::<Vec<_>>();
    let following = app.plans.len();
    let title = match following {
        0 => String::from(" Reading plans "),
        1 => String::from(" Reading plans · following 1 "),
        count => format!(" Reading plans · following {count} "),
    };
    render_list(
        frame,
        area,
        theme,
        title,
        items,
        Some(app.plans_selected),
        "",
    );
}

pub(crate) fn render_plan(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let Some((active, plan)) = app.open_plan_info() else {
        return;
    };
    let today = app.today();
    let progress = active.progress(plan.len() as u32, today);
    let summary = vec![
        Line::from(vec![
            Span::styled(
                format!(" {}  ", plan.title),
                Style::new()
                    .fg(color(theme.foreground))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} ", bar(progress.percent, 20)),
                Style::new().fg(color(theme.accent)),
            ),
            Span::styled(
                format!(
                    "{}  ·  {} of {} days",
                    status_line(active, plan, today),
                    progress.done,
                    plan.len()
                ),
                Style::new().fg(color(theme.muted)),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                " Started {}{}",
                active.start.label(),
                if progress.behind > 0 {
                    format!(
                        "  ·  catch up: {} unread before today",
                        days(progress.behind)
                    )
                } else {
                    String::new()
                }
            ),
            Style::new().fg(color(theme.muted)),
        )),
    ];
    let [summary_area, list_area] =
        Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).areas(area);
    frame.render_widget(Paragraph::new(summary), summary_area);

    let items = (1..=plan.len() as u32)
        .map(|day| {
            let done = active.is_done(day);
            let is_today = progress.today == Some(day);
            let late = !done
                && match progress.today {
                    Some(today) => day < today,
                    None => progress.starts_in == 0,
                };
            let mark = if done { "✓" } else { "·" };
            let mark_style = Style::new().fg(color(if done { theme.accent } else { theme.muted }));
            let text_style =
                Style::new().fg(color(if done { theme.muted } else { theme.foreground }));
            let mut spans = vec![
                Span::styled(format!("{mark} "), mark_style),
                Span::styled(format!("Day {day:<4}"), Style::new().fg(color(theme.muted))),
                Span::styled(
                    format!("{:<8}", short_date(active.date_of(day))),
                    Style::new().fg(color(theme.muted)),
                ),
                Span::styled(app.day_label(plan, day), text_style),
            ];
            if is_today {
                spans.push(Span::styled(
                    "  today",
                    Style::new()
                        .fg(color(theme.accent))
                        .add_modifier(Modifier::BOLD),
                ));
            } else if late {
                spans.push(Span::styled(
                    "  behind",
                    Style::new().fg(color(theme.accent)),
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect::<Vec<_>>();
    render_list(
        frame,
        list_area,
        theme,
        format!(" Days ({}) ", plan.len()),
        items,
        Some(app.plan_day_selected),
        "",
    );
}

/// `28 Nov`.
fn short_date(date: Date) -> String {
    let label = date.label();
    label
        .rsplit_once(' ')
        .map_or(label.clone(), |(day_month, _)| day_month.to_string())
}
