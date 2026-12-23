//! Turns the bridge's commands into the application's, and its events back.
//! Pure state: no thread, clock or queue of its own.
//!
//! The backend never names the command an event answers. It does take commands
//! in order, one at a time, and `ListChatShared` answers with the number it was
//! given. So each operation runs alone between two of those, and what the
//! backend says in between is its answer. The first also proves that the
//! backend is showing private content, without which it answers no read and
//! would send a message without saying so.

use std::collections::VecDeque;

use zapfast::backend::{Command as AppCommand, Event as AppEvent, Unsent};
use zapfast::model;
use zapfast_bridge::protocol::{
    Chat, ChatKind, Command, Delivery, ErrorCode, Event, MAX_TEXT_BYTES, Message,
};

/// Events for the bridge, each with the command it answers.
pub type Answers = Vec<(Option<u64>, Event)>;

struct Operation {
    id: u64,
    chat: String,
    kind: Kind,
    answered: bool,
}

enum Kind {
    Open,
    Send { text: String, client_id: String },
}

#[derive(Default)]
pub struct Adapter {
    /// The chats that may be shown. Locked ones never enter it, and messages
    /// of a chat outside it do not cross.
    chats: Vec<model::Chat>,
    /// Operations in the order they came; the first is with the backend.
    operations: VecDeque<Operation>,
    /// Whether the first operation was handed over, or only its first fence.
    running: bool,
    /// The number of the last fence sent.
    fence: u64,
    /// Whether the chat list came, and with it `Ready`.
    ready: bool,
    outgoing: Vec<AppCommand>,
}

impl Adapter {
    /// What the backend has to be told now.
    pub fn take_outgoing(&mut self) -> Vec<AppCommand> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn command(&mut self, id: u64, command: Command) -> Answers {
        match self.accept(id, command) {
            Ok(Some(event)) => vec![(Some(id), event)],
            Ok(None) => vec![],
            Err(code) => vec![(Some(id), Event::Error { code })],
        }
    }

    fn accept(&mut self, id: u64, command: Command) -> Result<Option<Event>, ErrorCode> {
        let (chat, kind) = match command {
            Command::Refresh => return Ok(Some(self.snapshot())),
            Command::SelectChat { chat } => (chat, Kind::Open),
            Command::SendText {
                chat,
                text,
                client_id,
            } => (chat, Kind::Send { text, client_id }),
        };
        let row = self.chats.iter().find(|row| row.id == chat);
        let row = row.ok_or(ErrorCode::UnknownChat)?;
        if let Kind::Send { text, .. } = &kind {
            if row.read_only || row.kind == model::ChatKind::Broadcast {
                return Err(ErrorCode::ReadOnlyChat);
            }
            if text.trim().is_empty() {
                return Err(ErrorCode::EmptyText);
            }
            if text.len() > MAX_TEXT_BYTES {
                return Err(ErrorCode::TextTooLong);
            }
        }
        self.operations.push_back(Operation {
            id,
            chat,
            kind,
            answered: false,
        });
        if self.operations.len() == 1 {
            self.send_fence();
        }
        Ok(None)
    }

    /// No chat has an empty id, so there is nothing to look up or answer with.
    fn send_fence(&mut self) {
        self.fence += 1;
        self.outgoing.push(AppCommand::ListChatShared {
            chat: String::new(),
            request: self.fence,
        });
    }

