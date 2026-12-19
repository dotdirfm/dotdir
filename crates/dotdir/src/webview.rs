// Embedded panels and standalone windows share resource loading and the VS Code bridge.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    path::PathBuf,
    sync::{Arc, RwLock},
};
use wry::{WebViewBuilder, http::Response};

struct Content {
    html: String,
    roots: Vec<PathBuf>,
    scripts: bool,
}
impl Content {
    fn resource(&self, path: &str) -> Option<(String, Vec<u8>)> {
        if path == "/index.html" {
            return Some((
                "text/html; charset=utf-8".into(),
                self.html.as_bytes().to_vec(),
            ));
        }
        let url = url::Url::parse(&format!("file://{}", path.strip_prefix("/resource")?)).ok()?;
        let file = url.to_file_path().ok()?.canonicalize().ok()?;
        if !self.roots.iter().any(|root| file.starts_with(root)) || !file.is_file() {
            return None;
        }
        let mime = mime_guess::from_path(&file)
            .first_or_octet_stream()
            .to_string();
        Some((mime, std::fs::read(file).ok()?))
    }
    fn serve(&self, path: &str) -> Response<Cow<'static, [u8]>> {
        let Some((mime, bytes)) = self.resource(path) else {
            return Response::builder()
                .status(404)
                .body(Cow::Owned(vec![]))
                .unwrap();
        };
        let mut response = Response::builder()
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff");
        if !self.scripts {
            response = response.header(
                "Content-Security-Policy",
                "script-src 'none'; object-src 'none'",
            );
        }
        response.body(Cow::Owned(bytes)).unwrap()
    }
}
const BRIDGE: &str = r#"(()=>{
 let acquired=false;
 let state=JSON.parse(sessionStorage.getItem('dotdir.state')??JSON.stringify(__INITIAL_STATE__));
 Object.defineProperty(window,'acquireVsCodeApi',{value:()=>{
 if(acquired)throw Error('VS Code API already acquired');
 acquired=true;
 return Object.freeze({
 postMessage(value){window.ipc.postMessage(JSON.stringify({event:'message',value}))},
 getState(){return state},
 setState(value){state=value;sessionStorage.setItem('dotdir.state',JSON.stringify(value??null));window.ipc.postMessage(JSON.stringify({event:'saveState',value}));return value}
 });
 }});
})()"#;
// Compare the exact URL constructed for this panel. A reload may append
// a revision query and a fragment, but may never change the resource.
fn panel_document(page: &str, sender: &str) -> bool {
    !page.is_empty() && sender.split(['?', '#']).next() == Some(page)
}

// Wry 0.58 uses the sending frame request on WKWebView and WebMessage
// Source on WebView2. WebKitGTK reports the top-level page only, so this
// check there cannot authenticate individual frames. Never use JSON to
// establish sender identity.
fn panel_event(page: &str, sender: &str, embedded: bool, body: &str) -> Option<Value> {
    if !panel_document(page, sender) {
        return None;
    }
    let value: Value = serde_json::from_str(body).ok()?;
    match value.get("event")?.as_str()? {
        "message" | "saveState" => Some(value),
        "activate" | "palette" | "switchPanel" if embedded => Some(value),
        _ => None,
    }
}

struct Page {
    content: Arc<RwLock<Content>>,
    url: String,
    revision: u64,
}

