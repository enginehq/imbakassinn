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

## Where the data comes from

RÚV doesn't document these addresses, so they can change:

- `https://geo.spilari.ruv.is/channel/{ruv,ruv2}`: the live HLS stream for the viewer's country
- `https://muninn.ruv.is/files/json/{ruv,ruv2}/`: today's schedule (`files/xml/` has it as XML)

Some programmes are only cleared for Iceland. The app labels them and plays whatever RÚV serves.

## License

[MIT](LICENSE)
