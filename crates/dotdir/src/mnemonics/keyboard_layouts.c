// Read Unicode labels from the keyboard layouts enabled in macOS Keyboard settings.
#include <Carbon/Carbon.h>
#include <stdint.h>

typedef void (*RecordKey)(void *, uint32_t, uint8_t);

static void record_layout(TISInputSourceRef source, RecordKey record, void *context) {
    CFDataRef data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
    if (!data) return;
    const UCKeyboardLayout *layout = (const UCKeyboardLayout *)CFDataGetBytePtr(data);
    static const char us[] = {
        [kVK_ANSI_A] = 'a', [kVK_ANSI_B] = 'b', [kVK_ANSI_C] = 'c',
        [kVK_ANSI_D] = 'd', [kVK_ANSI_E] = 'e', [kVK_ANSI_F] = 'f',
        [kVK_ANSI_G] = 'g', [kVK_ANSI_H] = 'h', [kVK_ANSI_I] = 'i',
        [kVK_ANSI_J] = 'j', [kVK_ANSI_K] = 'k', [kVK_ANSI_L] = 'l',
        [kVK_ANSI_M] = 'm', [kVK_ANSI_N] = 'n', [kVK_ANSI_O] = 'o',
        [kVK_ANSI_P] = 'p', [kVK_ANSI_Q] = 'q', [kVK_ANSI_R] = 'r',
        [kVK_ANSI_S] = 's', [kVK_ANSI_T] = 't', [kVK_ANSI_U] = 'u',
        [kVK_ANSI_V] = 'v', [kVK_ANSI_W] = 'w', [kVK_ANSI_X] = 'x',
        [kVK_ANSI_Y] = 'y', [kVK_ANSI_Z] = 'z', [kVK_ANSI_0] = '0',
        [kVK_ANSI_1] = '1', [kVK_ANSI_2] = '2', [kVK_ANSI_3] = '3',
        [kVK_ANSI_4] = '4', [kVK_ANSI_5] = '5', [kVK_ANSI_6] = '6',
        [kVK_ANSI_7] = '7', [kVK_ANSI_8] = '8', [kVK_ANSI_9] = '9',
        [kVK_ANSI_Equal] = '=', [kVK_ANSI_Minus] = '-', [kVK_ANSI_RightBracket] = ']',
        [kVK_ANSI_LeftBracket] = '[', [kVK_ANSI_Semicolon] = ';', [kVK_ANSI_Quote] = '\'',
        [kVK_ANSI_Backslash] = '\\', [kVK_ANSI_Comma] = ',', [kVK_ANSI_Slash] = '/',
        [kVK_ANSI_Period] = '.', [kVK_ANSI_Grave] = '`',
    };
    UInt32 keyboard = LMGetKbdType();
    for (UInt16 code = 0; code < sizeof(us); ++code) {
        if (!us[code]) continue;
        UInt32 dead = 0;
        UniChar chars[2];
        UniCharCount length = 0;
        OSStatus status = UCKeyTranslate(layout, code, kUCKeyActionDisplay, 0, keyboard,
                                         kUCKeyTranslateNoDeadKeysMask, &dead, 2, &length, chars);
        if (status == noErr && length == 1 && chars[0] > 127)
            record(context, chars[0], us[code]);
    }
}

void dotdir_keyboard_layout_keys(RecordKey record, void *context) {
    // A character on several enabled layouts uses the active layout's position first.
    TISInputSourceRef current = TISCopyCurrentKeyboardLayoutInputSource();
    if (current) {
        record_layout(current, record, context);
        CFRelease(current);
    }
    CFArrayRef sources = TISCreateInputSourceList(NULL, false);
    if (!sources) return;
    for (CFIndex i = 0; i < CFArrayGetCount(sources); ++i)
        record_layout((TISInputSourceRef)CFArrayGetValueAtIndex(sources, i), record, context);
    CFRelease(sources);
}
