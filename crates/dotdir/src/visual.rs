//! A static crop of production panel cells and the production editor. No
//! filesystem, timers, focus, extension host or user profile in the fixture.
use crate::{
    model::{PanelLayout, Presentation},
    panels::*,
    theme::Palette,
};
use gpui_kit::{
    component::input::{Editor, EditorState},
    *,
};

struct SceneView {
    palette: Palette,
    editor: Entity<EditorState>,
}
impl Render for SceneView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let layout = PanelLayout::body(Presentation::Brief, 224., 104.);
        let mut root = div()
            .w(px(224.))
            .h(px(158.))
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.fg)
            .font_family("Menlo")
            .text_size(px(13.));
        let rows = [
            ("main.rs".to_string(), p.git.modified),
            ("removed.rs".into(), p.git.deleted),
            ("new.txt".into(), p.git.added),
            (crate::tr!("undo-files").to_string(), p.git.untracked),
        ];
        for (index, (name, color)) in rows.into_iter().enumerate() {
            let item = PanelCell {
                layout,
                top: 0,
                index,
                active: true,
                interactive: false,
                cursor: index == 1,
            }
            .frame(div().id(("row", index)), p, |_| false);
            let item = line_cell(item, div().size(px(12.)).bg(p.folder).into_any_element()).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(panel_caption(name, index == 1, p)),
            );
            root = root.child(git_gutter(item, false, color, String::new()));
        }
        root.child(
            div().h(px(58.)).child(
                Editor::new(&self.editor)
                    .h_full()
                    .appearance(false)
                    .bordered(false)
                    .readonly(true),
            ),
        )
    }
}

pub fn capture() {
    let mut args = std::env::args().skip(1);
    let locale = args.next().unwrap();
    let theme = args.next().unwrap();
    let output = args.next().unwrap();
    dotdir_i18n::initialize(&locale);
    gpui_kit::application()
        .with_assets(crate::DotDirAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let theme = crate::vscode_theme::ImportedTheme::builtin(crate::theme::builtin(&theme));
            theme.apply(cx);
            let palette = theme.palette;
            let (window, _) = gpui_kit::open_window(
                WindowOptions {
                    show: false,
                    focus: false,
                    titlebar: None,
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(20.), px(20.)),
                        size(px(480.), px(340.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |w, cx| {
                    let editor =
                        cx.new(|cx| EditorState::new(w, cx).default_value("let n = f(42);"));
                    editor.update(cx, |s, cx| {
                        s.set_inlay_hints(
                            vec![(5, ": i32".into()), (10, "x: ".into())],
                            palette.muted,
                            cx,
                        )
                    });
                    cx.new(|_| SceneView { palette, editor })
                },
            )
            .unwrap();
            window
                .update(cx, |_, w, cx| {
                    w.set_scale_factor(2.0);
                    for _ in 0..3 {
                        w.refresh();
                        w.draw(cx).clear(cx);
                    }
                    let img = w.render_to_image().unwrap();
                    let scale = w.scale_factor() as u32;
                    eprintln!("Captured {}x{} @{}", img.width(), img.height(), scale);
                    image::imageops::crop_imm(&img, 0, 0, 224 * scale, 158 * scale)
                        .to_image()
                        .save(&output)
                        .unwrap();
                })
                .unwrap();
            cx.quit();
        });
}
