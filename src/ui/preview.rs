//! Renders all pages with made-up data. This also creates the screenshots for the website:
//! TDM_SCREENSHOTS=folder cargo test -- --ignored screenshots

use std::path::Path;

use chrono::Duration;
use serde_json::json;
use tokio::sync::mpsc::unbounded_channel;

use super::*;
use crate::model::{Game, parse_id};

fn campaign(
    id: usize,
    game: &str,
    name: &str,
    linked: bool,
    (start, end): (i64, i64),
    drops: &[(&str, i64, i64)],
) -> Campaign {
    let now = Utc::now();
    let time = |hours: i64| (now + Duration::hours(hours)).to_rfc3339();
    let drops: Vec<_> = drops
        .iter()
        .enumerate()
        .map(|(index, (reward, required, watched))| {
            json!({
                "id": format!("{id}-{index}"), "name": reward, "startAt": time(start), "endAt": time(end),
                "requiredMinutesWatched": required, "preconditionDrops": null,
                "benefitEdges": [{"benefit": {"id": reward, "name": reward,
                    "distributionType": "DIRECT_ENTITLEMENT",
                    "imageAssetURL": format!("reward-{}", (id * 3 + index) % 8)}}],
                "self": {"dropInstanceID": null, "isClaimed": required == watched,
                         "currentMinutesWatched": watched},
            })
        })
        .collect();
    let channels = (id % 3 == 1).then(|| {
        ["NovaPlays", "PixelFox", "Quietstorm", "Lumen", "Ortega"]
            .iter()
            .enumerate()
            .map(|(id, name)| json!({"id": id, "name": name}))
            .collect::<Vec<_>>()
    });
    let data = json!({
        "id": id.to_string(), "name": name, "status": "ACTIVE",
        "game": {"id": id, "displayName": game, "boxArtURL": format!("art-{}", id % 8)},
        "self": {"isAccountConnected": linked}, "accountLinkURL": "https://example.com",
        "startAt": time(start), "endAt": time(end),
        "allow": {"channels": channels}, "timeBasedDrops": drops,
    });
    Campaign::from_json(&data, &HashMap::new(), false).unwrap()
}

/// A plain gradient instead of real artwork.
fn artwork(index: u32, width: u32, height: u32) -> image::Handle {
    let base = [
        [0x7b, 0x4d, 0xff],
        [0x1f, 0xa2, 0xff],
        [0xff, 0x7a, 0x59],
        [0x2b, 0xb6, 0x73],
        [0xf5, 0xb0, 0x41],
        [0xe8, 0x4a, 0x8a],
        [0x3a, 0x6e, 0xa5],
        [0x8e, 0x6b, 0x4f],
    ][index as usize % 8];
    let pixel = |x: u32, y: u32| {
        let light = 1.15 - 0.75 * (x + 2 * y) as f32 / (width + 2 * height) as f32;
        let [r, g, b] = base.map(|c: u8| (f32::from(c) * light).min(255.0) as u8);
        [r, g, b, 255]
    };
    let pixels =
        (0..height).flat_map(|y| (0..width).flat_map(move |x| pixel(x, y))).collect::<Vec<_>>();
    image::Handle::from_rgba(width, height, pixels)
}

fn channel(id: u64, name: &str, game: &str, viewers: Option<u64>, acl_based: bool) -> ChannelRow {
    let game = json!({"id": id % 2 + 1, "displayName": game});
    assert!(parse_id(&game["id"]).is_some());
    ChannelRow {
        id,
        name: name.into(),
        login: name.to_lowercase(),
        game: viewers.and_then(|_| Game::from_json(&game)),
        viewers,
        online: viewers.is_some(),
        pending: name == "Lumen",
        drops_enabled: true,
        acl_based,
    }
}

