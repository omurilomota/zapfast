//! ZapFast's real [`Backend`] behind the experiment's C ABI. Reading chats and
//! sending text only: whatever the protocol has no message for is dropped here.
//!
//! The backend never names the command an event answers, so this module pairs
//! them itself: a page with the chat that asked for one, a new message with
//! the oldest unanswered send of the same text.

use std::time::{Duration, Instant};

use zapfast::backend::{Backend, Command as AppCommand, Event as AppEvent, Unsent};
use zapfast::model;
use zapfast_bridge::protocol::{
    Chat, ChatKind, Command, CommandEnvelope, Delivery, ErrorCode, Event, MAX_TEXT_BYTES, Message,
};
use zapfast_bridge::{Bridge, Events, Io};

/// How often the backend's queue is read. Its `Waker` could replace this.
const POLL: Duration = Duration::from_millis(20);
/// Shorter than the bridge's own wait in `zfb_destroy`.
const STOP: Duration = Duration::from_secs(4);

/// Hands `backend` to a bridge worker and returns the handle for the C ABI.
/// The caller keeps the startup permit, and with it the decision to open an
/// account at all.
pub fn start(backend: Backend) -> std::io::Result<u64> {
    let bridge = Bridge::start(move |io| serve(Owned(backend), io))?;
    Ok(zapfast_bridge::register(bridge))
}

/// Stops the runtime however the worker ends, a panic included.
struct Owned(Backend);

impl Drop for Owned {
    fn drop(&mut self) {
        self.0.request_shutdown();
        self.0.wait_for_shutdown(Instant::now() + STOP);
    }
}

async fn serve(backend: Owned, mut io: Io) {
    let mut adapter = Adapter::default();
    let mut tick = tokio::time::interval(POLL);
    loop {
        tokio::select! {
            command = io.commands.recv() => {
                let Some(CommandEnvelope { id, command, .. }) = command else { return };
                let offline = backend.0.is_offline();
                match adapter.command(id, command, offline) {
                    Ok((commands, answers)) => {
                        for command in commands { backend.0.send(command); }
                        if !send(&mut io.events, answers).await { return }
                    }
                    Err(code) => {
                        if !io.events.send(Some(id), Event::Error { code }).await { return }
                    }
                }
            }
            _ = tick.tick() => {
                for event in backend.0.poll() {
                    if !send(&mut io.events, adapter.event(event)).await { return }
                }
            }
        }
    }
}

type Answers = Vec<(Option<u64>, Event)>;

async fn send(events: &mut Events, answers: Answers) -> bool {
    for (id, event) in answers {
        if !events.send(id, event).await {
            return false;
        }
    }
    true
}

struct Unacknowledged {
    id: u64,
    chat: String,
    text: String,
    client_id: String,
}

#[derive(Default)]
struct Adapter {
    /// The chats that may be shown. Locked ones never enter it, and messages
    /// of a chat outside it do not cross.
    chats: Vec<model::Chat>,
    /// Chats asked for, with the command that did.
    opening: Vec<(u64, String)>,
    sending: Vec<Unacknowledged>,
}

impl Adapter {
    fn command(
        &mut self,
        id: u64,
        command: Command,
        offline: bool,
    ) -> Result<(Vec<AppCommand>, Answers), ErrorCode> {
        let chat = match &command {
            Command::Refresh => return Ok((vec![], vec![(Some(id), self.snapshot())])),
            Command::SelectChat { chat } | Command::SendText { chat, .. } => chat,
        };
        let row = self.chats.iter().find(|row| row.id == *chat);
        let row = row.ok_or(ErrorCode::UnknownChat)?;
        let read_only = row.read_only || row.kind == model::ChatKind::Broadcast;
        if offline {
            return Err(ErrorCode::Unavailable);
        }
        let commands = match command {
            Command::Refresh => vec![],
            Command::SelectChat { chat } => {
                self.opening.push((id, chat.clone()));
                vec![
                    AppCommand::LoadChat {
                        chat: chat.clone(),
                        before: None,
                    },
                    // Read here, without telling the sender.
                    AppCommand::MarkRead {
                        chat,
                        receipts: false,
                    },
                ]
            }
            Command::SendText {
                chat,
                text,
                client_id,
            } => {
                if read_only {
                    return Err(ErrorCode::ReadOnlyChat);
                }
                if text.trim().is_empty() {
                    return Err(ErrorCode::EmptyText);
                }
                if text.len() > MAX_TEXT_BYTES {
                    return Err(ErrorCode::TextTooLong);
                }
                self.sending.push(Unacknowledged {
                    id,
                    chat: chat.clone(),
                    text: text.clone(),
                    client_id,
                });
                vec![AppCommand::SendText {
                    chat,
                    text,
                    quoting: None,
                    mentions: vec![],
                    preview: None,
                }]
            }
        };
        Ok((commands, vec![]))
    }

