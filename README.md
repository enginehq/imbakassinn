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

## Where the data comes from

RÚV doesn't document these addresses, so they can change:

- `https://geo.spilari.ruv.is/channel/{ruv,ruv2}`: the live HLS stream for the viewer's country
- `https://muninn.ruv.is/files/json/{ruv,ruv2}/2026-12-31/`: the schedule for that day (`files/xml/` has it as XML)
- `https://www.ruv.is/gql/`: the video of a programme on demand
- `https://www.ruv.is/auth/`: signing in, and the viewer's own address for a video that needs it

Some programmes are only cleared for Iceland. Abroad, RÚV plays them to viewers signed in with Icelandic electronic ID. The app opens RÚV's own sign-in page for that, and the login stays in WebKit's storage.

## License

[MIT](LICENSE)
