//! What's happening right now.

use iced::alignment::Vertical;
use iced::widget::{button, column, container, progress_bar, row, space, text_input};
use iced::{Element, Fill, FillPortion, Padding, Shrink};

use super::theme::{self, Tone};
use super::widgets::*;
use super::{App, Message, Page, label_of};
use crate::events::{ChannelRow, Command, Login, Mood};
use crate::i18n::{t, tf};

pub fn view(app: &App) -> Element<'_, Message> {
    let mut content = column![header(app)].spacing(16);
    content = match app.login {
        Login::Required | Login::InBrowser | Login::NeedsAddress => content.push(login(app)),
        Login::LoggedOut | Login::LoggedIn(_) => content.push(progress(app)),
    };
    let lower = row![channels(app), log(app)].spacing(16).height(Fill);
    container(content.push(lower)).padding(24).into()
}

fn header(app: &App) -> Element<'_, Message> {
    let tone = match app.mood {
        Mood::Mining => Tone::Success,
        Mood::Starting | Mood::Working => Tone::Accent,
        Mood::Idle => Tone::Warning,
        Mood::Error => Tone::Danger,
    };
    let dot = container(space()).width(10).height(10).style(theme::dot(tone));
    let reload = secondary_button(Icon::Refresh, t("gui/settings/reload"))
        .on_press_maybe(app.is_logged_in().then_some(Message::Command(Command::Reload)));
    row![dot, line(title(app.status.as_str(), 20)), reload]
        .spacing(12)
        .align_y(Vertical::Center)
        .into()
}

fn login(app: &App) -> Element<'_, Message> {
    let mut content = column![card_title(Icon::Login, t("gui/login/required"))].spacing(14);
    let elsewhere = secondary_button(Icon::External, t("gui/login/other_browser"))
        .on_press(Message::Command(Command::LoginElsewhere));
    match app.login {
        Login::NeedsAddress => {
            let valid = crate::browser::token_from_address(&app.address).is_some();
            let submit = valid.then_some(Message::SubmitAddress);
            let input = text_input(&t("gui/login/address"), &app.address)
                .on_input(Message::Address)
                .on_submit_maybe(submit.clone())
                .secure(!app.address.is_empty())
                .padding(10)
                .size(14)
                .style(theme::input);
            let confirm = primary_button(Icon::Check, t("gui/login/button")).on_press_maybe(submit);
            content = content
                .push(label(t("gui/login/address_intro"), 14, Tone::Muted))
                .push(row![input, confirm].spacing(10).align_y(Vertical::Center));
        }
        Login::InBrowser => {
            content = content.push(label(t("gui/login/waiting"), 14, Tone::Muted)).push(elsewhere);
        }
        _ => {
            let browser = primary_button(Icon::Login, t("gui/login/browser_button"))
                .on_press(Message::Command(Command::Login));
            content = content
                .push(label(t("gui/login/intro"), 14, Tone::Muted))
                .push(row![browser, elsewhere].spacing(10));
        }
    }
    card(content).into()
}

fn progress(app: &App) -> Element<'_, Message> {
    let Some((campaign, drop)) = app.current_drop() else {
        let has_games = !app.settings.priority.is_empty()
            || app.settings.priority_mode != crate::planner::PriorityMode::PriorityOnly;
        let hint = if has_games { "gui/progress/nothing_hint" } else { "gui/progress/no_games" };
        let mut content =
            column![empty(Icon::Drops, t("gui/progress/nothing"), t(hint))].spacing(14);
        if !has_games && app.is_logged_in() {
            let button = primary_button(Icon::Plus, t("gui/progress/open_settings"))
                .on_press(Message::Page(Page::Settings));
            content = content.push(container(button).center_x(Fill));
        }
        return card(content).padding(28).into();
    };
    let percent = |value: f32| format!("{:.0}%", value * 100.0);
    let remaining = |minutes: i64| {
        let seconds = app.remaining_seconds(minutes);
        let time = format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
        tf("gui/progress/remaining", &[("time", &time)])
    };
    let numbers = |left: String, right: String| {
        row![label(left, 13, Tone::Normal).width(Fill), label(right, 13, Tone::Muted)]
    };
    let claimed = tf(
        "gui/progress/drops",
        &[
            ("claimed", &campaign.claimed_drops().to_string()),
            ("total", &campaign.drops.len().to_string()),
        ],
    );
    let bar = |value: f32, girth: u32, tone: Tone| {
        progress_bar(0.0..=1.0, value).girth(girth).style(theme::bar(tone))
    };
    let details = column![
        line(label(campaign.game.name.as_str(), 13, Tone::Accent).font(theme::SEMIBOLD)),
        line(title(drop.rewards_text(), 20)),
        space().height(2),
        bar(drop.progress(), 10, Tone::Accent),
        numbers(percent(drop.progress()), remaining(drop.remaining_minutes())),
        space().height(6),
        line(label(campaign.name.as_str(), 13, Tone::Normal)),
        bar(campaign.progress(), 5, Tone::Success),
        numbers(claimed, remaining(campaign.remaining_minutes())),
    ];
    let reward = drop.benefits.first().and_then(|benefit| app.images.get(&benefit.image_url));
    let content = row![
        picture(app.images.get(&campaign.image_url), 126, 168),
        details.spacing(6).width(Fill),
        container(picture(reward, 112, 112)).center_y(168),
    ];
    card(content.spacing(20).align_y(Vertical::Center)).into()
}

