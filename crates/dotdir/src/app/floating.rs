//! In-window utility pages. Docking moves the existing page, including its input entities.
use super::*;
use gpui_kit::{component::tooltip::Tooltip, prelude::FluentBuilder};

#[derive(Default)]
pub(crate) struct Floating {
    pub(crate) page: Option<TabContent>,
    normal: Option<Rect>,
    maximized: bool,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone, Copy)]
struct Drag {
    start: Point<Pixels>,
    rect: Rect,
    edges: (i8, i8),
}

impl Rect {
    const MIN_WIDTH: f32 = 460.;
    const MIN_HEIGHT: f32 = 300.;

    fn fit(self, w: f32, h: f32) -> Self {
        let width = self.w.clamp(Self::MIN_WIDTH.min(w), w);
        let height = self.h.clamp(Self::MIN_HEIGHT.min(h), h);
        Self {
            x: self.x.clamp(0., w - width),
            y: self.y.clamp(0., h - height),
            w: width,
            h: height,
        }
    }
    fn adjust(self, edges: (i8, i8), dx: f32, dy: f32, w: f32, h: f32) -> Self {
        let mut r = self.fit(w, h);
        if edges == (0, 0) {
            r.x += dx;
            r.y += dy;
        } else {
            if edges.0 < 0 {
                let d = dx.clamp(-r.x, r.w - Self::MIN_WIDTH.min(w));
                r.x += d;
                r.w -= d;
            }
            if edges.0 > 0 {
                r.w = (r.w + dx).min(w - r.x);
            }
            if edges.1 < 0 {
                let d = dy.clamp(-r.y, r.h - Self::MIN_HEIGHT.min(h));
                r.y += d;
                r.h -= d;
            }
            if edges.1 > 0 {
                r.h = (r.h + dy).min(h - r.y);
            }
        }
        r.fit(w, h)
    }
}

impl Floating {
    const RADIUS: f32 = 8.;

    // GPUI's rectangular overflow mask alone cannot clip a child background.
    // The title and close hover meet the inside of the one-pixel frame.
    fn title_radius(&self) -> Pixels {
        px(if self.maximized {
            0.
        } else {
            Self::RADIUS - 1.
        })
    }

    fn bounds(&self, width: f32, height: f32) -> Rect {
        if self.maximized {
            Rect {
                x: 0.,
                y: 0.,
                w: width,
                h: height,
            }
        } else {
            let inset = (width.min(height) * 0.045).min(40.);
            self.normal
                .unwrap_or(Rect {
                    x: inset,
                    y: inset,
                    w: width - 2. * inset,
                    h: height - 2. * inset,
                })
                .fit(width, height)
        }
    }
}

impl DotDir {
    fn floating_area(&self, w: &Window) -> (f32, f32) {
        let size = workspace::content_bounds(w).size;
        (
            size.width.into(),
            (f32::from(size.height) - self.toolbar_extra_height(w)).max(0.),
        )
    }

