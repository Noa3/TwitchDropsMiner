# Twitch Drops Miner

Collects Twitch drops for your games in the background, without streaming any video. One file for Windows, macOS and Linux.

![The main page with the progress of the current drop, a list of channels and a log](docs/images/dashboard.png)

**[Download](https://noa3.github.io/TwitchDropsMiner/)** · [All versions](https://github.com/Noa3/TwitchDropsMiner/releases) · [Report a problem](https://github.com/Noa3/TwitchDropsMiner/issues)

## How to use it

1. Download the file for your system and start it.
2. Log in. This happens on twitch.tv, the application never sees your password.
3. Link your games on the [Twitch campaigns page](https://www.twitch.tv/drops/campaigns).
4. Add the games to the priority list in the settings.

The rest is automatic: it finds a channel, switches when the stream ends, and claims your drops.

Click *Minimize to Tray* to hide the window. It keeps working, and a click on the tray icon opens the window again. If you can't find the icon, just start the application once more.

> [!IMPORTANT]
> Don't watch other streams with the same account in the meantime. Twitch only counts one stream at a time.

## Download

| System | File | First start |
|---|---|---|
| Windows 10 or newer | `TwitchDropsMiner-windows-x64.exe` | If Windows shows a warning: *More info → Run anyway* |
| macOS 11 or newer | `TwitchDropsMiner-macos.dmg` | If macOS refuses: *System Settings → Privacy & Security → Open Anyway* |
| Linux (x86-64) | `TwitchDropsMiner-linux-x64` | `chmod +x TwitchDropsMiner-linux-x64` |
| Linux (ARM64) | `TwitchDropsMiner-linux-arm64` | `chmod +x TwitchDropsMiner-linux-arm64` |

The warnings appear because the files aren't signed with a paid certificate.

This is a beta. It has claimed a real drop on Linux. On Windows and macOS, it starts, but hasn't been tested with a real account yet.

## Questions

**I used the Python version. Do I have to start over?**
No. Put the new file into the folder of the old version, and it takes over your settings and your login. On macOS, copy `settings.json` and `cookies.jar` to `~/Library/Application Support/TwitchDropsMiner`.

**My game is linked, but Twitch says it isn't.**
Add it to the priority list and turn on *Mine games on the priority list, even if Twitch shows them as not linked* in the advanced settings.

**Where are my files?**
*Help → Open the data folder*. Never share `session.json`, it contains your login.

**Can it run on a server?**
Yes, with `--headless`. It asks for the login in the terminal, or uses the `session.json` and `settings.json` of another computer. `--data-dir <folder>` selects where the files are.

**Is it safe for my account?**
There's no guarantee. This project isn't affiliated with Twitch, so use it at your own risk.

## Build it yourself

You need [Rust](https://rustup.rs/) and a C compiler.

```sh
git clone https://github.com/Noa3/TwitchDropsMiner
cd TwitchDropsMiner
cargo build --release
```

`cargo test` runs the tests. Translations are in [`lang`](lang), missing texts are shown in English.

## Credits

This is an independent continuation of [Twitch Drops Miner by DevilXD](https://github.com/DevilXD/TwitchDropsMiner), rewritten in Rust. If you want to say thanks, [buy the original author a coffee](https://www.buymeacoffee.com/DevilXD). Icons by [Lucide](https://lucide.dev), font [Inter](https://rsms.me/inter/).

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

[MIT License](LICENSE)
