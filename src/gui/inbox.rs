//! The conversation list: tabs, bulk toolbar, rows with hover actions and infinite scroll.

use std::collections::HashSet;

use egui::{Align, Color32, CursorIcon, FontId, Layout, RichText, Sense, Ui, Vec2};
use jiff::ZonedDateTime;

use crate::config::Density;
use crate::models::action::ThreadAction;
use crate::models::label::{Category, Label, LabelEdit, Mailbox, SystemLabel};
use crate::models::thread::{loaded_label, merge_refreshed, ThreadId, ThreadPage, ThreadSummary};

use super::app::{OverlayTarget, WindowInput};
use super::icons;
use super::images::Avatars;
use super::msg::Tx;
use super::theme;
use super::widgets::{avatar, icon_button, icon_toggle, loading, placeholder};

/// How close to the end of the list (in rows) loading the next batch starts.
const LOOKAHEAD_ROWS: f32 = 12.0;

#[derive(Debug)]
pub enum InboxInput {
    ShowPage(ThreadPage),
    RefreshPage(ThreadPage),
    AppendThreads {
        threads: Vec<ThreadSummary>,
        has_more: bool,
        estimate: u32,
    },
    SetLoadingMore(bool),
    SetLoading,
    /// Which list is being shown, so an empty one can say something useful.
    SetContext {
        mailbox: Mailbox,
        searching: bool,
    },
    SetError(String),
    SetTabsVisible(bool),
    SetCategories(Vec<Category>),
    SetLabels(Vec<Label>),
    Command(InboxCommand),
    Apply {
        ids: Vec<ThreadId>,
        action: ThreadAction,
        remove: bool,
    },
    ApplyLabels {
        ids: Vec<ThreadId>,
        edit: LabelEdit,
        remove: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxCommand {
    Next,
    Previous,
    SelectNext,
    SelectPrevious,
    Open,
    ToggleSelect,
    ToggleStar,
    Action(ThreadAction),
    Snooze,
    Label,
    Top,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Loading,
    List,
    Empty,
    Error,
}

struct Row {
    thread: ThreadSummary,
    selected: bool,
}

pub struct Inbox {
    tx: Tx,
    rows: Vec<Row>,
    view: View,
    error: String,
    mailbox: Mailbox,
    searching: bool,
    has_more: bool,
    loading_more: bool,
    asked_more: bool,
    estimate: u32,
    range: String,
    categories: Vec<Category>,
    active_category: Category,
    show_tabs: bool,
    labels: Vec<Label>,
    cursor: Option<usize>,
    scroll_to_cursor: bool,
    scroll_to_top: bool,
    /// Rows hold dates relative to this; refreshed once a minute.
    now: ZonedDateTime,
    /// Senders whose photo has already been asked for, so scrolling does not ask again.
    photos_requested: HashSet<String>,
    copied_otp: Option<(String, std::time::Instant)>,
}

impl Inbox {
    pub fn new(tx: Tx, categories: Vec<Category>) -> Self {
        Self {
            tx,
            rows: Vec::new(),
            view: View::Loading,
            error: String::new(),
            mailbox: Mailbox::System(SystemLabel::Inbox),
            searching: false,
            has_more: false,
            loading_more: false,
            asked_more: false,
            estimate: 0,
            range: String::new(),
            categories,
            active_category: Category::Primary,
            show_tabs: true,
            labels: Vec::new(),
            cursor: None,
            scroll_to_cursor: false,
            scroll_to_top: false,
            now: ZonedDateTime::now(),
            photos_requested: HashSet::new(),
            copied_otp: None,
        }
    }

    fn threads(&self) -> Vec<ThreadSummary> {
        self.rows.iter().map(|r| r.thread.clone()).collect()
    }

    fn refresh_range(&mut self) {
        self.range = loaded_label(self.rows.len() as u32, self.estimate);
    }

    /// Replaces the rows with `target`, keeping selection and the cursor on surviving ids.
    fn apply_target(&mut self, target: Vec<ThreadSummary>) {
        let selected: HashSet<String> = self
            .rows
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.thread.id.as_str().to_owned())
            .collect();
        let cursor_id = self.cursor_id();
        self.rows = target
            .into_iter()
            .map(|thread| Row {
                selected: selected.contains(thread.id.as_str()),
                thread,
            })
            .collect();
        self.cursor = cursor_id
            .and_then(|id| self.rows.iter().position(|r| r.thread.id == id))
            .or(if self.rows.is_empty() {
                None
            } else {
                self.cursor.map(|c| c.min(self.rows.len() - 1))
            });
    }

    fn cursor_id(&self) -> Option<ThreadId> {
        self.cursor
            .and_then(|c| self.rows.get(c))
            .map(|r| r.thread.id.clone())
    }

    fn selected_ids(&self) -> Vec<ThreadId> {
        self.rows
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.thread.id.clone())
            .collect()
    }

