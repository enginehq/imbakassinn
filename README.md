# Imbakassinn

A Mac and Windows app for RÚV, Iceland's public broadcaster: watch RÚV and RÚV 2 live, browse everything they have on demand, and on a Mac send it to a TV over AirPlay. The app itself is in Icelandic. Built with [Rune](https://github.com/anomalyco/rune).

Download it from [the releases](https://github.com/enginehq/imbakassinn/releases). It needs a Mac with Apple silicon and macOS 14 or newer, or a PC with Windows 11. This is an unofficial app, not made by RÚV.

## What it does

- **Live:** RÚV and RÚV 2, with a timeline that reaches two hours back. `BEINT` has a red dot while you watch live, and takes you back there when you press it.
- **Schedule:** the whole day, and any other day from the arrows or the calendar behind the day's name. Press a programme for its description, and to play it once RÚV has it on demand.
- **On demand:** the grid icon at the top left opens everything RÚV has, with a search and a page for each series. The next episode starts ten seconds after one ends unless you say no, and programmes continue from where you stopped.
- **Reminders:** press a programme that hasn't started. The system shows the reminder at the start, even when Imbakassinn is closed.
- **AirPlay, on a Mac:** press the button at the bottom right and pick the TV. The volume slider then controls the TV's own volume. Leave the app open while watching.
- **Window:** full screen, a picture that fills the window, and a mini player that stays above other windows.

The settings, in the icon beside the grid, turn these on and off: remembering the channel, sound and subtitles, continuing programmes, playing the next episode, and changing channel at a reminder. They are kept in `~/Library/Application Support/Imbakassinn/settings.json`, or `%LOCALAPPDATA%\Imbakassinn\settings.json` on Windows.

## Build it

```sh
scripts/bundle.sh         # builds dist/Imbakassinn.app
open dist/Imbakassinn.app
swift scripts/icon.swift  # redraws the app icon
scripts/app-windows.sh    # builds dist/Imbakassinn.exe for Windows, from a Mac; needs cargo-xwin
cargo test                # add `-- --include-ignored` to check RÚV's endpoints too
```

## Keys

On Windows, Ctrl takes the place of ⌘.

| Key | |
| --- | --- |
| Space | Play or pause |
| ← → | 15 seconds back or forward |
| ↑ ↓ | Volume |
| M | Mute |
| L | Live |
| N | Next episode |
| F | Full screen. Press the picture to hide the controls |
| W | The picture fills the window, without the schedule |
| P | Mini player, above other windows |
| ⌘F | Search |
| ⌘, | Settings |

## Where the data comes from

RÚV doesn't document these addresses, so they can change:

- `https://geo.spilari.ruv.is/channel/{ruv,ruv2}`: the live HLS stream for the viewer's country
- `https://muninn.ruv.is/files/json/{ruv,ruv2}/2026-12-31/`: the schedule for that day (`files/xml/` has it as XML)
- `https://www.ruv.is/gql/`: programmes on demand: the front page, search, series and their videos
- `https://www.ruv.is/auth/`: signing in, and the viewer's own address for a video that needs it

Some programmes are only cleared for Iceland. Abroad, RÚV plays them to viewers signed in with Icelandic electronic ID. The app opens RÚV's own sign-in page for that, and the login stays in the web view's own storage.

## License

[MIT](LICENSE)
