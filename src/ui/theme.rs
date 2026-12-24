//! Colors and styles.

use iced::border::{Border, radius};
use iced::theme::Palette;
use iced::widget::{
    button, container, pick_list, progress_bar, scrollable, svg, text, text_input, toggler,
};
use iced::{Background, Color, Font, Shadow, Theme, color, font};

pub const REGULAR: Font = Font::with_name("Inter");
pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..REGULAR };

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub background: Color,
    pub sidebar: Color,
    pub surface: Color,
    pub raised: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
}

const DARK: Colors = Colors {
    background: color!(0x0f0f14),
    sidebar: color!(0x15151c),
    surface: color!(0x1a1a22),
    raised: color!(0x25252f),
    border: color!(0x2b2b37),
    text: color!(0xededf2),
    muted: color!(0x9c9cab),
    accent: color!(0x8b45f7),
    accent_hover: color!(0x9d62fa),
    success: color!(0x45d19a),
    warning: color!(0xf2b552),
    danger: color!(0xff7373),
};

const LIGHT: Colors = Colors {
    background: color!(0xf4f4f8),
    sidebar: color!(0xffffff),
    surface: color!(0xffffff),
    raised: color!(0xececf3),
    border: color!(0xdfdfe8),
    text: color!(0x1a1a22),
    muted: color!(0x646473),
    accent: color!(0x772ce8),
    accent_hover: color!(0x8a48ec),
    success: color!(0x12805a),
    warning: color!(0x9a6200),
    danger: color!(0xc93434),
};

pub fn theme(dark: bool) -> Theme {
    let (name, colors) = if dark { ("Dark", DARK) } else { ("Light", LIGHT) };
    Theme::custom(
        name,
        Palette {
            background: colors.background,
            text: colors.text,
            primary: colors.accent,
            success: colors.success,
            warning: colors.warning,
            danger: colors.danger,
        },
    )
}

pub fn colors(theme: &Theme) -> Colors {
    if theme.extended_palette().is_dark { DARK } else { LIGHT }
}

/// The meaning of a text, icon or label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
    /// Text on top of the accent color.
    Inverted,
}

impl Tone {
    pub fn color(self, theme: &Theme) -> Color {
        let colors = colors(theme);
        match self {
            Self::Normal => colors.text,
            Self::Muted => colors.muted,
            Self::Accent if theme.extended_palette().is_dark => color!(0xb794ff),
            Self::Accent => colors.accent,
            Self::Success => colors.success,
            Self::Warning => colors.warning,
            Self::Danger => colors.danger,
            Self::Inverted => Color::WHITE,
        }
    }
}

pub fn toned_text(tone: Tone) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style { color: Some(tone.color(theme)) }
}

pub fn toned_icon(tone: Tone) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |theme, _| svg::Style { color: Some(tone.color(theme)) }
}

fn filled(background: Color, border: Color, corner: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(background)),
        border: Border { color: border, width: 1.0, radius: radius(corner) },
        ..container::Style::default()
    }
}

pub fn page(theme: &Theme) -> container::Style {
    container::Style::default().background(colors(theme).background)
}

pub fn sidebar(theme: &Theme) -> container::Style {
    container::Style::default().background(colors(theme).sidebar)
}

pub fn card(theme: &Theme) -> container::Style {
    let colors = colors(theme);
    filled(colors.surface, colors.border, 12.0)
}

/// A box inside of a card.
pub fn inset(theme: &Theme) -> container::Style {
    let colors = colors(theme);
    filled(colors.background, colors.border, 10.0)
}

pub fn placeholder(theme: &Theme) -> container::Style {
    let colors = colors(theme);
    filled(colors.raised, colors.raised, 8.0)
}

pub fn tooltip(theme: &Theme) -> container::Style {
    let colors = colors(theme);
    filled(colors.raised, colors.border, 8.0).color(colors.text)
}

pub fn pill(tone: Tone) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let color = tone.color(theme);
        filled(color.scale_alpha(0.14), Color::TRANSPARENT, 99.0)
    }
}

