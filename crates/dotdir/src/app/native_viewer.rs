use super::*;
use base64::Engine;
use gpui_kit::component::{
    button::Button,
    input::{Input, InputState},
};
use serde_json::{Value, json};
use std::io::Write;
type Provider = crate::detection::Viewer;
impl DotDir {
    pub(crate) fn provider(&self, path: &Location) -> Option<Provider> {
        if let Some(h) = self.viewer_hints.get(path) {
            return h.viewer.clone().filter(|v| {
                self.settings.vscode.enabled(&v.0)
                    && self.config_catalog.associations.contains_viewer(v)
            });
        }
        self.config_catalog
            .viewers
            .get(&path.name_path().extension()?.to_str()?.to_ascii_lowercase())
            .filter(|p| self.settings.vscode.enabled(&p.0))
            .cloned()
    }
}
fn run(
    fs: &crate::filesystems::Filesystems,
    path: &Location,
    provider: &Provider,
    req: Value,
) -> anyhow::Result<(Value, Option<Arc<Image>>)> {
    let exe = crate::native_package::provider_binary(
        &provider.1,
        &provider.0,
        crate::native_package::Capability::Viewer,
    )?;
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join(
        path.name_path()
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("Missing filename"))?,
    );
    let source = if let Some(p) = path.local() {
        p
    } else {
        anyhow::ensure!(req["edit"].is_null(), "Read-only source");
        std::fs::write(
            &copy,
            path.read_limited(fs, 256 << 20, &CancelToken::new())?,
        )?;
        &copy
    };
    let mut input = tempfile::tempfile()?;
    use std::io::Seek;
    input.write_all(&serde_json::to_vec(&req)?)?;
    input.rewind()?;
    let mut out = tempfile::tempfile()?;
    let mut err = tempfile::tempfile()?;
    let mut child = crate::extension_adapter::background_command(&exe)
        .arg("--dotdir-view-v1")
        .arg(source)
        .stdin(input)
        .stdout(out.try_clone()?)
        .stderr(err.try_clone()?)
        .spawn()?;
    let start = std::time::Instant::now();
    loop {
        if start.elapsed().as_secs() > 45
            || out.metadata()?.len() > 64 << 20
            || err.metadata()?.len() > 65536
        {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Viewer exceeded time or output limit")
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                err.rewind()?;
                anyhow::bail!("Viewer failed ({status}) {}", std::io::read_to_string(err)?)
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    out.rewind()?;
    let mut data: Value = serde_json::from_reader(out)?;
    let image = if let Some(s) = data["png"].take().as_str() {
        Some(Arc::new(Image::from_bytes(
            ImageFormat::Png,
            base64::engine::general_purpose::STANDARD.decode(s)?,
        )))
    } else {
        None
    };
    Ok((data, image))
}
pub(crate) struct View {
    owner: WeakEntity<DotDir>,
    fs: crate::filesystems::Filesystems,
    path: Location,
    provider: Provider,
    input: Entity<InputState>,
    data: Value,
    image: Option<Arc<Image>>,
    page: usize,
    edit: Value,
    busy: bool,
    error: String,
}
impl View {
    pub(super) fn new(
        owner: WeakEntity<DotDir>,
        fs: crate::filesystems::Filesystems,
        path: Location,
        provider: Provider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = Self {
            owner,
            fs,
            path,
            provider,
            input: cx.new(|cx| {
                InputState::new(w, cx).placeholder(tr_static!("native-viewer-new-sample-text"))
            }),
            data: Value::Null,
            image: None,
            page: 0,
            edit: Value::Null,
            busy: false,
            error: String::new(),
        };
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |s, cx| s.load(0, Value::Null, false, cx));
        });
        s
    }
    fn writable(&self, cx: &App) -> bool {
        self.path.local().is_some_and(|p| {
            self.owner
                .upgrade()
                .is_some_and(|a| a.read(cx).settings.trusts(p))
        })
    }
    fn load(&mut self, page: usize, table: Value, save: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if !self
            .owner
            .upgrade()
            .is_some_and(|a| a.read(cx).provider(&self.path).as_ref() == Some(&self.provider))
            || save && !self.writable(cx)
        {
            self.error =
                tr_static!("native-viewer-load-viewer-disabled-or-workspace-access-denied").into();
            cx.notify();
            return;
        }
        let text = self.input.read(cx).value().to_string();
        let mut edit = Value::Null;
        if save {
            edit = self.edit.clone();
            edit["value"] = json!(text)
        }
        let req = json!({"page":page,"table":table,"sample":text,"edit":edit});
        let (fs, path, p) = (self.fs.clone(), self.path.clone(), self.provider.clone());
        self.busy = true;
        self.error.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run(&fs, &path, &p, req) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match result {
                    Ok((data, image)) => {
                        s.data = data;
                        s.image = image;
                        s.page = page;
                        s.edit = Value::Null
                    }
                    Err(e) => s.error = format!("{e:#}"),
                }
                cx.notify()
            });
        })
        .detach();
    }
}
impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap_2()
            .p_2()
            .overflow_hidden();
        let mut bar = div().flex().items_center().gap_2();
        if self.busy {
            bar = bar.child(tr_static!("native-viewer-render-loading"))
        } else if !self.edit.is_null() {
            bar = bar
                .child(Input::new(&self.input))
                .child(
                    Button::new("save-cell")
                        .label(tr_static!("native-viewer-render-save-cell"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.load(s.page, s.data["table"].clone(), true, cx)
                        })),
                )
                .child(
                    Button::new("cancel-cell")
                        .label(tr_static!("native-viewer-render-cancel"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.edit = Value::Null;
                            s.error.clear();
                            cx.notify()
                        })),
                )
        } else {
            for (id, label, page, visible) in [
                (
                    "prev",
                    tr_static!("native-viewer-render-previous"),
                    self.page.saturating_sub(1),
                    self.page > 0,
                ),
                (
                    "next",
                    tr_static!("native-viewer-render-next"),
                    self.page + 1,
                    self.data["more"] == true,
                ),
                (
                    "refresh",
                    tr_static!("native-viewer-render-refresh"),
                    self.page,
                    true,
                ),
            ] {
                if visible {
                    bar = bar.child(Button::new(id).label(label).on_click(cx.listener(
                        move |s, _, _, cx| s.load(page, s.data["table"].clone(), false, cx),
                    )))
                }
            }
            bar = bar.child(self.data["title"].as_str().unwrap_or_default().to_owned());
            if self.provider.0 == "dotdirfm.font" {
                bar = bar.child(Input::new(&self.input)).child(
                    Button::new("sample")
                        .label(tr_static!("native-viewer-render-apply"))
                        .on_click(
                            cx.listener(|s, _, _, cx| s.load(s.page, Value::Null, false, cx)),
                        ),
                )
            }
        }
        body = body.child(bar);
        if !self.error.is_empty() {
            body = body.child(self.error.clone());
        }
        if self.data.is_null() {
            return body;
        }
        if let Some(image) = &self.image {
            return body.child(
                div().flex_1().min_h_0().child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
            );
        }
        let mut tables = div()
            .id("tables")
            .w(px(170.))
            .flex_none()
            .overflow_y_scroll();
        for (i, t) in self.data["tables"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let name = t.clone();
            tables = tables.child(
                div().child(
                    Button::new(("table", i))
                        .label(t.as_str().unwrap_or_default().to_owned())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.edit.is_null() {
                                s.load(0, name.clone(), false, cx)
                            }
                        })),
                ),
            )
        }
        let writable = self.writable(cx);
        let mut grid = div()
            .id(("grid", self.page))
            .flex_1()
            .min_w_0()
            .overflow_scroll();
        let cols = self.data["columns"].as_array().cloned().unwrap_or_default();
        let row = || div().flex().w(px(cols.len() as f32 * 190.)).items_center();
        let cell = || {
            div()
                .w(px(190.))
                .flex_none()
                .p_1()
                .overflow_hidden()
                .whitespace_nowrap()
        };
        grid = grid.child(
            row().font_weight(FontWeight::BOLD).children(
                cols.iter()
                    .map(|c| cell().child(c.as_str().unwrap_or_default().to_owned())),
            ),
        );
        for (i, r) in self.data["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let mut line = row();
            for (j, v) in r["cells"].as_array().into_iter().flatten().enumerate() {
                let text = v
                    .as_str()
                    .or_else(|| v["label"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                let mut item = cell().id(("cell", i * cols.len() + j)).child(text.clone());
                if writable
                    && !self.busy
                    && self.edit.is_null()
                    && r["id"].is_number()
                    && !v.is_object()
                {
                    let edit = json!({"column":cols.get(j),"id":r["id"],"old":v});
                    item = item
                        .cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.edit = edit.clone();
                            s.input.update(cx, |input, cx| {
                                input.set_value(
                                    if edit["old"].is_null() {
                                        String::new()
                                    } else {
                                        text.clone()
                                    },
                                    w,
                                    cx,
                                )
                            });
                            cx.notify()
                        }))
                }
                line = line.child(item)
            }
            grid = grid.child(line)
        }
        body.child(if writable {
            tr_static!("native-viewer-render-select-a-writable-cell-to-edit")
        } else {
            tr_static!("native-viewer-render-read-only")
        })
        .child(div().flex().flex_1().min_h_0().child(tables).child(grid))
    }
}
