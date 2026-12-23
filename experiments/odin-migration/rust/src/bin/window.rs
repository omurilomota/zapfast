//! `view` in a real window over the same Rust worker as the other two. A thread
//! polls the bridge and wakes the window only when something came.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use zapfast_bridge::protocol::{Command, CommandEnvelope, EventEnvelope, PROTOCOL_VERSION};
use zapfast_bridge::{ZFB_OK, zfb_create, zfb_destroy, zfb_send_command};
use zapfast_compare::{apply, copy, decode, take, view};

struct Window {
    view: view::View,
    bridge: u64,
    events: mpsc::Receiver<EventEnvelope>,
    asked: u64,
    /// Commands not answered yet, so it is worth polling often.
    waiting: Arc<AtomicU64>,
}

impl Window {
    fn send(&mut self, command: Command) {
        self.asked += 1;
        let (v, id) = (PROTOCOL_VERSION, self.asked);
        let json = serde_json::to_vec(&CommandEnvelope { v, id, command }).unwrap();
        // SAFETY: `json` is readable for its whole length.
        let status = unsafe { zfb_send_command(self.bridge, json.as_ptr(), json.len()) };
        assert_eq!(status, ZFB_OK, "the bridge refused a command");
        self.waiting.store(self.asked, Ordering::Relaxed);
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        for envelope in self.events.try_iter() {
            apply(&mut self.view.store, envelope.event);
        }
        self.view.show(ui);
        for command in std::mem::take(&mut self.view.outbox) {
            self.send(command);
        }
        if self.view.quit {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Hands events over until the window is gone.
fn listen(
    bridge: u64,
    waiting: &AtomicU64,
    ctx: &egui::Context,
    events: &mpsc::Sender<EventEnvelope>,
) {
    let mut answered = 0;
    let mut ready = false;
    loop {
        while let Some(event) = take(bridge) {
            let envelope = decode(&copy(event));
            answered = answered.max(envelope.command_id.unwrap_or(0));
            ready = true;
            if events.send(envelope).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        let due = !ready || answered < waiting.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(if due { 15 } else { 250 }));
    }
}

fn main() -> eframe::Result {
    let config = std::env::args().nth(1).unwrap_or_default();
    let mut bridge = 0;
    // SAFETY: `config` is readable for its whole length and `bridge` writable.
    let status = unsafe { zfb_create(config.as_ptr(), config.len(), &mut bridge) };
    assert_eq!(status, ZFB_OK, "no worker");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ZapFast × egui")
            .with_inner_size(view::SIZE),
        ..Default::default()
    };
    let shown = eframe::run_native(
        "zapfast-compare",
        options,
        Box::new(move |cc| {
            let (tx, events) = mpsc::channel();
            let waiting = Arc::new(AtomicU64::new(0));
            let (ctx, asked) = (cc.egui_ctx.clone(), waiting.clone());
            std::thread::spawn(move || listen(bridge, &asked, &ctx, &tx));
            Ok(Box::new(Window {
                view: view::View::default(),
                bridge,
                events,
                asked: 0,
                waiting,
            }))
        }),
    );
    // The listener may still be polling: it ends with the process.
    if shown.is_ok() {
        std::process::exit(i32::from(zfb_destroy(bridge) != ZFB_OK) * 3);
    }
    shown
}
