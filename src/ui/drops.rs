//! All campaigns, and the progress of their drops.

use chrono::{Local, Utc};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, progress_bar, row, space, text, text_input};
use iced::{Element, Fill, Padding};

use super::theme::{self, SEMIBOLD, Tone};
use super::widgets::*;
use super::{App, Filter, List, Message, label_of};
use crate::i18n::{t, tf};
use crate::model::{Campaign, Time, TimedDrop};

pub const PAGE_SIZE: usize = 30;

pub fn date(time: Time) -> String {
    time.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let search = text_input(&t("gui/inventory/search"), &app.search)
        .on_input(Message::Search)
        .padding(10)
        .size(14)
        .style(theme::input);
    let found: Vec<&Campaign> = app.campaigns.iter().filter(|c| app.matches_search(c)).collect();
    let filters = Filter::ALL.map(|filter| {
        let amount = found.iter().filter(|c| app.matches_filter(c, filter)).count();
        let name = text(label_of(filter.key())).size(13).font(SEMIBOLD);
        button(row![name, text(amount).size(13)].spacing(7))
            .padding(Padding::from([6, 13]))
            .style(theme::chip(app.filter == filter))
            .on_press(Message::Filter(filter))
            .into()
    });
    let header = column![
        row![
            title(t("gui/tabs/inventory"), 20).width(Fill),
            container(
                row![icon(Icon::Search, 16, Tone::Muted), search]
                    .spacing(10)
                    .align_y(Vertical::Center)
            )
            .max_width(360)
        ]
        .spacing(16)
        .align_y(Vertical::Center),
        row(filters).spacing(8).wrap().vertical_spacing(8),
    ];
    let visible: Vec<&Campaign> = app.visible_campaigns().collect();
    let mut content = column![header.spacing(14)].spacing(14);
    if visible.is_empty() {
        let message = empty(Icon::Drops, t("gui/inventory/empty"), String::new());
        return scroll_page(content.push(card(message).padding(32)));
    }
    let hidden = visible.len().saturating_sub(app.shown_campaigns);
    for campaign in visible.into_iter().take(app.shown_campaigns) {
        content = content.push(campaign_card(app, campaign));
    }
    if hidden > 0 {
        let text = tf("gui/inventory/show_more", &[("amount", &hidden.to_string())]);
        let more = secondary_button(Icon::Down, text).on_press(Message::ShowMore);
        content = content.push(container(more).center_x(Fill));
    }
    scroll_page(content)
}