    pub(crate) fn market_open(&self) -> bool {
        matches!(self.floating.page, Some(TabContent::Marketplace(_)))
            || self.market_tab().is_some()
    }
    fn market_tab(&self) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(i, p)| {
            p.tabs
                .iter()
                .position(|t| matches!(t.content, TabContent::Marketplace(_)))
                .map(|j| (i, j))
        })
    }
    pub(crate) fn show_existing_market(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some((i, j)) = self.market_tab() {
            self.clear_floating(cx);
            self.panels_visible = true;
            self.set_tab(i, j, w, cx);
        } else if matches!(self.floating.page, Some(TabContent::Marketplace(_))) {
            self.focus_floating(w, cx);
        } else {
            return false;
        }
        true
    }
    pub(super) fn focus_floating(&self, w: &mut Window, cx: &mut Context<Self>) {
        match &self.floating.page {
            Some(TabContent::Settings(page)) => page.search.update(cx, |s, cx| s.focus(w, cx)),
            Some(TabContent::Marketplace(_)) => {
                self.market_input.update(cx, |s, cx| s.focus(w, cx))
            }
            _ => return,
        }
        cx.notify();
    }
    pub(crate) fn show_floating(
        &mut self,
        page: TabContent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_floating(cx);
        self.dismiss_hover(cx);
        self.floating.page = Some(page);
        self.focus_floating(w, cx);
    }
    pub(super) fn clear_floating(&mut self, cx: &mut Context<Self>) {
        self.floating.drag = None;
        if matches!(self.floating.page.take(), Some(TabContent::Marketplace(_))) {
            self.close_market_media(cx);
        }
    }
    pub(super) fn close_floating(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.clear_floating(cx);
        self.focus_pane(self.active, w, cx);
    }
    pub(super) fn dock_floating(&mut self, pane: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.floating.page.take() else {
            return;
        };
        self.floating.drag = None;
        self.panels_visible = true;
        self.panes[pane].insert_after_active(Tab::new(page));
        self.set_tab(pane, self.panes[pane].active, w, cx);
    }
    pub(crate) fn undock(&mut self, pane: usize, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.panes[pane].tabs.iter().position(|t| {
            t.id() == id
                && matches!(
                    t.content,
                    TabContent::Settings(_) | TabContent::Marketplace(_)
                )
        }) else {
            return;
        };
        let fallback = self.pane_location(pane);
        let page = self.panes[pane].remove_tab(index).content;
        self.ensure_welcome_tab(pane, fallback);
        self.active = pane;
        self.show_floating(page, w, cx);
        self.persist(cx);
    }
    fn toggle_floating(&mut self, cx: &mut Context<Self>) {
        self.floating.maximized = !self.floating.maximized;
        self.floating.drag = None;
        cx.notify();
    }

    // Track the pointer across occluding children and outside the frame during a drag.
    fn observe_panel_drag(cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let view = weak.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = view.update(cx, |this, cx| {
                        let Some(drag) = this.floating.drag else {
                            return;
                        };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.floating.drag = None;
                        } else {
                            let delta = e.position - drag.start;
                            let (width, height) = this.floating_area(w);
                            this.floating.normal = Some(drag.rect.adjust(
                                drag.edges,
                                delta.x.into(),
                                delta.y.into(),
                                width,
                                height,
                            ));
                        }
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let _ = weak.update(cx, |this, cx| {
                            this.floating.drag = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
    }

    pub(crate) fn render_floating(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let (title, icon, body) = match self.floating.page.as_ref()? {
            TabContent::Settings(page) => (
                tr_static!("floating-render-floating-settings"),
                "settings-gear",
                self.render_settings_page(page, cx),
            ),
            TabContent::Marketplace(_) => (
                tr_static!("floating-render-floating-extensions"),
                "extensions",
                self.market_page(cx),
            ),
            _ => return None,
        };
        let p = self.palette;
        let (width, height) = self.floating_area(w);
        let full = self.floating.maximized;
        let title_radius = self.floating.title_radius();
        let rect = self.floating.bounds(width, height);
        let start = |edges| {
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                this.floating.drag = Some(Drag {
                    start: e.position,
                    rect,
                    edges,
                });
                cx.notify();
                cx.stop_propagation();
            })
        };
        let button = |name: &'static str,
                      label: &'static str,
                      action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            div()
                .id(name)
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .w(px(40.))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(name == "close", |s| s.rounded_tr(title_radius))
                .hover(move |s| s.bg(p.selected))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .children(prompt_ui::glyph(name))
                .on_click(cx.listener(move |this, _, w, cx| action(this, w, cx)))
        };
        let title_bar = div()
            .flex()
            .items_center()
            .h(px(36.))
            .flex_none()
            .rounded_t(title_radius)
            .bg(p.command_bg)
            .border_b_1()
            .border_color(p.inactive_outline())
            .child(
                div()
                    .id("floating-title")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .pl(px(14.))
                    .gap(px(9.))
                    .children(prompt_ui::glyph(icon))
                    .child(crate::ui::text(title).font_weight(FontWeight::SEMIBOLD))
                    .when(!full, |s| {
                        s.cursor(CursorStyle::OpenHand)
                            .on_mouse_down(MouseButton::Left, start((0, 0)))
                    })
                    .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            this.toggle_floating(cx)
                        }
                    })),
            )
            .child(button(
                "layout-sidebar-left-dock",
                tr_static!("floating-render-floating-move-to-left-panel"),
                |s, w, cx| s.dock_floating(0, w, cx),
            ))
            .child(button(
                "layout-sidebar-right-dock",
                tr_static!("floating-render-floating-move-to-right-panel"),
                |s, w, cx| s.dock_floating(1, w, cx),
            ))
            .child(button(
                if full { "screen-normal" } else { "screen-full" },
                if full {
                    tr_static!("floating-render-floating-restore")
                } else {
                    tr_static!("floating-render-floating-maximize")
                },
                |s, _, cx| s.toggle_floating(cx),
            ))
            .child(button(
                "close",
                tr_static!("floating-render-floating-close"),
                Self::close_floating,
            ));
        let mut frame = div()
            .id("floating-page")
            .role(Role::Dialog)
            .aria_label(title)
            .tab_group()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.w))
            .h(px(rect.h))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(p.bg)
            .text_color(p.fg)
            .when(!full, |s| {
                s.rounded(px(Floating::RADIUS))
                    .border_1()
                    .border_color(p.inactive_outline())
                    .shadow_lg()
            })
            .child(title_bar)
            .child(body);
        if !full {
            for (i, (x, y)) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ]
            .into_iter()
            .enumerate()
            {
                let corner = x != 0 && y != 0;
                let thickness = px(if corner { 10. } else { 5. });
                let cursor = match (x, y) {
                    (0, _) => CursorStyle::ResizeUpDown,
                    (_, 0) => CursorStyle::ResizeLeftRight,
                    (-1, -1) | (1, 1) => CursorStyle::ResizeUpLeftDownRight,
                    _ => CursorStyle::ResizeUpRightDownLeft,
                };
                frame = frame.child(
                    div()
                        .id(("floating-edge", i))
                        .absolute()
                        .occlude()
                        .cursor(cursor)
                        .when(x == 0, |s| s.left_0().right_0())
                        .when(x < 0, |s| s.left_0().w(thickness))
                        .when(x > 0, |s| s.right_0().w(thickness))
                        .when(y == 0, |s| s.top_0().bottom_0())
                        .when(y < 0, |s| s.top_0().h(thickness))
                        .when(y > 0, |s| s.bottom_0().h(thickness))
                        .on_mouse_down(MouseButton::Left, start((x, y))),
                );
            }
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .child(
                    div()
                        .id("floating-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(black().opacity(0.44))
                        .on_click(cx.listener(|this, _, w, cx| this.close_floating(w, cx))),
                )
                .child(frame)
                .when(self.floating.drag.is_some(), |overlay| {
                    overlay.child(Self::observe_panel_drag(cx))
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Floating, Rect};

    #[test]
    fn maximize_and_window_resize_preserve_normal_bounds() {
        let mut panel = Floating::default();
        let initial = panel.bounds(1200., 800.);
        assert_eq!(panel.title_radius(), super::px(Floating::RADIUS - 1.));
        assert!(initial.x > 0. && initial.y > 0. && initial.w > 1080. && initial.h > 720.);
        let moved = Rect {
            x: 120.,
            y: 80.,
            w: 800.,
            h: 600.,
        };
        panel.normal = Some(moved);
        panel.maximized = true;
        assert_eq!(panel.title_radius(), super::px(0.));
        assert_eq!(
            panel.bounds(1200., 800.),
            Rect {
                x: 0.,
                y: 0.,
                w: 1200.,
                h: 800.
            }
        );
        panel.maximized = false;
        assert_eq!(panel.title_radius(), super::px(Floating::RADIUS - 1.));
        assert_eq!(
            panel.bounds(640., 480.),
            Rect {
                x: 0.,
                y: 0.,
                w: 640.,
                h: 480.
            }
        );
        assert_eq!(panel.bounds(1200., 800.), moved);
    }

    #[test]
    fn move_and_resize_stay_inside_window() {
        let r = Rect {
            x: 40.,
            y: 30.,
            w: 600.,
            h: 400.,
        };
        assert_eq!(
            r.adjust((0, 0), 900., -90., 800., 600.),
            Rect {
                x: 200.,
                y: 0.,
                ..r
            }
        );
        assert_eq!(
            r.adjust((-1, -1), 500., 500., 800., 600.),
            Rect {
                x: 180.,
                y: 130.,
                w: 460.,
                h: 300.
            }
        );
        assert_eq!(
            r.adjust((1, 1), 500., 500., 800., 600.),
            Rect {
                w: 760.,
                h: 570.,
                ..r
            }
        );
        assert_eq!(
            r.fit(320., 200.),
            Rect {
                x: 0.,
                y: 0.,
                w: 320.,
                h: 200.
            }
        );
    }
}
