//! The Rust third of the comparison in `SPEC.md`. The others are
//! `odin/bench` and `blood/zapfast_compare`; each prints the lines
//! `scripts/compare.py` reads.

use std::hint::black_box;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use zapfast_bridge::protocol::*;
use zapfast_bridge::*;
use zapfast_compare::store::Store;
use zapfast_compare::{apply, copy, decode, take, view};

const WARM_UPS: usize = 3;
const ROUNDS: usize = 15;

const FIRST: [&str; 8] = [
    "Ana", "Bruno", "Célia", "Davi", "Érica", "Flávio", "Graça", "Hugo",
];
const LAST: [&str; 8] = [
    "Almeida",
    "Barros",
    "Conceição",
    "Duarte",
    "Esteves",
    "Farias",
    "Gonçalves",
    "Íris",
];
const TEXTS: [&str; 8] = [
    "Bom dia! Tudo certo para hoje?",
    "Vou passar no mercado e comprar CAFÉ.",
    "Reunião às 10h, sala 3",
    "Obrigado pela ajuda ontem",
    "Te ligo depois do almoço",
    "O café está pronto",
    "Fotos da viagem à praia",
    "Relatório enviado, confira por favor",
];
const EPOCH: i64 = 1_700_000_000;

fn chats(n: usize) -> Vec<Chat> {
    (0..n)
        .map(|i| Chat {
            id: format!("chat-{i}"),
            name: format!("{} {} {i}", FIRST[i % 8], LAST[i / 8 % 8]),
            kind: if i % 4 == 0 {
                ChatKind::Group
            } else {
                ChatKind::Direct
            },
            last_activity: EPOCH + (i * 7919 % n / 2) as i64,
            unread: (i % 3) as u32,
            favorite: i % 7 == 0,
            preview: format!("{} #{i}", TEXTS[i % 8]),
        })
        .collect()
}

fn messages(
    prefix: &str,
    range: std::ops::Range<usize>,
    chats: usize,
    delivery: Delivery,
    suffix: &str,
) -> Vec<Message> {
    range
        .map(|i| Message {
            id: format!("{prefix}-{i}"),
            chat: format!("chat-{}", i % chats),
            from_me: i % 2 == 1,
            sender: if i % 2 == 1 { "You" } else { FIRST[i % 8] }.to_owned(),
            text: format!("{} Mensagem {i}{suffix}", TEXTS[i / 2 % 8]),
            timestamp: EPOCH + i as i64,
            delivery,
        })
        .collect()
}

/// FNV-1a.
struct Sum(u64);

impl Sum {
    fn new() -> Self {
        Self(14_695_981_039_346_656_037)
    }

    fn text(&mut self, text: &[u8]) {
        for &byte in text {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
        }
    }

    fn number(&mut self, n: i64) {
        self.text(format!("{n},").as_bytes());
    }

    fn chats(&mut self, rows: &[Chat]) {
        for chat in rows {
            self.text(chat.id.as_bytes());
            self.text(chat.name.as_bytes());
            self.text(chat.preview.as_bytes());
            self.number(chat.kind as i64);
            self.number(chat.last_activity);
            self.number(chat.unread.into());
            self.number(chat.favorite.into());
        }
    }

    fn messages(&mut self, rows: &[Message]) {
        for message in rows {
            self.text(message.id.as_bytes());
            self.text(message.chat.as_bytes());
            self.text(message.sender.as_bytes());
            self.text(message.text.as_bytes());
            self.number(message.from_me.into());
            self.number(message.timestamp);
            self.number(message.delivery as i64);
        }
    }
}

fn sum_bytes(bytes: &[u8]) -> u64 {
    let mut sum = Sum::new();
    sum.text(bytes);
    sum.0
}

fn sum_store(store: &Store) -> u64 {
    let mut sum = Sum::new();
    sum.chats(&store.chats);
    sum.messages(&store.messages);
    sum.0
}

fn sum_rows(rows: &[usize]) -> u64 {
    let mut sum = Sum::new();
    for &row in rows {
        sum.number(row as i64);
    }
    sum.0
}

fn sum_event(event: &Event) -> u64 {
    let mut sum = Sum::new();
    match event {
        Event::Snapshot { chats } => sum.chats(chats),
        Event::Messages { messages, .. } => sum.messages(messages),
        Event::MessageUpdated { message, .. } => sum.messages(std::slice::from_ref(message)),
        other => panic!("unexpected {other:?}"),
    }
    sum.0
}