fn campaign_card<'a>(app: &'a App, campaign: &'a Campaign) -> Element<'a, Message> {
    let now = Utc::now();
    let (status, tone, when) = if campaign.active(now) {
        ("active", Tone::Success, tf("gui/inventory/ends", &[("time", &date(campaign.ends_at))]))
    } else if campaign.upcoming(now) {
        let time = date(campaign.starts_at);
        ("upcoming", Tone::Warning, tf("gui/inventory/starts", &[("time", &time)]))
    } else {
        ("expired", Tone::Danger, tf("gui/inventory/ends", &[("time", &date(campaign.ends_at))]))
    };
    let mut labels = row![pill(label_of(&format!("gui/inventory/status/{status}")), tone)]
        .spacing(8)
        .align_y(Vertical::Center);
    labels = if campaign.linked {
        labels.push(pill(label_of("gui/inventory/status/linked"), Tone::Success))
    } else {
        labels.push(pill(label_of("gui/inventory/status/not_linked"), Tone::Danger))
    };
    let details = |symbol: Icon, text: String| {
        row![icon(symbol, 13, Tone::Muted), label(text, 13, Tone::Muted)]
            .spacing(6)
            .align_y(Vertical::Center)
    };
    let allowed = &campaign.allowed_channels;
    let name = |c: &crate::model::AclChannel| c.display_name.clone().unwrap_or(c.login.clone());
    let channels: Element<'_, Message> = if allowed.is_empty() {
        details(Icon::Users, t("gui/inventory/all_channels")).into()
    } else {
        let mut names: Vec<String> = allowed.iter().take(3).map(name).collect();
        if allowed.len() > 3 {
            let more = (allowed.len() - 3).to_string();
            names.push(tf("gui/inventory/and_more", &[("amount", &more)]));
        }
        let all: Vec<String> = allowed.iter().take(40).map(name).collect();
        let title = t("gui/inventory/allowed_channels");
        hint(details(Icon::Users, names.join(", ")), format!("{title}\n{}", all.join(", ")))
    };

    let mut actions = row![].spacing(8);
    if !campaign.linked && !campaign.link_url.is_empty() {
        let link = secondary_button(Icon::Link, t("gui/inventory/link_account"));
        actions = actions.push(link.on_press(Message::Open(campaign.link_url.clone())));
    }
    let game = &campaign.game.name;
    if app.settings.priority.contains(game) {
        actions = actions.push(secondary_button(Icon::Star, t("gui/inventory/prioritized")));
    } else {
        let add = |list| Message::AddGame(list, game.clone());
        actions = actions.push(
            secondary_button(Icon::Star, t("gui/inventory/prioritize"))
                .on_press(add(List::Priority)),
        );
        if !app.settings.exclude.contains(game) {
            actions = actions.push(icon_button(
                Icon::Ban,
                t("gui/settings/exclude"),
                Some(add(List::Exclude)),
            ));
        }
    }

    let heading = row![
        column![
            label(game.as_str(), 13, Tone::Accent).font(SEMIBOLD),
            title(campaign.name.as_str(), 17),
        ]
        .spacing(3)
        .width(Fill),
        actions.align_y(Vertical::Center),
    ];
    let info = row![labels, details(Icon::Clock, when), channels];
    let tiles = campaign.drops.iter().map(|drop| drop_tile(app, campaign, drop));
    let content = column![
        heading.spacing(12),
        info.spacing(16).align_y(Vertical::Center).wrap().vertical_spacing(8),
        space().height(2),
        row(tiles).spacing(10).wrap().vertical_spacing(10),
    ];
    let art = picture(app.images.get(&campaign.image_url), 96, 128);
    card(row![art, content.spacing(8).width(Fill)].spacing(18)).into()
}

fn drop_tile<'a>(
    app: &'a App,
    campaign: &'a Campaign,
    drop: &'a TimedDrop,
) -> Element<'a, Message> {
    let now = Utc::now();
    let minutes = drop.required_minutes.to_string();
    let (status, tone) = if drop.claimed {
        (label_of("gui/inventory/status/claimed"), Tone::Success)
    } else if campaign.can_claim(drop, now) {
        (label_of("gui/inventory/status/ready_to_claim"), Tone::Warning)
    } else if drop.current_minutes() > 0 {
        let percent = format!("{:.0}%", drop.progress() * 100.0);
        let values = [("percent", percent.as_str()), ("minutes", minutes.as_str())];
        (tf("gui/inventory/percent_progress", &values), Tone::Normal)
    } else if drop.required_minutes > 0 {
        (tf("gui/inventory/minutes_progress", &[("minutes", &minutes)]), Tone::Muted)
    } else {
        // these need a subscription
        (String::new(), Tone::Muted)
    };
    let bar = if drop.claimed { Tone::Success } else { Tone::Accent };
    let reward = drop.benefits.first().and_then(|benefit| app.images.get(&benefit.image_url));
    let mut content = column![
        line(text(drop.rewards_text()).size(13)),
        progress_bar(0.0..=1.0, drop.progress()).girth(5).style(theme::bar(bar)),
        label(status, 12, tone),
    ]
    .spacing(6)
    .width(Fill);
    let time = if now < drop.starts_at && drop.starts_at > campaign.starts_at {
        Some(tf("gui/inventory/starts", &[("time", &date(drop.starts_at))]))
    } else if drop.ends_at < campaign.ends_at && !drop.claimed {
        Some(tf("gui/inventory/ends", &[("time", &date(drop.ends_at))]))
    } else {
        None
    };
    if let Some(time) = time {
        content = content.push(label(time, 11, Tone::Muted));
    }
    let content = row![picture(reward, 48, 48), content].spacing(10).align_y(Vertical::Center);
    hint(container(content).padding(10).width(250).style(theme::inset), drop.rewards_text())
}
