//! C ABI between a Blood UI and a Rust worker. `../zapfast_bridge.h` is the
//! contract callers read; every function here is declared and documented there.
//!
//! Nothing but integers and caller-owned byte ranges crosses the boundary, no
//! function waits for the worker except `zfb_destroy`, and no panic leaves.

mod bridge;
mod handles;
mod mock;
pub mod protocol;

use std::panic::{AssertUnwindSafe, catch_unwind};

pub use bridge::{Bridge, Events, Io, Polled, SendError};
use handles::REGISTRY;
use protocol::{CommandEnvelope, Config, MAX_COMMAND_BYTES, PROTOCOL_VERSION};

pub const ZFB_OK: i32 = 0;
pub const ZFB_EMPTY: i32 = 1;
pub const ZFB_ERR_HANDLE: i32 = -1;
pub const ZFB_ERR_ARGUMENT: i32 = -2;
pub const ZFB_ERR_TOO_LARGE: i32 = -3;
pub const ZFB_ERR_PROTOCOL: i32 = -4;
pub const ZFB_ERR_BUSY: i32 = -5;
pub const ZFB_ERR_CLOSED: i32 = -6;
pub const ZFB_ERR_TIMEOUT: i32 = -7;
pub const ZFB_ERR_PANIC: i32 = -8;
pub const ZFB_ERR_INTERNAL: i32 = -9;

/// Runs an entry point's body, turning a panic into a status code.
fn guard(body: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(code) | Err(code)) => code,
        Err(_) => ZFB_ERR_PANIC,
    }
}

/// # Safety
/// `data` must be readable for `len` bytes unless `len` is zero.
unsafe fn input<'a>(data: *const u8, len: usize) -> Result<&'a [u8], i32> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(ZFB_ERR_ARGUMENT);
    }
    if len > MAX_COMMAND_BYTES {
        return Err(ZFB_ERR_TOO_LARGE);
    }
    // SAFETY: non-null and, by the caller's promise, readable for `len` bytes.
    Ok(unsafe { std::slice::from_raw_parts(data, len) })
}

#[unsafe(no_mangle)]
pub extern "C" fn zfb_abi_version() -> u32 {
    PROTOCOL_VERSION
}

/// The common part of every function that starts a bridge: `start` gets the
/// caller's bytes, and the handle of what it returns goes to `out_bridge`.
///
/// # Safety
/// `data` must be readable for `len` bytes and `out_bridge` writable.
pub unsafe fn open(
    data: *const u8,
    len: usize,
    out_bridge: *mut u64,
    start: impl FnOnce(&[u8]) -> Result<Bridge, i32>,
) -> i32 {
    guard(|| {
        if out_bridge.is_null() {
            return Err(ZFB_ERR_ARGUMENT);
        }
        // SAFETY: checked for null; writable by the caller's promise.
        unsafe { out_bridge.write(0) };
        // SAFETY: forwarded from this function's own contract.
        let bridge = start(unsafe { input(data, len) }?)?;
        // SAFETY: as above.
        unsafe { out_bridge.write(REGISTRY.insert(bridge)) };
        Ok(ZFB_OK)
    })
}

/// # Safety
/// `config` must be readable for `config_len` bytes and `out_bridge` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_create(
    config: *const u8,
    config_len: usize,
    out_bridge: *mut u64,
) -> i32 {
    let start = |bytes: &[u8]| {
        let config: Config = if bytes.is_empty() {
            Config::default()
        } else {
            serde_json::from_slice(bytes).map_err(|_| ZFB_ERR_PROTOCOL)?
        };
        if !config.is_valid() {
            return Err(ZFB_ERR_PROTOCOL);
        }
        Bridge::start(move |io| mock::run(config, io)).map_err(|_| ZFB_ERR_INTERNAL)
    };
    // SAFETY: forwarded from this function's own contract.
    unsafe { open(config, config_len, out_bridge, start) }
}

/// # Safety
/// `command` must be readable for `command_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_send_command(
    bridge: u64,
    command: *const u8,
    command_len: usize,
) -> i32 {
    guard(|| {
        let bridge = REGISTRY.bridge(bridge).ok_or(ZFB_ERR_HANDLE)?;
        // SAFETY: forwarded from this function's own contract.
        let bytes = unsafe { input(command, command_len) }?;
        let command: CommandEnvelope =
            serde_json::from_slice(bytes).map_err(|_| ZFB_ERR_PROTOCOL)?;
        if command.v != PROTOCOL_VERSION {
            return Err(ZFB_ERR_PROTOCOL);
        }
        match bridge.send(command) {
            Ok(()) => Ok(ZFB_OK),
            Err(SendError::Busy) => Err(ZFB_ERR_BUSY),
            Err(SendError::Closed) => Err(ZFB_ERR_CLOSED),
        }
    })
}

