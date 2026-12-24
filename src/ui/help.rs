//! Explanations, links and credits.

use iced::alignment::Vertical;
use iced::widget::{column, row, text};
use iced::{Element, Fill};

use super::theme::Tone;
use super::widgets::*;
use super::{App, Message};
use crate::events::Command;
use crate::i18n::{t, tf};

pub const PROJECT: &str = "https://github.com/Noa3/TwitchDropsMiner";

pub fn view(app: &App) -> Element<'_, Message> {
    let link = |symbol: Icon, text: String, url: &str| {
        secondary_button(symbol, text).on_press(Message::Open(url.to_owned())).into()
    };
    let section = |symbol: Icon, heading: String, content: String| {
        let content = text(content).size(14).line_height(1.5);
        card(column![card_title(symbol, heading), content].spacing(12))
    };
    let twitch = row([
        link(Icon::Drops, t("gui/help/links/inventory"), "https://www.twitch.tv/drops/inventory"),
        link(Icon::Link, t("gui/help/links/campaigns"), "https://www.twitch.tv/drops/campaigns"),
    ]);
    let issues = format!("{PROJECT}/issues");
    let project = row([
        link(Icon::External, t("gui/help/project"), PROJECT),
        link(Icon::Alert, t("gui/help/report"), &issues),
        secondary_button(Icon::Log, t("gui/help/files")).on_press(Message::OpenFolder).into(),
        link(Icon::Star, t("gui/help/support"), "https://www.buymeacoffee.com/DevilXD"),
    ]);
    let about = column![
        card_title(Icon::Info, t("gui/help/about")),
        text(tf("gui/help/version", &[("version", env!("CARGO_PKG_VERSION"))])).size(14),
        label(t("gui/help/original"), 14, Tone::Muted),
        project.spacing(10).wrap().vertical_spacing(10),
    ];
    let logout = secondary_button(Icon::Logout, t("gui/help/invalidate/button"))
        .on_press_maybe(app.is_logged_in().then_some(Message::Command(Command::Logout)));
    let account = row![
        icon(Icon::User, 16, Tone::Muted),
        text(t("gui/help/invalidate/text")).size(14).width(Fill),
        logout
    ];
    scroll_page(
        column![
            title(t("gui/tabs/help"), 20),
            section(Icon::Check, t("gui/help/getting_started"), t("gui/help/getting_started_text")),
            card(
                column![
                    card_title(Icon::Link, t("gui/help/links/name")),
                    twitch.spacing(10).wrap().vertical_spacing(10)
                ]
                .spacing(12)
            ),
            section(Icon::Help, t("gui/help/how_it_works"), t("gui/help/how_it_works_text")),
            card(account.spacing(12).align_y(Vertical::Center)),
            card(about.spacing(12)),
        ]
        .spacing(16),
    )
}