    fn fence_reached(&mut self) -> Answers {
        let Some(operation) = self.operations.front() else {
            return vec![];
        };
        // It may have been locked or removed while the operation waited.
        let shown = self.shows(&operation.chat);
        if !self.running && shown {
            let chat = operation.chat.clone();
            match &operation.kind {
                Kind::Open => self.outgoing.extend([
                    AppCommand::LoadChat {
                        chat: chat.clone(),
                        before: None,
                    },
                    // Read here, without telling the sender.
                    AppCommand::MarkRead {
                        chat,
                        receipts: false,
                    },
                ]),
                Kind::Send { text, .. } => self.outgoing.push(AppCommand::SendText {
                    chat,
                    text: text.clone(),
                    quoting: None,
                    mentions: vec![],
                    preview: None,
                }),
            }
            self.running = true;
            self.send_fence();
            return vec![];
        }
        let ran = std::mem::take(&mut self.running);
        let done = self.operations.pop_front();
        if !self.operations.is_empty() {
            self.send_fence();
        }
        let Some(done) = done.filter(|done| !done.answered) else {
            return vec![];
        };
        let code = match done.kind {
            // The backend sends even what it could not file, so this is not
            // known to have failed.
            Kind::Send { .. } if ran => ErrorCode::Unconfirmed,
            _ if !shown => ErrorCode::UnknownChat,
            _ => ErrorCode::Unavailable,
        };
        vec![(Some(done.id), Event::Error { code })]
    }

    /// The operation the backend is on, if it is in `chat` and unanswered.
    fn current(&mut self, chat: &str) -> Option<&mut Operation> {
        let running = self.running;
        self.operations
            .front_mut()
            .filter(|operation| running && !operation.answered && operation.chat == chat)
    }

