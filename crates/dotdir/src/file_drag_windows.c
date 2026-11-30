// Hand a captured GPUI drag to Explorer's native Shell/OLE drag loop.
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <stdlib.h>

// SetTimer dispatches on the GUI thread after GPUI's mouse callback returns.
// The nested OLE loop can then deliver drops back into other DotDir windows.
static IDataObject *pending_drag;

static void CALLBACK start_drag(HWND window, UINT message, UINT_PTR timer, DWORD time) {
    KillTimer(NULL, timer);
    IDataObject *data = pending_drag;
    pending_drag = NULL;
    if (!data) return;
    if (GetAsyncKeyState(VK_LBUTTON) < 0) {
        DWORD effect = DROPEFFECT_NONE;
        ReleaseCapture();
        SHDoDragDrop(NULL, data, NULL, DROPEFFECT_COPY, &effect);
    }
    IDataObject_Release(data);
}

int dotdir_queue_shell_drag(const wchar_t *const *paths, UINT count) {
    if (!count || pending_drag) return 0;
    PIDLIST_ABSOLUTE *ids = calloc(count, sizeof(*ids));
    if (!ids) return 0;
    HRESULT hr = S_OK;
    UINT loaded = 0;
    for (; loaded < count; ++loaded) {
        hr = SHParseDisplayName(paths[loaded], NULL, &ids[loaded], 0, NULL);
        if (FAILED(hr)) break;
    }
    IShellItemArray *items = NULL;
    if (SUCCEEDED(hr)) {
        hr = SHCreateShellItemArrayFromIDLists(count, (PCIDLIST_ABSOLUTE_ARRAY)ids, &items);
    }
    for (UINT i = 0; i < loaded; ++i) CoTaskMemFree(ids[i]);
    free(ids);
    if (FAILED(hr)) return 0;
    hr = IShellItemArray_BindToHandler(items, NULL, &BHID_DataObject, &IID_IDataObject,
                                       (void **)&pending_drag);
    IShellItemArray_Release(items);
    if (FAILED(hr)) return 0;
    if (!SetTimer(NULL, 0, USER_TIMER_MINIMUM, start_drag)) {
        IDataObject_Release(pending_drag);
        pending_drag = NULL;
        return 0;
    }
    return 1;
}