impl Page {
    fn prepare<'a>(
        first: &Value,
        embedded: bool,
        emit: impl Fn(Value) + Clone + 'static,
    ) -> Result<(Self, WebViewBuilder<'a>)> {
        let host = first["host"].as_str().unwrap_or("");
        ensure!(
            host.len() == 32 && host.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid panel identifier"
        );
        let url = if cfg!(windows) {
            format!("http://dotdir.{host}/index.html")
        } else {
            format!("dotdir://{host}/index.html")
        };
        let scripts = first["scripts"] == true;
        let roots = serde_json::from_value::<Vec<PathBuf>>(first["roots"].clone())?
            .into_iter()
            .filter_map(|p| p.canonicalize().ok())
            .collect();
        let content = Arc::new(RwLock::new(Content {
            html: first["html"].as_str().unwrap_or("").into(),
            roots,
            scripts,
        }));
        let resources = content.clone();
        let page = url.clone();
        let ready = emit.clone();
        let sender_page = url.clone();
        let builder = WebViewBuilder::new()
            .with_incognito(true)
            .with_custom_protocol("dotdir".into(), move |_, request| {
                resources.read().unwrap().serve(request.uri().path())
            })
            .with_navigation_handler(move |target| panel_document(&page, &target))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_on_page_load_handler(move |event, _| {
                if matches!(event, wry::PageLoadEvent::Finished) {
                    ready(json!({"event":"ready"}))
                }
            })
            .with_url(&url);
        let builder = if scripts {
            let builder = if embedded {
                builder.with_initialization_script(
                    r#"addEventListener('pointerdown', e => {
                if (e.isTrusted) window.ipc.postMessage('{"event":"activate"}');
            }, true);
            addEventListener('keydown', e => {
                if (!e.isTrusted) return;
                const switchPanel = e.key === 'Tab' && e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey;
                if (!switchPanel && e.key !== 'F1') return;
                e.preventDefault(); e.stopImmediatePropagation();
                window.ipc.postMessage(JSON.stringify({event: switchPanel ? 'switchPanel' : 'palette'}));
            }, true);"#,
                )
            } else {
                builder
            };
            builder
                .with_initialization_script(
                    &BRIDGE.replace("__INITIAL_STATE__", &first["savedState"].to_string()),
                )
                .with_ipc_handler(move |request| {
                    if let Some(value) = panel_event(
                        &sender_page,
                        &request.uri().to_string(),
                        embedded,
                        request.body(),
                    ) {
                        emit(value)
                    }
                })
        } else {
            builder.with_javascript_disabled()
        };
        Ok((
            Self {
                content,
                url,
                revision: 0,
            },
            builder,
        ))
    }

    fn update(&mut self, view: &wry::WebView, action: &str, value: &Value) -> Result<()> {
        match action {
            "html" => {
                self.content.write().unwrap().html = value.as_str().unwrap_or("").into();
                self.revision += 1;
                view.load_url(&format!("{}?v={}", self.url, self.revision))?;
            }
            "post" if self.content.read().unwrap().scripts => {
                let data = serde_json::to_string(&value.to_string())?;
                view.evaluate_script(&format!(
                    "window.dispatchEvent(new MessageEvent('message',{{data:JSON.parse({data})}}))"
                ))?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Interaction {
    Activate,
    Palette,
    SwitchPanel,
}

fn rect(bounds: gpui_kit::Bounds<gpui_kit::Pixels>) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::LogicalPosition::new(
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
        )
        .into(),
        size: wry::dpi::LogicalSize::new(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        )
        .into(),
    }
}

#[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
mod composition;
mod snapshot;
pub(crate) const CORNER_RADIUS: f32 = 7.;

pub(crate) struct Surface {
    #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
    composition: std::cell::RefCell<Option<composition::Composition>>,
    snapshot: std::cell::RefCell<Option<gpui_kit::Entity<snapshot::Snapshot>>>,
    page: std::cell::RefCell<Page>,
    view: wry::WebView,
    bounds: std::cell::Cell<Option<(wry::Rect, f32)>>,
    active: std::cell::Cell<bool>,
    needs_focus: std::cell::Cell<bool>,
    theme: std::rc::Rc<std::cell::Cell<Option<crate::theme::Palette>>>,
    pub interaction: std::rc::Rc<std::cell::Cell<Option<Interaction>>>,
}

impl Surface {
    pub fn new(
        config: &Value,
        window: &gpui_kit::Window,
        _cx: &gpui_kit::App,
        emit: impl Fn(Value) + Clone + 'static,
    ) -> Result<Self> {
        let interaction = std::rc::Rc::new(std::cell::Cell::new(None));
        let signal = interaction.clone();
        let theme = std::rc::Rc::new(std::cell::Cell::new(None));
        let loaded_theme = theme.clone();
        let (page, builder) =
            Page::prepare(config, true, move |event| match event["event"].as_str() {
                Some("activate") => signal.set(Some(Interaction::Activate)),
                Some("palette") => signal.set(Some(Interaction::Palette)),
                Some("switchPanel") => signal.set(Some(Interaction::SwitchPanel)),
                _ => {
                    if event["event"] == "ready" {
                        loaded_theme.set(None);
                    }
                    emit(event)
                }
            })?;
        let builder = builder.with_visible(false);
        #[cfg(not(target_os = "linux"))]
        let view = builder.build_as_child(window)?;
        #[cfg(target_os = "linux")]
        let view = {
            use raw_window_handle::{
                HasWindowHandle, RawWindowHandle, WindowHandle, XlibWindowHandle,
            };
            let handle = HasWindowHandle::window_handle(window)?;
            let RawWindowHandle::Xcb(parent) = handle.as_raw() else {
                anyhow::bail!("An X11 window is required");
            };
            if !gtk::is_initialized() {
                // The parent is X11 even when the desktop also offers Wayland.
                gtk::gdk::set_allowed_backends("x11");
            }
            gtk::init()?;
            use gtk::prelude::*;
            ensure!(
                gtk::gdk::Display::default()
                    .is_some_and(|display| display.type_().name() == "GdkX11Display"),
                "GTK requires an X11 display for embedding"
            );
            // Wry accepts the Xlib representation of the same X11 window ID.
            let raw = RawWindowHandle::Xlib(XlibWindowHandle::new(parent.window.get().into()));
            let parent = unsafe { WindowHandle::borrow_raw(raw) };
            builder.build_as_child(&parent)?
        };

        #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
        let composition = if std::env::var_os("DOTDIR_WEBVIEW_COMPOSITION").as_deref()
            == Some(std::ffi::OsStr::new("0"))
        {
            None
        } else {
            composition::Composition::attach(&view, window, _cx)
                .inspect_err(|error| eprintln!("Using webview snapshots: {error:#}"))
                .ok()
        };
        Ok(Self {
            #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
            composition: composition.into(),
            snapshot: Default::default(),
            page: page.into(),
            view,
            bounds: Default::default(),
            interaction,
            theme,
            active: Default::default(),
            needs_focus: Default::default(),
        })
    }

    #[cfg(target_os = "linux")]
    pub fn supports_window(window: &gpui_kit::Window) -> bool {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        matches!(
            HasWindowHandle::window_handle(window).map(|h| h.as_raw()),
            Ok(RawWindowHandle::Xcb(_))
        )
    }

    pub fn update(&self, action: &str, value: &Value) -> Result<()> {
        self.page.borrow_mut().update(&self.view, action, value)
    }

    pub fn resume(&self, active: bool) {
        self.snapshot.borrow_mut().take();
        self.set_active(active);
    }

    fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            self.needs_focus.set(active);
            if !active {
                let _ = self.view.focus_parent();
            }
        }
    }

    pub fn apply_theme(&self, p: crate::theme::Palette) {
        if self.theme.replace(Some(p)) == Some(p) {
            return;
        }
        use gpui_kit::Rgba;
        let selected_fg = p.selected_fg.unwrap_or(p.fg);
        let colors = json!({
            "foreground": Rgba::from(p.fg),
            "editor-background": Rgba::from(p.bg),
            "editor-foreground": Rgba::from(p.fg),
            "focusBorder": Rgba::from(p.accent),
            "button-background": Rgba::from(p.accent),
            "button-foreground": Rgba::from(p.accent_fg),
            "dropdown-background": Rgba::from(p.dropdown_field_bg),
            "dropdown-listBackground": Rgba::from(p.dropdown_bg),
            "dropdown-border": Rgba::from(p.dropdown_border.unwrap_or_else(|| p.inactive_outline())),
            "dropdown-foreground": Rgba::from(p.dropdown_field_fg),
            "input-background": Rgba::from(p.input),
            "input-foreground": Rgba::from(p.fg),
            "checkbox-border": Rgba::from(p.checkbox_border),
            "checkbox-background": Rgba::from(p.input),
            "list-hoverBackground": Rgba::from(p.command_bg),
            "list-activeSelectionBackground": Rgba::from(p.selected),
            "list-activeSelectionForeground": Rgba::from(selected_fg),
            "list-inactiveSelectionBackground": Rgba::from(p.selected),
            "menu-background": Rgba::from(p.dropdown_bg),
            "menu-foreground": Rgba::from(p.fg),
            "menu-selectionBackground": Rgba::from(p.selected),
            "menu-selectionForeground": Rgba::from(selected_fg),
            "font-family": "system-ui",
            "editor-font-family": "monospace"
        });
        let mode = if p.mode.is_dark() { "dark" } else { "light" };
        let _ = self.view.evaluate_script(&format!(r#"(() => {{
            if (!document.body) return;
            const root = document.documentElement.style;
            for (const [key,value] of Object.entries({colors})) root.setProperty('--vscode-'+key,value);
            root.colorScheme = '{mode}';
            root.backgroundColor = 'var(--vscode-editor-background)';
            root.color = 'var(--vscode-foreground)';
            document.body.classList.remove('vscode-dark','vscode-light');
            document.body.classList.add('vscode-{mode}');
            document.body.dataset.vscodeThemeKind = 'vscode-{mode}';
        }})()"#));
    }

    pub fn composed(&self) -> bool {
        #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
        if self.composition.borrow().is_some() {
            return true;
        }
        false
    }

    pub fn place(&self, bounds: gpui_kit::Bounds<gpui_kit::Pixels>, window: &mut gpui_kit::Window) {
        let scale = window.scale_factor();
        let rect = rect(bounds);
        let old = self.bounds.replace(Some((rect, scale)));
        if old != Some((rect, scale)) {
            #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
            {
                let result = self
                    .composition
                    .borrow()
                    .as_ref()
                    .map(|surface| surface.place(&self.view, bounds, scale));
                if let Some(Err(error)) = result {
                    eprintln!("Webview composition failed, using snapshots: {error:#}");
                    self.composition.borrow_mut().take();
                    window.refresh();
                }
            }
            if !self.composed() {
                let _ = self.view.set_bounds(rect);
            }
            snapshot::round(&self.view, rect);
        }
        if old.is_none() {
            let _ = self.view.set_visible(true);
        }
        if self.needs_focus.take() {
            let _ = self.view.focus();
        }
    }

    pub fn hide(&self) {
        self.snapshot.borrow_mut().take();
        self.hide_native();
    }

    fn hide_native(&self) {
        self.set_active(false);
        if self.bounds.take().is_some() {
            #[cfg(all(feature = "fast-ui", any(target_os = "macos", target_os = "linux")))]
            if let Some(surface) = self.composition.borrow().as_ref() {
                surface.hide();
            }
            let _ = self.view.set_visible(false);
        }
    }
}