    /// The selection, or the cursor row when nothing is ticked.
    fn target_ids(&self) -> Vec<ThreadId> {
        let selected = self.selected_ids();
        if selected.is_empty() {
            self.cursor_id().into_iter().collect()
        } else {
            selected
        }
    }

    fn move_cursor(&mut self, position: usize) {
        self.cursor = Some(position);
        self.scroll_to_cursor = true;
    }

    fn out(&self, message: WindowInput) {
        self.tx.emit(message);
    }

    /// Sign-out or account switch: the photos have to be asked for again.
    pub fn forget_photo_requests(&mut self) {
        self.photos_requested.clear();
    }

    pub fn emit(&mut self, input: InboxInput) {
        match input {
            InboxInput::ShowPage(page) => {
                self.estimate = page.total_estimate;
                self.has_more = page.next_page_token.is_some();
                self.loading_more = false;
                self.asked_more = false;
                self.view = if page.threads.is_empty() {
                    View::Empty
                } else {
                    View::List
                };
                self.apply_target(page.threads);
                self.refresh_range();
            }
            InboxInput::RefreshPage(page) => {
                if page.from_cache {
                    return;
                }
                let old = self.threads();
                let merged = merge_refreshed(page.threads, &old);
                self.estimate = self.estimate.max(page.total_estimate);
                self.view = if merged.is_empty() {
                    View::Empty
                } else {
                    View::List
                };
                self.apply_target(merged);
                self.refresh_range();
            }
            InboxInput::AppendThreads {
                threads,
                has_more,
                estimate,
            } => {
                let mut known: HashSet<String> = self
                    .rows
                    .iter()
                    .map(|r| r.thread.id.as_str().to_owned())
                    .collect();
                for thread in threads {
                    if known.insert(thread.id.as_str().to_owned()) {
                        self.rows.push(Row {
                            thread,
                            selected: false,
                        });
                    }
                }
                self.has_more = has_more;
                self.loading_more = false;
                self.asked_more = false;
                if estimate > 0 {
                    self.estimate = estimate;
                }
                self.refresh_range();
            }
            InboxInput::SetLoadingMore(on) => self.loading_more = on,
            InboxInput::SetLoading => {
                self.view = View::Loading;
                self.rows.clear();
                self.cursor = None;
                self.has_more = false;
                self.loading_more = false;
                self.asked_more = false;
                self.estimate = 0;
                self.range.clear();
                self.scroll_to_top = true;
            }
            InboxInput::SetContext { mailbox, searching } => {
                self.mailbox = mailbox;
                self.searching = searching;
            }
            InboxInput::SetError(message) => {
                self.error = message;
                self.view = View::Error;
            }
            InboxInput::SetTabsVisible(visible) => self.show_tabs = visible,
            InboxInput::SetCategories(categories) => {
                self.categories = categories;
                if !self.categories.contains(&self.active_category) {
                    self.active_category = Category::Primary;
                    self.out(WindowInput::CategorySelected(Category::Primary));
                }
            }
            InboxInput::SetLabels(labels) => self.labels = labels,
            InboxInput::Command(command) => self.command(command),
            InboxInput::Apply {
                ids,
                action,
                remove,
            } => {
                if remove {
                    self.remove_rows(&ids);
                } else {
                    for row in self.rows.iter_mut().filter(|r| ids.contains(&r.thread.id)) {
                        action.apply_to(&mut row.thread);
                    }
                }
            }
            InboxInput::ApplyLabels { ids, edit, remove } => {
                if remove {
                    self.remove_rows(&ids);
                } else {
                    for row in self.rows.iter_mut().filter(|r| ids.contains(&r.thread.id)) {
                        edit.apply_to(&mut row.thread.label_ids);
                    }
                }
            }
        }
    }

    fn remove_rows(&mut self, ids: &[ThreadId]) {
        let cursor_before = self.cursor;
        self.rows.retain(|r| !ids.contains(&r.thread.id));
        if self.rows.is_empty() {
            self.view = View::Empty;
            self.cursor = None;
        } else if let Some(cursor) = cursor_before {
            self.cursor = Some(cursor.min(self.rows.len() - 1));
        }
        self.refresh_range();
    }

