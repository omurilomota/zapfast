//! The exported functions, used as a C caller would.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use zapfast_bridge::protocol::{
    Command, CommandEnvelope, Delivery, ErrorCode, Event, EventEnvelope, MAX_COMMAND_BYTES,
};
use zapfast_bridge::*;

struct Handle(u64);

impl Handle {
    fn new(config: &str) -> Self {
        let mut id = 0;
        let status = unsafe { zfb_create(config.as_ptr(), config.len(), &mut id) };
        assert_eq!(status, ZFB_OK);
        assert_ne!(id, 0);
        Self(id)
    }

    fn send(&self, id: u64, command: Command) -> i32 {
        let json = serde_json::to_vec(&CommandEnvelope { v: 1, id, command }).unwrap();
        self.send_raw(&json)
    }

    fn send_raw(&self, bytes: &[u8]) -> i32 {
        unsafe { zfb_send_command(self.0, bytes.as_ptr(), bytes.len()) }
    }

    fn poll(&self) -> Result<EventEnvelope, i32> {
        let (buffer, len) = self.poll_raw()?;
        let mut bytes = vec![0; len as usize];
        let copied = unsafe { zfb_buffer_copy(buffer, bytes.as_mut_ptr(), bytes.len()) };
        assert_eq!(copied, ZFB_OK);
        assert_eq!(zfb_buffer_free(buffer), ZFB_OK);
        Ok(serde_json::from_slice(&bytes).unwrap())
    }

    fn poll_raw(&self) -> Result<(u64, u64), i32> {
        let (mut buffer, mut len) = (9, 9);
        let status = unsafe { zfb_poll_event(self.0, &mut buffer, &mut len) };
        if status == ZFB_OK {
            return Ok((buffer, len));
        }
        assert_eq!((buffer, len), (0, 0));
        Err(status)
    }

