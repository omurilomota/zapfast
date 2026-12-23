//! ZapFast's real [`Backend`] behind the experiment's C ABI. Reading chats and
//! sending text only: whatever the protocol has no message for is dropped.

mod adapter;
mod rehearsal;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use zapfast::backend::{Backend, Command as AppCommand, Event as AppEvent, Waker};
use zapfast::i18n::Locale;
use zapfast::model::AccountId;
use zapfast::paths::AccountDirs;
use zapfast_bridge::protocol::CommandEnvelope;
use zapfast_bridge::{Bridge, Events, Io, ZFB_ERR_ARGUMENT, ZFB_ERR_INTERNAL};

use adapter::{Adapter, Answers};

/// The backend gives its connection five seconds to stop. This is longer, and
/// than the wait of `zfb_destroy` too, which then says that it did not stop.
const STOP: Duration = Duration::from_secs(8);

/// What the adapter talks to: the application, or its stand-in for tests.
trait App {
    fn send(&mut self, command: AppCommand);
    /// Resolves when there may be something to `poll`.
    async fn changed(&mut self);
    fn poll(&mut self) -> Vec<AppEvent>;
}

/// The application's backend. Stops its runtime however the worker ends, a
/// panic included.
struct Linked {
    backend: Backend,
    /// No window: the backend's `Waker` only knows how to ask one to repaint.
    repaint: egui::Context,
    woken: Arc<Notify>,
}

impl Linked {
    /// The backend waits for its startup permit before it touches the account.
    fn spawn(dirs: AccountDirs) -> Self {
        let woken = Arc::new(Notify::new());
        let ring = Arc::clone(&woken);
        let repaint = egui::Context::default();
        repaint.set_request_repaint_callback(move |_| ring.notify_one());
        let waker = Waker::default();
        waker.attach(&repaint);
        Self {
            backend: Backend::spawn(dirs, Locale::default(), waker),
            repaint,
            woken,
        }
    }
}

impl App for Linked {
    fn send(&mut self, command: AppCommand) {
        self.backend.send(command);
    }

    async fn changed(&mut self) {
        self.woken.notified().await;
        // egui stays silent about further requests until this one is served.
        // The events are read after it, so none can slip in between.
        let _ = self.repaint.run_logic(&egui::RawInput::default(), |_| {});
    }

    fn poll(&mut self) -> Vec<AppEvent> {
        self.backend.poll()
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        self.backend.request_shutdown();
        self.backend.wait_for_shutdown(Instant::now() + STOP);
    }
}

async fn serve(mut app: impl App, mut io: Io) {
    let mut adapter = Adapter::default();
    loop {
        tokio::select! {
            command = io.commands.recv() => {
                let Some(CommandEnvelope { id, command, .. }) = command else { return };
                if !send(&mut io.events, adapter.command(id, command)).await { return }
            }
            () = app.changed() => {
                for event in app.poll() {
                    if !send(&mut io.events, adapter.event(event)).await { return }
                }
            }
        }
        for command in adapter.take_outgoing() {
            app.send(command);
        }
    }
}

async fn send(events: &mut Events, answers: Answers) -> bool {
    for (id, event) in answers {
        if !events.send(id, event).await {
            return false;
        }
    }
    true
}

fn open_account(dir: &Path) -> std::io::Result<Bridge> {
    let dirs = AccountDirs {
        id: AccountId::first(),
        state: dir.join("state"),
        cache: dir.join("cache"),
    };
    dirs.ensure()?;
    let mut app = Linked::spawn(dirs);
    if let Some(permit) = app.backend.take_startup() {
        let _ = permit.send(());
    }
    Bridge::start(move |io| serve(app, io))
}

/// # Safety
/// `dir` must be readable for `dir_len` bytes and `out_bridge` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_open_backend(
    dir: *const u8,
    dir_len: usize,
    out_bridge: *mut u64,
) -> i32 {
    let start = |bytes: &[u8]| {
        let dir = std::str::from_utf8(bytes).map_err(|_| ZFB_ERR_ARGUMENT)?;
        let dir = Path::new(dir);
        // An empty or relative one would open an account wherever the program
        // happened to be started.
        if !dir.is_absolute() {
            return Err(ZFB_ERR_ARGUMENT);
        }
        open_account(dir).map_err(|_| ZFB_ERR_INTERNAL)
    };
    // SAFETY: forwarded from this function's own contract.
    unsafe { zapfast_bridge::open(dir, dir_len, out_bridge, start) }
}

/// # Safety
/// `out_bridge` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_open_rehearsal(out_bridge: *mut u64) -> i32 {
    let start = |_: &[u8]| {
        Bridge::start(|io| serve(rehearsal::Rehearsal::new(), io)).map_err(|_| ZFB_ERR_INTERNAL)
    };
    // SAFETY: no bytes are passed; the rest is this function's own contract.
    unsafe { zapfast_bridge::open(std::ptr::null(), 0, out_bridge, start) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_permit_the_real_runtime_starts_and_stops_untouched() {
        let root = std::env::temp_dir().join(format!("zapfast-bridge-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let app = Linked::spawn(AccountDirs {
            id: AccountId::first(),
            state: root.join("state"),
            cache: root.join("cache"),
        });
        let bridge = Bridge::start(move |io| serve(app, io)).unwrap();
        assert!(bridge.join(), "it did not stop");
        let touched = std::fs::read_dir(&root).unwrap().count();
        assert_eq!(touched, 0, "it touched the account");
        std::fs::remove_dir(&root).unwrap();
    }

    #[tokio::test]
    async fn every_wake_is_heard() {
        let woken = Arc::new(Notify::new());
        let ring = Arc::clone(&woken);
        let repaint = egui::Context::default();
        repaint.set_request_repaint_callback(move |_| ring.notify_one());
        let waker = Waker::default();
        waker.attach(&repaint);
        let mut app = Linked {
            backend: Backend::detached().0,
            repaint,
            woken,
        };
        for _ in 0..50 {
            waker.wake();
            let heard = tokio::time::timeout(Duration::from_secs(5), app.changed());
            heard.await.expect("a wake was lost");
            // egui repeats a request once to settle; then it must go quiet.
            let quiet = Duration::from_millis(5);
            for _ in 0..3 {
                let _ = tokio::time::timeout(quiet, app.changed()).await;
            }
            let more = tokio::time::timeout(quiet, app.changed()).await;
            assert!(more.is_err(), "it repaints forever");
        }
    }
}
