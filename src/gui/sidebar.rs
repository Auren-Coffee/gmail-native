//! The mailbox list on the left: Compose, the fixed mailboxes with unread counts, user labels.

use egui::{Align, Align2, Color32, CursorIcon, FontId, Layout, RichText, Sense, Ui, Vec2};

use crate::models::label::{LabelsSnapshot, Mailbox, SystemLabel};

use super::app::WindowInput;
use super::icons;
use super::msg::Tx;
use super::theme;

pub enum SidebarInput {
    SetLabels(LabelsSnapshot),
    Select(Mailbox),
}

pub struct Sidebar {
    tx: Tx,
    selected: Mailbox,
    snapshot: LabelsSnapshot,
}

impl Sidebar {
    pub fn new(tx: Tx, selected: Mailbox) -> Self {
        Self {
            tx,
            selected,
            snapshot: LabelsSnapshot::default(),
        }
    }

    pub fn emit(&mut self, input: SidebarInput) {
        match input {
            SidebarInput::SetLabels(snapshot) => self.snapshot = snapshot,
            SidebarInput::Select(mailbox) => self.selected = mailbox,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        ui.add_space(4.0);
        let compose = egui::Button::new(
            RichText::new(format!("{}   Compose", icons::PENCIL_SIMPLE))
                .family(theme::bold_family())
                .size(14.5)
                .color(theme::strong_text(dark)),
        )
        .fill(theme::pill_fill(dark))
        .stroke(theme::hairline_stroke(dark))
        .min_size(Vec2::new(142.0, 44.0))
        .corner_radius(22.0);
        if ui
            .add(compose)
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            self.tx.emit(WindowInput::ComposeRequested);
        }
        ui.add_space(12.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for label in SystemLabel::SIDEBAR {
                    let count = self
                        .snapshot
                        .counts
                        .iter()
                        .find(|(l, _)| *l == label)
                        .map(|(_, n)| *n);
                    let mailbox = Mailbox::System(label);
                    let icon_color = icons::system_label_color(label);
                    if self.row(
                        ui,
                        dark,
                        icons::for_system_label(label),
                        icon_color,
                        label.title(),
                        count,
                        &mailbox,
                    ) {
                        self.choose(mailbox);
                    }
                }
                if !self.snapshot.user.is_empty() {
                    ui.add_space(10.0);
                    let (div_rect, _) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().hline(
                        (div_rect.left() + 8.0)..=(div_rect.right() - 8.0),
                        div_rect.center().y,
                        theme::hairline_stroke(dark),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Labels")
                                .family(theme::bold_family())
                                .size(13.5)
                                .color(theme::strong_text(dark)),
                        );
                    });
                    ui.add_space(4.0);
                    for label in self.snapshot.user.clone() {
                        let mailbox = Mailbox::User(label.id.clone());
                        if self.row(
                            ui,
                            dark,
                            icons::TAG,
                            icons::label_color(),
                            &label.name,
                            Some(label.threads_unread),
                            &mailbox,
                        ) {
                            self.choose(mailbox);
                        }
                    }
                }
            });
    }

    fn choose(&mut self, mailbox: Mailbox) {
        if mailbox != self.selected {
            self.selected = mailbox.clone();
            self.tx.emit(WindowInput::MailboxSelected(mailbox));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut Ui,
        dark: bool,
        icon: &str,
        icon_color: Color32,
        title: &str,
        count: Option<u32>,
        mailbox: &Mailbox,
    ) -> bool {
        let active = *mailbox == self.selected;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if active {
            ui.painter()
                .rect_filled(rect, 18.0, theme::pill_fill(dark));
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 18.0, theme::row_hover_fill(dark));
        }

        let text_color = if active {
            theme::strong_text(dark)
        } else {
            theme::body_text(dark)
        };
        let resolved_icon_color = if active {
            theme::strong_text(dark)
        } else {
            icon_color
        };

        let inner = rect.shrink2(Vec2::new(14.0, 0.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 12.0;
        child.style_mut().interaction.selectable_labels = false;

        // Fixed-width icon slot so every mailbox label lines up on the same vertical axis.
        let (icon_rect, _) = child.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
        child.painter().text(
            icon_rect.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::proportional(17.5),
            resolved_icon_color,
        );

        let badge_reserve = count.filter(|n| *n > 0).map_or(0.0, |_| 44.0);
        let label_width = (child.available_width() - badge_reserve).max(40.0);
        let label_rect = egui::Rect::from_min_size(
            egui::pos2(child.cursor().left(), inner.top()),
            Vec2::new(label_width, inner.height()),
        );
        let mut label_ui = child.new_child(
            egui::UiBuilder::new()
                .max_rect(label_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let text = RichText::new(title).size(14.0).color(text_color);
        label_ui.add(
            egui::Label::new(if active {
                text.family(theme::bold_family())
            } else {
                text
            })
            .truncate(),
        );

        if let Some(count) = count.filter(|n| *n > 0) {
            let is_inbox = *mailbox == Mailbox::System(SystemLabel::Inbox);
            let badge_text = count.to_string();
            let badge_font = if is_inbox {
                FontId::new(12.0, theme::bold_family())
            } else {
                FontId::proportional(12.0)
            };
            let badge_fg = if is_inbox {
                theme::strong_text(dark)
            } else {
                theme::muted_text(dark)
            };
            let galley = ui
                .painter()
                .layout_no_wrap(badge_text, badge_font, badge_fg);
            let pad_x = 7.0;
            let pill_w = (galley.size().x + pad_x * 2.0).max(22.0);
            let pill_h = 20.0;
            let pill_rect = egui::Rect::from_min_size(
                egui::pos2(inner.right() - pill_w, inner.center().y - pill_h / 2.0),
                Vec2::new(pill_w, pill_h),
            );
            if !is_inbox {
                ui.painter()
                    .rect_filled(pill_rect, 10.0, theme::badge_fill(dark));
            }
            let text_pos = egui::pos2(
                pill_rect.center().x - galley.size().x / 2.0,
                pill_rect.center().y - galley.size().y / 2.0,
            );
            ui.painter().galley(text_pos, galley, Color32::PLACEHOLDER);
        }

        response.clicked()
    }
}
