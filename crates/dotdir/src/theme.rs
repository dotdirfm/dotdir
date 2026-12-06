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
    pub gutter: [Hsla; 3],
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
    /// One opaque surface across the title, tab rails and panel gap.
    pub fn window_background(self, active: bool) -> Hsla {
        let surface = self.bg.blend(self.secondary);
        if active {
            surface
        } else {
            surface.blend(self.muted.opacity(0.12))
        }
    }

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
            "vscode-light" => [
                0xffffff, 0x1f1f1f, 0xf8f8f8, 0x616161, 0xe5e5e5, 0x005fb8, 0xffffff, 0xd4e7fa,
                0xf5ebca, 0xffffff, 0x005fb8, 0xb91c1c,
            ],
            "vscode-dark" => [
                0x1f1f1f, 0xcccccc, 0x181818, 0x9d9d9d, 0x313131, 0x4daafc, 0x121212, 0x264f78,
                0x433812, 0x313131, 0x80bfff, 0xf85149,
            ],
            "visual-studio-light" => [
                0xffffff, 0x1e1e1e, 0xf5f5f5, 0x5c5c5c, 0xdddddd, 0x5e2ca5, 0xffffff, 0xdde8fd,
                0xf6e9be, 0xffffff, 0x6941a5, 0xbb2525,
            ],
            "visual-studio-dark" => [
                0x1e1e1e, 0xd4d4d4, 0x252526, 0xaaaaaa, 0x3f3f46, 0xb59af7, 0x211638, 0x334460,
                0x483e29, 0x333337, 0xc0adf0, 0xf08383,
            ],
            "jetbrains-light" => [
                0xffffff, 0x23252a, 0xf2f3f5, 0x5e626a, 0xdfe1e5, 0x315fca, 0xffffff, 0xd4e2ff,
                0xf7ecc9, 0xffffff, 0x4365a8, 0xb72533,
            ],
            "jetbrains-dark" => [
                0x1e1f22, 0xbcbec4, 0x2b2d30, 0x989ba3, 0x393b40, 0x7d9fff, 0x161b29, 0x2e436e,
                0x494024, 0x2b2d30, 0x9eaecc, 0xf0808b,
            ],
            "zed-light" => [
                0xfdfdfd, 0x303641, 0xf2f3f6, 0x626e80, 0xdde1e7, 0x315da8, 0xffffff, 0xdbe7f8,
                0xf7ebd8, 0xf7f8fa, 0x336a9e, 0xb32442,
            ],
            "zed-dark" => [
                0x282c33, 0xd4d8e1, 0x21252b, 0xa0a8b7, 0x3b414c, 0x81b3ff, 0x172033, 0x354968,
                0x514433, 0x303540, 0x9cbde8, 0xf08b90,
            ],
            "norton-commander" => [
                0x000080, 0xffffff, 0x000065, 0xb1c4ff, 0x7488ed, 0x55ffff, 0x000040, 0x14599b,
                0x473488, 0x111175, 0x55ffff, 0xffa4aa,
            ],
            "solarized-light" => [
                0xfdf6e3, 0x415b64, 0xeee8d5, 0x576f75, 0xd4cbb6, 0x006a95, 0xffffff, 0xd5e6e5,
                0xf2e5ad, 0xfffaeb, 0x176882, 0xb12b28,
            ],
            "solarized-dark" => [
                0x002b36, 0xa8bec0, 0x073642, 0x8ba7aa, 0x225360, 0x63c7e9, 0x002b36, 0x124b5c,
                0x4b401e, 0x073642, 0x7ed2dc, 0xf47d77,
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
        let builtin_name = BUILTIN_THEMES
            .iter()
            .find(|(id, _)| *id == name)
            .map_or("ayu", |(id, _)| *id);
        let light = builtin_name == "light" || builtin_name.ends_with("-light");
        let added = rgb(if light { 0x28763c } else { 0xa6da95 }).into();
        Self {
            gutter: [
                added,
                rgb(if light { 0x2467ac } else { 0x65a9ef }).into(),
                error,
            ],
            git: GitColors {
                added,
                untracked: added,
                modified: accent,
                renamed: accent,
                deleted: error,
                conflict: error,
            },
            builtin_name,
            high_contrast: false,
            mode: if light {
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
            command_bg: if matches!(builtin_name, "ayu" | "mocha") {
                rgb(0x171b24).into()
            } else {
                input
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
            if !matches!(self.builtin_name, "ayu" | "mocha" | "light") {
                let editor = std::sync::Arc::make_mut(&mut t.highlight_theme);
                editor.style.editor_background = Some(self.bg);
                editor.style.editor_foreground = Some(self.fg);
                editor.style.editor_gutter_background = Some(self.bg);
                editor.style.editor_line_number = Some(self.muted);
                editor.style.editor_active_line_number = Some(self.fg);
                t.colors.caret = self.fg;
            }
        });
    }
}

pub(crate) const BUILTIN_THEMES: [(&str, &str); 14] = [
    ("ayu", "Ayu Mirage"),
    ("mocha", "Catppuccin Mocha"),
    ("light", "Catppuccin Latte"),
    ("vscode-light", "VS Code Light Modern"),
    ("vscode-dark", "VS Code Dark Modern"),
    ("visual-studio-light", "Visual Studio Light"),
    ("visual-studio-dark", "Visual Studio Dark"),
    ("jetbrains-light", "JetBrains Light"),
    ("jetbrains-dark", "JetBrains Dark"),
    ("zed-light", "Zed Light"),
    ("zed-dark", "Zed Dark"),
    ("norton-commander", "Norton Commander"),
    ("solarized-light", "Solarized Light"),
    ("solarized-dark", "Solarized Dark"),
];

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn window_background_tracks_focus_in_both_theme_modes() {
        for name in ["light", "ayu"] {
            let mut palette = Palette::named(name);
            palette.secondary = palette.secondary.opacity(0.5);
            let active = palette.window_background(true);
            let inactive = palette.window_background(false);
            assert_eq!(active, palette.bg.blend(palette.secondary));
            assert_ne!(active, inactive);
            assert_eq!(inactive.a, 1.);
        }
    }
}
