//! One worker thread with its own Tokio runtime, a bounded command queue in
//! and a bounded event queue out.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc as std_mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use crate::protocol::{
    CommandEnvelope, ErrorCode, Event, EventEnvelope, MAX_EVENT_BYTES, PROTOCOL_VERSION,
};

const COMMAND_QUEUE: usize = 256;
const EVENT_QUEUE: usize = 1024;
/// How long `destroy` waits for the worker before abandoning its thread.
const JOIN_DEADLINE: Duration = Duration::from_secs(5);

/// A worker's ends of the queues.
pub struct Io {
    pub commands: mpsc::Receiver<CommandEnvelope>,
    pub events: Events,
}

/// Sends events, giving up once shutdown was requested so a caller that
/// stopped polling cannot keep the worker alive.
#[derive(Clone)]
pub struct Events {
    queue: mpsc::Sender<Vec<u8>>,
    shutdown: watch::Receiver<bool>,
}

impl Events {
    /// Queues an event, waiting for room. `false` once shutting down.
    pub async fn send(&mut self, command_id: Option<u64>, event: Event) -> bool {
        let mut bytes = encode(command_id, event);
        if bytes.len() > MAX_EVENT_BYTES {
            let code = ErrorCode::EventTooLarge;
            bytes = encode(command_id, Event::Error { code });
        }
        tokio::select! {
            biased;
            _ = self.shutdown.wait_for(|stop| *stop) => false,
            sent = self.queue.send(bytes) => sent.is_ok(),
        }
    }

    /// Resolves when shutdown was requested.
    pub async fn stopping(&mut self) {
        let _ = self.shutdown.wait_for(|stop| *stop).await;
    }
}

fn encode(command_id: Option<u64>, event: Event) -> Vec<u8> {
    let envelope = EventEnvelope {
        v: PROTOCOL_VERSION,
        command_id,
        event,
    };
    // Strings, integers and enums only: this cannot fail, and an empty buffer
    // would be reported to the caller as malformed rather than hidden.
    serde_json::to_vec(&envelope).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    Busy,
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Polled {
    Event(Vec<u8>),
    Empty,
    /// The worker ended and every event it left was read.
    Closed,
}

pub struct Bridge {
    commands: mpsc::Sender<CommandEnvelope>,
    events: Mutex<mpsc::Receiver<Vec<u8>>>,
    shutdown: watch::Sender<bool>,
    finished: Mutex<Option<std_mpsc::Receiver<()>>>,
}

impl Bridge {
    /// Starts `worker` on a thread of its own. The returned future runs until
    /// it finishes, panics, or shutdown is requested.
    pub fn start<F, W>(worker: W) -> std::io::Result<Self>
    where
        W: FnOnce(Io) -> F + Send + 'static,
        F: Future<Output = ()>,
    {
        let (commands, command_rx) = mpsc::channel(COMMAND_QUEUE);
        let (event_tx, events) = mpsc::channel(EVENT_QUEUE);
        let (shutdown, shutdown_rx) = watch::channel(false);
        let (finished_tx, finished) = std_mpsc::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        std::thread::Builder::new()
            .name("zapfast-bridge".to_owned())
            .spawn(move || {
                let last_words = event_tx.clone();
                let io = Io {
                    commands: command_rx,
                    events: Events {
                        queue: event_tx,
                        shutdown: shutdown_rx.clone(),
                    },
                };
                let outcome = catch_unwind(AssertUnwindSafe(move || {
                    let mut stop = shutdown_rx;
                    runtime.block_on(async move {
                        tokio::select! {
                            _ = worker(io) => {}
                            _ = stop.wait_for(|stop| *stop) => {}
                        }
                    });
                }));
                let event = match outcome {
                    Ok(()) => Event::Stopped,
                    Err(_) => Event::Error {
                        code: ErrorCode::WorkerFailed,
                    },
                };
                // A full queue loses this event, never the fact: the caller
                // still reads `Closed` after draining the rest.
                let _ = last_words.try_send(encode(None, event));
                drop(last_words);
                let _ = finished_tx.send(());
            })?;
        Ok(Self {
            commands,
            events: Mutex::new(events),
            shutdown,
            finished: Mutex::new(Some(finished)),
        })
    }

    /// Queues a command without waiting.
    pub fn send(&self, command: CommandEnvelope) -> Result<(), SendError> {
        if *self.shutdown.borrow() {
            return Err(SendError::Closed);
        }
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => SendError::Busy,
                mpsc::error::TrySendError::Closed(_) => SendError::Closed,
            })
    }

    /// Takes the next event without waiting.
    pub fn poll(&self) -> Polled {
        match lock(&self.events).try_recv() {
            Ok(bytes) => Polled::Event(bytes),
            Err(mpsc::error::TryRecvError::Empty) => Polled::Empty,
            Err(mpsc::error::TryRecvError::Disconnected) => Polled::Closed,
        }
    }

    /// Asks the worker to stop. Safe to repeat; returns at once.
    pub fn request_shutdown(&self) {
        self.shutdown.send_replace(true);
    }

    /// Stops the worker and waits for its thread, up to a deadline. `false`
    /// when the thread was still running and had to be abandoned.
    pub fn join(&self) -> bool {
        self.request_shutdown();
        match lock(&self.finished).take() {
            Some(finished) => !matches!(
                finished.recv_timeout(JOIN_DEADLINE),
                Err(std_mpsc::RecvTimeoutError::Timeout)
            ),
            None => true,
        }
    }
}

