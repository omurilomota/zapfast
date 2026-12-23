/* C ABI between a Blood UI and the Rust worker in bridge/rust.
 *
 * Experimental and internal: linked into one process, never installed, and not
 * an interface for other programs. Messages are the JSON documents described
 * in CONTRACT.md.
 *
 * Handles are 64-bit ids, never pointers. An id is never reused, zero is never
 * issued, and passing a stale or foreign one returns ZFB_ERR_HANDLE.
 *
 * Threads: every function may be called from any thread. Events are ordered
 * for a single polling thread.
 */
#ifndef ZAPFAST_BRIDGE_H
#define ZAPFAST_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define ZFB_ABI_VERSION (1)

#define ZFB_OK (0)
#define ZFB_EMPTY (1)             /* nothing to read yet */
#define ZFB_ERR_HANDLE (-1)       /* unknown, destroyed or freed id */
#define ZFB_ERR_ARGUMENT (-2)     /* null pointer where one is not allowed */
#define ZFB_ERR_TOO_LARGE (-3)    /* input over its limit, or buffer too small */
#define ZFB_ERR_PROTOCOL (-4)     /* malformed JSON or another version */
#define ZFB_ERR_BUSY (-5)         /* queue full, or too many unfreed buffers */
#define ZFB_ERR_CLOSED (-6)       /* worker ended; for polls, and all was read */
#define ZFB_ERR_TIMEOUT (-7)      /* destroy abandoned a worker still running */
#define ZFB_ERR_PANIC (-8)        /* a Rust panic was contained */
#define ZFB_ERR_INTERNAL (-9)     /* the worker could not be started */

#define ZFB_MAX_COMMAND_BYTES (262144)
#define ZFB_MAX_EVENT_BYTES (16777216)
#define ZFB_MAX_BUFFERS (64)      /* unfreed event buffers per bridge */

uint32_t zfb_abi_version(void);

/* Starts a worker over synthetic data. `config` is a JSON object, or empty for
 * the defaults; it is copied. On success *out_bridge is the new handle, on
 * failure it is zero. */
int32_t zfb_create(const uint8_t *config, size_t config_len, uint64_t *out_bridge);

/* Only in the library built from bridge/backend. Opens the account kept under
 * the directory `dir` with the application's own backend. That unlocks its
 * archive through the desktop keyring and CONNECTS TO WHATSAPP when there is a
 * network, so tests run it without one. */
int32_t zfb_open_backend(const uint8_t *dir, size_t dir_len, uint64_t *out_bridge);

/* Only in the library built from bridge/backend. The same adapter over a
 * scripted stand-in for the backend, for tests: see rehearsal.rs. */
int32_t zfb_open_rehearsal(uint64_t *out_bridge);

/* Queues one command; the bytes are copied. Never waits. */
int32_t zfb_send_command(uint64_t bridge, const uint8_t *command, size_t command_len);

/* Takes the next event. On ZFB_OK, *out_buffer is a buffer of *out_len bytes
 * that belongs to the caller until zfb_buffer_free or zfb_destroy. Otherwise
 * both are zero. Never waits, and ZFB_ERR_BUSY leaves the event queued. */
int32_t zfb_poll_event(uint64_t bridge, uint64_t *out_buffer, uint64_t *out_len);

/* Copies a whole buffer into `dst`. A `capacity` below its length copies
 * nothing and returns ZFB_ERR_TOO_LARGE. */
int32_t zfb_buffer_copy(uint64_t buffer, uint8_t *dst, size_t capacity);

int32_t zfb_buffer_free(uint64_t buffer);

/* Asks the worker to stop and returns at once. Repeatable. Remaining events
 * can still be polled, ending with "stopped" and then ZFB_ERR_CLOSED. */
int32_t zfb_shutdown(uint64_t bridge);

/* Stops the worker, waits for its thread (5 seconds at most), and frees the
 * handle with its buffers. A second call returns ZFB_ERR_HANDLE. */
int32_t zfb_destroy(uint64_t bridge);

#ifdef __cplusplus
}
#endif

#endif /* ZAPFAST_BRIDGE_H */
