//! Preferences. All changes are applied immediately.

use iced::alignment::Vertical;
use iced::widget::{Column, button, column, container, pick_list, row, text, text_input, toggler};
use iced::{Element, Fill, Padding};

use super::theme::{self, Tone};
use super::widgets::*;
use super::{App, Change, List, Message, Move, label_of};
use crate::i18n::{self, t};
use crate::planner::PriorityMode;

#[derive(Debug, Clone, PartialEq)]
struct ModeOption(PriorityMode);

impl std::fmt::Display for ModeOption {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let key = match self.0 {
            PriorityMode::PriorityOnly => "priority_only",
            PriorityMode::PriorityEndingSoonest => "priority_ending_soonest",
            PriorityMode::EndingSoonest => "ending_soonest",
            PriorityMode::LowAvailabilityFirst => "low_availability",
        };
        f.write_str(&t(&format!("gui/settings/priority_modes/{key}")))
    }
}

pub fn view(app: &App) -> Element<'_, Message> {
    let lists = row![games(app, List::Priority), games(app, List::Exclude)].spacing(16);
    let options = row![general(app), advanced(app)].spacing(16);
    let header = row![
        title(t("gui/tabs/settings"), 20).width(Fill),
        label(t("gui/settings/applied"), 13, Tone::Muted)
    ];
    scroll_page(column![header.align_y(Vertical::Center), lists, options].spacing(16))
}

fn switch<'a>(name: &str, value: bool, change: fn(bool) -> Change) -> Element<'a, Message> {
    let control = toggler(value)
        .on_toggle(move |value| Message::Change(change(value)))
        .size(20)
        .style(theme::switch);
    setting(label_of(name), control).into()
}

fn general(app: &App) -> Element<'_, Message> {
    let settings = &app.settings;
    let modes = [
        PriorityMode::PriorityOnly,
        PriorityMode::PriorityEndingSoonest,
        PriorityMode::EndingSoonest,
        PriorityMode::LowAvailabilityFirst,
    ];
    let mode = pick_list(
        modes.map(ModeOption),
        Some(ModeOption(settings.priority_mode)),
        |ModeOption(mode)| Message::Change(Change::PriorityMode(mode)),
    );
    let mode = mode.text_size(14).padding(8).width(Fill).style(theme::select);
    let language = pick_list(i18n::languages(), Some(settings.language.clone()), |language| {
        Message::Change(Change::Language(language))
    });
    let mut content = column![
        card_title(Icon::Settings, t("gui/settings/general/name")),
        column![text(label_of("gui/settings/general/priority_mode")).size(14), mode].spacing(8),
        setting(
            t("gui/settings/general/language"),
            language.text_size(14).padding(8).width(190).style(theme::select)
        ),
        switch("gui/settings/general/dark_mode", settings.dark_mode, Change::DarkMode),
        switch("gui/settings/general/autostart", app.autostart, Change::Autostart),
    ];
    if app.has_tray() {
        content = content.push(switch(
            "gui/settings/general/tray",
            settings.autostart_tray,
            Change::AutostartTray,
        ));
        content = content.push(switch(
            "gui/settings/general/close_to_tray",
            settings.close_to_tray,
            Change::CloseToTray,
        ));
    }
    let proxy = text_input(&t("gui/settings/general/proxy_hint"), &app.proxy)
        .on_input(Message::Proxy)
        .on_submit(Message::SubmitProxy)
        .padding(9)
        .size(14)
        .style(theme::input);
    let changed = app.proxy != settings.proxy;
    let confirm = icon_button(Icon::Check, t("gui/login/button"), Some(Message::SubmitProxy));
    let mut proxy = row![proxy].spacing(6).align_y(Vertical::Center);
    if changed && app.is_proxy_valid() {
        proxy = proxy.push(confirm);
    } else if changed {
        proxy = proxy.push(icon(Icon::Alert, 16, Tone::Danger));
    }
    content = content
        .push(switch(
            "gui/settings/general/tray_notifications",
            settings.tray_notifications,
            Change::Notifications,
        ))
        .push(switch(
            "gui/settings/general/campaign_notifications",
            settings.campaign_notifications,
            Change::CampaignNotifications,
        ))
        .push(switch(
            "gui/settings/general/check_updates",
            settings.check_updates,
            Change::CheckUpdates,
        ))
        .push(column![text(label_of("gui/settings/general/proxy")).size(14), proxy].spacing(8));
    card(content.spacing(16)).into()
}

