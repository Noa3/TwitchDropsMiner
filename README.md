<div align="center">

<img src="assets/icon.png" width="96" alt="">

# Twitch Drops Miner

Earns timed Twitch drops for you, without streaming any video.

[**Download**](https://noa3.github.io/TwitchDropsMiner/) · [All releases](https://github.com/Noa3/TwitchDropsMiner/releases) · [Report a problem](https://github.com/Noa3/TwitchDropsMiner/issues)

<img src="docs/images/dashboard.png" width="800" alt="The main page, showing the progress of the current drop, a list of channels and a log">

</div>

This is an independent continuation of [Twitch Drops Miner by DevilXD](https://github.com/DevilXD/TwitchDropsMiner), rewritten in Rust with a new interface. It's a single file for each system, and doesn't need anything else to be installed.

> [!NOTE]
> Version 1.0 is a beta. Finding channels, watching them and receiving live updates work with the real Twitch. The login, progress and claiming have only been tested against an imitation of Twitch so far. Please [report](https://github.com/Noa3/TwitchDropsMiner/issues) anything that goes wrong.

## Install

| System | File | First start |
|---|---|---|
| Windows 10 or newer | `TwitchDropsMiner-windows-x64.exe` | Windows may warn about an unknown publisher: *More info*, then *Run anyway*. |
| macOS 11 or newer | `TwitchDropsMiner-macos.dmg` | Drag the application into *Applications*. If macOS refuses to open it, go to *System Settings → Privacy & Security* and choose *Open Anyway*. |
| Linux, x86-64 | `TwitchDropsMiner-linux-x64` | Make it executable: `chmod +x TwitchDropsMiner-linux-x64` |
| Linux, ARM64 | `TwitchDropsMiner-linux-arm64` | Make it executable: `chmod +x TwitchDropsMiner-linux-arm64` |

The warnings appear because the files aren't signed with a paid certificate. You can compare a download with `SHA256SUMS.txt`, or [build it yourself](#build). On Linux, glibc 2.35 or newer is required (Ubuntu 22.04, Debian 12, Fedora 36). With X11 instead of Wayland, it also needs `libxkbcommon-x11`, which most desktops already include.

## Use

1. Start the application and log in. The login happens on twitch.tv in your browser, the application never sees your password.
2. Link your Twitch account to your games on the [campaigns page](https://www.twitch.tv/drops/campaigns).
3. Add these games to the priority list in the settings. The game at the top is mined first.

That's all. It picks a channel, moves on to another one when the stream ends, claims finished drops, and continues with new campaigns as they appear. With a priority mode other than *Priority list only*, it also mines games that aren't on your list.

> [!WARNING]
> Don't watch other streams with the same account in the meantime. Twitch only counts one of them, which stops the progress of the drops.

### Coming from the Python version

Put the new file into the folder of the old version. Settings and login are taken over on the first start. On macOS, copy `settings.json` and `cookies.jar` from the old application (*Show Package Contents → Contents/MacOS*) to the folder below instead.

### Files

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\TwitchDropsMiner` |
| macOS | `~/Library/Application Support/TwitchDropsMiner` |
| Linux | `~/.local/share/TwitchDropsMiner` |

If `settings.json` already exists next to the executable, that folder is used instead, which makes it portable. `--data-dir` selects any other folder, and `--help` shows all options.

> [!CAUTION]
> `session.json` contains your login. Anyone who has this file can use your Twitch account, so never share it. *Help → Log out* makes it worthless.

## What it doesn't do

It's made for one person with one account on their own computer. Channel points, several accounts and running without a window on a server aren't supported.

This project isn't affiliated with Twitch. Use it at your own risk.

## Build

You need [Rust](https://rustup.rs/), and a C compiler for one of the libraries.

```sh
git clone https://github.com/Noa3/TwitchDropsMiner
cd TwitchDropsMiner
cargo test
cargo build --release
```

If something stops working, `cargo test -- --ignored --nocapture real_twitch` checks whether Twitch still answers as expected. It doesn't need an account.

Translations are in [`lang`](lang). Texts that are missing in a language are shown in English, so incomplete translations are welcome as well. The last Python version is available at [`3548b67`](https://github.com/Noa3/TwitchDropsMiner/tree/3548b67).

## Credits

[DevilXD](https://github.com/DevilXD) created the original application and figured out how all of this works. If you want to thank somebody, [buy them a coffee](https://www.buymeacoffee.com/DevilXD). The icons in the interface are from [Lucide](https://lucide.dev), and the font is [Inter](https://rsms.me/inter/).

<details>
<summary>Contributors and translators of the original</summary>

@kdcao1 - For skipping campaigns that can't be finished in time.  
@guihkx - For the CI script, CI maintenance, and everything related to Linux builds.  
@kWAYTV - For the implementation of the dark mode theme.  
@crocchetto - For the macOS port.  

@Bamboozul - For the entirety of the Arabic (العربية) translation.  
@Suz1e - For the entirety of the Chinese (简体中文) translation and revisions.  
@wwj010, @zhangminghao1989, @Self4215 - For the Chinese (简体中文) translation corrections and revisions.  
@Ricky103403 - For the entirety of the Traditional Chinese (繁體中文) translation.  
@LusTerCsI - For the Traditional Chinese (繁體中文) translation corrections and revisions.  
@nwvh - For the entirety of the Czech (Čeština) translation.  
@Kjerne - For the entirety of the Danish (Dansk) translation.  
@lmdpocus - For the entirety of the Dutch (Nederlandse) translation.  
@Rensoraa - For the Traditional Dutch (Nederlandse) translation corrections and revisions.  
@roobini-gamer - For the entirety of the French (Français) translation.  
@Calvineries - For the French (Français) translation revisions.  
@ThisIsCyreX - For the entirety of the German (Deutsch) translation.  
@Nagyhoho1234 - For the entirety of the Hungarian (Magyar) translation.  
@Eriza-Z - For the entirety of the Indonesian translation.  
@casungo - For the entirety of the Italian (Italiano) translation.  
@ShimadaNanaki - For the entirety of the Japanese (日本語) translation.  
@biroman -  For the entirety of the Norwegian (Norsk) translation.  
@Patriot99 - For the Polish (Polski) translation and revisions (co-authored with @DevilXD).  
@zarigata - For the entirety of the Portuguese (Português) translation.  
@Sergo1217 - For the entirety of the Russian (Русский) translation.  
@kilroy98, @flamesv - For the Russian (Русский) translation corrections and revisions.  
@Shofuu - For the entirety of the Spanish (Español) translation and revisions.  
@Forero-0 - For the Spanish (Español) translation revisions.  
@alikdb - For the entirety of the Turkish (Türkçe) translation.  
@DogancanYr, @Elderly-Emre, @Hweord - For the Turkish (Türkçe) translation corrections and revisions.  
@Nollasko - For the entirety of the Ukrainian (Українська) translation and revisions.  
@kilroy98 - For the Ukrainian (Українська) translation corrections and revisions.

</details>

Available under the [MIT License](LICENSE).
