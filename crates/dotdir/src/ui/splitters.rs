use super::*;

impl DotDir {
    pub(super) fn render_terminal_splitter(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let height = self.terminal_height_for(window, self.settings.terminal_height);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .justify_center()
            .h(px(PANEL_SPLITTER_WIDTH))
            .w_full()
            .bg(self.palette.window_background(window.is_window_active()))
            .child(
                div().relative().h(px(1.)).w_full().child(
                    resize_handle("terminal-splitter", Axis::Vertical)
                        .with_appearance(component::resizable::indicator_only_appearance())
                        .role(Role::Splitter)
                        .aria_label(tr_static!(
                            "splitters-render-terminal-splitter-resize-terminal"
                        ))
                        .on_drag(TerminalResize, |_, _, _, cx| cx.new(|_| PanelResize))
                        .on_drag_move(cx.listener(
                            move |this, event: &DragMoveEvent<TerminalResize>, window, cx| {
                                if this.has_dialog()
                                    || event.event.pressed_button != Some(MouseButton::Left)
                                {
                                    return;
                                }
                                // Measure against the rendered divider, including any output pane below it.
                                let delta =
                                    f32::from(event.bounds.center().y - event.event.position.y);
                                let next = this.terminal_height_for(window, height + delta);
                                if next != height {
                                    this.settings.terminal_height = next;
                                    this.checkpoints.split_changed();
                                    cx.notify();
                                }
                            },
                        ))
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 && !this.has_dialog() {
                                this.settings.terminal_height = DEFAULT_TERMINAL_HEIGHT;
                                this.persist(cx);
                                cx.notify();
                            }
                        })),
                ),
            )
    }

    pub(super) fn render_panel_splitter(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .justify_center()
            .w(px(PANEL_SPLITTER_WIDTH))
            .h_full()
            .child(
                div().relative().w(px(1.)).h_full().child(
                    resize_handle("panel-splitter", Axis::Horizontal)
                        .with_appearance(component::resizable::indicator_only_appearance())
                        .role(Role::Splitter)
                        .aria_label(tr_static!(
                            "splitters-render-panel-splitter-resize-file-panels"
                        ))
                        .on_drag(PanelResize, |_, _, _, cx| cx.new(|_| PanelResize))
                        .on_drag_move(cx.listener(
                            |this, event: &DragMoveEvent<PanelResize>, window, cx| {
                                if this.has_dialog()
                                    || event.event.pressed_button != Some(MouseButton::Left)
                                {
                                    return;
                                }
                                let bounds = workspace::content_bounds(window);
                                let x = event.event.position.x - bounds.left();
                                if let Some(split) =
                                    panel_split_at(bounds.size.width.into(), x.into())
                                    && split != this.settings.panel_split
                                {
                                    this.settings.panel_split = split;
                                    this.checkpoints.split_changed();
                                    cx.notify();
                                }
                            },
                        ))
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 && !this.has_dialog() {
                                this.settings.panel_split = 0.5;
                                this.persist(cx);
                                cx.notify();
                            }
                        })),
                ),
            )
    }
}
