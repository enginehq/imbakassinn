# Imbakassinn

Watch RÚV and RÚV 2 live on a TV over AirPlay. A macOS app built with [Rune](https://github.com/anomalyco/rune).

Download it from [the releases](https://github.com/enginehq/imbakassinn/releases). It needs a Mac with Apple silicon and macOS 14 or newer. This is an unofficial app, not made by RÚV.

```sh
scripts/bundle.sh      # builds dist/Imbakassinn.app
open dist/Imbakassinn.app
swift scripts/icon.swift  # redraws the app icon
cargo test             # add `-- --include-ignored` to check RÚV's endpoints too
```

Press the AirPlay button at the bottom right and pick the TV. Leave the app open while watching.

The timeline reaches two hours back. `BEINT` has a red dot while you watch live, and takes you back there when you press it.

The schedule shows the whole day. The arrows above it change the day, the day's name opens a calendar, and pressing a programme shows its description and a button to play it, once RÚV has it on demand.

The grid icon at the top left opens everything RÚV has on demand, with a search. When an episode ends, the next one starts after ten seconds unless you say no. Programmes continue from where you stopped.

Press a programme that hasn't started to get a reminder. macOS shows it at the start, even when Imbakassinn is closed.

The settings, in the icon beside it, turn these on and off: remembering the channel, sound and subtitles, continuing programmes, playing the next episode, and changing channel at a reminder. They are kept in `~/Library/Application Support/Imbakassinn/settings.json`.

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

Some programmes are only cleared for Iceland. Abroad, RÚV plays them to viewers signed in with Icelandic electronic ID. The app opens RÚV's own sign-in page for that, and the login stays in WebKit's storage.

## License

[MIT](LICENSE)
