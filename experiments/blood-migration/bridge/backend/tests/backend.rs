//! The application's `Backend` driven through the C functions. Nothing here
//! grants the startup permit, so no archive, keyring or connection is opened.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zapfast::backend::{Backend, Event, LinkStatus, Refusal, Unsent, Waker};
use zapfast::i18n::Locale;
use zapfast::model::{AccountId, ChatKind, Content, Delivery, Message};
use zapfast_bridge::*;

const CHAT: &str = "15550100@s.whatsapp.net";

fn chat() -> zapfast::model::Chat {
    let mut chat = zapfast::model::Chat::new(CHAT.to_owned(), "Alice Example".to_owned());
    chat.unread = 2;
    chat
}

fn message(id: &str, text: &str, from_me: bool, status: Delivery) -> Message {
    Message {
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

fn next(bridge: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (mut buffer, mut len) = (0u64, 0u64);
        match unsafe { zfb_poll_event(bridge, &mut buffer, &mut len) } {
            0 => {
                let mut bytes = vec![0u8; len as usize];
                assert_eq!(
                    unsafe { zfb_buffer_copy(buffer, bytes.as_mut_ptr(), bytes.len()) },
                    0
                );
                assert_eq!(zfb_buffer_free(buffer), 0);
                return serde_json::from_slice(&bytes).unwrap();
            }
            1 => assert!(Instant::now() < deadline, "no event arrived"),
            status => panic!("poll failed with {status}"),
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn send(bridge: u64, id: u64, command: Value) {
    let json = json!({ "v": 1, "id": id, "command": command }).to_string();
    assert_eq!(
        unsafe { zfb_send_command(bridge, json.as_ptr(), json.len()) },
        0
    );
}

#[test]
fn the_applications_events_cross_the_abi_with_their_command_ids() {
    let (mut backend, app) = Backend::detached();
    backend.set_offline(false);
    let bridge = zapfast_backend_bridge::start(backend).unwrap();

    app.send(Event::Link(LinkStatus::Connected)).unwrap();
    app.send(Event::Chats(vec![chat()])).unwrap();
    assert_eq!(next(bridge)["event"]["type"], "ready");
    let snapshot = next(bridge);
    assert_eq!(snapshot["event"]["chats"][0]["name"], "Alice Example");
    assert_eq!(snapshot["event"]["chats"][0]["unread"], 2);
    assert_eq!(snapshot["event"]["chats"][0]["kind"], "direct");

    send(bridge, 7, json!({ "type": "refresh" }));
    assert_eq!(next(bridge)["command_id"], 7);

    // Commands are taken in order, so the second answer proves the first ran.
    send(bridge, 8, json!({ "type": "select_chat", "chat": CHAT }));
    send(bridge, 9, json!({ "type": "refresh" }));
    assert_eq!(next(bridge)["command_id"], 9);
    // A message arriving before the page is not the page.
    app.send(Event::Messages {
        chat: CHAT.into(),
        messages: vec![message("B", "early", false, Delivery::None)],
        older: false,
        complete: false,
    })
    .unwrap();
    let early = next(bridge);
    assert_eq!(early["command_id"], Value::Null);
    assert_eq!(early["event"]["type"], "message_updated");
    app.send(Event::Messages {
        chat: CHAT.into(),
        messages: vec![message("A", "hello", false, Delivery::None)],
        older: false,
        complete: true,
    })
    .unwrap();
    let page = next(bridge);
    assert_eq!(page["command_id"], 8);
    assert_eq!(page["event"]["messages"][0]["text"], "hello");
    assert_eq!(
        page["event"]["messages"][0]["sender"], "",
        "an address is not a name"
    );

    let text = |client: &str| json!({ "type": "send_text", "chat": CHAT, "text": "hi", "client_id": client });
    send(bridge, 10, text("local-10"));
    send(bridge, 11, text("local-11"));
    send(bridge, 12, json!({ "type": "refresh" }));
    assert_eq!(next(bridge)["command_id"], 12);
    // The worker files a new row as a one-message page.
    app.send(Event::Messages {
        chat: CHAT.into(),
        messages: vec![message("B", "hi", true, Delivery::Pending)],
        older: false,
        complete: false,
    })
    .unwrap();
    let sent = next(bridge);
    assert_eq!(sent["command_id"], 10);
    assert_eq!(sent["event"]["client_id"], "local-10");
    assert_eq!(sent["event"]["message"]["delivery"], "sending");
    app.send(Event::MessageUpdated(Box::new(message(
        "B",
        "hi",
        true,
        Delivery::Read,
    ))))
    .unwrap();
    let read = next(bridge);
    assert_eq!(read["command_id"], Value::Null);
    assert_eq!(read["event"]["message"]["delivery"], "read");
    app.send(Event::SendRefused {
        chat: CHAT.into(),
        quoting: None,
        unsent: Unsent::Text("hi".into()),
        reason: Refusal::Offline,
    })
    .unwrap();
    let refused = next(bridge);
    assert_eq!(refused["command_id"], 11);
    assert_eq!(refused["event"]["code"], "unavailable");

    app.send(Event::Error("private detail".into())).unwrap();
    assert!(!next(bridge).to_string().contains("private"));
    app.send(Event::ChatRemoved { chat: CHAT.into() }).unwrap();
    assert_eq!(next(bridge)["event"]["chats"], json!([]));
    assert_eq!(zfb_destroy(bridge), 0);
}

#[test]
fn an_offline_backend_refuses_instead_of_staying_silent() {
    let (backend, app) = Backend::detached();
    let bridge = zapfast_backend_bridge::start(backend).unwrap();
    app.send(Event::Chats(vec![chat()])).unwrap();
    next(bridge);
    send(bridge, 1, json!({ "type": "select_chat", "chat": CHAT }));
    let answer = next(bridge);
    assert_eq!(answer["command_id"], 1);
    assert_eq!(answer["event"]["code"], "unavailable");
    assert_eq!(zfb_destroy(bridge), 0);
}

#[test]
fn the_real_runtime_starts_and_stops_behind_the_bridge() {
    let root = std::env::temp_dir().join(format!("zapfast-bridge-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let dirs = zapfast::paths::AccountDirs {
        id: AccountId::first(),
        state: root.join("state"),
        cache: root.join("cache"),
    };
    let started = Instant::now();
    let backend = Backend::spawn(dirs, Locale::default(), Waker::default());
    let bridge = zapfast_backend_bridge::start(backend).unwrap();
    assert_eq!(zfb_destroy(bridge), 0);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "it was abandoned"
    );
    assert_eq!(
        std::fs::read_dir(&root).unwrap().count(),
        0,
        "it touched the account"
    );
    std::fs::remove_dir(&root).unwrap();
}

#[test]
fn locked_chats_and_their_messages_stay_out() {
    let (backend, app) = Backend::detached();
    let bridge = zapfast_backend_bridge::start(backend).unwrap();
    let mut locked = chat();
    locked.locked = true;
    app.send(Event::Chats(vec![chat()])).unwrap();
    app.send(Event::ChatUpdated(Box::new(locked))).unwrap();
    app.send(Event::MessageUpdated(Box::new(message(
        "A",
        "hidden",
        false,
        Delivery::None,
    ))))
    .unwrap();
    app.send(Event::Link(LinkStatus::Connected)).unwrap();
    assert_eq!(next(bridge)["event"]["chats"][0]["id"], CHAT);
    assert_eq!(next(bridge)["event"]["chats"], json!([]));
    assert_eq!(next(bridge)["event"]["type"], "ready");
    assert_eq!(zfb_destroy(bridge), 0);
}

#[test]
fn every_kind_of_chat_has_a_counterpart() {
    for (kind, expected) in [
        (ChatKind::Direct, "direct"),
        (ChatKind::Group, "group"),
        (ChatKind::Broadcast, "channel"),
    ] {
        let (backend, app) = Backend::detached();
        let bridge = zapfast_backend_bridge::start(backend).unwrap();
        let mut row = chat();
        row.kind = kind;
        app.send(Event::ChatUpdated(Box::new(row))).unwrap();
        assert_eq!(next(bridge)["event"]["chat"]["kind"], expected);
        assert_eq!(zfb_destroy(bridge), 0);
    }
}