/// One measured case: `inner` runs per round, each timed by `op` itself, which
/// returns how long it took and the sum of its result.
fn run(name: &str, inner: usize, mut op: impl FnMut() -> (Duration, u64)) {
    let mut rounds = Vec::new();
    let mut sum = 0;
    for round in 0..WARM_UPS + ROUNDS {
        let mut total = Duration::ZERO;
        for _ in 0..inner {
            let (took, result) = op();
            total += took;
            sum = result;
        }
        if round >= WARM_UPS {
            rounds.push(total.as_nanos().to_string());
        }
    }
    println!("case\t{name}\t{inner}\t{sum}\t{}", rounds.join(","));
}

/// Times `op` alone; summing its result and dropping it are not counted.
fn timed<T>(op: impl FnOnce() -> T, sum: impl FnOnce(&T) -> u64) -> (Duration, u64) {
    let from = Instant::now();
    let result = black_box(op());
    let took = from.elapsed();
    (took, sum(&result))
}

/// Percentiles of single operations.
fn latency(name: &str, mut took: Vec<Duration>) {
    took.sort_unstable();
    let n = took.len();
    let at = |p: usize| took[(n * p).div_ceil(100) - 1].as_nanos();
    println!(
        "latency\t{name}\t{n}\t{}\t{}\t{}\t{}",
        at(50),
        at(95),
        at(99),
        at(100)
    );
}

fn logic() {
    for (n, inner) in [(5, 2000), (1000, 50), (10_000, 5), (100_000, 1)] {
        let store = Store {
            chats: chats(n),
            messages: Vec::new(),
        };
        run(&format!("filter_sort_{n}"), inner, || {
            timed(|| store.visible_chats(true, ""), |rows| sum_rows(rows))
        });
        if n >= 1000 {
            run(&format!("search_{n}"), (inner / 5).max(1), || {
                timed(|| store.visible_chats(false, "CAFÉ"), |rows| sum_rows(rows))
            });
        }
    }
    let held = |n| Store {
        chats: chats(100),
        messages: messages("msg", 0..n, 100, Delivery::Sent, ""),
    };
    let put_all = |mut store: Store, rows: Vec<Message>| {
        let from = Instant::now();
        for message in rows {
            store.put_message(None, message);
        }
        (from.elapsed(), sum_store(&store))
    };
    for (n, inner) in [(1, 100), (100, 20), (10_000, 1)] {
        run(&format!("insert_{n}"), inner, || {
            let fresh = messages("msg", 1000..1000 + n, 100, Delivery::Sent, "");
            put_all(held(1000), fresh)
        });
        run(&format!("update_{n}"), inner, || {
            let edited = messages("msg", 0..n, 100, Delivery::Read, " (editada)");
            put_all(held(n.max(1000)), edited)
        });
    }
    for (n, inner) in [(100, 20), (1000, 5), (10_000, 1)] {
        run(&format!("history_{n}"), inner, || {
            let mut store = held(1000);
            store
                .messages
                .extend(messages("hist", 0..n, 1, Delivery::Sent, ""));
            let fresh = messages("hist", 0..n, 1, Delivery::Read, "");
            let from = Instant::now();
            store.put_history("chat-0", fresh);
            (from.elapsed(), sum_store(&store))
        });
    }
}

fn encode(event: Event) -> Vec<u8> {
    serde_json::to_vec(&EventEnvelope {
        v: PROTOCOL_VERSION,
        command_id: None,
        event,
    })
    .unwrap()
}

/// What the Odin version does by hand: the tag first, then the event it names.
/// Serde's `tag = "type"` copies the whole event into a tree instead, so this
/// tells what the language costs apart from what that attribute costs.
fn decode_by_tag(json: &[u8]) -> Event {
    #[derive(Deserialize)]
    struct Tag {
        r#type: String,
    }
    #[derive(Deserialize)]
    struct Head {
        v: u32,
        event: Tag,
    }
    #[derive(Deserialize)]
    struct Envelope<T> {
        event: T,
    }
    #[derive(Deserialize)]
    struct Snapshot {
        chats: Vec<Chat>,
    }
    #[derive(Deserialize)]
    struct Messages {
        chat: String,
        messages: Vec<Message>,
    }
    #[derive(Deserialize)]
    struct Updated {
        client_id: Option<String>,
        message: Message,
    }
    let head: Head = serde_json::from_slice(json).unwrap();
    assert_eq!(head.v, PROTOCOL_VERSION);
    match head.event.r#type.as_str() {
        "snapshot" => {
            let Snapshot { chats } = serde_json::from_slice::<Envelope<_>>(json).unwrap().event;
            Event::Snapshot { chats }
        }
        "messages" => {
            let Messages { chat, messages } =
                serde_json::from_slice::<Envelope<_>>(json).unwrap().event;
            Event::Messages { chat, messages }
        }
        "message_updated" => {
            let Updated { client_id, message } =
                serde_json::from_slice::<Envelope<_>>(json).unwrap().event;
            Event::MessageUpdated { client_id, message }
        }
        other => panic!("unexpected {other}"),
    }
}

