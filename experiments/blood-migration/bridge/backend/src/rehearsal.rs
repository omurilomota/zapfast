//! A stand-in for the backend, speaking the application's own commands and
//! events. The real one accepts a send only on a linked account, so this is how
//! that path is tested. The text sent says what happens to it.

use std::sync::Arc;

use tokio::sync::Notify;
use zapfast::backend::{Command, Event, Refusal, Unsent};
use zapfast::model::{Chat, ChatMedia, Content, Delivery, Message};

use crate::App;

pub struct Rehearsal {
    chats: Vec<Chat>,
    rows: Vec<Message>,
    events: Vec<Event>,
    changed: Arc<Notify>,
    /// Whether the message meant to get no answer went by.
    lost: bool,
    sent: usize,
}

impl Rehearsal {
    pub fn new() -> Self {
        let mut chats: Vec<Chat> = [("alice", "Alice Example"), ("bob", "Bob Example")]
            .map(|(id, name)| Chat::new(id.to_owned(), name.to_owned()))
            .into();
        chats[0].unread = 2;
        let rows = vec![
            message("A1", "alice", "first", false, Delivery::None),
            message("A2", "alice", "second", true, Delivery::Read),
            message("B1", "bob", "hello", false, Delivery::None),
        ];
        let mut rehearsal = Self {
            events: vec![],
            changed: Arc::default(),
            lost: false,
            sent: 0,
            chats: chats.clone(),
            rows,
        };
        rehearsal.emit(Event::Chats(chats));
        rehearsal
    }

    fn emit(&mut self, event: Event) {
        self.events.push(event);
        self.changed.notify_one();
    }

    /// A new row, the way the application's worker announces one.
    fn file(&mut self, row: Message) {
        self.rows.push(row.clone());
        self.emit(Event::Messages {
            chat: row.chat.clone(),
            messages: vec![row],
            older: false,
            complete: false,
        });
    }

    fn send_text(&mut self, chat: String, text: String) {
        self.sent += 1;
        let id = format!("S{}", self.sent);
        match text.as_str() {
            "refuse this" => {
                return self.emit(Event::SendRefused {
                    chat,
                    quoting: None,
                    unsent: Unsent::Text(text),
                    reason: Refusal::Blocked,
                });
            }
            // As when the archive cannot store the row: nothing is said.
            "say this twice" if !self.lost => {
                self.lost = true;
                return;
            }
            "delete the first" => {
                self.rows.retain(|row| row.id != "A1");
                let id = "A1".to_owned();
                self.emit(Event::MessageDeleted {
                    chat: chat.clone(),
                    id,
                });
            }
            "clear this chat" => {
                self.rows.retain(|row| row.chat != chat);
                let cleared = chat.clone();
                self.emit(Event::ChatCleared {
                    chat: cleared,
                    through: i64::MAX,
                });
            }
            "lock this chat" => {
                if let Some(at) = self.chats.iter().position(|row| row.id == chat) {
                    self.chats[at].locked = true;
                    let locked = Box::new(self.chats[at].clone());
                    return self.emit(Event::ChatUpdated(locked));
                }
            }
            _ => {}
        }
        let mut row = message(&id, &chat, &text, true, Delivery::Pending);
        self.file(row.clone());
        for status in [Delivery::Sent, Delivery::Delivered] {
            row.status = status;
            self.emit(Event::MessageUpdated(Box::new(row.clone())));
        }
    }
}

impl App for Rehearsal {
    fn send(&mut self, command: Command) {
        match command {
            Command::ListChatShared { chat, request } => {
                let result = Ok(ChatMedia::collect(chat, vec![], 1));
                self.emit(Event::ChatShared { request, result });
            }
            Command::LoadChat { chat, .. } => {
                // Somebody writes just before the page: it is not the page.
                if chat == "alice" && !self.rows.iter().any(|row| row.id == "A3") {
                    self.file(message("A3", "alice", "third", false, Delivery::None));
                }
                let rows = self.rows.iter().filter(|row| row.chat == chat);
                let messages = rows.cloned().collect();
                self.emit(Event::Messages {
                    chat,
                    messages,
                    older: false,
                    complete: true,
                });
            }
            Command::MarkRead { chat, .. } => {
                if let Some(at) = self.chats.iter().position(|row| row.id == chat) {
                    self.chats[at].unread = 0;
                    let read = Box::new(self.chats[at].clone());
                    self.emit(Event::ChatUpdated(read));
                }
            }
            Command::SendText { chat, text, .. } => self.send_text(chat, text),
            _ => {}
        }
    }

    async fn changed(&mut self) {
        self.changed.notified().await;
    }

    fn poll(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
}

fn message(id: &str, chat: &str, text: &str, from_me: bool, status: Delivery) -> Message {
    Message {
        id: id.into(),
        chat: chat.into(),
        sender: "15550100@s.whatsapp.net".into(),
        sender_name: None,
        from_me,
        timestamp: 1_700_000_000,
        history_order: None,
        content: Content::text(text),
        status,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: vec![],
        edited: false,
        mentions: vec![],
        forwarded: false,
        thumbnail: None,
    }
}