#[cfg(not(any(target_os = "linux", feature = "standalone-webview")))]
pub fn run() -> Result<()> {
    anyhow::bail!("Build with --features standalone-webview for standalone webview tests")
}

#[cfg(any(target_os = "linux", feature = "standalone-webview"))]
pub fn run() -> Result<()> {
    use std::io::{self, BufRead};
    use tao::{
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder},
        window::WindowBuilder,
    };

    let mut lines = io::BufReader::new(io::stdin()).lines();
    let first: Value = serde_json::from_str(
        &lines
            .next()
            .ok_or_else(|| anyhow::anyhow!("Missing panel"))??,
    )?;
    let custom = first["custom"] == true;
    let (mut page, builder) = Page::prepare(&first, false, |v| println!("{v}"))?;
    let events = EventLoopBuilder::<Value>::with_user_event().build();
    // Integration tests exercise the real browser and IPC without taking focus.
    let hidden = std::env::var_os("DOTDIR_TEST_HIDE_WEBVIEWS").is_some();
    #[cfg(target_os = "macos")]
    let events = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        let mut events = events;
        if hidden {
            events.set_activation_policy(ActivationPolicy::Prohibited);
            events.set_dock_visibility(false);
            events.set_activate_ignoring_other_apps(false);
        }
        events
    };
    let window = WindowBuilder::new()
        .with_visible(!hidden)
        .with_title(first["title"].as_str().unwrap_or("DotDir"))
        .build(&events)?;
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().unwrap())?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window)?;
    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            if let Ok(value) = serde_json::from_str(&line)
                && proxy.send_event(value).is_err()
            {
                return;
            }
        }
        let _ = proxy.send_event(json!({"kind":"close"}));
    });
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if custom {
                    println!("{}", json!({"event":"requestClose"}));
                } else {
                    *flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(active),
                ..
            } => println!("{}", json!({"event":"focus","active":active})),
            Event::UserEvent(v) => match v["kind"].as_str() {
                Some("close") => *flow = ControlFlow::Exit,
                Some("title") => window.set_title(v["value"].as_str().unwrap_or("DotDir")),
                Some("reveal") if hidden => {}
                Some("reveal") => {
                    window.set_visible(true);
                    window.set_minimized(false);
                    if v["preserveFocus"] != true {
                        window.set_focus();
                    }
                }
                _ => {
                    let _ = page.update(
                        &webview,
                        v["kind"].as_str().unwrap_or_default(),
                        &v["value"],
                    );
                }
            },
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confines_resources_to_canonical_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allowed");
        std::fs::create_dir(&root).unwrap();
        let outside = dir.path().join("other.js");
        std::fs::write(&outside, "outside").unwrap();
        let inside = root.join("local file.js");
        std::fs::write(&inside, "inside").unwrap();
        let content = Content {
            html: String::new(),
            roots: vec![root.canonicalize().unwrap()],
            scripts: false,
        };
        let path = |file: &std::path::Path| {
            format!(
                "/resource{}",
                url::Url::from_file_path(file).unwrap().path()
            )
        };
        assert_eq!(content.serve(&path(&inside)).status(), 200);
        assert_eq!(content.serve(&path(&outside)).status(), 404);
        #[cfg(unix)]
        {
            let link = root.join("alias");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert_eq!(content.serve(&path(&link)).status(), 404);
        }
    }
}

#[test]
fn panel_events_require_the_current_document() {
    for page in ["dotdir://abc/index.html", "http://dotdir.abc/index.html"] {
        for kind in ["message", "saveState", "activate", "palette", "switchPanel"] {
            let body = json!({"event":kind,"origin":page}).to_string();
            for suffix in ["", "?v=3", "#line", "?v=4#section"] {
                let sender = format!("{page}{suffix}");
                assert!(panel_event(page, &sender, true, &body).is_some());
                assert_eq!(
                    panel_event(page, &sender, false, &body).is_some(),
                    matches!(kind, "message" | "saveState")
                );
            }
            for sender in [
                "",
                "about:blank",
                "dotdir://other/index.html",
                "dotdir://abc/resource",
                "http://dotdir.abc:9000/index.html",
                "http://dotdir.abc.example/index.html",
                "http://dotdir.abc/index.html/extra",
            ] {
                assert!(panel_event(page, sender, true, &body).is_none());
            }
        }
        assert!(panel_event(page, page, true, "{}").is_none());
        assert!(panel_event(page, page, true, "broken").is_none());
        assert!(panel_event(page, page, true, r#"{"event":"ready"}"#).is_none());
    }
}