fn app(dir: &Path) -> App {
    let settings = Settings {
        priority: ["Starfall Tactics", "Iron Harbor", "Mossgarden"].map(String::from).to_vec(),
        exclude: BTreeSet::from(["Gridiron 27".to_owned()]),
        ..Settings::default()
    };
    let mut app = App::new(dir.to_owned(), settings, unbounded_channel().0);
    app.autostart = false;
    app.login = Login::LoggedIn(12345678);
    app.mood = Mood::Mining;
    app.sockets = (1, 14);
    app.campaigns = vec![
        campaign(
            1,
            "Starfall Tactics",
            "Season 4 Launch Party",
            true,
            (-20, 52),
            &[("Comet Banner", 60, 60), ("Navigator Skin", 120, 78), ("500 Star Shards", 240, 78)],
        ),
        campaign(
            2,
            "Iron Harbor",
            "Dockside Winter Drops",
            true,
            (-40, 90),
            &[("Frosted Hull Paint", 30, 0), ("Captain's Lantern", 90, 0)],
        ),
        campaign(
            3,
            "Mossgarden",
            "Creator Weekend: Seeds of Spring",
            false,
            (12, 80),
            &[
                ("Clover Wreath", 45, 0),
                ("Tiny Watering Can", 90, 0),
                ("Snail Companion", 180, 0),
                ("Golden Trowel", 300, 0),
            ],
        ),
        campaign(4, "Gridiron 27", "Kickoff Rewards", true, (-10, 30), &[("Team Pack", 60, 0)]),
    ];
    app.progress = Some(("1".into(), "1-1".into()));
    app.channels = vec![
        channel(1, "NovaPlays", "Starfall Tactics", Some(18423), true),
        channel(2, "PixelFox", "Starfall Tactics", Some(5210), true),
        channel(3, "Quietstorm", "Starfall Tactics", Some(947), true),
        channel(4, "Lumen", "", None, true),
        channel(5, "Ortega", "", None, true),
        channel(6, "HarborMaster", "Iron Harbor", Some(2304), false),
        channel(7, "saltydeckhand", "Iron Harbor", Some(311), false),
        channel(8, "原神チャンネル", "Iron Harbor", Some(58), false),
    ];
    app.watching = Some(1);
    app.status = tf("status/watching", &[("channel", "NovaPlays")]);
    for (time, line) in [
        ("18:02:11", "Watching: NovaPlays"),
        ("18:41:37", "Claimed drop: Starfall Tactics Comet Banner (1/3)"),
        ("19:20:04", "PixelFox goes ONLINE"),
    ] {
        app.log.push_back((time.into(), line.into()));
    }
    for index in 0..8 {
        app.images.insert(format!("art-{index}"), artwork(index, 216, 288));
        app.images.insert(format!("reward-{index}"), artwork(index + 3, 224, 224));
    }
    app
}

fn render(app: &App, size: (f32, f32), path: &Path) {
    let settings = iced::Settings {
        fonts: vec![
            include_bytes!("../../assets/fonts/Inter-Regular.ttf").into(),
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf").into(),
        ],
        default_font: theme::REGULAR,
        ..iced::Settings::default()
    };
    let mut ui = iced_test::Simulator::with_size(settings, size, app.content());
    let snapshot = ui.snapshot(&theme::theme(app.settings.dark_mode)).unwrap();
    assert!(snapshot.matches_image(path).unwrap());
}

#[test]
#[ignore]
fn screenshots() {
    let folder = PathBuf::from(std::env::var("TDM_SCREENSHOTS").expect("folder is required"));
    std::fs::create_dir_all(&folder).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    for dark in [true, false] {
        app.settings.dark_mode = dark;
        let mode = if dark { "dark" } else { "light" };
        for page in [Page::Dashboard, Page::Drops, Page::Settings, Page::Help] {
            app.page = page;
            let name = format!("{page:?}-{mode}").to_lowercase();
            render(&app, (1120.0, 760.0), &folder.join(&name));
            render(&app, (MIN_SIZE.width, MIN_SIZE.height), &folder.join(format!("{name}-small")));
        }
    }
    app.settings.dark_mode = true;
    for language in ["Deutsch", "العربية"] {
        i18n::set_language(language);
        for page in [Page::Dashboard, Page::Drops, Page::Settings] {
            app.page = page;
            let name = format!("{page:?}-{language}").to_lowercase();
            render(&app, (MIN_SIZE.width, MIN_SIZE.height), &folder.join(name));
        }
    }
    i18n::set_language("English");
    app.page = Page::Dashboard;
    app.progress = None;
    app.channels.clear();
    app.settings.priority.clear();
    (app.mood, app.status) = (Mood::Idle, t("gui/status/idle"));
    render(&app, (1120.0, 760.0), &folder.join("empty"));
    app.status = t("gui/login/required");
    for login in [Login::Required, Login::InBrowser, Login::NeedsAddress] {
        app.login = login;
        render(&app, (1120.0, 760.0), &folder.join(format!("login-{login:?}").to_lowercase()));
    }
}
