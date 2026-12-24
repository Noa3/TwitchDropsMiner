This version fixes minimizing on Linux, and adds the most requested features from the original project.

## Fixed

- **A minimized window didn't open again** when clicking on the tray icon. This affected Linux with Wayland.
- On desktops without tray icons, such as GNOME without an extension, a hidden window couldn't be opened anymore. It's minimized instead now.
- Starting the application a second time only showed a message. Now it opens the window that's already there.
- **The filters in the inventory often didn't seem to do anything.** New campaigns were added at the end of a long list, or were still hidden by another filter. Now each button shows its own group of campaigns, together with their number. They also work while searching.
- A page opens at the top now, instead of the position of the previous page.

## New

- **Games that Twitch wrongly shows as not linked** can be mined, if they're on your priority list. Turn it on in the advanced settings. If a game really needs the link, its campaign is skipped after the first failed claim. (DevilXD/TwitchDropsMiner#814)
- **Notifications about new campaigns** for your games. (DevilXD/TwitchDropsMiner#767)
- **New priority mode:** only the games on your list, but the campaign that ends first comes first. (DevilXD/TwitchDropsMiner#813)
- **Runs without a window** with `--headless`, for example on a server. (DevilXD/TwitchDropsMiner#17)
- **Tells you about new versions.** Nothing is downloaded or installed on its own. (DevilXD/TwitchDropsMiner#127)
- Closing the window can hide it in the tray instead of quitting. This is off by default.

## Update

Replace the old file with the new one. Your settings and your login stay.

| System | File |
|---|---|
| Windows 10 or newer | `TwitchDropsMiner-windows-x64.exe` |
| macOS 11 or newer, Apple and Intel | `TwitchDropsMiner-macos.dmg` |
| Linux x86-64, glibc 2.35 or newer | `TwitchDropsMiner-linux-x64` |
| Linux ARM64, glibc 2.35 or newer | `TwitchDropsMiner-linux-arm64` |

Windows and macOS show a warning at the first start, because the files aren't signed with a paid certificate. [How to start it anyway](https://github.com/Noa3/TwitchDropsMiner/blob/v1.0.0-beta.2/README.md#download)

## What was checked

- Minimizing, hiding, opening and starting twice in a KDE session, on Wayland and on X11. While hidden, it kept mining and claimed a drop from an imitation of Twitch.
- Minimizing, hiding and opening the window again on Windows, by starting the application a second time.
- All filters of the inventory with real mouse clicks and more than 160 made-up campaigns.
- Automated tests on Windows, macOS and Linux, and one start of every file on its system.

## What this release doesn't claim

- The new features haven't been used much with a real account yet. Mining and claiming a real drop has only been confirmed on Linux.
- **Known problem:** some drops are reported as claimed again after every start, because Twitch still lists them as unclaimed. If you see this, check your [inventory on Twitch](https://www.twitch.tv/drops/inventory) and claim them there.
- The login window hasn't been confirmed with a real account.
- Windows and macOS haven't mined any drops with a real account.
- New texts are only available in English and German.