    fn command(&mut self, command: InboxCommand) {
        let len = self.rows.len();
        match command {
            InboxCommand::Next => {
                if len > 0 {
                    let p = self.cursor.map_or(0, |c| (c + 1).min(len - 1));
                    self.move_cursor(p);
                }
            }
            InboxCommand::Previous => {
                if len > 0 {
                    let p = self.cursor.map_or(0, |c| c.saturating_sub(1));
                    self.move_cursor(p);
                }
            }
            InboxCommand::SelectNext => {
                if len > 0 {
                    let cur = match self.cursor {
                        Some(c) => {
                            self.rows[c].selected = true;
                            (c + 1).min(len - 1)
                        }
                        None => 0,
                    };
                    self.rows[cur].selected = true;
                    self.move_cursor(cur);
                }
            }
            InboxCommand::SelectPrevious => {
                if len > 0 {
                    let cur = match self.cursor {
                        Some(c) => {
                            self.rows[c].selected = true;
                            c.saturating_sub(1)
                        }
                        None => 0,
                    };
                    self.rows[cur].selected = true;
                    self.move_cursor(cur);
                }
            }
            InboxCommand::Open => {
                if let Some(id) = self.cursor_id() {
                    self.out(WindowInput::OpenThread(id));
                }
            }
            InboxCommand::ToggleSelect => {
                if let Some(row) = self.cursor.and_then(|c| self.rows.get_mut(c)) {
                    row.selected = !row.selected;
                }
            }
            InboxCommand::Action(action) => {
                let ids = self.target_ids();
                if !ids.is_empty() {
                    self.out(WindowInput::Action { ids, action });
                }
            }
            InboxCommand::ToggleStar => {
                let ids = self.target_ids();
                if ids.is_empty() {
                    return;
                }
                let all_starred = self
                    .rows
                    .iter()
                    .filter(|r| ids.contains(&r.thread.id))
                    .all(|r| r.thread.starred);
                let action = if all_starred {
                    ThreadAction::Unstar
                } else {
                    ThreadAction::Star
                };
                self.out(WindowInput::Action { ids, action });
            }
            InboxCommand::Top => {
                self.scroll_to_top = true;
                if len > 0 {
                    self.cursor = Some(0);
                }
            }
            InboxCommand::Snooze => {
                let ids = self.target_ids();
                if !ids.is_empty() {
                    self.out(WindowInput::OpenSnooze(OverlayTarget::Threads(ids)));
                }
            }
            InboxCommand::Label => {
                let ids = self.target_ids();
                if !ids.is_empty() {
                    self.out(WindowInput::OpenLabels(OverlayTarget::Threads(ids)));
                }
            }
        }
    }

    /// The labels of the given conversations, for the label dialog's tri-state boxes.
    pub fn labels_of(&self, ids: &[ThreadId]) -> Vec<Vec<crate::models::label::LabelId>> {
        self.rows
            .iter()
            .filter(|r| ids.contains(&r.thread.id))
            .map(|r| r.thread.label_ids.clone())
            .collect()
    }

    pub fn user_labels(&self) -> &[Label] {
        &self.labels
    }

    pub fn set_now(&mut self, now: ZonedDateTime) {
        self.now = now;
    }

    // ---- drawing -----------------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut Ui, avatars: &Avatars, density: Density) {
        let dark = ui.visuals().dark_mode;
        theme::card_frame(dark).show(ui, |ui| {
            ui.set_min_size(Vec2::new(ui.available_width(), ui.available_height()));
            ui.spacing_mut().item_spacing.y = 0.0;
            self.toolbar(ui, dark);
            if self.show_tabs {
                self.tabs(ui, dark);
            }
            let (div_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(
                div_rect.x_range(),
                div_rect.center().y,
                theme::hairline_stroke(dark),
            );
            match self.view {
                View::Loading => loading(ui, "Loading mail…"),
                View::Empty => self.empty(ui),
                View::Error => {
                    placeholder(
                        ui,
                        icons::WARNING_OCTAGON,
                        "Couldn't load this view",
                        &self.error,
                        |ui| {
                            if ui.button("Try again").clicked() {
                                self.tx.emit(WindowInput::Refresh);
                            }
                        },
                    );
                }
                View::List => self.list(ui, avatars, density, dark),
            }
        });
    }

    fn empty(&self, ui: &mut Ui) {
        // Every loaded row was archived or deleted, but the server still has older mail.
        if self.has_more {
            placeholder(
                ui,
                icons::ARROW_CLOCKWISE,
                "That's all that was loaded",
                "Refresh to bring in older mail.",
                |ui| {
                    if ui.button("Refresh").clicked() {
                        self.out(WindowInput::Refresh);
                    }
                },
            );
            return;
        }
        let (icon, title, hint) = empty_message(&self.mailbox, self.searching);
        placeholder(ui, icon, title, hint, |_| {});
    }