/// # Safety
/// `out_buffer` and `out_len` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_poll_event(
    bridge: u64,
    out_buffer: *mut u64,
    out_len: *mut u64,
) -> i32 {
    guard(|| {
        if out_buffer.is_null() || out_len.is_null() {
            return Err(ZFB_ERR_ARGUMENT);
        }
        // SAFETY: checked for null; writable by the caller's promise.
        unsafe {
            out_buffer.write(0);
            out_len.write(0);
        }
        let owner = bridge;
        let bridge = REGISTRY.bridge(owner).ok_or(ZFB_ERR_HANDLE)?;
        // Before taking the event, so refusing cannot lose it.
        if !REGISTRY.has_buffer_room(owner) {
            return Err(ZFB_ERR_BUSY);
        }
        let bytes = match bridge.poll() {
            Polled::Event(bytes) => bytes,
            Polled::Empty => return Ok(ZFB_EMPTY),
            Polled::Closed => return Err(ZFB_ERR_CLOSED),
        };
        let len = bytes.len() as u64;
        let buffer = REGISTRY.insert_buffer(owner, bytes).ok_or(ZFB_ERR_HANDLE)?;
        // SAFETY: as above.
        unsafe {
            out_buffer.write(buffer);
            out_len.write(len);
        }
        Ok(ZFB_OK)
    })
}

/// # Safety
/// `dst` must be writable for `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn zfb_buffer_copy(buffer: u64, dst: *mut u8, capacity: usize) -> i32 {
    guard(|| {
        let bytes = REGISTRY.buffer(buffer).ok_or(ZFB_ERR_HANDLE)?;
        if capacity < bytes.len() {
            return Err(ZFB_ERR_TOO_LARGE);
        }
        if bytes.is_empty() {
            return Ok(ZFB_OK);
        }
        if dst.is_null() {
            return Err(ZFB_ERR_ARGUMENT);
        }
        // SAFETY: `dst` holds `capacity >= bytes.len()` writable bytes, and the
        // source is a private allocation the caller has no pointer to.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()) };
        Ok(ZFB_OK)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn zfb_buffer_free(buffer: u64) -> i32 {
    guard(|| {
        if REGISTRY.free_buffer(buffer) {
            Ok(ZFB_OK)
        } else {
            Err(ZFB_ERR_HANDLE)
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn zfb_shutdown(bridge: u64) -> i32 {
    guard(|| {
        let bridge = REGISTRY.bridge(bridge).ok_or(ZFB_ERR_HANDLE)?;
        bridge.request_shutdown();
        Ok(ZFB_OK)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn zfb_destroy(bridge: u64) -> i32 {
    guard(|| {
        let bridge = REGISTRY.remove(bridge).ok_or(ZFB_ERR_HANDLE)?;
        if bridge.join() {
            Ok(ZFB_OK)
        } else {
            Err(ZFB_ERR_TIMEOUT)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_a_status_code() {
        assert_eq!(guard(|| panic!("synthetic")), ZFB_ERR_PANIC);
        assert_eq!(guard(|| Ok(ZFB_EMPTY)), ZFB_EMPTY);
        assert_eq!(guard(|| Err(ZFB_ERR_BUSY)), ZFB_ERR_BUSY);
    }

    /// The header is written by hand, so its constants are checked here and
    /// its prototypes by the C program that links against the library.
    #[test]
    fn the_header_agrees_with_the_library() {
        let header = include_str!("../../zapfast_bridge.h");
        for (name, value) in [
            ("ZFB_ABI_VERSION", PROTOCOL_VERSION as i64),
            ("ZFB_OK", ZFB_OK as i64),
            ("ZFB_EMPTY", ZFB_EMPTY as i64),
            ("ZFB_ERR_HANDLE", ZFB_ERR_HANDLE as i64),
            ("ZFB_ERR_ARGUMENT", ZFB_ERR_ARGUMENT as i64),
            ("ZFB_ERR_TOO_LARGE", ZFB_ERR_TOO_LARGE as i64),
            ("ZFB_ERR_PROTOCOL", ZFB_ERR_PROTOCOL as i64),
            ("ZFB_ERR_BUSY", ZFB_ERR_BUSY as i64),
            ("ZFB_ERR_CLOSED", ZFB_ERR_CLOSED as i64),
            ("ZFB_ERR_TIMEOUT", ZFB_ERR_TIMEOUT as i64),
            ("ZFB_ERR_PANIC", ZFB_ERR_PANIC as i64),
            ("ZFB_ERR_INTERNAL", ZFB_ERR_INTERNAL as i64),
            ("ZFB_MAX_COMMAND_BYTES", MAX_COMMAND_BYTES as i64),
            ("ZFB_MAX_EVENT_BYTES", protocol::MAX_EVENT_BYTES as i64),
            ("ZFB_MAX_BUFFERS", handles::MAX_BUFFERS as i64),
        ] {
            let line = format!("#define {name} ({value})");
            assert!(
                header.lines().any(|found| found.starts_with(&line)),
                "missing: {line}"
            );
        }
    }
}
