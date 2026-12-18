use crate::{
    app::DotDir, archive::Location, hex_view::ByteViewMode, media::is_video, theme::Palette,
};
use gpui_kit::{
    component::menu::{PopupMenu, PopupMenuItem},
    *,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(
    Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Presentation {
    #[default]
    Auto,
    Text,
    Hex,
    Dump,
    Media,
    Extension,
    Archive,
}

impl Presentation {
    pub fn file_type(path: &Path) -> String {
        if let Some(ext) = path
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|s| !s.is_empty())
        {
            return format!(".{}", ext.to_lowercase());
        }
        // Extensionless types such as Makefile and Dockerfile have different contents.
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    }

    pub fn bytes(self) -> Option<ByteViewMode> {
        match self {
            Self::Hex => Some(ByteViewMode::Hex),
            Self::Dump => Some(ByteViewMode::Dump),
            _ => None,
        }
    }

    fn label(self, video: bool) -> &'static str {
        match self {
            Self::Extension => tr_static!("viewer-presentation-label-viewer"),
            Self::Archive => tr_static!("viewer-presentation-label-archive"),
            Self::Auto => tr_static!("viewer-presentation-label-automatic"),
            Self::Text => tr_static!("viewer-presentation-label-text"),
            Self::Hex => tr_static!("viewer-presentation-label-hex"),
            Self::Dump => tr_static!("viewer-presentation-label-dump"),
            Self::Media if video => tr_static!("viewer-presentation-label-video"),
            Self::Media => tr_static!("viewer-presentation-label-image"),
        }
    }
}

impl From<ByteViewMode> for Presentation {
    fn from(value: ByteViewMode) -> Self {
        match value {
            ByteViewMode::Hex => Self::Hex,
            ByteViewMode::Dump => Self::Dump,
        }
    }
}

#[derive(Clone, IntoElement)]
pub(crate) struct ViewerMenu {
    pub owner: WeakEntity<DotDir>,
    pub tab: u64,
    pub path: Location,
    pub archive: bool,
    pub extension: Option<String>,
    pub current: Presentation,
    pub preference: Presentation,
    pub palette: Palette,
}

impl RenderOnce for ViewerMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let suggestion = if self.current != Presentation::Text {
            self.owner.upgrade().and_then(|owner| {
                crate::ui::file_suggestion(
                    self.owner.clone(),
                    self.tab,
                    owner.read(cx).file_suggestions(&self.path, None),
                    self.palette,
                )
            })
        } else {
            None
        };
        let video = is_video(self.path.name_path());
        let label = self.extension.clone();
        let name = move |mode: Presentation| {
            if mode == Presentation::Extension {
                label.clone().unwrap_or_default()
            } else {
                mode.label(video).to_owned()
            }
        };
        let title = name(self.current);
        let state = window.use_keyed_state(("viewer-menu-state", self.tab), cx, |_, _| {
            None::<Entity<PopupMenu>>
        });
        let open = state.read(cx).clone();
        let trigger = div()
            .id(("viewer-presentation", self.tab))
            .role(Role::Button)
            .aria_label(crate::tr!(
                "viewer-presentation-render-viewer-presentation",
                title = title.to_string()
            ))
            .cursor_pointer()
            .flex_shrink_0()
            .h(px(crate::ui::STATUS_HEIGHT - 1.))
            .flex()
            .items_center()
            .px_1()
            .text_size(px(crate::ui::STATUS_FONT_SIZE))
            .font_weight(FontWeight::NORMAL)
            .text_color(self.palette.muted)
            .hover(|s| s.underline())
            .child(title)
            .on_click(move |_, window, cx| {
                if state.update(cx, |value, _| value.take()).is_some() {
                    window.refresh();
                    return;
                }
                let media = self.current == Presentation::Media
                    || self
                        .owner
                        .upgrade()
                        .is_some_and(|app| app.read(cx).has_media_viewer(&self.path));
                let previous_focus = window.focused(cx);
                let menu = PopupMenu::build(window, cx, |mut menu, _, _| {
                    if let Some(focus) = previous_focus {
                        menu = menu.action_context(focus);
                    }
                    for mode in [
                        Presentation::Auto,
                        Presentation::Extension,
                        Presentation::Archive,
                        Presentation::Text,
                        Presentation::Hex,
                        Presentation::Dump,
                        Presentation::Media,
                    ] {
                        if mode == Presentation::Extension && self.extension.is_none()
                            || mode == Presentation::Archive && !self.archive
                        {
                            continue;
                        }
                        if mode == Presentation::Media && !media {
                            continue;
                        }
                        let owner = self.owner.clone();
                        let path = self.path.clone();
                        let tab = self.tab;
                        menu = menu.item(
                            PopupMenuItem::new(name(mode))
                                .checked(mode == self.preference)
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.select_viewer_presentation(tab, &path, mode, window, cx)
                                    });
                                }),
                        );
                    }
                    menu
                });
                let weak = state.downgrade();
                window
                    .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                        let _ = weak.update(cx, |value, _| *value = None);
                        window.refresh();
                    })
                    .detach();
                menu.focus_handle(cx).focus(window, cx);
                state.update(cx, |value, _| *value = Some(menu));
                window.refresh();
            });
        let popup = gpui_kit::base::Popup::new(("viewer-menu", self.tab), trigger)
            .anchor(Anchor::BottomRight);
        let popup = if let Some(menu) = open {
            popup.content(menu)
        } else {
            popup
        };
        div()
            .flex()
            .items_center()
            .children(suggestion)
            .child(popup)
    }
}
