use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Rgba, black, rgb, white};

#[derive(Clone, Copy, PartialEq)]
pub struct GitColors {
    pub added: Hsla,
    pub untracked: Hsla,
    pub modified: Hsla,
    pub renamed: Hsla,
    pub deleted: Hsla,
    pub conflict: Hsla,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub git: GitColors,
    pub mode: ThemeMode,
    pub builtin_name: &'static str,
    pub high_contrast: bool,
    pub bg: Hsla,
    pub fg: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub checkbox_border: Hsla,
    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub selected: Hsla,
    pub selected_fg: Option<Hsla>,
    pub marked: Hsla,
    pub input: Hsla,
    pub command_bg: Hsla,
    pub dropdown_bg: Hsla,
    pub dropdown_fg: Hsla,
    pub hover_colors: Option<(Hsla, Hsla)>,
    pub folder: Hsla,
    pub error: Hsla,
}
fn luminance(color: Hsla) -> f32 {
    let rgb = Rgba::from(color);
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

/// Resolve once per theme, accounting for translucent VS Code border colors.
pub(super) fn checkbox_border(bg: Hsla, candidates: impl IntoIterator<Item = Hsla>) -> Hsla {
    let surface = luminance(bg);
    candidates
        .into_iter()
        .chain([black(), white()])
        .find(|&candidate| {
            let edge = luminance(bg.blend(candidate));
            (surface.max(edge) + 0.05) / (surface.min(edge) + 0.05) >= 3.0
        })
        .expect("black or white contrasts with every surface")
}

impl Palette {
    /// Shared edge for inactive panels, inputs and secondary buttons.
    pub fn inactive_outline(self) -> Hsla {
        self.bg.blend(if self.mode.is_dark() {
            white().opacity(0.14)
        } else {
            black().opacity(0.18)
        })
    }

    pub fn named(name: &str) -> Self {
        let colors = match name {
            "light" => [
                0xeff1f5, 0x4c4f69, 0xe6e9ef, 0x8c8fa1, 0xccd0da, 0x1e66f5, 0xffffff, 0xccd0da,
                0xf1dfb4, 0xffffff, 0xdba31c, 0xd20f39,
            ],
            "mocha" => [
                0x1e1e2e, 0xcdd6f4, 0x181825, 0x6c7086, 0x313244, 0x89b4fa, 0x1e1e2e, 0x313244,
                0x403c3b, 0x181825, 0x89b4fa, 0xf38ba8,
            ],
            _ => [
                0x1f2430, 0xcac8be, 0x1f2430, 0x707e91, 0x171b24, 0xffcc66, 0x735923, 0x292f3e,
                0x3c3832, 0x242936, 0x48505b, 0xff6666,
            ],
        };
        let [
            bg,
            fg,
            secondary,
            muted,
            border,
            accent,
            accent_fg,
            selected,
            marked,
            input,
            folder,
            error,
        ] = colors.map(|v| rgb(v).into());
        let added = rgb(if name == "light" { 0x28763c } else { 0xa6da95 }).into();
        Self {
            git: GitColors {
                added,
                untracked: added,
                modified: accent,
                renamed: accent,
                deleted: error,
                conflict: error,
            },
            builtin_name: match name {
                "light" => "light",
                "mocha" => "mocha",
                _ => "ayu",
            },
            high_contrast: false,
            mode: if name == "light" {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            bg,
            fg,
            secondary,
            muted,
            border,
            checkbox_border: checkbox_border(bg, [muted, fg]),
            accent,
            accent_fg,
            selected,
            selected_fg: None,
            marked,
            input,
            dropdown_fg: fg,
            hover_colors: None,
            dropdown_bg: match name {
                "light" => secondary,
                "mocha" => selected,
                _ => input,
            },
            command_bg: if name == "light" {
                input
            } else {
                rgb(0x171b24).into()
            },
            folder,
            error,
        }
    }
    pub fn apply(self, cx: &mut App) {
        cx.set_global(crate::file_decorations::Colors::default());
        cx.set_global(crate::textmate::ActiveTheme(None));
        cx.set_global(crate::semantic_theme::ThemeRules::default());
        cx.set_window_appearance(Some(if self.mode.is_dark() {
            gpui_kit::WindowAppearance::Dark
        } else {
            gpui_kit::WindowAppearance::Light
        }));
        Theme::change(self.mode, None, cx);
        Theme::update(cx, |t| {
            t.window_radius = gpui_kit::px(10.);
            t.font_family = ".AppleSystemUIFont".into();
            t.colors.background = self.bg;
            t.colors.foreground = self.fg;
            // GPUI uses popovers for dropdown and context menus.
            t.colors.popover = self.dropdown_bg;
            t.colors.popover_foreground = self.dropdown_fg;
            t.colors.border = self.inactive_outline();
            t.colors.input = self.inactive_outline();
            t.colors.ring = self.accent;
            t.colors.primary = self.accent;
            t.colors.primary_foreground = self.accent_fg;
            t.colors.accent = self.selected;
            t.colors.accent_foreground = self.fg;
            t.colors.muted = self.secondary;
            t.colors.muted_foreground = self.muted;
            t.colors.selection = self.selected;
        });
    }
}

pub(crate) const BUILTIN_THEMES: [(&str, &str); 3] = [
    ("ayu", "Ayu Mirage"),
    ("mocha", "Catppuccin Mocha"),
    ("light", "Catppuccin Latte"),
];