/// A small circle that shows a state.
pub fn dot(tone: Tone) -> impl Fn(&Theme) -> container::Style {
    move |theme| filled(tone.color(theme), Color::TRANSPARENT, 99.0)
}

fn button_style(background: Option<Color>, text_color: Color, border: Color) -> button::Style {
    button::Style {
        background: background.map(Background::Color),
        text_color,
        border: Border { color: border, width: 1.0, radius: radius(8) },
        shadow: Shadow::default(),
        ..button::Style::default()
    }
}

pub fn primary(theme: &Theme, status: button::Status) -> button::Style {
    let colors = colors(theme);
    let background = match status {
        button::Status::Hovered => colors.accent_hover,
        button::Status::Disabled => colors.raised,
        _ => colors.accent,
    };
    let text = if status == button::Status::Disabled { colors.muted } else { Color::WHITE };
    button_style(Some(background), text, Color::TRANSPARENT)
}

pub fn secondary(theme: &Theme, status: button::Status) -> button::Style {
    let colors = colors(theme);
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let text = if status == button::Status::Disabled { colors.muted } else { colors.text };
    button_style(hovered.then_some(colors.raised), text, colors.border)
}

/// A button without a visible frame.
pub fn plain(theme: &Theme, status: button::Status) -> button::Style {
    let colors = colors(theme);
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button_style(hovered.then_some(colors.raised), colors.text, Color::TRANSPARENT)
}

/// A button that can stay selected.
pub fn selectable(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if !selected {
            return plain(theme, status);
        }
        let colors = colors(theme);
        button_style(Some(colors.accent.scale_alpha(0.18)), colors.text, Color::TRANSPARENT)
    }
}

pub fn chip(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let colors = colors(theme);
        let mut style = if selected {
            let background = Some(colors.accent.scale_alpha(0.18));
            button_style(background, Tone::Accent.color(theme), colors.accent.scale_alpha(0.5))
        } else {
            let style = secondary(theme, status);
            button::Style { text_color: colors.muted, ..style }
        };
        style.border.radius = radius(99);
        style
    }
}

pub fn bar(tone: Tone) -> impl Fn(&Theme) -> progress_bar::Style {
    move |theme| {
        let color = if tone == Tone::Accent { colors(theme).accent } else { tone.color(theme) };
        progress_bar::Style {
            background: Background::Color(colors(theme).raised),
            bar: Background::Color(color),
            border: Border { radius: radius(99), ..Border::default() },
        }
    }
}

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let colors = colors(theme);
    let border = match status {
        text_input::Status::Focused { .. } => colors.accent,
        text_input::Status::Hovered => colors.muted,
        _ => colors.border,
    };
    text_input::Style {
        background: Background::Color(colors.background),
        border: Border { color: border, width: 1.0, radius: radius(8) },
        icon: colors.muted,
        placeholder: colors.muted,
        value: colors.text,
        selection: colors.accent.scale_alpha(0.4),
    }
}

pub fn select(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let colors = colors(theme);
    let active = !matches!(status, pick_list::Status::Active);
    pick_list::Style {
        text_color: colors.text,
        placeholder_color: colors.muted,
        handle_color: colors.muted,
        background: Background::Color(colors.background),
        border: Border {
            color: if active { colors.muted } else { colors.border },
            width: 1.0,
            radius: radius(8),
        },
    }
}

pub fn switch(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let colors = colors(theme);
    let mut style = toggler::default(theme, status);
    let (toggler::Status::Active { is_toggled }
    | toggler::Status::Hovered { is_toggled }
    | toggler::Status::Disabled { is_toggled }) = status;
    style.background = Background::Color(if is_toggled { colors.accent } else { colors.raised });
    style.foreground = Background::Color(if is_toggled { Color::WHITE } else { colors.muted });
    style
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let colors = colors(theme);
    let mut style = scrollable::default(theme, status);
    let active = !matches!(status, scrollable::Status::Active { .. });
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.scroller.border.radius = radius(99);
        rail.scroller.background =
            Background::Color(if active { colors.muted } else { colors.raised });
    }
    style
}