    fn toolbar(&mut self, ui: &mut Ui, dark: bool) {
        let selected = self.rows.iter().filter(|r| r.selected).count();
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(18, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut all = !self.rows.is_empty() && selected == self.rows.len();
                    let partial = selected > 0 && !all;
                    let mut check = all;
                    let response = ui.checkbox(&mut check, "");
                    if partial {
                        ui.painter().text(
                            response.rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "–",
                            egui::FontId::proportional(14.0),
                            theme::strong_text(dark),
                        );
                    }
                    if response.changed() {
                        all = check;
                        for row in &mut self.rows {
                            row.selected = all;
                        }
                    }
                    if selected > 0 {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{selected} selected"))
                                .size(13.5)
                                .color(theme::strong_text(dark)),
                        );
                        ui.add_space(4.0);
                        let ids = self.selected_ids();
                        let bulk = |ui: &mut Ui,
                                    icon: &str,
                                    tip: &str,
                                    action: ThreadAction,
                                    tx: &Tx,
                                    ids: &Vec<ThreadId>| {
                            if icon_button(ui, icon, tip).clicked() {
                                tx.emit(WindowInput::Action {
                                    ids: ids.clone(),
                                    action,
                                });
                            }
                        };
                        bulk(
                            ui,
                            icons::ARCHIVE,
                            "Archive",
                            ThreadAction::Archive,
                            &self.tx,
                            &ids,
                        );
                        bulk(
                            ui,
                            icons::TRASH,
                            "Move to Trash",
                            ThreadAction::Trash,
                            &self.tx,
                            &ids,
                        );
                        bulk(
                            ui,
                            icons::WARNING_OCTAGON,
                            "Report spam",
                            ThreadAction::ReportSpam,
                            &self.tx,
                            &ids,
                        );
                        bulk(
                            ui,
                            icons::ENVELOPE_SIMPLE_OPEN,
                            "Mark as read",
                            ThreadAction::MarkRead,
                            &self.tx,
                            &ids,
                        );
                        bulk(
                            ui,
                            icons::ENVELOPE_SIMPLE,
                            "Mark as unread",
                            ThreadAction::MarkUnread,
                            &self.tx,
                            &ids,
                        );
                        if icon_button(ui, icons::CLOCK, "Snooze").clicked() {
                            self.out(WindowInput::OpenSnooze(OverlayTarget::Threads(ids.clone())));
                        }
                        if icon_button(ui, icons::TAG, "Label as…").clicked() {
                            self.out(WindowInput::OpenLabels(OverlayTarget::Threads(ids)));
                        }
                    } else if icon_button(ui, icons::ARROW_CLOCKWISE, "Refresh").clicked() {
                        self.out(WindowInput::Refresh);
                    }
                    // Clear expired "Copied" feedback indicator.
                    if let Some((_, at)) = &self.copied_otp {
                        if at.elapsed() > std::time::Duration::from_secs(2) {
                            self.copied_otp = None;
                        }
                    }
                    // Newest code across visible threads automatically replaces any older one.
                    let latest_otp = self
                        .rows
                        .iter()
                        .max_by_key(|r| r.thread.last_message_at)
                        .and_then(|r| {
                            crate::models::otp::extract_from_thread(
                                &r.thread.subject,
                                &r.thread.snippet,
                            )
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.range.is_empty() {
                            ui.label(
                                RichText::new(&self.range)
                                    .size(13.0)
                                    .color(theme::muted_text(dark)),
                            );
                        }
                        if self.loading_more {
                            ui.add(egui::Spinner::new().size(14.0));
                        }
                        if let Some(code) = latest_otp {
                            let is_copied =
                                self.copied_otp.as_ref().is_some_and(|(c, _)| c == &code);
                            let label = if is_copied {
                                format!("{}  Copied", icons::CHECK)
                            } else {
                                format!("Latest code  {code}")
                            };
                            let pill = egui::Button::new(
                                RichText::new(label)
                                    .size(12.0)
                                    .family(theme::bold_family())
                                    .color(theme::strong_text(dark)),
                            )
                            .fill(theme::pill_fill(dark))
                            .stroke(theme::hairline_stroke(dark))
                            .corner_radius(12.0);
                            if ui
                                .add(pill)
                                .on_hover_text("Copy latest verification code (auto-clears in 45s)")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                crate::services::notifications::copy_secret_with_ttl(
                                    code.clone(),
                                    crate::services::notifications::OTP_CLIPBOARD_TTL_SECS,
                                );
                                self.copied_otp = Some((code, std::time::Instant::now()));
                            }
                        }
                    });
                });
            });
    }

    /// Refined, centred category pill tabs (`Primary`, `Promotions`, `Social`).
    fn tabs(&mut self, ui: &mut Ui, dark: bool) {
        const GAP: f32 = 14.0;
        const PAD: Vec2 = Vec2::new(18.0, 8.0);
        const ICON_GAP: f32 = 8.0;
        const ROW_MARGIN_TOP: f32 = 2.0;
        const ROW_MARGIN_BOTTOM: f32 = 10.0;

        let categories = self.categories.clone();
        let pill_fill = theme::pill_fill(dark);
        let hover_fill = theme::row_hover_fill(dark);
        let body_color = theme::body_text(dark);
        let strong_color = theme::strong_text(dark);

        let mut tabs = Vec::with_capacity(categories.len());
        for category in &categories {
            let active = *category == self.active_category;
            let color = if active { strong_color } else { body_color };
            let title_font = if active {
                FontId::new(14.5, theme::bold_family())
            } else {
                FontId::proportional(14.5)
            };
            let icon = ui.painter().layout_no_wrap(
                icons::for_category(*category).to_owned(),
                FontId::proportional(17.0),
                color,
            );
            let title = ui
                .painter()
                .layout_no_wrap(category.title().to_owned(), title_font, color);
            let size = Vec2::new(
                icon.size().x + ICON_GAP + title.size().x + PAD.x * 2.0,
                icon.size().y.max(title.size().y) + PAD.y * 2.0,
            );
            tabs.push((*category, active, icon, title, size));
        }
        let count = tabs.len() as f32;
        let total_width = tabs.iter().map(|t| t.4.x).sum::<f32>() + GAP * (count - 1.0).max(0.0);
        let row_height = tabs.iter().map(|t| t.4.y).fold(0.0, f32::max);

        ui.add_space(ROW_MARGIN_TOP);
        let (row, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), row_height), Sense::hover());
        let mut x = (row.center().x - total_width / 2.0).max(row.left() + 12.0);

        for (index, (category, active, icon, title, size)) in tabs.into_iter().enumerate() {
            let rect =
                egui::Rect::from_min_size(egui::pos2(x, row.center().y - size.y / 2.0), size);
            x += size.x + GAP;
            let response = ui
                .interact(
                    rect,
                    ui.scope_id().with(("category-tab", index)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if active {
                ui.painter().rect_filled(rect, 18.0, pill_fill);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, 18.0, hover_fill);
            }
            let painter = ui.painter();
            let icon_pos = egui::pos2(rect.left() + PAD.x, rect.center().y - icon.size().y / 2.0);
            let title_pos = egui::pos2(
                icon_pos.x + icon.size().x + ICON_GAP,
                rect.center().y - title.size().y / 2.0,
            );
            painter.galley(icon_pos, icon, Color32::PLACEHOLDER);
            painter.galley(title_pos, title, Color32::PLACEHOLDER);
            if response.clicked() && !active {
                self.active_category = category;
                self.out(WindowInput::CategorySelected(category));
            }
        }
        ui.add_space(ROW_MARGIN_BOTTOM);
    }

    fn list(&mut self, ui: &mut Ui, avatars: &Avatars, density: Density, dark: bool) {
        let row_height = density.row_height();
        let total = self.rows.len();
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let cursor_to_show = if std::mem::take(&mut self.scroll_to_cursor) {
            self.cursor
        } else {
            None
        };
        let mut open: Option<ThreadId> = None;
        let mut row_action: Option<(ThreadId, ThreadAction)> = None;
        let mut snooze_for: Option<ThreadId> = None;
        let mut new_cursor: Option<usize> = None;
        let mut copied_now: Option<String> = None;

        let mut visible_end = 0usize;
        let output = scroll.show_rows(ui, row_height, total, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            visible_end = range.end;
            if let Some(index) = cursor_to_show {
                if !range.contains(&index) || index == range.start || index + 1 == range.end {
                    let y = ui.cursor().top() + (index as f32 - range.start as f32) * row_height;
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(ui.max_rect().left(), y),
                        Vec2::new(ui.available_width(), row_height),
                    );
                    ui.scroll_to_rect(rect, None);
                }
            }
            for index in range {
                let is_cursor = self.cursor == Some(index);
                if let Some(email) = self.rows[index].thread.sender_emails.last() {
                    if !avatars.has(email) && self.photos_requested.insert(email.clone()) {
                        self.tx.emit(WindowInput::NeedSenderPhoto(email.clone()));
                    }
                }
                let row = &mut self.rows[index];
                let copied_ref = self.copied_otp.as_ref().map(|(c, _)| c.as_str());
                let outcome = draw_row(
                    ui, row, is_cursor, row_height, &self.now, avatars, dark, copied_ref,
                );
                if outcome.clicked {
                    new_cursor = Some(index);
                    open = Some(row.thread.id.clone());
                }
                if let Some(action) = outcome.action {
                    row_action = Some((row.thread.id.clone(), action));
                }
                if outcome.snooze {
                    snooze_for = Some(row.thread.id.clone());
                }
                if let Some(code) = outcome.copied_code {
                    copied_now = Some(code);
                }
            }
        });
        let _ = output;

        if let Some(code) = copied_now {
            self.copied_otp = Some((code, std::time::Instant::now()));
        }
        if let Some(c) = new_cursor {
            self.cursor = Some(c);
        }
        if let Some(id) = open {
            self.out(WindowInput::OpenThread(id));
        }
        if let Some((id, action)) = row_action {
            self.out(WindowInput::Action {
                ids: vec![id],
                action,
            });
        }
        if let Some(id) = snooze_for {
            self.out(WindowInput::OpenSnooze(OverlayTarget::Threads(vec![id])));
        }

        // Infinite scroll: ask for more when the end is within sight.
        let rows_left = total.saturating_sub(visible_end) as f32;
        if self.has_more && !self.loading_more && !self.asked_more && rows_left < LOOKAHEAD_ROWS {
            self.loading_more = true;
            self.asked_more = true;
            self.out(WindowInput::LoadMore);
        }
    }
}

