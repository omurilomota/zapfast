//! The adapter driven through the C functions, over the scripted backend. The
//! real one is driven from Blood: see `backend-window` in validate.sh.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zapfast_backend_bridge::{zfb_open_backend, zfb_open_rehearsal};
use zapfast_bridge::*;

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

/// The next event that answers `id`.
fn answer(bridge: u64, id: u64) -> Value {
    loop {
        let event = next(bridge);
        if event["command_id"] == id {
            return event["event"].clone();
        }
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
fn commands_queued_at_once_each_get_their_own_answer() {
    let mut bridge = 0;
    assert_eq!(unsafe { zfb_open_rehearsal(&mut bridge) }, 0);
    assert_eq!(next(bridge)["event"]["type"], "ready");
    assert_eq!(next(bridge)["event"]["chats"][0]["name"], "Alice Example");

    send(bridge, 1, json!({ "type": "select_chat", "chat": "alice" }));
    for (id, text) in [
        (2, "say this twice"),
        (3, "say this twice"),
        (4, "refuse this"),
    ] {
        let client = format!("local-{id}");
        send(
            bridge,
            id,
            json!({ "type": "send_text", "chat": "alice", "text": text, "client_id": client }),
        );
    }
    assert_eq!(answer(bridge, 1)["messages"].as_array().unwrap().len(), 3);
    assert_eq!(answer(bridge, 2)["code"], "unconfirmed");
    assert_eq!(answer(bridge, 3)["client_id"], "local-3");
    assert_eq!(answer(bridge, 4)["code"], "unavailable");
    assert_eq!(zfb_destroy(bridge), 0);
}

#[test]
fn an_account_is_never_opened_in_an_unnamed_place() {
    for dir in ["", "relative/path"] {
        let mut bridge = 7;
        let status = unsafe { zfb_open_backend(dir.as_ptr(), dir.len(), &mut bridge) };
        assert_eq!((status, bridge), (ZFB_ERR_ARGUMENT, 0));
    }
}
