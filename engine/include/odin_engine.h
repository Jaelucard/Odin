#ifndef ODIN_ENGINE_H
#define ODIN_ENGINE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// All calls and handles are main-thread-only except wake, which may run on
// any thread. Wake must enqueue a pump, never call back into Servo inline.
typedef struct OdinEngine OdinEngine;
typedef struct OdinPage OdinPage;

OdinEngine *odin_create(void (*wake)(void));
bool odin_pump(OdinEngine *);
void odin_destroy(OdinEngine *); // Drop all owned pages first.
const char *odin_last_error(void); // Borrow until the next failed call.

// Each page owns one WebView. All strings in this API are UTF-8.
OdinPage *odin_open(OdinEngine *, uint64_t generation, const char *url,
                    bool restore, uint32_t width, uint32_t height, float scale);
void odin_close(OdinPage *);
#define ODIN_NAVIGATE 1
#define ODIN_BACK 2
#define ODIN_FORWARD 3
#define ODIN_RELOAD 4
bool odin_navigate(OdinPage *, uint64_t generation, int32_t action, const char *url);
bool odin_display(OdinPage *, bool visible, bool focused);
bool odin_resize(OdinPage *, uint32_t width, uint32_t height, float scale);
bool odin_animating(OdinPage *);
bool odin_ready(OdinPage *);
bool odin_interactive(const OdinPage *);
bool odin_recheck_pending(const OdinPage *);
bool odin_has_edits(const OdinPage *);
// Number of Servo script exception diagnostics since this WebView opened.
uint32_t odin_script_errors(const OdinPage *);
bool odin_can_unload(OdinPage *);
bool odin_restartable(OdinPage *, const char *url);
uint64_t odin_read_identity(OdinPage *, const char *url);

#define ODIN_UPDATED 1
#define ODIN_SUCCEEDED 2
#define ODIN_FAILED 3
#define ODIN_JS_RESULT 4
#define ODIN_JS_ERROR 5
typedef struct {
    uint64_t generation;
    uint64_t request;
    int32_t kind;
    const char *url;
    const char *title;
    const char *detail;
} OdinEvent;
// Borrowed strings expire at the next poll on this page or its close.
bool odin_poll(OdinPage *, OdinEvent *out);
bool odin_evaluate(OdinPage *, uint64_t request, const char *script);
bool odin_inspect_target(const OdinPage *, uint64_t request, const char *selector, uint32_t index);

// RGBA8, top row first. On success the caller owns exactly width*height*4
// bytes. Release once on any thread, including after the page closes.
typedef struct {
    const uint8_t *bytes;
    uint32_t width;
    uint32_t height;
} OdinFrame;
bool odin_frame(OdinPage *, OdinFrame *out);
void odin_free_pixels(const uint8_t *bytes, size_t length);

// Point and scroll deltas use CSS pixels. Positive deltas reveal content
// to the right and below. Buttons use DOM numbering (zero is primary).
#define ODIN_MOVE 1
#define ODIN_DOWN 2
#define ODIN_UP 3
#define ODIN_LEAVE 4
#define ODIN_WHEEL 5
#define ODIN_SHIFT 1
#define ODIN_CONTROL 2
#define ODIN_ALT 4
#define ODIN_META 8
bool odin_pointer(OdinPage *, int32_t action, float x, float y, uint16_t button,
                  double dx, double dy, uint32_t modifiers);
bool odin_key(OdinPage *, bool down, const char *key, const char *code,
              uint32_t modifiers, bool repeat);

#ifdef __cplusplus
}
#endif
#endif
