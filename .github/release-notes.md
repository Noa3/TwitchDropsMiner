This version fixes drops that were reported as claimed, although they weren't.

## Fixed

- **Finished drops were announced as claimed again after every start**, if the game needs a linked account. Twitch answers as if claiming had worked, but keeps the drop open. The log now tells you to link your account instead. The application keeps trying, so it claims the drop once the account is linked.
- With the option to mine games that Twitch shows as not linked, such a campaign is now skipped as intended, instead of being treated as claimed.

If you saw this message in an earlier version, open the inventory, search for the game, and link your account before the campaign ends.

## Update

Replace the old file with the new one. Your settings and your login stay.

| System | File |
|---|---|
| Windows 10 or newer | `TwitchDropsMiner-windows-x64.exe` |
| macOS 11 or newer, Apple and Intel | `TwitchDropsMiner-macos.dmg` |
| Linux x86-64, glibc 2.35 or newer | `TwitchDropsMiner-linux-x64` |
| Linux ARM64, glibc 2.35 or newer | `TwitchDropsMiner-linux-arm64` |

Windows and macOS show a warning at the first start, because the files aren't signed with a paid certificate. [How to start it anyway](https://github.com/Noa3/TwitchDropsMiner/blob/v1.0.0-beta.3/README.md#download)

## What was checked

- The answer that Twitch gives without a linked account, with an imitation of Twitch.
- Automated tests on Windows, macOS and Linux, and one start of every file on its system.

## What this release doesn't claim

- The fix hasn't been confirmed with a real account yet.
- Mining and claiming a real drop has only been confirmed on Linux, and the login window not at all.
- New texts are only available in English and German.
