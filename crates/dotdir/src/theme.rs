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
    pub ansi: [Hsla; 16],
    pub git: GitColors,
    pub gutter: [Hsla; 3],
    pub mode: ThemeMode,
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
    pub dropdown_field_bg: Hsla,
    pub dropdown_field_fg: Hsla,
    pub dropdown_border: Option<Hsla>,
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

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Resolve once per theme, accounting for translucent VS Code border colors.
pub(super) fn checkbox_border(bg: Hsla, candidates: impl IntoIterator<Item = Hsla>) -> Hsla {
    let surface = luminance(bg);
    candidates
        .into_iter()
        .chain([black(), white()])
        .find(|&candidate| {
            let edge = luminance(bg.blend(candidate));
            contrast(surface, edge) >= 3.0
        })
        .expect("black or white contrasts with every surface")
}

impl Palette {
    // A bright ANSI slot can be text on paper or a full-screen application's
    // background. Correct only the text, against the actual cell surface.
    pub fn terminal_foreground(&self, fg: Hsla, bg: Hsla) -> Hsla {
        let surface = self.bg.blend(bg);
        let paper = luminance(surface);
        let ink = surface.blend(fg);
        if contrast(paper, luminance(ink)) >= 4.5 {
            return fg;
        }
        // Keep hue and saturation. Find the nearest readable lightness,
        // allowing a small margin for conversion to 8-bit display colors.
        let mut readable = if contrast(paper, 0.) >= contrast(paper, 1.) {
            0.
        } else {
            1.
        };
        let mut faint = ink.l;
        for _ in 0..12 {
            let l = (faint + readable) / 2.;
            if contrast(paper, luminance(Hsla { l, ..ink })) >= 4.55 {
                readable = l;
            } else {
                faint = l;
            }
        }
        Hsla { l: readable, ..ink }
    }

    /// One opaque surface across the title, tab rails and panel gap.
    pub fn window_background(self, active: bool) -> Hsla {
        let surface = self.bg.blend(self.secondary);
        if active {
            surface
        } else {
            surface.blend(self.muted.opacity(0.12))
        }
    }

    pub fn surface_outline(self, focused: bool) -> Hsla {
        if focused {
            self.command_bg.blend(self.accent.opacity(0.55))
        } else {
            self.inactive_outline()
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

    // Missing colors in sparse extension themes need readable light and dark defaults.
    pub fn fallback(light: bool) -> Self {
        let colors = if light {
            [
                0xffffff, 0x1f1f1f, 0xf8f8f8, 0x616161, 0xe5e5e5, 0x005fb8, 0xffffff, 0xd4e7fa,
                0xf5ebca, 0xffffff, 0x005fb8, 0xb91c1c,
            ]
        } else {
            [
                0x141e2c, 0xe0e7f1, 0x101722, 0x708199, 0x45556a, 0xffb454, 0x101722, 0x30415b,
                0x3c3832, 0x202d40, 0x708199, 0xff6666,
            ]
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
        let added = rgb(if light { 0x28763c } else { 0xa6da95 }).into();
        Self {
            // ANSI applications use the same slots for text and backgrounds.
            // Keep normal blue dark and reserve pastel colors for bright slots.
            ansi: [
                0x101722, 0xc44242, 0x23874b, 0xc28718, 0x174593, 0x9447a0, 0x35adb5, 0xd9e1ec,
                0x66768b, 0xff7979, 0x81dc95, 0xffdf73, 0x75baff, 0xe6a1ef, 0x83e3e1, 0xffffff,
            ]
            .map(|v| rgb(v).into()),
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
            dropdown_field_bg: input,
            dropdown_field_fg: fg,
            dropdown_border: None,
            dropdown_fg: fg,
            hover_colors: None,
            dropdown_bg: input,
            command_bg: input,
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

#[derive(Clone, Copy)]
pub(crate) struct Builtin {
    pub id: &'static str,
    pub label: &'static str,
    pub json: &'static str,
}
pub(crate) const BUILTINS: [Builtin; 2] = [
    Builtin {
        id: "midnight",
        label: "DotDir Midnight",
        json: include_str!("../assets/midnight.json"),
    },
    Builtin {
        id: "daylight",
        label: "DotDir Daylight",
        json: include_str!("../assets/daylight.json"),
    },
];
pub(crate) const DEFAULT_THEME: &str = BUILTINS[0].id;
pub(crate) fn builtin(id: &str) -> Builtin {
    BUILTINS
        .into_iter()
        .find(|t| t.id == id)
        .unwrap_or(BUILTINS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_terminal_keeps_ansi_text_readable_on_each_surface() {
        let p = Palette::fallback(true);
        let paper = rgb(0xf6f9ff).into();
        for bg in [paper, p.ansi[4], p.ansi[6], p.ansi[8]] {
            for fg in p.ansi {
                let ink = p.terminal_foreground(fg, bg);
                let displayed: Hsla = rgb(u32::from(Rgba::from(ink)) >> 8).into();
                assert!(contrast(luminance(displayed), luminance(bg)) >= 4.5);
            }
        }
        let cyan = p.terminal_foreground(p.ansi[14], paper);
        assert!(cyan.l < p.ansi[14].l);
        assert!((cyan.h - p.ansi[14].h).abs() < 0.001);
        assert_eq!(p.terminal_foreground(p.ansi[11], p.ansi[4]), p.ansi[11]);
        assert_eq!(p.terminal_foreground(p.fg, paper), p.fg);
    }

    #[test]
    fn window_background_tracks_focus_in_both_theme_modes() {
        for light in [true, false] {
            let mut palette = Palette::fallback(light);
            palette.secondary = palette.secondary.opacity(0.5);
            let active = palette.window_background(true);
            let inactive = palette.window_background(false);
            assert_eq!(active, palette.bg.blend(palette.secondary));
            assert_ne!(active, inactive);
            assert_eq!(inactive.a, 1.);
        }
    }
}
