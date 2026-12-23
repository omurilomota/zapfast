//! The synthetic backend: invented chats held in memory. It opens no account,
//! file or connection.

use std::collections::HashMap;
use std::time::Duration;

use crate::bridge::{Events, Io};
use crate::protocol::{
    Chat, ChatKind, Command, CommandEnvelope, Config, Delivery, ErrorCode, Event, MAX_TEXT_BYTES,
    Message,
};

const EPOCH: i64 = 1_700_000_000;

struct Mock {
    chats: Vec<Chat>,
    messages: HashMap<String, Vec<Message>>,
    next_id: u64,
}

/// Serves commands until the queue closes.
pub async fn run(config: Config, mut io: Io) {
    let mut mock = Mock::new(&config);
    let delay = Duration::from_millis(config.delivery_delay_ms);
    let (delivered_tx, mut delivered) = tokio::sync::mpsc::unbounded_channel::<Message>();
    let chats = mock.chats.clone();
    if !io.events.send(None, Event::Ready).await
        || !io.events.send(None, Event::Snapshot { chats }).await
    {
        return;
    }
    loop {
        tokio::select! {
            command = io.commands.recv() => {
                let Some(CommandEnvelope { id, command, .. }) = command else { return };
                match mock.handle(command) {
                    Ok(events) => {
                        for event in events {
                            if let Event::MessageUpdated { message, .. } = &event {
                                let message = message.clone();
                                let tx = delivered_tx.clone();
                                tokio::spawn(async move {
                                    tokio::time::sleep(delay).await;
                                    let _ = tx.send(message);
                                });
                            }
                            if !io.events.send(Some(id), event).await { return }
                        }
                    }
                    Err(code) => {
                        if !io.events.send(Some(id), Event::Error { code }).await { return }
                    }
                }
            }
            Some(message) = delivered.recv() => {
                if !mock.deliver(message, &mut io.events).await { return }
            }
        }
    }
}

impl Mock {
    fn new(config: &Config) -> Self {
        let mut chats = vec![
            chat(
                "demo-alice",
                "Alice Example",
                ChatKind::Direct,
                300,
                2,
                true,
            ),
            chat("demo-team", "Team Project", ChatKind::Group, 200, 5, false),
            chat("demo-bob", "Bob Example", ChatKind::Direct, 100, 0, false),
            chat("demo-news", "City News", ChatKind::Channel, 50, 0, false),
            chat("demo-carol", "Carol Example", ChatKind::Direct, 0, 1, true),
        ];
        for n in 0..config.extra_chats {
            chats.push(chat(
                &format!("demo-extra-{n}"),
                &format!("Synthetic {n}"),
                if n % 4 == 0 {
                    ChatKind::Group
                } else {
                    ChatKind::Direct
                },
                -1 - i64::from(n),
                n % 3,
                n % 7 == 0,
            ));
        }
        let mut next_id = 0;
        let mut messages = HashMap::new();
        for chat in &mut chats {
            let count = 2 + config.extra_messages;
            let rows: Vec<Message> = (0..count)
                .map(|n| {
                    next_id += 1;
                    let from_me = n % 2 == 1;
                    Message {
                        id: format!("mock-{next_id}"),
                        chat: chat.id.clone(),
                        from_me,
                        sender: if from_me {
                            "You".to_owned()
                        } else {
                            chat.name.clone()
                        },
                        text: format!("Synthetic message {} of {count}", n + 1),
                        timestamp: chat.last_activity - i64::from(count - 1 - n),
                        delivery: Delivery::Read,
                    }
                })
                .collect();
            chat.preview = rows.last().map(|row| row.text.clone()).unwrap_or_default();
            messages.insert(chat.id.clone(), rows);
        }
        Self {
            chats,
            messages,
            next_id,
        }
    }

    fn handle(&mut self, command: Command) -> Result<Vec<Event>, ErrorCode> {
        match command {
            Command::Refresh => Ok(vec![Event::Snapshot {
                chats: self.chats.clone(),
            }]),
            Command::SelectChat { chat } => {
                let index = self.index_of(&chat)?;
                let messages = self.messages.get(&chat).cloned().unwrap_or_default();
                let mut events = vec![Event::Messages { chat, messages }];
                let row = &mut self.chats[index];
                if row.unread > 0 {
                    row.unread = 0;
                    events.push(Event::ChatUpdated { chat: row.clone() });
                }
                Ok(events)
            }
            Command::SendText {
                chat,
                text,
                client_id,
            } => {
                let index = self.index_of(&chat)?;
                if self.chats[index].kind == ChatKind::Channel {
                    return Err(ErrorCode::ReadOnlyChat);
                }
                if text.trim().is_empty() {
                    return Err(ErrorCode::EmptyText);
                }
                if text.len() > MAX_TEXT_BYTES {
                    return Err(ErrorCode::TextTooLong);
                }
                self.next_id += 1;
                // Newer than everything else, so the chat moves to the top.
                let newest = self.chats.iter().map(|row| row.last_activity).max();
                let timestamp = newest.unwrap_or(EPOCH) + 1;
                let message = Message {
                    id: format!("mock-{}", self.next_id),
                    chat: chat.clone(),
                    from_me: true,
                    sender: "You".to_owned(),
                    text,
                    timestamp,
                    delivery: Delivery::Sent,
                };
                let row = &mut self.chats[index];
                row.last_activity = timestamp;
                row.preview = message.text.clone();
                let row = row.clone();
                self.messages.entry(chat).or_default().push(message.clone());
                Ok(vec![
                    Event::MessageUpdated {
                        client_id: Some(client_id),
                        message,
                    },
                    Event::ChatUpdated { chat: row },
                ])
            }
        }
    }

    async fn deliver(&mut self, mut message: Message, events: &mut Events) -> bool {
        message.delivery = Delivery::Delivered;
        if let Some(rows) = self.messages.get_mut(&message.chat)
            && let Some(row) = rows.iter_mut().rev().find(|row| row.id == message.id)
        {
            row.delivery = Delivery::Delivered;
        }
        let event = Event::MessageUpdated {
            client_id: None,
            message,
        };
        events.send(None, event).await
    }

    fn index_of(&self, chat: &str) -> Result<usize, ErrorCode> {
        self.chats
            .iter()
            .position(|row| row.id == chat)
            .ok_or(ErrorCode::UnknownChat)
    }
}

fn chat(id: &str, name: &str, kind: ChatKind, age: i64, unread: u32, favorite: bool) -> Chat {
    Chat {
        id: id.to_owned(),
        name: name.to_owned(),
        kind,
        last_activity: EPOCH + age,
        unread,
        favorite,
        preview: String::new(),
    }
}