    fn event(&mut self, event: AppEvent) -> Answers {
        match event {
            AppEvent::Link(status) if status.is_connected() => vec![(None, Event::Ready)],
            AppEvent::Chats(chats) => {
                self.chats = chats;
                self.chats.retain(|row| !row.locked);
                vec![(None, self.snapshot())]
            }
            AppEvent::ChatUpdated(row) if row.locked => self.remove(&row.id),
            AppEvent::ChatUpdated(row) => {
                let shown = chat(&row);
                match self.chats.iter_mut().find(|known| known.id == row.id) {
                    Some(known) => *known = *row,
                    None => self.chats.push(*row),
                }
                vec![(None, Event::ChatUpdated { chat: shown })]
            }
            AppEvent::ChatRemoved { chat } => self.remove(&chat),
            AppEvent::Messages { chat, .. } if !self.shows(&chat) => vec![],
            AppEvent::MessageUpdated(row) if !self.shows(&row.chat) => vec![],
            AppEvent::Incoming { chat, .. } if !self.shows(&chat) => vec![],
            AppEvent::Messages {
                chat,
                messages,
                older,
                complete,
            } => {
                // The backend uses one event for a page and for a single new
                // row; the protocol's `messages` replaces the whole history. A
                // page of one row can only be a whole chat.
                let page = !older && (complete || messages.len() != 1);
                let asked = self.opening.iter().position(|(_, asked)| *asked == chat);
                match asked.filter(|_| page) {
                    Some(at) => {
                        let (id, _) = self.opening.remove(at);
                        let messages = messages.iter().map(message).collect();
                        vec![(Some(id), Event::Messages { chat, messages })]
                    }
                    None => messages.iter().map(|row| self.updated(row)).collect(),
                }
            }
            AppEvent::MessageUpdated(row) => vec![self.updated(&row)],
            AppEvent::Incoming { message: row, .. } => vec![self.updated(&row)],
            AppEvent::SendRefused {
                chat,
                unsent: Unsent::Text(text),
                ..
            } => {
                let id = self.settle(&chat, &text).map(|sent| sent.id);
                let code = ErrorCode::Unavailable;
                vec![(id, Event::Error { code })]
            }
            // Its text may quote private data, so only the fact crosses.
            AppEvent::Error(_) => {
                let code = ErrorCode::Unavailable;
                vec![(None, Event::Error { code })]
            }
            _ => vec![],
        }
    }

    fn shows(&self, chat: &str) -> bool {
        self.chats.iter().any(|row| row.id == chat)
    }

    fn remove(&mut self, chat: &str) -> Answers {
        self.chats.retain(|row| row.id != chat);
        vec![(None, self.snapshot())]
    }

    fn snapshot(&self) -> Event {
        let chats = self.chats.iter().map(chat).collect();
        Event::Snapshot { chats }
    }

    fn updated(&mut self, row: &model::Message) -> (Option<u64>, Event) {
        let message = message(row);
        let sent = (row.from_me && row.status == model::Delivery::Pending)
            .then(|| self.settle(&message.chat, &message.text))
            .flatten();
        let id = sent.as_ref().map(|sent| sent.id);
        let client_id = sent.map(|sent| sent.client_id);
        (id, Event::MessageUpdated { client_id, message })
    }

    fn settle(&mut self, chat: &str, text: &str) -> Option<Unacknowledged> {
        let at = self
            .sending
            .iter()
            .position(|sent| sent.chat == chat && sent.text == text)?;
        Some(self.sending.remove(at))
    }
}

fn chat(row: &model::Chat) -> Chat {
    Chat {
        id: row.id.clone(),
        name: row.name.clone(),
        kind: match row.kind {
            model::ChatKind::Direct => ChatKind::Direct,
            model::ChatKind::Group => ChatKind::Group,
            model::ChatKind::Broadcast => ChatKind::Channel,
        },
        last_activity: row.last_activity,
        unread: row.unread,
        favorite: row.favorite,
        preview: row
            .last
            .as_ref()
            .map_or_else(String::new, |last| last.summary.clone()),
    }
}

fn message(row: &model::Message) -> Message {
    Message {
        id: row.id.clone(),
        chat: row.chat.clone(),
        from_me: row.from_me,
        // Without a name the sender is only an address, which is not for show.
        sender: row.sender_name.clone().unwrap_or_default(),
        text: match &row.content {
            model::Content::Text { text, .. } | model::Content::Interactive { text, .. } => {
                text.clone()
            }
            other => other.full_summary(),
        },
        timestamp: row.timestamp,
        delivery: match row.status {
            model::Delivery::Pending => Delivery::Sending,
            // The protocol has no "received"; the UI shows no state for it.
            model::Delivery::None | model::Delivery::Delivered => Delivery::Delivered,
            model::Delivery::Sent => Delivery::Sent,
            model::Delivery::Read | model::Delivery::Played => Delivery::Read,
            model::Delivery::Failed => Delivery::Failed,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_become_the_applications_own() {
        let mut adapter = Adapter {
            chats: vec![model::Chat::new("1@g.us".into(), "Example".into())],
            ..Adapter::default()
        };
        let select = Command::SelectChat {
            chat: "1@g.us".into(),
        };
        let (commands, _) = adapter.command(1, select.clone(), false).unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                AppCommand::LoadChat { before: None, .. },
                AppCommand::MarkRead {
                    receipts: false,
                    ..
                }
            ]
        ));
        let text = Command::SendText {
            chat: "1@g.us".into(),
            text: "hi".into(),
            client_id: "local-2".into(),
        };
        let (commands, _) = adapter.command(2, text, false).unwrap();
        assert!(
            matches!(commands.as_slice(), [AppCommand::SendText { chat, text, .. }] if chat == "1@g.us" && text == "hi")
        );
        assert_eq!(
            adapter.command(3, select, true).unwrap_err(),
            ErrorCode::Unavailable
        );
    }
}