fn encoding() {
    run("json_encode_command", 2000, || {
        timed(
            || {
                serde_json::to_vec(&CommandEnvelope {
                    v: PROTOCOL_VERSION,
                    id: 7,
                    command: Command::SendText {
                        chat: "chat-1".to_owned(),
                        text: r#"Olá! "Café" às 10h?"#.to_owned(),
                        client_id: "local-7".to_owned(),
                    },
                })
                .unwrap()
            },
            |json| sum_bytes(json),
        )
    });
    let decoding = |name: &str, inner, json: &[u8]| {
        run(name, inner, || {
            timed(|| decode(black_box(json)), |got| sum_event(&got.event))
        });
        run(&format!("{name}_by_tag"), inner, || {
            timed(|| decode_by_tag(black_box(json)), sum_event)
        });
    };
    let message = messages("msg", 1..2, 100, Delivery::Delivered, "").remove(0);
    let client_id = None;
    decoding(
        "json_decode_message",
        2000,
        &encode(Event::MessageUpdated { client_id, message }),
    );

    // The event is built outside the timing: only its encoding counts.
    let encoding = |name: &str, inner, event: Event| {
        let envelope = EventEnvelope {
            v: PROTOCOL_VERSION,
            command_id: None,
            event,
        };
        run(name, inner, || {
            timed(
                || serde_json::to_vec(black_box(&envelope)).unwrap(),
                |json| sum_bytes(json),
            )
        });
        serde_json::to_vec(&envelope).unwrap()
    };
    let chats = chats(1000);
    let json = encoding("json_encode_chats_1000", 20, Event::Snapshot { chats });
    decoding("json_decode_chats_1000", 20, &json);
    let messages = messages("msg", 0..10_000, 1, Delivery::Read, "");
    let chat = "chat-0".to_owned();
    let json = encoding(
        "json_encode_messages_10000",
        2,
        Event::Messages { chat, messages },
    );
    decoding("json_decode_messages_10000", 2, &json);
}

fn open(config: &str) -> u64 {
    let mut bridge = 0;
    let status = unsafe { zfb_create(config.as_ptr(), config.len(), &mut bridge) };
    assert_eq!(status, ZFB_OK);
    bridge
}

fn send(bridge: u64, id: u64, command: Command) -> i32 {
    let v = PROTOCOL_VERSION;
    let json = serde_json::to_vec(&CommandEnvelope { v, id, command }).unwrap();
    unsafe { zfb_send_command(bridge, json.as_ptr(), json.len()) }
}

fn wait(bridge: u64) -> (u64, u64) {
    loop {
        if let Some(event) = take(bridge) {
            return event;
        }
    }
}

fn close(bridge: u64) {
    assert_eq!(zfb_destroy(bridge), ZFB_OK);
}