/// Icon, title and hint for a list with no conversations in it.
fn empty_message(mailbox: &Mailbox, searching: bool) -> (&'static str, &'static str, &'static str) {
    if searching {
        return (
            icons::MAGNIFYING_GLASS,
            "No results",
            "Try fewer or different words.",
        );
    }
    let icon = icons::for_mailbox(mailbox);
    let (title, hint) = match mailbox {
        Mailbox::System(SystemLabel::Inbox) => {
            ("You're all caught up", "New mail will show up here.")
        }
        Mailbox::System(SystemLabel::Starred) => (
            "No starred conversations",
            "Star one to find it here quickly.",
        ),
        Mailbox::System(SystemLabel::Snoozed) => (
            "Nothing snoozed",
            "Snoozed conversations wait here until their time.",
        ),
        Mailbox::System(SystemLabel::Sent) => ("No sent mail", ""),
        Mailbox::System(SystemLabel::Drafts) => ("No drafts", ""),
        Mailbox::System(SystemLabel::Important) => ("Nothing marked important", ""),
        Mailbox::System(SystemLabel::AllMail) => ("No mail yet", ""),
        Mailbox::System(SystemLabel::Spam) => ("No spam", "Nothing to worry about here."),
        Mailbox::System(SystemLabel::Trash) => ("Trash is empty", ""),
        Mailbox::User(_) => ("No conversations with this label", ""),
    };
    (icon, title, hint)
}

