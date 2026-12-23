//! The Rust side of the comparison in `SPEC.md`: the same rules and the same
//! window as the Blood and Odin versions, with ZapFast's own toolkit.

pub mod store;
pub mod view;

use zapfast_bridge::protocol::{Event, EventEnvelope, PROTOCOL_VERSION};
use zapfast_bridge::{ZFB_EMPTY, ZFB_OK, zfb_buffer_copy, zfb_buffer_free, zfb_poll_event};

/// Reads the version first and the envelope second, as the other two do.
pub fn decode(json: &[u8]) -> EventEnvelope {
    #[derive(serde::Deserialize)]
    struct Versioned {
        v: u32,
    }
    let head: Versioned = serde_json::from_slice(json).unwrap();
    assert_eq!(head.v, PROTOCOL_VERSION);
    serde_json::from_slice(json).unwrap()
}

/// The handle and length of the next event, if there is one.
pub fn take(bridge: u64) -> Option<(u64, u64)> {
    let (mut buffer, mut len) = (0, 0);
    // SAFETY: both point to local variables.
    match unsafe { zfb_poll_event(bridge, &mut buffer, &mut len) } {
        ZFB_OK => Some((buffer, len)),
        ZFB_EMPTY => None,
        status => panic!("the bridge refused: {status}"),
    }
}

pub fn copy((buffer, len): (u64, u64)) -> Vec<u8> {
    let mut bytes = vec![0; len as usize];
    // SAFETY: `bytes` is writable for its whole length.
    let status = unsafe { zfb_buffer_copy(buffer, bytes.as_mut_ptr(), bytes.len()) };
    assert_eq!(status, ZFB_OK);
    zfb_buffer_free(buffer);
    bytes
}

pub fn apply(store: &mut store::Store, event: Event) {
    match event {
        Event::Snapshot { chats } => store.put_snapshot(chats),
        Event::ChatUpdated { chat } => store.put_chat(chat),
        Event::Messages { chat, messages } => store.put_history(&chat, messages),
        Event::MessageUpdated { client_id, message } => {
            store.put_message(client_id.as_deref(), message);
        }
        Event::MessageDeleted { chat, id } => store
            .messages
            .retain(|message| message.chat != chat || message.id != id),
        Event::Ready | Event::Error { .. } | Event::Stopped => {}
    }
}
