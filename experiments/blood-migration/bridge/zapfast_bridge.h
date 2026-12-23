/* ZapFast <-> Blood native bridge — C ABI header (DESIGN ONLY).
 *
 * Part of the ZapFast -> Blood migration experiment
 * (experiments/blood-migration/). See CONTRACT.md in this directory.
 *
 * This header is NOT implemented or compiled yet: the Rust cdylib and
 * the Blood `extern service` binding are Phase 2 work, gated on the
 * pinned Blood 0.0.19 toolchain. Do not link against it.
 *
 * Ownership: the Rust side allocates all buffers; callers release
 * them with zapfast_free(). Handles are opaque and one per account.
 * No Rust types cross this boundary. No panics cross it.
 */
#ifndef ZAPFAST_BRIDGE_H
#define ZAPFAST_BRIDGE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ZapfastBackend ZapfastBackend; /* opaque handle */

ZapfastBackend *zapfast_backend_create(const char *account_id, char **err);
int zapfast_backend_destroy(ZapfastBackend *h);
int zapfast_backend_send_command(ZapfastBackend *h, uint32_t kind,
                                 const char *payload_json,
                                 uint64_t generation);
int zapfast_backend_poll_event(ZapfastBackend *h, char **out_json,
                               uint64_t *out_len, char **err);
int zapfast_backend_shutdown(ZapfastBackend *h);
void zapfast_free(void *p);

#ifdef __cplusplus
}
#endif

#endif /* ZAPFAST_BRIDGE_H */