fn round_trips(size: usize, each: usize) {
    let bridge = open(&format!(r#"{{"v":1,"extra_chats":{}}}"#, size - 5));
    (0..2).for_each(|_| drop(copy(wait(bridge))));
    let mut parts: [Vec<Duration>; 5] = Default::default();
    for n in 0..(WARM_UPS + ROUNDS) * each {
        let id = n as u64 + 1;
        let from = Instant::now();
        assert_eq!(send(bridge, id, Command::Refresh), ZFB_OK);
        let sent = Instant::now();
        let event = wait(bridge);
        let answered = Instant::now();
        let bytes = copy(event);
        let copied = Instant::now();
        let envelope = decode(&bytes);
        drop(bytes);
        let done = Instant::now();
        assert_eq!(envelope.command_id, Some(id));
        assert!(matches!(&envelope.event, Event::Snapshot { chats } if chats.len() == size));
        if n >= WARM_UPS * each {
            let spans = [
                done - from,
                sent - from,
                answered - sent,
                copied - answered,
                done - copied,
            ];
            for (part, span) in parts.iter_mut().zip(spans) {
                part.push(span);
            }
        }
    }
    close(bridge);
    for (suffix, took) in ["", "_send", "_wait", "_copy", "_decode"]
        .into_iter()
        .zip(parts)
    {
        latency(&format!("rt_{size}{suffix}"), took);
    }
}

/// The same question and answer between two Rust threads, as ZapFast does it:
/// the values themselves cross, with no JSON and no C ABI.
fn native_round_trips(size: usize, each: usize) {
    let bridge = open(&format!(r#"{{"v":1,"extra_chats":{}}}"#, size - 5));
    drop(copy(wait(bridge)));
    let Event::Snapshot { chats } = decode(&copy(wait(bridge))).event else {
        panic!("the second event is the snapshot");
    };
    close(bridge);
    let (commands, asked) = mpsc::channel::<Command>();
    let (events, answers) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        while let Ok(Command::Refresh) = asked.recv() {
            let chats = chats.clone();
            events.send(Event::Snapshot { chats }).unwrap();
        }
    });
    let mut took = Vec::new();
    for n in 0..(WARM_UPS + ROUNDS) * each {
        let from = Instant::now();
        commands.send(Command::Refresh).unwrap();
        let answer = loop {
            if let Ok(answer) = answers.try_recv() {
                break answer;
            }
        };
        let done = from.elapsed();
        assert!(matches!(&answer, Event::Snapshot { chats } if chats.len() == size));
        if n >= WARM_UPS * each {
            took.push(done);
        }
    }
    drop(commands);
    worker.join().unwrap();
    latency(&format!("rt_{size}_native"), took);
}

fn ffi() {
    let call = black_box(zfb_abi_version as extern "C" fn() -> u32);
    run("null_call", 1, || {
        timed(
            || (0..1_000_000).map(|_| u64::from(call())).sum(),
            |sum: &u64| *sum,
        )
    });
    round_trips(5, 500);
    round_trips(1000, 30);
    native_round_trips(5, 500);
    native_round_trips(1000, 30);

    run("flood", 1, || {
        let bridge = open("");
        let mut accepted = 0;
        let mut last = Instant::now();
        while last.elapsed() < Duration::from_millis(100) {
            match send(bridge, accepted + 1, Command::Refresh) {
                ZFB_OK => {
                    accepted += 1;
                    last = Instant::now();
                }
                status => assert_eq!(status, ZFB_ERR_BUSY),
            }
        }
        let from = Instant::now();
        let mut next = 1;
        while next <= accepted {
            let Some(event) = take(bridge) else { continue };
            if let Some(id) = decode(&copy(event)).command_id {
                assert_eq!(id, next, "an answer is missing or out of order");
                next += 1;
            }
        }
        let took = from.elapsed();
        close(bridge);
        (took, accepted)
    });

    run("burst_1000", 1, || {
        let bridge = open(r#"{"v":1,"delivery_delay_ms":0}"#);
        let mut store = Store::default();
        while store.chats.is_empty() {
            let envelope = decode(&copy(wait(bridge)));
            apply(&mut store, envelope.event);
        }
        let from = Instant::now();
        let (mut sent, mut delivered) = (0, 0);
        while delivered < 1000 {
            while sent < 1000 {
                let command = Command::SendText {
                    chat: "demo-bob".to_owned(),
                    text: format!("{} {sent}", TEXTS[sent % 8]),
                    client_id: "none".to_owned(),
                };
                match send(bridge, sent as u64 + 1, command) {
                    ZFB_OK => sent += 1,
                    status => {
                        assert_eq!(status, ZFB_ERR_BUSY);
                        break;
                    }
                }
            }
            while let Some(event) = take(bridge) {
                let event = decode(&copy(event)).event;
                if let Event::MessageUpdated { message, .. } = &event
                    && message.delivery == Delivery::Delivered
                {
                    delivered += 1;
                }
                apply(&mut store, event);
            }
        }
        let took = from.elapsed();
        close(bridge);
        (took, sum_store(&store))
    });
}

/// `frame_1000` stops where the other two do, at the list of shapes; turning
/// it into triangles, which only egui does on the CPU, is told apart.
fn frames() {
    let ctx = egui::Context::default();
    let mut view = view::View {
        store: Store {
            chats: chats(1000),
            messages: messages("hist", 0..20, 1, Delivery::Read, ""),
        },
        selected: "chat-0".to_owned(),
        ..Default::default()
    };
    let (mut drawn, mut tessellated) = (Vec::new(), Vec::new());
    for n in 0..(WARM_UPS + ROUNDS) * 20 {
        let input = egui::RawInput {
            time: Some(n as f64 / 60.0),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, view::SIZE)),
            ..Default::default()
        };
        let from = Instant::now();
        let output = ctx.run_ui(input, |ui| view.show(ui));
        let done = from.elapsed();
        assert!(output.shapes.len() > 50);
        let from = Instant::now();
        black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        if n >= WARM_UPS * 20 {
            drawn.push(done);
            tessellated.push(from.elapsed());
        }
    }
    latency("frame_1000", drawn);
    latency("frame_1000_tessellate", tessellated);
}

/// Bytes of this process in memory, or 0 where there is no `/proc`.
fn resident() -> i64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split(' ').nth(1)?.parse::<i64>().ok())
        .map_or(0, |pages| pages * 4096)
}

fn main() {
    let before = resident();
    let held = chats(100_000);
    println!("value\tmemory_100000_chats\t{}", resident() - before);
    drop(held);
    logic();
    encoding();
    ffi();
    frames();
}