    fn next(&self) -> EventEnvelope {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match self.poll() {
                Ok(event) => return event,
                Err(status) => assert_eq!(status, ZFB_EMPTY),
            }
            assert!(Instant::now() < deadline, "no event arrived");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Reads past the two events every worker opens with.
    fn started(config: &str) -> Self {
        let handle = Self::new(config);
        assert_eq!(handle.next().event, Event::Ready);
        assert!(matches!(handle.next().event, Event::Snapshot { .. }));
        handle
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        zfb_destroy(self.0);
    }
}

fn select(chat: &str) -> Command {
    Command::SelectChat { chat: chat.into() }
}

fn send_text(chat: &str, text: &str) -> Command {
    Command::SendText {
        chat: chat.into(),
        text: text.into(),
        client_id: "local-1".into(),
    }
}

#[test]
fn select_send_and_acknowledge() {
    let bridge = Handle::started("");
    assert_eq!(bridge.send(1, select("demo-alice")), ZFB_OK);
    let opened = bridge.next();
    assert_eq!(opened.command_id, Some(1));
    let Event::Messages { chat, messages } = opened.event else {
        panic!("expected messages");
    };
    assert_eq!((chat.as_str(), messages.len()), ("demo-alice", 2));
    let Event::ChatUpdated { chat } = bridge.next().event else {
        panic!("expected the cleared unread count");
    };
    assert_eq!(chat.unread, 0);

    assert_eq!(bridge.send(2, send_text("demo-alice", "olá 👋")), ZFB_OK);
    let sent = bridge.next();
    assert_eq!(sent.command_id, Some(2));
    let Event::MessageUpdated { client_id, message } = sent.event else {
        panic!("expected the sent message");
    };
    assert_eq!(client_id.as_deref(), Some("local-1"));
    assert_eq!(
        (message.text.as_str(), message.delivery),
        ("olá 👋", Delivery::Sent)
    );
    let Event::ChatUpdated { chat } = bridge.next().event else {
        panic!("expected the updated chat");
    };
    assert_eq!(
        (chat.preview.as_str(), chat.last_activity),
        ("olá 👋", message.timestamp)
    );
    let Event::MessageUpdated {
        message: delivered, ..
    } = bridge.next().event
    else {
        panic!("expected the delivery");
    };
    assert_eq!(
        (delivered.id, delivered.delivery),
        (message.id, Delivery::Delivered)
    );
}

#[test]
fn refused_commands_answer_with_an_error_event() {
    let bridge = Handle::started("");
    for (id, command, expected) in [
        (1, select("missing"), ErrorCode::UnknownChat),
        (2, send_text("missing", "x"), ErrorCode::UnknownChat),
        (3, send_text("demo-news", "x"), ErrorCode::ReadOnlyChat),
        (4, send_text("demo-bob", "  \n"), ErrorCode::EmptyText),
        (
            5,
            send_text("demo-bob", &"x".repeat(65_537)),
            ErrorCode::TextTooLong,
        ),
    ] {
        assert_eq!(bridge.send(id, command), ZFB_OK);
        let answer = bridge.next();
        assert_eq!(answer.command_id, Some(id));
        assert_eq!(answer.event, Event::Error { code: expected });
    }
}

#[test]
fn malformed_input_is_refused_without_reaching_the_worker() {
    let bridge = Handle::started("");
    for bytes in [
        &b""[..],
        b"{",
        b"\xff\xfe",
        br#"{"v":2,"id":1,"command":{"type":"refresh"}}"#,
        br#"{"v":1,"id":1,"command":{"type":"nonsense"}}"#,
        br#"{"v":1,"id":-1,"command":{"type":"refresh"}}"#,
    ] {
        assert_eq!(bridge.send_raw(bytes), ZFB_ERR_PROTOCOL);
    }
    assert_eq!(
        bridge.send_raw(&vec![b' '; MAX_COMMAND_BYTES + 1]),
        ZFB_ERR_TOO_LARGE
    );
    assert_eq!(
        unsafe { zfb_send_command(bridge.0, std::ptr::null(), 3) },
        ZFB_ERR_ARGUMENT
    );
    assert_eq!(bridge.poll(), Err(ZFB_EMPTY));

    let mut id = 0;
    let config = r#"{"v":9}"#;
    let status = unsafe { zfb_create(config.as_ptr(), config.len(), &mut id) };
    assert_eq!((status, id), (ZFB_ERR_PROTOCOL, 0));
    assert_eq!(
        unsafe { zfb_poll_event(bridge.0, std::ptr::null_mut(), std::ptr::null_mut()) },
        ZFB_ERR_ARGUMENT
    );
}

#[test]
fn stale_and_foreign_handles_are_refused() {
    let first = Handle::started("");
    let id = first.0;
    assert_eq!(first.send(1, Command::Refresh), ZFB_OK);
    let deadline = Instant::now() + Duration::from_secs(5);
    let (buffer, _) = loop {
        if let Ok(found) = first.poll_raw() {
            break found;
        }
        assert!(Instant::now() < deadline);
    };
    // A buffer is not a bridge and the reverse.
    assert_eq!(zfb_shutdown(buffer), ZFB_ERR_HANDLE);
    assert_eq!(zfb_buffer_free(id), ZFB_ERR_HANDLE);
    drop(first);
    // Destroying took the unfreed buffer along.
    assert_eq!(
        unsafe { zfb_buffer_copy(buffer, [0; 8].as_mut_ptr(), 8) },
        ZFB_ERR_HANDLE
    );
    assert_eq!(zfb_destroy(id), ZFB_ERR_HANDLE);
    assert_eq!(zfb_shutdown(id), ZFB_ERR_HANDLE);
    assert_eq!(zfb_destroy(0), ZFB_ERR_HANDLE);
    let second = Handle::new("");
    assert!(second.0 > id, "a new bridge must not take an old id");
}

#[test]
fn unfreed_buffers_are_capped_without_losing_events() {
    let bridge = Handle::started("");
    for id in 0..70 {
        assert_eq!(bridge.send(id, Command::Refresh), ZFB_OK);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut held = Vec::new();
    loop {
        match bridge.poll_raw() {
            Ok((buffer, _)) => held.push(buffer),
            Err(ZFB_ERR_BUSY) => break,
            Err(status) => assert_eq!(status, ZFB_EMPTY),
        }
        assert!(Instant::now() < deadline, "the cap never applied");
    }
    assert_eq!(held.len(), 64);
    for buffer in held {
        assert_eq!(zfb_buffer_free(buffer), ZFB_OK);
    }
    for id in 64..70 {
        assert_eq!(bridge.next().command_id, Some(id));
    }
}

#[test]
fn shutdown_leaves_the_rest_readable_and_then_closes() {
    let bridge = Handle::started("");
    assert_eq!(zfb_shutdown(bridge.0), ZFB_OK);
    assert_eq!(zfb_shutdown(bridge.0), ZFB_OK);
    assert_eq!(bridge.send(1, Command::Refresh), ZFB_ERR_CLOSED);
    assert_eq!(bridge.next().event, Event::Stopped);
    let deadline = Instant::now() + Duration::from_secs(5);
    while bridge.poll() != Err(ZFB_ERR_CLOSED) {
        assert!(Instant::now() < deadline);
    }
}

#[test]
fn many_bridges_start_and_stop_independently() {
    for _ in 0..100 {
        let one = Handle::started("");
        let two = Handle::started("");
        assert_eq!(one.send(1, send_text("demo-bob", "only here")), ZFB_OK);
        assert!(matches!(one.next().event, Event::MessageUpdated { .. }));
        assert_eq!(two.poll(), Err(ZFB_EMPTY));
    }
}

#[test]
fn threads_can_send_poll_and_destroy_at_once() {
    for _ in 0..20 {
        let bridge = Handle::new("");
        let id = bridge.0;
        let gone = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let raw = Handle(id);
                    while !gone.load(Ordering::Relaxed) {
                        let status = raw.send(1, Command::Refresh);
                        assert!(
                            [ZFB_OK, ZFB_ERR_BUSY, ZFB_ERR_CLOSED, ZFB_ERR_HANDLE]
                                .contains(&status)
                        );
                    }
                    std::mem::forget(raw);
                });
            }
            for _ in 0..2 {
                scope.spawn(|| {
                    let raw = Handle(id);
                    while !gone.load(Ordering::Relaxed) {
                        if let Ok((buffer, len)) = raw.poll_raw() {
                            let mut bytes = vec![0; len as usize];
                            let copied =
                                unsafe { zfb_buffer_copy(buffer, bytes.as_mut_ptr(), bytes.len()) };
                            // Destroy may take the buffer at any point.
                            assert!([ZFB_OK, ZFB_ERR_HANDLE].contains(&copied));
                            zfb_buffer_free(buffer);
                        }
                    }
                    std::mem::forget(raw);
                });
            }
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(zfb_destroy(id), ZFB_OK);
            gone.store(true, Ordering::Relaxed);
        });
        std::mem::forget(bridge);
    }
}
