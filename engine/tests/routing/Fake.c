// Queue events asynchronously through the production C interface. This double
// keeps input per handle, injects stale completions and never loads a real URL.
#include "odin_engine.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct OdinEngine { void (*wake)(void); };
struct OdinPage {
    OdinEngine *engine;
    bool visible, focused, loading;
    uint64_t generation;
    char url[320], typed[320], snapshot[1024];
    int clicks, wheel;
    OdinEvent events[16];
    unsigned read, write;
};

static void push(OdinPage *p, int kind, uint64_t request) {
    assert(p->write < sizeof p->events / sizeof p->events[0]);
    p->events[p->write++] = (OdinEvent){
        p->generation, request, kind, p->url, "Test", p->snapshot
    };
    p->engine->wake();
}

OdinEngine *odin_create(void (*wake)(void)) {
    OdinEngine *e = calloc(1, sizeof *e);
    e->wake = wake;
    return e;
}

void odin_destroy(OdinEngine *e) { free(e); }
const char *odin_last_error(void) { return "Unsupported history or invalid URL"; }
bool odin_pump(OdinEngine *e) { return true; }

OdinPage *odin_open(OdinEngine *e, uint64_t gen, const char *url, bool restore,
                    uint32_t width, uint32_t height, float scale) {
    if (strncmp(url, "file:", 5) == 0) return NULL;
    OdinPage *p = calloc(1, sizeof *p);
    p->engine = e;
    p->generation = gen;
    p->loading = true;
    snprintf(p->url, sizeof p->url, "%s", url);
    push(p, ODIN_UPDATED, 0);
    push(p, strstr(url, "fail") ? ODIN_FAILED : ODIN_SUCCEEDED, 0);
    return p;
}

void odin_close(OdinPage *p) { free(p); }

bool odin_navigate(OdinPage *p, uint64_t gen, int32_t action, const char *url) {
    if (p->loading) return false;
    push(p, ODIN_SUCCEEDED, 0); // A late result for the previous generation.
    p->generation = gen;
    if (action == ODIN_BACK || action == ODIN_FORWARD) return false;
    if (action != ODIN_RELOAD) snprintf(p->url, sizeof p->url, "%s", url);
    char *route = strstr(p->url, "/redirect");
    if (route) strcpy(route, "/actual");
    p->loading = true;
    push(p, ODIN_SUCCEEDED, 0);
    return true;
}

bool odin_display(OdinPage *p, bool visible, bool focused) {
    p->visible = visible;
    p->focused = focused;
    return true;
}

bool odin_resize(OdinPage *p, uint32_t w, uint32_t h, float scale) { return true; }
bool odin_animating(OdinPage *p) { return false; }
bool odin_ready(OdinPage *p) { return !p->loading; }
bool odin_interactive(const OdinPage *p) { return !p->loading || strstr(p->url, "/interactive") != NULL; }
bool odin_recheck_pending(const OdinPage *p) { return false; }
bool odin_has_edits(const OdinPage *p) { return p->typed[0] != 0; }
bool odin_can_unload(OdinPage *p) { return !p->visible; }
bool odin_restartable(OdinPage *p, const char *url) { return !p->loading && !strcmp(p->url, url); }
uint64_t odin_read_identity(OdinPage *p, const char *url) { (void)p; (void)url; return 0; }

bool odin_poll(OdinPage *p, OdinEvent *out) {
    if (p->read == p->write) return false;
    *out = p->events[p->read++];
    if (out->generation == p->generation && (out->kind == ODIN_SUCCEEDED || out->kind == ODIN_FAILED))
        p->loading = false;
    return true;
}

bool odin_evaluate(OdinPage *p, uint64_t request, const char *script) {
    snprintf(p->snapshot, sizeof p->snapshot, "%s|%d|%d|%s", p->url, p->clicks, p->wheel, p->typed);
    push(p, strcmp(script, "throw") == 0 ? ODIN_JS_ERROR : ODIN_JS_RESULT, request);
    return true;
}

bool odin_frame(OdinPage *p, OdinFrame *f) { return false; }
void odin_free_pixels(const uint8_t *pixels, size_t count) {}

bool odin_key(OdinPage *p, bool down, const char *key, const char *code, uint32_t mods, bool repeat) {
    assert(p->visible && p->focused);
    if (down) strncat(p->typed, key, sizeof p->typed - strlen(p->typed) - 1);
    return true;
}

bool odin_pointer(OdinPage *p, int32_t action, float x, float y, uint16_t button,
                  double dx, double dy, uint32_t mods) {
    assert(p->visible && p->focused);
    if (action == ODIN_UP) p->clicks++;
    if (action == ODIN_WHEEL) p->wheel += (int)dy;
    return true;
}
