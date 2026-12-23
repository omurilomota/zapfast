//! The same window contents as the other two, in egui: list, search, filters,
//! one open chat and the composer. Not ZapFast's interface, which draws more.

use crate::store::Store;
use zapfast_bridge::protocol::{ChatKind, Command, Delivery, Message};

#[derive(Default)]
pub struct View {
    pub store: Store,
    pub selected: String,
    pub query: String,
    pub draft: String,
    /// What the user asked of the backend and is still to be sent.
    pub outbox: Vec<Command>,
    pub quit: bool,
    unread_only: bool,
    sent: u64,
}

pub const SIZE: egui::Vec2 = egui::vec2(980.0, 620.0);
const CHAT_HEIGHT: f32 = 44.0;

impl View {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("ZapFast × egui");
                let unread: u32 = self.store.chats.iter().map(|chat| chat.unread).sum();
                ui.label(format!("{unread} unread"));
                self.quit |= ui.button("Quit").clicked();
            });
        });
        egui::Panel::left("list")
            .default_size(300.0)
            .show(ui, |ui| self.list(ui));
        egui::CentralPanel::default().show(ui, |ui| self.chat(ui));
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.unread_only, false, "All");
            ui.selectable_value(&mut self.unread_only, true, "Unread");
        });
        let rows = self.store.visible_chats(self.unread_only, &self.query);
        let mut picked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            CHAT_HEIGHT,
            rows.len(),
            |ui, range| {
                for &ix in &rows[range] {
                    let chat = &self.store.chats[ix];
                    let size = egui::vec2(ui.available_width(), CHAT_HEIGHT);
                    ui.allocate_ui(size, |ui| {
                        ui.set_min_size(size);
                        ui.horizontal(|ui| {
                            let open = chat.id == self.selected;
                            if ui.selectable_label(open, chat.name.as_str()).clicked() {
                                picked = Some(ix);
                            }
                            if chat.unread > 0 {
                                ui.label(chat.unread.to_string());
                            }
                        });
                        ui.add(egui::Label::new(&chat.preview).truncate());
                    });
                }
            },
        );
        if let Some(ix) = picked {
            self.store.chats[ix].unread = 0;
            self.selected.clone_from(&self.store.chats[ix].id);
            let chat = self.selected.clone();
            self.outbox.push(Command::SelectChat { chat });
        }
    }

    fn chat(&mut self, ui: &mut egui::Ui) {
        let Some(at) = self.store.find_chat(&self.selected) else {
            ui.label("Choose a chat to read it.");
            return;
        };
        ui.heading(&self.store.chats[at].name);
        if self.store.chats[at].kind != ChatKind::Channel {
            egui::Panel::bottom("composer").show(ui, |ui| {
                ui.horizontal(|ui| {
                    let field = egui::TextEdit::singleline(&mut self.draft).desired_width(500.0);
                    let entered =
                        ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button("Send").clicked() || entered) && !self.draft.trim().is_empty() {
                        self.send(at);
                    }
                });
            });
        }
        let rows = self.store.messages_in(&self.selected);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for ix in rows {
                    let message = &self.store.messages[ix];
                    ui.label(format!("{} · {:?}", message.sender, message.delivery));
                    ui.label(&message.text);
                }
            });
    }

    fn send(&mut self, at: usize) {
        let chats = &mut self.store.chats;
        let newest = chats.iter().map(|chat| chat.last_activity).max();
        let timestamp = newest.unwrap_or(0) + 1;
        let text = std::mem::take(&mut self.draft);
        chats[at].last_activity = timestamp;
        chats[at].preview.clone_from(&text);
        self.sent += 1;
        let client_id = format!("local-{}", self.sent);
        self.store.messages.push(Message {
            id: client_id.clone(),
            chat: self.selected.clone(),
            from_me: true,
            sender: "You".to_owned(),
            text: text.clone(),
            timestamp,
            delivery: Delivery::Sending,
        });
        self.outbox.push(Command::SendText {
            chat: self.selected.clone(),
            text,
            client_id,
        });
    }
}
