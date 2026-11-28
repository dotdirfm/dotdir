#include <stdlib.h>
#include <xcb/xcb.h>
#include <xkbcommon/xkbcommon-x11.h>

typedef void (*RecordKey)(void *, uint32_t, uint8_t);

static void record_key(struct xkb_keymap *map, xkb_layout_index_t group, const char *name,
                       char ascii, RecordKey record, void *context) {
    xkb_keycode_t code = xkb_keymap_key_by_name(map, name);
    if (code == XKB_KEYCODE_INVALID) return;
    const xkb_keysym_t *syms;
    if (xkb_keymap_key_get_syms_by_level(map, code, group, 0, &syms) == 1) {
        uint32_t ch = xkb_keysym_to_utf32(*syms);
        if (ch > 127) record(context, ch, ascii);
    }
}

static void record_group(struct xkb_keymap *map, xkb_layout_index_t group,
                         RecordKey record, void *context) {
    // XKB key names describe physical positions within the keyboard rows.
    static const struct { const char *prefix; const char *keys; } rows[] = {
        {"AE", "1234567890-="}, {"AD", "qwertyuiop[]"},
        {"AC", "asdfghjkl;'"}, {"AB", "zxcvbnm,./"}
    };
    for (size_t row = 0; row < sizeof(rows) / sizeof(rows[0]); ++row) {
        for (unsigned i = 0; rows[row].keys[i]; ++i) {
            char name[] = {rows[row].prefix[0], rows[row].prefix[1],
                           '0' + (i + 1) / 10, '0' + (i + 1) % 10, 0};
            record_key(map, group, name, rows[row].keys[i], record, context);
        }
    }
    record_key(map, group, "TLDE", '`', record, context);
    record_key(map, group, "BKSL", '\\', record, context);
}

static struct xkb_keymap *desktop_keymap(struct xkb_context *ctx, xkb_layout_index_t *active) {
    if (!getenv("DISPLAY")) return NULL;
    xcb_connection_t *conn = xcb_connect(NULL, NULL);
    struct xkb_keymap *map = NULL;
    if (!xcb_connection_has_error(conn) &&
        xkb_x11_setup_xkb_extension(conn, XKB_X11_MIN_MAJOR_XKB_VERSION,
                                    XKB_X11_MIN_MINOR_XKB_VERSION,
                                    XKB_X11_SETUP_XKB_EXTENSION_NO_FLAGS,
                                    NULL, NULL, NULL, NULL)) {
        int device = xkb_x11_get_core_keyboard_device_id(conn);
        if (device >= 0) map = xkb_x11_keymap_new_from_device(ctx, conn, device, 0);
        if (map) {
            struct xkb_state *state = xkb_x11_state_new_from_device(map, conn, device);
            if (state) {
                *active = xkb_state_serialize_layout(state, XKB_STATE_LAYOUT_EFFECTIVE);
                xkb_state_unref(state);
            }
        }
    }
    xcb_disconnect(conn);
    return map;
}

void dotdir_keyboard_layout_keys(RecordKey record, void *context) {
    struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    if (!ctx) return;
    xkb_layout_index_t active = 0;
    struct xkb_keymap *map = desktop_keymap(ctx, &active);
    // Without an X server use the session's XKB_DEFAULT_* configuration.
    if (!map) map = xkb_keymap_new_from_names(ctx, NULL, XKB_KEYMAP_COMPILE_NO_FLAGS);
    if (map) {
        xkb_layout_index_t count = xkb_keymap_num_layouts(map);
        if (active < count) record_group(map, active, record, context);
        for (xkb_layout_index_t i = 0; i < count; ++i)
            if (i != active) record_group(map, i, record, context);
        xkb_keymap_unref(map);
    }
    xkb_context_unref(ctx);
}
