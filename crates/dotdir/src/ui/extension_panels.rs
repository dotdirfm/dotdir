use super::*;

impl DotDir {
    pub(super) fn render_extension_node(
        &self,
        node: PanelNode,
        extension: String,
        command: String,
        title: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let row = matches!(node, PanelNode::Row { .. });
        match node {
            PanelNode::Column { children } | PanelNode::Row { children } => {
                let mut view = div().flex().gap(px(12.)).when(!row, |s| s.flex_col());
                for child in children {
                    view = view.child(self.render_extension_node(
                        child,
                        extension.clone(),
                        command.clone(),
                        title.clone(),
                        cx,
                    ));
                }
                view.into_any_element()
            }
            PanelNode::Text { text: value, muted } => text(value)
                .text_color(if muted { p.muted } else { p.fg })
                .into_any_element(),
            PanelNode::Button { id, text: value } => self
                .button(
                    SharedString::from(format!("ext-{id}")),
                    value,
                    move |this, _, cx| {
                        this.invoke_extension(
                            extension.clone(),
                            command.clone(),
                            title.clone(),
                            json!({"id":id}),
                            cx,
                        )
                    },
                    cx,
                )
                .into_any_element(),
            PanelNode::Table { columns, rows } => {
                self.render_panel_table(columns, rows).into_any_element()
            }
        }
    }

    fn render_panel_table(&self, columns: Vec<String>, rows: Vec<Vec<String>>) -> Div {
        let p = self.palette;
        let header = div()
            .flex()
            .bg(p.input)
            .children(columns.into_iter().map(|column| {
                text(column)
                    .flex_1()
                    .p(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
            }));
        div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.border)
            .child(header)
            .children(rows.into_iter().enumerate().map(|(index, row)| {
                div()
                    .flex()
                    .when(index % 2 == 0, |s| s.bg(p.selected))
                    .children(row.into_iter().map(|cell| text(cell).flex_1().p(px(8.))))
            }))
    }
}
