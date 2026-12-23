//! The Rust half of `blood/zapfast_bridge/src/bench.blood`: the same worker,
//! payloads and algorithm, through the same C functions.

use std::hint::black_box;
use std::time::Instant;

use zapfast_bridge::protocol::{Chat, ChatKind, Event, EventEnvelope};
use zapfast_bridge::*;

fn report(name: &str, per: u64, mut took: Vec<u64>) {
    took.sort_unstable();
    let n = took.len();
    let at = |p: usize| took[(n * p).div_ceil(100) - 1] / per;
    println!(
        "rust {name} samples={n} median_ns={} p95_ns={} p99_ns={}",
        at(50),
        at(95),
        at(99)
    );
}

fn timed(samples: usize, mut body: impl FnMut()) -> Vec<u64> {
    (0..samples)
        .map(|_| {
            let from = Instant::now();
            body();
            from.elapsed().as_nanos() as u64
        })
        .collect()
}

/// Reads the version first and the envelope second, as the Blood side does.
fn decode(json: &[u8]) -> EventEnvelope {
    #[derive(serde::Deserialize)]
    struct Versioned {
        v: u32,
    }
    let head: Versioned = serde_json::from_slice(json).unwrap();
    assert_eq!(head.v, 1);
    serde_json::from_slice(json).unwrap()
}

fn refresh(bridge: u64, id: u64) {
    let command = format!(r#"{{"v":1,"id":{id},"command":{{"type":"refresh"}}}}"#);
    assert_eq!(
        unsafe { zfb_send_command(bridge, command.as_ptr(), command.len()) },
        0
    );
    loop {
        let (mut buffer, mut len) = (0u64, 0u64);
        match unsafe { zfb_poll_event(bridge, &mut buffer, &mut len) } {
            0 => {
                let mut bytes = vec![0u8; len as usize];
                assert_eq!(
                    unsafe { zfb_buffer_copy(buffer, bytes.as_mut_ptr(), bytes.len()) },
                    0
                );
                zfb_buffer_free(buffer);
                if decode(&bytes).command_id == Some(id) {
                    return;
                }
            }
            1 => {}
            status => panic!("poll failed with {status}"),
        }
    }
}

fn round_trips(name: &str, config: &str, samples: usize) {
    let mut bridge = 0u64;
    assert_eq!(
        unsafe { zfb_create(config.as_ptr(), config.len(), &mut bridge) },
        0
    );
    let mut id = 0;
    let mut next = || {
        id += 1;
        refresh(bridge, id);
    };
    (0..20).for_each(|_| next());
    report(name, 1, timed(samples, next));
    assert_eq!(zfb_destroy(bridge), 0);
}

fn chats(count: u64) -> Vec<Chat> {
    (0..count)
        .map(|n| Chat {
            id: format!("demo-extra-{n}"),
            name: format!("Synthetic {n}"),
            kind: ChatKind::Direct,
            last_activity: (n * 7919 % count) as i64,
            unread: (n % 3) as u32,
            favorite: n % 7 == 0,
            preview: "Synthetic message 2 of 2".into(),
        })
        .collect()
}

/// `Store.visible_chats`, line for line.
fn visible(chats: &[Chat], unread: bool, query: &str) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..chats.len())
        .filter(|&ix| {
            let chat = &chats[ix];
            if unread && chat.unread == 0 {
                return false;
            }
            let needle = query.trim().to_lowercase();
            needle.is_empty()
                || chat.name.to_lowercase().contains(&needle)
                || chat.preview.to_lowercase().contains(&needle)
        })
        .collect();
    rows.sort_by(|&a, &b| chats[b].last_activity.cmp(&chats[a].last_activity));
    rows
}

fn main() {
    let calls = timed(1000, || {
        for _ in 0..1000 {
            black_box(black_box(zfb_abi_version as extern "C" fn() -> u32)());
        }
    });
    report("null_call", 1000, calls);
    round_trips("round_trip_5_chats", "", 5000);
    round_trips("round_trip_1000_chats", r#"{"v":1,"extra_chats":995}"#, 500);

    let snapshot = EventEnvelope {
        v: 1,
        command_id: None,
        event: Event::Snapshot { chats: chats(1000) },
    };
    let json = serde_json::to_vec(&snapshot).unwrap();
    let decoded = timed(500, || {
        black_box(decode(black_box(&json)));
    });
    report(
        &format!("decode_1000_chats_{}_bytes", json.len()),
        1,
        decoded,
    );

    let chats = chats(10_000);
    let listed = timed(200, || {
        assert_eq!(black_box(visible(&chats, false, "")).len(), 10_000)
    });
    report("list_10000_chats", 1, listed);
    let found = timed(200, || {
        assert_eq!(black_box(visible(&chats, true, "SYNTHETIC 99")).len(), 72)
    });
    report("search_10000_chats", 1, found);
}
