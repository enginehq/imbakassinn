# Imbakassinn

- `dist/Imbakassinn.app` must always be a ready-built app that matches the source. After any change to the
  code, `assets/`, `Cargo.toml` or `scripts/bundle.sh`, run `scripts/bundle.sh` before you finish.
  Never delete `dist/Imbakassinn.app` when clearing build output.
- The app may be playing on the TV. Don't quit a running copy without asking; the bundle script is
  safe to run beside it.
- The app icon is drawn by `scripts/icon.swift`. Run it after changing the design, then bundle.
- To release: raise the version in `Cargo.toml`, commit, tag it `v` and the version, and run
  `scripts/release.sh`. It signs with Engine's certificate and has Apple notarize the app.