/// Locks past poisoning: every critical section leaves the data usable.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Command;
    use std::time::Instant;

    fn command(id: u64) -> CommandEnvelope {
        CommandEnvelope {
            v: PROTOCOL_VERSION,
            id,
            command: Command::Refresh,
        }
    }

    fn drain(bridge: &Bridge) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        loop {
            match bridge.poll() {
                Polled::Event(bytes) => {
                    seen.push(
                        serde_json::from_slice::<EventEnvelope>(&bytes)
                            .unwrap()
                            .event,
                    );
                }
                Polled::Closed => return seen,
                Polled::Empty => {
                    assert!(Instant::now() < deadline, "the worker never closed");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    #[test]
    fn a_panicking_worker_is_contained_and_reported() {
        let bridge = Bridge::start(|_io| async { panic!("synthetic worker failure") }).unwrap();
        let failed = Event::Error {
            code: ErrorCode::WorkerFailed,
        };
        assert_eq!(drain(&bridge), [failed]);
        assert_eq!(bridge.send(command(1)), Err(SendError::Closed));
        assert!(bridge.join());
    }

    #[test]
    fn a_worker_blocked_on_a_full_event_queue_still_stops() {
        let bridge =
            Bridge::start(
                |mut io| async move { while io.events.send(None, Event::Ready).await {} },
            )
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        assert!(bridge.join());
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(drain(&bridge).len(), EVENT_QUEUE);
    }

    #[test]
    fn a_full_command_queue_reports_busy_instead_of_blocking() {
        let bridge = Bridge::start(|io| async move {
            let Io {
                commands: _unread,
                mut events,
            } = io;
            events.stopping().await
        })
        .unwrap();
        for id in 0..COMMAND_QUEUE as u64 {
            assert_eq!(bridge.send(command(id)), Ok(()));
        }
        assert_eq!(bridge.send(command(0)), Err(SendError::Busy));
        assert!(bridge.join());
        assert_eq!(bridge.send(command(0)), Err(SendError::Closed));
    }

    #[test]
    fn shutdown_and_join_are_repeatable() {
        let bridge = Bridge::start(|mut io| async move { io.events.stopping().await }).unwrap();
        bridge.request_shutdown();
        bridge.request_shutdown();
        assert!(bridge.join());
        assert!(bridge.join());
        assert_eq!(drain(&bridge), [Event::Stopped]);
    }
}