fn advanced(app: &App) -> Element<'_, Message> {
    let settings = &app.settings;
    let quality =
        pick_list([1u8, 2, 3, 4, 5, 6], Some(settings.connection_quality.clamp(1, 6)), |quality| {
            Message::Change(Change::ConnectionQuality(quality))
        });
    let content = column![
        card_title(Icon::Alert, t("gui/settings/advanced/name")),
        label(t("gui/settings/advanced/warning_text"), 13, Tone::Warning),
        switch("gui/settings/advanced/mine_unlinked", settings.mine_unlinked, Change::MineUnlinked),
        switch(
            "gui/settings/advanced/enable_badges_emotes",
            settings.enable_badges_emotes,
            Change::Badges
        ),
        switch(
            "gui/settings/advanced/available_drops_check",
            settings.available_drops_check,
            Change::AvailableDrops
        ),
        setting(
            t("gui/settings/advanced/connection_quality"),
            quality.text_size(14).padding(8).width(70).style(theme::select)
        ),
    ];
    card(content.spacing(16)).into()
}

fn games(app: &App, list: List) -> Element<'_, Message> {
    let (symbol, key) = match list {
        List::Priority => (Icon::Star, "priority"),
        List::Exclude => (Icon::Ban, "exclude"),
    };
    let input = app.game_input(list);
    let add = (!input.trim().is_empty())
        .then(|| Message::AddGame(list, app.best_match(list).unwrap_or(input.trim().to_owned())));
    let entry = text_input(&t("gui/settings/game_name"), input)
        .on_input(move |value| Message::GameInput(list, value))
        .on_submit_maybe(add.clone())
        .padding(9)
        .size(14)
        .style(theme::input);
    let entry = row![entry, icon_button(Icon::Plus, t("gui/settings/game_name"), add)];
    let mut content = column![
        card_title(symbol, t(&format!("gui/settings/{key}"))),
        entry.spacing(6).align_y(Vertical::Center),
    ]
    .spacing(12);
    let suggestions = app.suggestions(list);
    if !suggestions.is_empty() {
        let chips = suggestions.into_iter().map(|name| {
            button(text(name.clone()).size(12))
                .padding(Padding::from([5, 11]))
                .style(theme::chip(false))
                .on_press(Message::AddGame(list, name))
                .into()
        });
        content = content.push(row(chips).spacing(6).wrap().vertical_spacing(6));
    }
    let names: Vec<&String> = match list {
        List::Priority => app.settings.priority.iter().collect(),
        List::Exclude => app.settings.exclude.iter().collect(),
    };
    if names.is_empty() {
        let text = label(t(&format!("gui/settings/{key}_empty")), 13, Tone::Muted);
        return card(content.push(container(text).center_x(Fill).padding(24))).into();
    }
    let last = names.len() - 1;
    let rows = names.into_iter().enumerate().map(|(index, name)| {
        let mut content = row![].spacing(2).align_y(Vertical::Center);
        if list == List::Priority {
            content = content.push(label(format!("{}", index + 1), 13, Tone::Muted).width(24));
        }
        content = content.push(line(text(name.as_str()).size(14)));
        if list == List::Priority {
            let step = |enabled: bool, to: Move| enabled.then_some(Message::MoveGame(index, to));
            content = content
                .push(icon_button(Icon::Top, String::new(), step(index > 0, Move::Top)))
                .push(icon_button(Icon::Up, String::new(), step(index > 0, Move::Up)))
                .push(icon_button(Icon::Down, String::new(), step(index < last, Move::Down)));
        }
        let remove = Message::RemoveGame(list, name.clone());
        content = content.push(icon_button(Icon::Close, String::new(), Some(remove)));
        container(content).padding(Padding::from([3, 10])).style(theme::inset).into()
    });
    card(content.push(Column::with_children(rows).spacing(6))).into()
}
