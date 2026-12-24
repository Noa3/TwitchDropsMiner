//! Building blocks shared by all pages.

use iced::alignment::Vertical;
use iced::widget::{
    Button, Container, Row, Svg, Text, button, column, container, image, row, scrollable, svg,
    text, tooltip,
};
use iced::{Element, Fill, Padding, Shrink};

use super::Message;
use super::theme::{self, SEMIBOLD, Tone};

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        impl Icon {
            fn handle(self) -> svg::Handle {
                let data: &'static [u8] = match self {
                    $(Self::$name => include_bytes!(concat!("../../assets/icons/", $file, ".svg"))),*
                };
                svg::Handle::from_memory(data)
            }
        }
    };
}

icons! {
    Dashboard = "dashboard", Drops = "drops", Settings = "settings", Help = "help",
    Search = "search", Refresh = "refresh", Plus = "plus", Close = "close", Up = "up",
    Down = "down", Top = "top", External = "external", Logout = "logout", Login = "login",
    Clock = "clock", Link = "link",  Check = "check", Users = "users",
    Star = "star", Ban = "ban", Wifi = "wifi", Offline = "offline", Alert = "alert",
    Tray = "tray", Eye = "eye", Info = "info", User = "user", Log = "log", Channels = "channels",
}

pub fn icon<'a>(icon: Icon, size: u32, tone: Tone) -> Svg<'a> {
    svg(icon.handle()).width(size).height(size).style(theme::toned_icon(tone))
}

pub fn label<'a>(content: impl text::IntoFragment<'a>, size: u32, tone: Tone) -> Text<'a> {
    text(content).size(size).style(theme::toned_text(tone))
}

pub fn title<'a>(content: impl text::IntoFragment<'a>, size: u32) -> Text<'a> {
    text(content).size(size).font(SEMIBOLD)
}

/// A single line that's cut off if there's not enough room.
pub fn line<'a>(content: Text<'a>) -> Container<'a, Message> {
    container(content.wrapping(text::Wrapping::None)).width(Fill).clip(true)
}

pub fn card<'a>(content: impl Into<Element<'a, Message>>) -> Container<'a, Message> {
    container(content).padding(18).width(Fill).style(theme::card)
}

pub fn card_title<'a>(symbol: Icon, content: String) -> Row<'a, Message> {
    row![icon(symbol, 16, Tone::Muted), title(content, 15)].spacing(8).align_y(Vertical::Center)
}

pub fn pill<'a>(content: String, tone: Tone) -> Container<'a, Message> {
    container(label(content, 12, tone).font(SEMIBOLD))
        .padding(Padding::from([3, 9]))
        .style(theme::pill(tone))
}

pub fn action<'a>(symbol: Icon, content: String, tone: Tone) -> Button<'a, Message> {
    let content = row![
        icon(symbol, 15, tone),
        text(content).size(14).font(SEMIBOLD).wrapping(text::Wrapping::None)
    ];
    button(content.spacing(8).align_y(Vertical::Center)).padding(Padding::from([9, 14]))
}

pub fn primary_button<'a>(symbol: Icon, content: String) -> Button<'a, Message> {
    action(symbol, content, Tone::Inverted).style(theme::primary)
}

pub fn secondary_button<'a>(symbol: Icon, content: String) -> Button<'a, Message> {
    action(symbol, content, Tone::Muted).style(theme::secondary)
}

/// A small button that only consists of an icon. The description is shown on hover.
pub fn icon_button<'a>(
    symbol: Icon,
    description: String,
    message: Option<Message>,
) -> Element<'a, Message> {
    let tone = if message.is_some() { Tone::Normal } else { Tone::Muted };
    let button =
        button(icon(symbol, 15, tone)).padding(7).style(theme::plain).on_press_maybe(message);
    if description.is_empty() { button.into() } else { hint(button, description) }
}

pub fn hint<'a>(
    content: impl Into<Element<'a, Message>>,
    description: String,
) -> Element<'a, Message> {
    let description = container(text(description).size(12))
        .padding(Padding::from([6, 10]))
        .max_width(320)
        .style(theme::tooltip);
    tooltip(content, description, tooltip::Position::Top).gap(6).into()
}

/// An image, or an empty box in the same size while it's not available.
pub fn picture<'a>(
    handle: Option<&image::Handle>,
    width: u32,
    height: u32,
) -> Element<'a, Message> {
    match handle {
        Some(handle) => image(handle.clone())
            .width(width)
            .height(height)
            .content_fit(iced::ContentFit::Contain)
            .border_radius(8)
            .into(),
        None => container(icon(Icon::Drops, 20, Tone::Muted))
            .center_x(width)
            .center_y(height)
            .style(theme::placeholder)
            .into(),
    }
}

pub fn scroll<'a>(content: impl Into<Element<'a, Message>>) -> scrollable::Scrollable<'a, Message> {
    let bar = scrollable::Scrollbar::new().width(6).scroller_width(6).margin(2);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(theme::scroll)
        .width(Fill)
        .height(Fill)
}

/// The scrollable area of the current page.
pub const PAGE: &str = "page";

/// A page that scrolls as a whole.
pub fn scroll_page<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    scroll(container(content).padding(24).max_width(1200)).id(PAGE).into()
}

pub fn empty<'a>(symbol: Icon, heading: String, details: String) -> Container<'a, Message> {
    let content = column![
        icon(symbol, 28, Tone::Muted),
        title(heading, 15),
        label(details, 13, Tone::Muted).align_x(iced::Center),
    ];
    container(content.spacing(8).align_x(iced::Center).max_width(420)).center_x(Fill)
}

/// A description on the left, with something to change on the right.
pub fn setting<'a>(name: String, control: impl Into<Element<'a, Message>>) -> Row<'a, Message> {
    row![text(name).size(14).width(Fill), control.into()]
        .spacing(16)
        .align_y(Vertical::Center)
        .height(Shrink)
}
