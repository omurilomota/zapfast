//! `Store` of the Blood and Odin versions, rule by rule and in the same order.

use zapfast_bridge::protocol::{Chat, Delivery, Message};

#[derive(Default)]
pub struct Store {
    pub chats: Vec<Chat>,
    pub messages: Vec<Message>,
}

impl Store {
    pub fn visible_chats(&self, unread_only: bool, query: &str) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.chats.len())
            .filter(|&ix| {
                let chat = &self.chats[ix];
                (!unread_only || chat.unread > 0) && matches_query(chat, query)
            })
            .collect();
        rows.sort_by(|&a, &b| {
            let newest = self.chats[b].last_activity;
            newest.cmp(&self.chats[a].last_activity)
        });
        rows
    }

    pub fn messages_in(&self, chat: &str) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.messages.len())
            .filter(|&ix| self.messages[ix].chat == chat)
            .collect();
        rows.sort_by_key(|&ix| self.messages[ix].timestamp);
        rows
    }

    pub fn find_chat(&self, id: &str) -> Option<usize> {
        self.chats.iter().position(|chat| chat.id == id)
    }

    fn find_message(&self, id: &str) -> Option<usize> {
        self.messages.iter().position(|message| message.id == id)
    }

    pub fn put_message(&mut self, client_id: Option<&str>, mut message: Message) {
        let Some(at) = self.find_chat(&message.chat) else {
            return;
        };
        let chat = &mut self.chats[at];
        if message.timestamp >= chat.last_activity {
            chat.last_activity = message.timestamp;
            chat.preview = message.text.clone();
        }
        let found = self
            .find_message(&message.id)
            .or_else(|| self.find_message(client_id?));
        match found {
            Some(ix) => {
                let before = self.messages[ix].delivery;
                if rank(before) > rank(message.delivery) {
                    message.delivery = before;
                }
                self.messages[ix] = message;
            }
            None => self.messages.push(message),
        }
    }

    pub fn put_snapshot(&mut self, chats: Vec<Chat>) {
        self.chats = chats;
        let held = std::mem::take(&mut self.messages);
        self.messages = held
            .into_iter()
            .filter(|message| self.find_chat(&message.chat).is_some())
            .collect();
    }

    pub fn put_chat(&mut self, chat: Chat) {
        match self.find_chat(&chat.id) {
            Some(ix) => self.chats[ix] = chat,
            None => self.chats.push(chat),
        }
    }

    pub fn put_history(&mut self, chat: &str, messages: Vec<Message>) {
        self.messages.retain(|message| {
            message.chat != chat || matches!(message.delivery, Delivery::Sending | Delivery::Failed)
        });
        for message in messages {
            self.put_message(None, message);
        }
    }
}

fn matches_query(chat: &Chat, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty()
        || chat.name.to_lowercase().contains(&needle)
        || chat.preview.to_lowercase().contains(&needle)
}

fn rank(delivery: Delivery) -> u8 {
    match delivery {
        Delivery::Failed => 0,
        Delivery::Sending => 1,
        Delivery::Sent => 2,
        Delivery::Delivered => 3,
        Delivery::Read => 4,
    }
}
