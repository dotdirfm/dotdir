// Keep Wry responsible for the page and IPC. GPUI positions its native parent
// between the main scene and deferred overlays.
use anyhow::{Context as _, Result};
use gpui_kit::{AnyWindowHandle, App, AsyncApp, Bounds, Pixels, Window, WindowCompositionSurface};

pub(super) struct Composition {
    parent: platform::Parent,
    surface: WindowCompositionSurface,
    window: AnyWindowHandle,
    cx: AsyncApp,
}

impl Composition {
    pub fn attach(view: &wry::WebView, window: &Window, cx: &App) -> Result<Self> {
        let tree = window.enable_window_composition()?;
        let surface = tree.create_native_surface()?;
        let attach = || {
            let native = surface.platform_surface()?;
            native.set_visible(false)?;
            platform::Parent::attach(view, window, native.platform_handle()?)
        };
        match attach() {
            Ok(parent) => Ok(Self {
                parent,
                surface,
                window: window.window_handle(),
                cx: cx.to_async(),
            }),
            Err(error) => {
                tree.remove_surface(surface.id())?;
                Err(error)
            }
        }
    }

    pub fn place(&self, view: &wry::WebView, bounds: Bounds<Pixels>, scale: f32) -> Result<()> {
        let native = self.surface.platform_surface()?;
        native.set_bounds(bounds.to_device_pixels(scale))?;
        let mut local = super::rect(bounds);
        local.position = wry::dpi::LogicalPosition::new(0., 0.).into();
        view.set_bounds(local)?;
        native.set_visible(true)
    }

    pub fn hide(&self) {
        if let Ok(native) = self.surface.platform_surface() {
            let _ = native.set_visible(false);
        }
    }
}

impl Drop for Composition {
    fn drop(&mut self) {
        self.hide();
        self.parent.restore();
        // Tabs can be dropped during a window update. Remove the surface after
        // that borrow ends, including when a page replaces its native view.
        let window = self.window;
        let id = self.surface.id();
        self.cx
            .spawn(async move |cx| {
                let _ = window.update(cx, |_, window, _| {
                    if let Ok(tree) = window.enable_window_composition() {
                        let _ = tree.remove_surface(id);
                    }
                    window.refresh();
                });
            })
            .detach();
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::rc::Retained;
    use objc2_app_kit::NSView;
    use wry::WebViewExtMacOS;

    pub struct Parent {
        original: Retained<NSView>,
        child: Retained<NSView>,
    }

    impl Parent {
        pub fn attach(
            view: &wry::WebView,
            _: &Window,
            handle: Box<dyn std::any::Any>,
        ) -> Result<Self> {
            let address = *handle
                .downcast_ref::<usize>()
                .context("Expected an AppKit composition surface")?;
            // GPUI owns this NSView for the lifetime of the surface. Both views
            // are on the main thread. Preserve Wry's original focus parent.
            let parent = unsafe { (address as *const NSView).as_ref() }
                .context("Missing composition view")?;
            let child: Retained<NSView> = view.webview().into_super().into_super();
            let original = unsafe { child.superview() }.context("Missing webview parent")?;
            parent.addSubview(&child);
            Ok(Self { original, child })
        }

        pub fn restore(&self) {
            self.original.addSubview(&self.child);
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use gtk::{gdk, glib::translate::*, prelude::*};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use wry::WebViewExtUnix;

    pub struct Parent {
        original: gdk::Window,
        child: gdk::Window,
        _container: gdk::Window,
    }

    fn foreign(display: &gdkx11::X11Display, handle: RawWindowHandle) -> Result<gdk::Window> {
        let RawWindowHandle::Xcb(x) = handle else {
            anyhow::bail!("Expected an X11 surface")
        };
        // GDK returns a new reference, or null if the X window has gone away.
        let window: Option<gdk::Window> = unsafe {
            from_glib_full(gdkx11::ffi::gdk_x11_window_foreign_new_for_display(
                display.to_glib_none().0,
                x.window.get().into(),
            ))
        };
        window.context("Missing X11 window")
    }

    impl Parent {
        pub fn attach(
            view: &wry::WebView,
            window: &Window,
            handle: Box<dyn std::any::Any>,
        ) -> Result<Self> {
            let child = view
                .webview()
                .toplevel()
                .and_then(|widget| widget.window())
                .context("Missing GTK webview window")?;
            // X11 shape cutouts alone cannot blend the translucent modal backdrop.
            let screen = child.screen();
            anyhow::ensure!(
                screen.is_composited() && screen.rgba_visual().is_some(),
                "X11 needs a compositing manager and an RGBA visual"
            );
            let display = child
                .display()
                .downcast::<gdkx11::X11Display>()
                .ok()
                .context("Expected X11 display")?;
            let original = foreign(&display, HasWindowHandle::window_handle(window)?.as_raw())?;
            let container = foreign(
                &display,
                *handle
                    .downcast_ref::<RawWindowHandle>()
                    .context("Expected X11 handle")?,
            )?;
            child.reparent(&container, 0, 0);
            Ok(Self {
                original,
                child,
                _container: container,
            })
        }

        pub fn restore(&self) {
            self.child.reparent(&self.original, 0, 0);
        }
    }
}
