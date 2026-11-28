#include <windows.h>
#include <stdint.h>
#include <stdlib.h>

typedef void (*RecordKey)(void *, uint32_t, uint8_t);

static void record_layout(HKL layout, RecordKey record, void *context) {
    // Set 1 scan codes for the four ANSI keyboard rows.
    static const struct { UINT first; const char *keys; } rows[] = {
        {0x02, "1234567890-="}, {0x10, "qwertyuiop[]"},
        {0x1e, "asdfghjkl;'`"}, {0x2b, "\\zxcvbnm,./"}
    };
    for (size_t row = 0; row < sizeof(rows) / sizeof(rows[0]); ++row) {
        for (UINT i = 0; rows[row].keys[i]; ++i) {
            UINT key = MapVirtualKeyExW(rows[row].first + i, MAPVK_VSC_TO_VK_EX, layout);
            UINT ch = MapVirtualKeyExW(key, MAPVK_VK_TO_CHAR, layout) & 0xffff;
            if (ch > 127) record(context, ch, rows[row].keys[i]);
        }
    }
}

void dotdir_keyboard_layout_keys(RecordKey record, void *context) {
    record_layout(GetKeyboardLayout(0), record, context);
    int count = GetKeyboardLayoutList(0, NULL);
    if (count <= 0) return;
    HKL *layouts = calloc((size_t)count, sizeof(HKL));
    if (!layouts) return;
    count = GetKeyboardLayoutList(count, layouts);
    for (int i = 0; i < count; ++i) record_layout(layouts[i], record, context);
    free(layouts);
}