/// Strips accidental raw HTML boilerplate (e.g. `<!doctype html> <html lang="en">...`) from a
/// snippet and collapses repeated whitespace so row previews always read cleanly.
fn clean_snippet(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let looks_html = lower.starts_with("<!doctype")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.contains("<meta ")
        || lower.contains("<style");

    let stripped = if looks_html {
        let mut out = String::with_capacity(trimmed.len());
        let mut in_tag = false;
        for ch in trimmed.chars() {
            match ch {
                '<' => {
                    in_tag = true;
                    out.push(' ');
                }
                '>' => in_tag = false,
                _ if !in_tag => out.push(ch),
                _ => {}
            }
        }
        out
    } else {
        trimmed.to_owned()
    };

    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if looks_html && collapsed.is_empty() {
        String::new()
    } else {
        collapsed
    }
}

struct RowOutcome {
    clicked: bool,
    action: Option<ThreadAction>,
    snooze: bool,
    copied_code: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui,
    row: &mut Row,
    is_cursor: bool,
    height: f32,
    now: &ZonedDateTime,
    avatars: &Avatars,
    dark: bool,
    copied_code: Option<&str>,
) -> RowOutcome {
    let mut outcome = RowOutcome {
        clicked: false,
        action: None,
        snooze: false,
        copied_code: None,
    };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return outcome;
    }
    let hovered = response.contains_pointer();
    let thread = &mut row.thread;

    // Clean, consistent row fill: selected gets a soft blush tint, hover gets a gentle neutral
    // tint, and at rest every row sits crisply on the white/charcoal card surface.
    let hover_t = ui
        .ctx()
        .animate_bool(response.id.with("row-hover"), hovered || is_cursor);
    let row_bg = if row.selected {
        Some(theme::row_selected_fill(dark))
    } else if hover_t > 0.0 {
        Some(theme::row_hover_fill(dark).gamma_multiply(hover_t))
    } else {
        None
    };
    if let Some(bg) = row_bg {
        ui.painter().rect_filled(rect, 0.0, bg);
    }

    // Keyboard cursor bar on the far left edge.
    if is_cursor {
        let bar = egui::Rect::from_min_size(
            rect.left_top() + Vec2::new(0.0, 6.0),
            Vec2::new(3.0, (rect.height() - 12.0).max(0.0)),
        );
        ui.painter().rect_filled(bar, 1.5, theme::accent());
    }

    // Delicate bottom hairline divider between rows.
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), theme::hairline_stroke(dark));

    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // Unread dot tucked cleanly inside the left gutter.
    if thread.unread {
        ui.painter().circle_filled(
            egui::pos2(rect.left() + 9.0, rect.center().y),
            3.0,
            theme::unread_dot(),
        );
    }

    // Fixed, deterministic column geometry so every single row aligns to the exact pixel.
    let left_pad = 20.0;
    let right_pad = 18.0;
    let check_w = 22.0;
    let star_w = 26.0;
    let diameter = (height - 16.0).clamp(22.0, 32.0);
    let date_w = 82.0;
    let attach_w = 20.0;
    let sender_w = (width * 0.20).clamp(120.0, 200.0);

    let x_check = rect.left() + left_pad;
    let x_star = x_check + check_w + 6.0;
    let x_avatar = x_star + star_w + 6.0;
    let x_sender = x_avatar + diameter + 12.0;
    let x_text = x_sender + sender_w + 14.0;
    let right_edge = rect.right() - right_pad;
    let _x_date = right_edge - date_w;
    let otp_code = crate::models::otp::extract_from_thread(&thread.subject, &thread.snippet);
    let actions_w = 140.0;
    let otp_w = if otp_code.is_some() { 82.0 } else { 0.0 };
    // Reserve the full hover-action width on OTP rows so the code chip stays completely
    // stationary when moving the pointer onto it (never vanishing or jumping on hover).
    let right_slot_w = if hovered || otp_code.is_some() {
        actions_w
    } else {
        date_w
    };
    let x_right_slot = right_edge - right_slot_w;
    let x_otp = x_right_slot - if otp_code.is_some() { otp_w + 8.0 } else { 0.0 };
    let attach_slot_w = if thread.has_attachment { attach_w } else { 0.0 };
    let text_right = (x_otp - attach_slot_w - 10.0).max(x_text + 40.0);

    // 1. Checkbox column.
    let check_rect =
        egui::Rect::from_min_size(egui::pos2(x_check, rect.top()), Vec2::new(check_w, height));
    let mut check_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(check_rect)
            .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    let mut selected = row.selected;
    if check_ui.checkbox(&mut selected, "").changed() {
        row.selected = selected;
    }

    // 2. Star column.
    let star_rect =
        egui::Rect::from_min_size(egui::pos2(x_star, rect.top()), Vec2::new(star_w, height));
    let mut star_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(star_rect)
            .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    let star = if thread.starred {
        icon_toggle(&mut star_ui, icons::filled_star(), true, "Starred")
    } else {
        icon_toggle(
            &mut star_ui,
            RichText::new(icons::STAR),
            false,
            "Not starred",
        )
    };
    if star.clicked() {
        outcome.action = Some(if thread.starred {
            ThreadAction::Unstar
        } else {
            ThreadAction::Star
        });
    }

    // 3. Avatar column.
    let avatar_rect = egui::Rect::from_min_size(
        egui::pos2(x_avatar, rect.center().y - diameter / 2.0),
        Vec2::splat(diameter),
    );
    let mut avatar_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(avatar_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let sender_email = thread.sender_emails.last().map_or("", String::as_str);
    let sender_name = thread.participants.last().map_or("", String::as_str);
    avatar(
        &mut avatar_ui,
        avatars,
        if sender_email.is_empty() {
            sender_name
        } else {
            sender_email
        },
        sender_name,
        diameter,
    );

    // 4. Sender column — strictly LEFT-aligned and hard-clipped inside its fixed rect.
    let sender_rect = egui::Rect::from_min_size(
        egui::pos2(x_sender, rect.top()),
        Vec2::new(sender_w, height),
    );
    let mut sender_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(sender_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    sender_ui.set_clip_rect(sender_rect.intersect(ui.clip_rect()));
    sender_ui.style_mut().interaction.selectable_labels = false;
    let sender_text = if thread.unread {
        RichText::new(thread.participants_display())
            .family(theme::bold_family())
            .size(14.0)
            .color(theme::strong_text(dark))
    } else {
        RichText::new(thread.participants_display())
            .size(14.0)
            .color(theme::body_text(dark))
    };
    sender_ui.add(egui::Label::new(sender_text).truncate());

    // 5. Subject + snippet column — strictly LEFT-aligned, truncated, AND hard-clipped so
    //    not a single pixel can ever overflow onto the OTP chip, date, or hover actions.
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(x_text, rect.top()),
        egui::pos2(text_right, rect.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    text_ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
    text_ui.style_mut().interaction.selectable_labels = false;
    let mut line = egui::text::LayoutJob::default();
    let subject_font = if thread.unread {
        FontId::new(14.0, theme::bold_family())
    } else {
        FontId::proportional(14.0)
    };
    let subject_color = if thread.unread {
        theme::strong_text(dark)
    } else {
        theme::body_text(dark)
    };
    line.append(
        if thread.subject.is_empty() {
            "(no subject)"
        } else {
            &thread.subject
        },
        0.0,
        egui::TextFormat {
            font_id: subject_font,
            color: subject_color,
            ..Default::default()
        },
    );
    let snippet = clean_snippet(&thread.snippet);
    if !snippet.is_empty() {
        line.append(
            &format!("  –  {snippet}"),
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(14.0),
                color: theme::muted_text(dark),
                ..Default::default()
            },
        );
    }
    line.wrap.max_width = text_rect.width().max(40.0);
    line.wrap.max_rows = 1;
    line.wrap.break_anywhere = true;
    line.wrap.overflow_character = Some('…');
    text_ui.add(egui::Label::new(line).truncate());

    // 6. Optional attachment paperclip (always strictly left of the OTP chip).
    if thread.has_attachment && !hovered {
        let clip_rect = egui::Rect::from_min_size(
            egui::pos2(x_otp - attach_w - 4.0, rect.top()),
            Vec2::new(attach_w, height),
        );
        let mut clip_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(clip_rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        clip_ui.style_mut().interaction.selectable_labels = false;
        clip_ui.label(
            RichText::new(icons::PAPERCLIP)
                .size(14.5)
                .color(theme::muted_text(dark)),
        );
    }

    // 7. Standalone verification-code pill — ALWAYS visible (both at rest AND on hover) at
    //    its own fixed column so hovering a row never hides or moves the code you want to copy.
    if let Some(code) = otp_code.filter(|_| x_otp >= x_text + 24.0) {
        let is_copied = copied_code == Some(code.as_str());
        let chip_rect = egui::Rect::from_min_size(
            egui::pos2(x_otp, rect.center().y - 12.0),
            Vec2::new(otp_w, 24.0),
        );
        let chip_resp = ui
            .interact(chip_rect, response.id.with("otp-chip"), Sense::click())
            .on_hover_text("Click to copy verification code (auto-clears in 45s)")
            .on_hover_cursor(CursorIcon::PointingHand);
        let bg = if chip_resp.hovered() {
            theme::accent().gamma_multiply(0.32)
        } else {
            theme::pill_fill(dark)
        };
        ui.painter().rect_filled(chip_rect, 12.0, bg);
        let label = if is_copied {
            format!("{} Copied", icons::CHECK)
        } else {
            code.clone()
        };
        let galley = ui.painter().layout_no_wrap(
            label,
            FontId::new(12.0, theme::bold_family()),
            theme::strong_text(dark),
        );
        let pos = egui::pos2(
            chip_rect.center().x - galley.size().x / 2.0,
            chip_rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(pos, galley, Color32::PLACEHOLDER);
        if chip_resp.clicked() {
            crate::services::notifications::copy_secret_with_ttl(
                code.clone(),
                crate::services::notifications::OTP_CLIPBOARD_TTL_SECS,
            );
            outcome.copied_code = Some(code);
        }
    }

    // 8. Rightmost slot: date at rest, action buttons on hover (strictly inside [x_right_slot, right_edge]).
    if hovered {
        let actions_rect = egui::Rect::from_min_max(
            egui::pos2(x_right_slot, rect.top() + 1.0),
            egui::pos2(right_edge, rect.bottom() - 1.0),
        );
        let mut act_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(actions_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        act_ui.set_clip_rect(actions_rect.intersect(ui.clip_rect()));
        act_ui.spacing_mut().item_spacing.x = 2.0;
        let read_tip = if thread.unread {
            "Mark as read"
        } else {
            "Mark as unread"
        };
        let read_icon = if thread.unread {
            icons::ENVELOPE_SIMPLE_OPEN
        } else {
            icons::ENVELOPE_SIMPLE
        };
        if icon_button(&mut act_ui, read_icon, read_tip).clicked() {
            outcome.action = Some(if thread.unread {
                ThreadAction::MarkRead
            } else {
                ThreadAction::MarkUnread
            });
        }
        if icon_button(&mut act_ui, icons::CLOCK, "Snooze").clicked() {
            outcome.snooze = true;
        }
        if icon_button(&mut act_ui, icons::TRASH, "Move to Trash").clicked() {
            outcome.action = Some(ThreadAction::Trash);
        }
        if icon_button(&mut act_ui, icons::ARCHIVE, "Archive").clicked() {
            outcome.action = Some(ThreadAction::Archive);
        }
    } else {
        let date_rect = egui::Rect::from_min_max(
            egui::pos2(x_right_slot, rect.top()),
            egui::pos2(right_edge, rect.bottom()),
        );
        let mut date_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(date_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        date_ui.set_clip_rect(date_rect.intersect(ui.clip_rect()));
        date_ui.style_mut().interaction.selectable_labels = false;
        let date = thread.date_display(now);
        let date_text = if thread.unread {
            RichText::new(date)
                .family(theme::bold_family())
                .size(12.5)
                .color(theme::strong_text(dark))
        } else {
            RichText::new(date)
                .size(12.5)
                .color(theme::muted_text(dark))
        };
        date_ui.label(date_text);
    }

    if response.clicked()
        && outcome.action.is_none()
        && !outcome.snooze
        && outcome.copied_code.is_none()
    {
        outcome.clicked = true;
    }
    outcome
}
