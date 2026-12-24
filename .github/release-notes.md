This is the first release of the continuation of Twitch Drops Miner by DevilXD. It has been rewritten in Rust, has a new interface, and is a single file for each system.

**It's a beta.** It mined and claimed its first drop with a real account on Linux, but there's no experience with longer use and other systems yet. If you rely on your drops, keep the Python version around and please [report](https://github.com/Noa3/TwitchDropsMiner/issues) what goes wrong.

## What you get

- One file per system that doesn't need anything else to be installed.
- A new interface with a dark and a light design. Changes in the settings are applied immediately, there's no need to reload anymore.
- Search and filters for campaigns, and buttons to link an account or prioritize a game right where you see it.

## Fixed, compared to the Python version

- A long list of campaigns crashed the application on Linux (`BadAlloc`, DevilXD/TwitchDropsMiner#1237, DevilXD/TwitchDropsMiner#1241).
- Login didn't work if no supported browser was found. Any browser can be used now (DevilXD/TwitchDropsMiner#1221).
- Damaged settings prevented the start. Everything that's still readable is kept now (DevilXD/TwitchDropsMiner#1042).
- Autostart stopped working after moving the application to a different folder. The entry is updated at the next start now.
- Campaigns that can't be finished in time took precedence over others that can.

## Install

| System | File |
|---|---|
| Windows 10 or newer | `TwitchDropsMiner-windows-x64.exe` |
| macOS 11 or newer, Apple and Intel | `TwitchDropsMiner-macos.dmg` |
| Linux x86-64, glibc 2.35 or newer | `TwitchDropsMiner-linux-x64` |
| Linux ARM64, glibc 2.35 or newer | `TwitchDropsMiner-linux-arm64` |

The files aren't signed with a paid certificate, so Windows and macOS show a warning at the first start. [How to start it anyway](https://github.com/Noa3/TwitchDropsMiner/blob/v1.0.0-beta.1/README.md#install)

To keep your settings and your login, put the file into the folder of the Python version. [macOS works differently](https://github.com/Noa3/TwitchDropsMiner/blob/v1.0.0-beta.1/README.md#coming-from-the-python-version).

## What was checked

- Automated tests on Windows, macOS and Linux. They cover a whole run from login to claimed drops, against an imitation of Twitch.
- About 25 minutes with a real account on Linux: settings and login were taken over from the Python version, 173 campaigns were loaded, and a drop was mined and claimed.
- Every file was started once on its system, up to the point where the login is required.

## What this release doesn't claim

- The new login window hasn't been confirmed with a real account yet, only the login that was taken over from the Python version.
- Windows and macOS haven't mined any drops with a real account yet.
- Texts that are new in this version are only available in English and German. Other languages show them in English.