fn channels(app: &App) -> Element<'_, Message> {
    let count = app.channels.iter().filter(|c| c.online).count();
    let heading = row![
        card_title(Icon::Channels, t("gui/channels/name")),
        space().width(Fill),
        label(format!("{count} / {}", app.channels.len()), 13, Tone::Muted),
    ];
    let list: Element<'_, Message> = if app.channels.is_empty() {
        let text = label(t("gui/channels/empty"), 13, Tone::Muted);
        container(text).center(Fill).into()
    } else {
        let rows = app.channels.iter().map(|channel| channel_row(app, channel));
        scroll(iced::widget::column(rows).spacing(2).padding(Padding::ZERO.right(10))).into()
    };
    card(column![heading.align_y(Vertical::Center), list].spacing(12))
        .width(FillPortion(3))
        .height(Fill)
        .into()
}

fn channel_row<'a>(app: &'a App, channel: &'a ChannelRow) -> Element<'a, Message> {
    let watching = app.watching == Some(channel.id);
    let tone = match (channel.online, channel.pending) {
        (true, _) => Tone::Success,
        (_, true) => Tone::Warning,
        _ => Tone::Muted,
    };
    let state = match (channel.online, channel.pending) {
        (true, _) => "online",
        (_, true) => "pending",
        _ => "offline",
    };
    let dot = container(space()).width(8).height(8).style(theme::dot(tone));
    let name_tone = if channel.online { Tone::Normal } else { Tone::Muted };
    let mut name = row![line(label(channel.name.as_str(), 14, name_tone)).width(Shrink)]
        .spacing(6)
        .align_y(Vertical::Center);
    if watching {
        name = name.push(icon(Icon::Eye, 14, Tone::Accent));
    }
    if channel.acl_based {
        name = name.push(icon(Icon::Star, 12, Tone::Warning));
    }
    let game = channel.game.as_ref().map_or("", |game| game.name.as_str());
    let viewers = channel.viewers.map(format_count).unwrap_or_default();
    let content = row![
        hint(dot, label_of(&format!("gui/channels/{state}"))),
        container(name).width(FillPortion(3)).clip(true),
        line(label(game, 13, Tone::Muted)).width(FillPortion(4)),
        label(viewers, 13, Tone::Muted).width(52).align_x(iced::Right),
    ];
    let can_switch = channel.online && !watching;
    button(content.spacing(10).align_y(Vertical::Center))
        .padding(Padding::from([7, 10]))
        .width(Fill)
        .style(theme::selectable(watching))
        .on_press_maybe(can_switch.then_some(Message::Command(Command::Switch(channel.id))))
        .into()
}

fn format_count(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{:.1}K", count as f64 / 1e3),
        _ => format!("{:.1}M", count as f64 / 1e6),
    }
}

fn log(app: &App) -> Element<'_, Message> {
    let lines = app.log.iter().map(|(time, message)| {
        let time = label(time.as_str(), 12, Tone::Muted).width(54);
        row![time, label(message.as_str(), 12, Tone::Normal).width(Fill)].spacing(10).into()
    });
    let list = iced::widget::column(lines).spacing(6).padding(Padding::ZERO.right(10));
    card(column![card_title(Icon::Log, t("gui/output")), scroll(list).anchor_bottom()].spacing(12))
        .width(FillPortion(2))
        .height(Fill)
        .into()
}