    pub fn event(&mut self, event: AppEvent) -> Answers {
        match event {
            AppEvent::ChatShared { request, .. } if request == self.fence => self.fence_reached(),
            AppEvent::Chats(chats) | AppEvent::BlocklistMapped { chats, .. } => {
                self.chats = chats;
                self.chats.retain(|row| !row.locked);
                let mut answers = vec![(None, self.snapshot())];
                if !std::mem::replace(&mut self.ready, true) {
                    answers.insert(0, (None, Event::Ready));
                }
                answers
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
            AppEvent::ChatCleared { chat, .. } if self.shows(&chat) => {
                let messages = vec![];
                vec![(None, Event::Messages { chat, messages })]
            }
            AppEvent::MessageDeleted { chat, id, .. } if self.shows(&chat) => {
                vec![(None, Event::MessageDeleted { chat, id })]
            }
            AppEvent::Messages {
                chat,
                messages,
                older,
                complete,
            } if self.shows(&chat) => self.messages(chat, &messages, older, complete),
            AppEvent::MessageUpdated(row) if self.shows(&row.chat) => vec![updated(&row)],
            AppEvent::Incoming { message: row, .. } if self.shows(&row.chat) => {
                vec![updated(&row)]
            }
            AppEvent::SendRefused {
                chat,
                unsent: Unsent::Text(_),
                ..
            } => {
                let sending = self
                    .current(&chat)
                    .filter(|operation| matches!(operation.kind, Kind::Send { .. }));
                let id = sending.map(|operation| {
                    operation.answered = true;
                    operation.id
                });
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

    /// The backend uses one event for a page and for a new row, while the
    /// protocol's `messages` replaces the whole history. It announces a new row
    /// alone and as not complete; a page is either complete or full.
    fn messages(
        &mut self,
        chat: String,
        rows: &[model::Message],
        older: bool,
        complete: bool,
    ) -> Answers {
        let is_page = !older && (complete || rows.len() != 1);
        if let Some(operation) = self.current(&chat) {
            match &operation.kind {
                Kind::Open if is_page => {
                    operation.answered = true;
                    let id = Some(operation.id);
                    let messages = rows.iter().map(message).collect();
                    return vec![(id, Event::Messages { chat, messages })];
                }
                // Only a send files a pending row, and only this one is under
                // way.
                Kind::Send { client_id, .. } if !is_page && !older => {
                    if let [row] = rows
                        && row.from_me
                        && row.status == model::Delivery::Pending
                    {
                        let client_id = Some(client_id.clone());
                        operation.answered = true;
                        let message = message(row);
                        let event = Event::MessageUpdated { client_id, message };
                        return vec![(Some(operation.id), event)];
                    }
                }
                _ => {}
            }
        }
        rows.iter().map(updated).collect()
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
}

fn updated(row: &model::Message) -> (Option<u64>, Event) {
    let message = message(row);
    let client_id = None;
    (None, Event::MessageUpdated { client_id, message })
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
    use zapfast::backend::Refusal;
    use zapfast::model::{ChatMedia, Content};

    const CHAT: &str = "15550100@s.whatsapp.net";

    fn row(id: &str, text: &str, from_me: bool, status: model::Delivery) -> model::Message {
        model::Message {
            id: id.into(),
            chat: CHAT.into(),
            sender: CHAT.into(),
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

    fn rows(messages: Vec<model::Message>, older: bool, complete: bool) -> AppEvent {
        AppEvent::Messages {
            chat: CHAT.into(),
            messages,
            older,
            complete,
        }
    }

    fn pending(id: &str, text: &str) -> AppEvent {
        let row = row(id, text, true, model::Delivery::Pending);
        rows(vec![row], false, false)
    }

    fn listed() -> Adapter {
        let mut adapter = Adapter::default();
        let chat = model::Chat::new(CHAT.into(), "Alice Example".into());
        let answers = adapter.event(AppEvent::Chats(vec![chat]));
        assert!(matches!(
            answers.as_slice(),
            [(None, Event::Ready), (None, Event::Snapshot { .. })]
        ));
        adapter
    }

    /// Answers the fence the adapter is waiting at.
    fn fence(adapter: &mut Adapter) -> Answers {
        let result = Ok(ChatMedia::collect(String::new(), vec![], 1));
        let request = adapter.fence;
        adapter.event(AppEvent::ChatShared { request, result })
    }

    fn send(adapter: &mut Adapter, id: u64, text: &str) -> Answers {
        let command = Command::SendText {
            chat: CHAT.into(),
            text: text.into(),
            client_id: format!("local-{id}"),
        };
        adapter.command(id, command)
    }

    fn select(adapter: &mut Adapter, id: u64) -> Answers {
        adapter.command(id, Command::SelectChat { chat: CHAT.into() })
    }

    fn sent_texts(adapter: &mut Adapter) -> usize {
        let is_send = |command: &AppCommand| matches!(command, AppCommand::SendText { .. });
        let outgoing = adapter.take_outgoing();
        outgoing.iter().filter(|command| is_send(command)).count()
    }

    fn failed(id: u64, code: ErrorCode) -> Answers {
        vec![(Some(id), Event::Error { code })]
    }

    #[test]
    fn equal_texts_are_answered_one_by_one_and_a_lost_one_does_not_take_the_next() {
        let mut adapter = listed();
        for id in 1..=3 {
            assert!(send(&mut adapter, id, "same").is_empty());
        }
        assert_eq!(sent_texts(&mut adapter), 0, "the fence goes first");
        fence(&mut adapter);
        assert_eq!(sent_texts(&mut adapter), 1, "one send at a time");
        // The backend says nothing about the first.
        assert_eq!(fence(&mut adapter), failed(1, ErrorCode::Unconfirmed));

        fence(&mut adapter);
        let answers = adapter.event(pending("B", "same"));
        assert!(
            matches!(&answers[..], [(Some(2), Event::MessageUpdated { client_id: Some(client), message })]
                if client == "local-2" && message.id == "B" && message.delivery == Delivery::Sending)
        );
        assert!(fence(&mut adapter).is_empty());

        fence(&mut adapter);
        let refused = adapter.event(AppEvent::SendRefused {
            chat: CHAT.into(),
            quoting: None,
            unsent: Unsent::Text("same".into()),
            reason: Refusal::Offline,
        });
        assert_eq!(refused, failed(3, ErrorCode::Unavailable));
        assert!(fence(&mut adapter).is_empty());
        assert!(adapter.operations.is_empty());
    }

    #[test]
    fn a_page_is_told_from_new_rows_and_older_history() {
        let mut adapter = listed();
        select(&mut adapter, 7);
        fence(&mut adapter);
        assert!(matches!(
            adapter.take_outgoing().as_slice(),
            [
                AppCommand::ListChatShared { .. },
                AppCommand::LoadChat { before: None, .. },
                AppCommand::MarkRead {
                    receipts: false,
                    ..
                },
                AppCommand::ListChatShared { .. },
            ]
        ));
        let hello = || row("A", "hello", false, model::Delivery::None);
        for other in [
            rows(vec![hello()], false, false),
            rows(vec![hello(), hello()], true, false),
        ] {
            for (id, event) in adapter.event(other) {
                assert!(id.is_none() && matches!(event, Event::MessageUpdated { .. }));
            }
        }
        let page = adapter.event(rows(vec![hello()], false, true));
        assert!(
            matches!(&page[..], [(Some(7), Event::Messages { messages, .. })]
                if messages[0].text == "hello" && messages[0].sender.is_empty()),
            "an address is not a name"
        );
        assert!(fence(&mut adapter).is_empty());

        select(&mut adapter, 8);
        fence(&mut adapter);
        assert_eq!(fence(&mut adapter), failed(8, ErrorCode::Unavailable));
    }

    #[test]
    fn rows_pending_from_before_answer_nothing() {
        let mut adapter = listed();
        let update = |answers: Answers| {
            matches!(
                &answers[..],
                [(
                    None,
                    Event::MessageUpdated {
                        client_id: None,
                        ..
                    }
                )]
            )
        };
        assert!(update(adapter.event(pending("old", "same"))));
        send(&mut adapter, 1, "same");
        assert!(
            update(adapter.event(pending("old", "same"))),
            "not sent yet"
        );
        fence(&mut adapter);
        let old = row("old", "same", true, model::Delivery::Pending);
        assert!(update(adapter.event(rows(vec![old], true, false))));
        assert_eq!(adapter.event(pending("new", "same"))[0].0, Some(1));
    }

    #[test]
    fn a_stale_fence_changes_nothing() {
        let mut adapter = listed();
        send(&mut adapter, 1, "hi");
        let result = Ok(ChatMedia::collect(String::new(), vec![], 1));
        let request = adapter.fence - 1;
        adapter.event(AppEvent::ChatShared { request, result });
        assert_eq!(sent_texts(&mut adapter), 0);
    }

    #[test]
    fn a_chat_that_gets_locked_disappears_with_what_was_waiting_for_it() {
        let mut locked = model::Chat::new(CHAT.into(), "Alice Example".into());
        locked.locked = true;
        let mapped = AppEvent::BlocklistMapped {
            from: "1@lid".into(),
            to: CHAT.into(),
            chats: vec![locked.clone()],
            state: Default::default(),
        };
        for event in [AppEvent::ChatUpdated(Box::new(locked)), mapped] {
            let mut adapter = listed();
            send(&mut adapter, 1, "secret");
            let empty = Event::Snapshot { chats: vec![] };
            assert_eq!(adapter.event(event), [(None, empty)]);
            assert_eq!(fence(&mut adapter), failed(1, ErrorCode::UnknownChat));
            assert_eq!(sent_texts(&mut adapter), 0);
            let new = row("A", "hidden", false, model::Delivery::None);
            assert!(
                adapter
                    .event(rows(vec![new.clone()], false, false))
                    .is_empty()
            );
            assert!(
                adapter
                    .event(AppEvent::MessageUpdated(Box::new(new)))
                    .is_empty()
            );
            assert_eq!(select(&mut adapter, 2), failed(2, ErrorCode::UnknownChat));
        }
    }

    #[test]
    fn private_text_in_errors_stays_behind() {
        let answers = listed().event(AppEvent::Error("private detail".into()));
        let code = ErrorCode::Unavailable;
        assert_eq!(answers, [(None, Event::Error { code })]);
    }

    #[test]
    fn channels_are_read_only() {
        let mut adapter = Adapter::default();
        let id = "1@newsletter";
        let channel = model::Chat::new(id.into(), "News".into());
        adapter.event(AppEvent::Chats(vec![channel]));
        let command = Command::SendText {
            chat: id.into(),
            text: "hi".into(),
            client_id: "local-1".into(),
        };
        let answers = adapter.command(1, command);
        assert_eq!(answers, failed(1, ErrorCode::ReadOnlyChat));
        assert!(adapter.take_outgoing().is_empty());
    }
}
