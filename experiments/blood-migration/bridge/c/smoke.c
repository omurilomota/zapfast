/* Drives the whole workflow through the public header alone. Exits non-zero at
 * the first broken expectation. */
#define _POSIX_C_SOURCE 200809L
#include "zapfast_bridge.h"

#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define CHECK(condition)                                                      \
    do {                                                                      \
        if (!(condition)) {                                                   \
            fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition);   \
            exit(1);                                                          \
        }                                                                     \
    } while (0)

static void pause_ms(long ms) {
    struct timespec wait = {0, ms * 1000000L};
    nanosleep(&wait, NULL);
}

static int32_t send_json(uint64_t bridge, const char *json) {
    return zfb_send_command(bridge, (const uint8_t *)json, strlen(json));
}

/* Waits for an event containing `needle`; the caller frees the text. */
static char *wait_for(uint64_t bridge, const char *needle) {
    for (int i = 0; i < 5000; i++) {
        uint64_t buffer = 0, len = 0;
        int32_t status = zfb_poll_event(bridge, &buffer, &len);
        if (status == ZFB_EMPTY) {
            pause_ms(1);
            continue;
        }
        CHECK(status == ZFB_OK);
        char *text = malloc(len + 1);
        CHECK(text != NULL);
        CHECK(len == 0 || zfb_buffer_copy(buffer, (uint8_t *)text, len - 1) == ZFB_ERR_TOO_LARGE);
        CHECK(zfb_buffer_copy(buffer, (uint8_t *)text, len) == ZFB_OK);
        text[len] = '\0';
        CHECK(zfb_buffer_free(buffer) == ZFB_OK);
        CHECK(zfb_buffer_free(buffer) == ZFB_ERR_HANDLE);
        if (strstr(text, needle)) return text;
        free(text);
    }
    fprintf(stderr, "no event contained %s\n", needle);
    exit(1);
}

static void *send_many(void *argument) {
    uint64_t bridge = *(uint64_t *)argument;
    for (int i = 0; i < 200; i++) {
        int32_t status = send_json(bridge, "{\"v\":1,\"id\":9,\"command\":{\"type\":\"refresh\"}}");
        CHECK(status == ZFB_OK || status == ZFB_ERR_BUSY);
    }
    return NULL;
}

int main(void) {
    CHECK(zfb_abi_version() == ZFB_ABI_VERSION);

    uint64_t bridge = 7;
    CHECK(zfb_create((const uint8_t *)"{", 1, &bridge) == ZFB_ERR_PROTOCOL && bridge == 0);
    CHECK(zfb_create(NULL, 0, NULL) == ZFB_ERR_ARGUMENT);
    CHECK(zfb_create(NULL, 4, &bridge) == ZFB_ERR_ARGUMENT);
    CHECK(zfb_create(NULL, 0, &bridge) == ZFB_OK && bridge != 0);

    free(wait_for(bridge, "\"type\":\"ready\""));
    char *snapshot = wait_for(bridge, "\"type\":\"snapshot\"");
    CHECK(strstr(snapshot, "demo-alice") != NULL);
    free(snapshot);

    CHECK(send_json(bridge, "{\"v\":1,\"id\":1,\"command\":{\"type\":\"select_chat\",\"chat\":\"demo-bob\"}}") == ZFB_OK);
    free(wait_for(bridge, "\"command_id\":1,\"event\":{\"type\":\"messages\""));

    CHECK(send_json(bridge, "{\"v\":1,\"id\":2,\"command\":{\"type\":\"send_text\",\"chat\":\"demo-bob\","
                            "\"text\":\"synthetic\",\"client_id\":\"c-1\"}}") == ZFB_OK);
    char *sent = wait_for(bridge, "\"client_id\":\"c-1\"");
    CHECK(strstr(sent, "\"delivery\":\"sent\"") != NULL);
    free(sent);
    free(wait_for(bridge, "\"type\":\"chat_updated\""));
    free(wait_for(bridge, "\"delivery\":\"delivered\""));

    CHECK(send_json(bridge, "not json") == ZFB_ERR_PROTOCOL);
    CHECK(send_json(bridge, "{\"v\":2,\"id\":3,\"command\":{\"type\":\"refresh\"}}") == ZFB_ERR_PROTOCOL);
    CHECK(zfb_send_command(bridge, (const uint8_t *)"", ZFB_MAX_COMMAND_BYTES + 1) == ZFB_ERR_TOO_LARGE);
    CHECK(send_json(0, "{}") == ZFB_ERR_HANDLE);

    pthread_t senders[4];
    for (int i = 0; i < 4; i++) CHECK(pthread_create(&senders[i], NULL, send_many, &bridge) == 0);
    for (int i = 0; i < 50; i++) free(wait_for(bridge, "\"command_id\":9"));
    for (int i = 0; i < 4; i++) CHECK(pthread_join(senders[i], NULL) == 0);

    CHECK(zfb_shutdown(bridge) == ZFB_OK);
    CHECK(send_json(bridge, "{\"v\":1,\"id\":4,\"command\":{\"type\":\"refresh\"}}") == ZFB_ERR_CLOSED);
    CHECK(zfb_destroy(bridge) == ZFB_OK);
    CHECK(zfb_destroy(bridge) == ZFB_ERR_HANDLE);

    puts("c smoke: ok");
    return 0;
}
