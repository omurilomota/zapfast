//! Integer handles. An id is never issued twice, and bridges and buffers draw
//! from one counter, so a stale or mistaken handle finds nothing instead of
//! reaching freed or unrelated memory.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use crate::bridge::{Bridge, lock};

/// Unfreed event buffers one bridge may have, so a leaking caller fails early.
pub const MAX_BUFFERS: usize = 64;

struct Buffer {
    owner: u64,
    bytes: Arc<[u8]>,
}

#[derive(Default)]
pub struct Registry {
    last: AtomicU64,
    bridges: Mutex<HashMap<u64, Arc<Bridge>>>,
    buffers: Mutex<HashMap<u64, Buffer>>,
}

pub static REGISTRY: LazyLock<Registry> = LazyLock::new(Registry::default);

impl Registry {
    /// The next id: never zero, which is the "no handle" value.
    fn issue(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn insert(&self, bridge: Bridge) -> u64 {
        let id = self.issue();
        lock(&self.bridges).insert(id, Arc::new(bridge));
        id
    }

    pub fn bridge(&self, id: u64) -> Option<Arc<Bridge>> {
        lock(&self.bridges).get(&id).cloned()
    }

    /// Forgets a bridge and frees the buffers it still had out.
    pub fn remove(&self, id: u64) -> Option<Arc<Bridge>> {
        let bridge = lock(&self.bridges).remove(&id)?;
        lock(&self.buffers).retain(|_, buffer| buffer.owner != id);
        Some(bridge)
    }

    pub fn has_buffer_room(&self, owner: u64) -> bool {
        let buffers = lock(&self.buffers);
        buffers
            .values()
            .filter(|buffer| buffer.owner == owner)
            .count()
            < MAX_BUFFERS
    }

    /// Keeps `bytes` until freed. `None` when `owner` was destroyed meanwhile,
    /// which would otherwise leave a buffer nobody can account for.
    pub fn insert_buffer(&self, owner: u64, bytes: Vec<u8>) -> Option<u64> {
        // Held across the insertion so `remove` cannot sweep in between.
        let bridges = lock(&self.bridges);
        if !bridges.contains_key(&owner) {
            return None;
        }
        let id = self.issue();
        let bytes = bytes.into();
        lock(&self.buffers).insert(id, Buffer { owner, bytes });
        Some(id)
    }

    pub fn buffer(&self, id: u64) -> Option<Arc<[u8]>> {
        lock(&self.buffers)
            .get(&id)
            .map(|buffer| buffer.bytes.clone())
    }

    pub fn free_buffer(&self, id: u64) -> bool {
        lock(&self.buffers).remove(&id).is_some()
    }
}
