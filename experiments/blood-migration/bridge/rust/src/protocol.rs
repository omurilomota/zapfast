//! JSON messages carried over the C ABI. The Blood side of the same shapes is
//! `blood/zapfast_poc/src/protocol.blood`.

use serde::{Deserialize, Serialize};

/// Bumped on any incompatible change to the messages below.
pub const PROTOCOL_VERSION: u32 = 1;
/// Longest accepted command or configuration, in bytes.
pub const MAX_COMMAND_BYTES: usize = 256 * 1024;
/// Longest accepted message text, in bytes.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Longest event handed to the caller, in bytes.
pub const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    Direct,
    Group,
    Channel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Sending,
    Sent,
    Delivered,
    Read,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub name: String,
    pub kind: ChatKind,
    pub last_activity: i64,
    pub unread: u32,
    pub favorite: bool,
    pub preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub chat: String,
    pub from_me: bool,
    pub sender: String,
    pub text: String,
    pub timestamp: i64,
    pub delivery: Delivery,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Asks for a fresh `snapshot`.
    Refresh,
    /// Opens a chat: answered by `messages`, and by `chat_updated` when that
    /// cleared its unread count.
    SelectChat { chat: String },
    /// Sends text. `client_id` is the id the UI gave its optimistic row; it
    /// comes back in the first `message_updated`.
    SendText {
        chat: String,
        text: String,
        client_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    UnknownChat,
    ReadOnlyChat,
    EmptyText,
    TextTooLong,
    EventTooLarge,
    /// The backend cannot do this now, for example while offline.
    Unavailable,
    /// The backend took a message without saying what became of it. It may
    /// have been sent, so sending it again could send it twice.
    Unconfirmed,
    /// The worker stopped by panicking. No further events follow.
    WorkerFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Ready,
    Snapshot {
        chats: Vec<Chat>,
    },
    ChatUpdated {
        chat: Chat,
    },
    Messages {
        chat: String,
        messages: Vec<Message>,
    },
    MessageUpdated {
        client_id: Option<String>,
        message: Message,
    },
    MessageDeleted {
        chat: String,
        id: String,
    },
    Error {
        code: ErrorCode,
    },
    /// The worker ended after a shutdown request.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub v: u32,
    /// Chosen by the caller and echoed in every event the command causes.
    pub id: u64,
    pub command: Command,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub v: u32,
    pub command_id: Option<u64>,
    pub event: Event,
}

/// Options for the synthetic backend, the only one `zfb_create` can start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub v: u32,
    /// Extra generated chats after the five fixed ones.
    pub extra_chats: u32,
    /// Generated messages added to every chat.
    pub extra_messages: u32,
    /// Pause before a sent message turns delivered.
    pub delivery_delay_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            v: PROTOCOL_VERSION,
            extra_chats: 0,
            extra_messages: 0,
            delivery_delay_ms: 20,
        }
    }
}

impl Config {
    /// Whether the options are of this version and within the size limits.
    pub fn is_valid(&self) -> bool {
        self.v == PROTOCOL_VERSION
            && self.extra_chats <= 20_000
            && self.extra_messages <= 20_000
            && self.delivery_delay_ms <= 60_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_have_the_documented_wire_form() {
        let json = r#"{"v":1,"id":7,"command":{"type":"send_text","chat":"a","text":"hi","client_id":"c1"}}"#;
        let parsed: CommandEnvelope = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.id, 7);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), json);
    }

    #[test]
    fn events_have_the_documented_wire_form() {
        let event = EventEnvelope {
            v: 1,
            command_id: None,
            event: Event::Error {
                code: ErrorCode::UnknownChat,
            },
        };
        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            r#"{"v":1,"command_id":null,"event":{"type":"error","code":"unknown_chat"}}"#
        );
    }

    #[test]
    fn config_limits_are_enforced() {
        assert!(Config::default().is_valid());
        let other_version = Config {
            v: 2,
            ..Config::default()
        };
        assert!(!other_version.is_valid());
        let oversized = Config {
            extra_chats: 20_001,
            ..Config::default()
        };
        assert!(!oversized.is_valid());
        assert!(serde_json::from_str::<Config>(r#"{"v":1,"surprise":true}"#).is_err());
    }
}
