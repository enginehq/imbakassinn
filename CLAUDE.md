# Imbakassinn

- `dist/Imbakassinn.app` must always be a ready-built app that matches the source. After any change to the
  code, `assets/`, `Cargo.toml` or `scripts/bundle.sh`, run `scripts/bundle.sh` before you finish.
  Never delete `dist/Imbakassinn.app` when clearing build output.
- `scripts/app-windows.sh` builds the Windows app, `dist/Imbakassinn.exe`, from the Mac. What only one
  system has is in `src/mac` and `src/windows`, with the same functions in both, and the rest is shared.
  After a change to shared or Windows code, build both. Only a release is signed.
- On Windows the picture is a layer under Rune's (`El::native_view_under`). Rune has such layers only
  with a DirectX 12 card, so `main` starts it another way without one. Parallels is without one.
- Windows shows nothing of the window while Rune's canvas changes to another size. So on the way to and
  from full screen and the mini player, `src/windows/curtain.rs` lies over it with the live picture,
  which moves to its new place meanwhile.
- The app may be playing on the TV. Don't quit a running copy without asking; the bundle script is
  safe to run beside it.
- The app icon is drawn by `scripts/icon.swift`, for both systems. Run it after changing the design, then bundle.
- To release: raise the version in `Cargo.toml`, commit, tag it `v` and the version, and run
  `scripts/release.sh` and `scripts/release-windows.sh`. They sign with Engine's certificates, and Apple
  notarizes the Mac app. For Windows the owner has to sign in to SimplySign Desktop first. One GitHub
  release holds both files.
- `site` is the website, https://imbakassinn.app: static files in `site/public`, in Icelandic, on the
  Engine Apps account at Cloudflare. Keep it true in the same change as the app: when a feature is
  added, changed or removed, or the app needs another macOS, Mac or Windows, change the text in
  `site/public/index.html`. When the window looks different, run `scripts/site-picture.sh`. When the
  icon changes, redraw `card.svg`, `icon.svg`, `icon.png` and `og.png` there. Show nothing RÚV has made.
- The website finds the newest version by itself, in `site/public/newest.js`: GitHub's latest release,
  and in it the files `Imbakassinn-<version>.zip` for a Mac and `Imbakassinn-<version>.exe` for Windows.
  Keep those names.
- After a release, or a change to the site, publish it with `cd site && wrangler deploy`, when asked to
  push. `wrangler dev` there shows it on this Mac first.

## Icelandic wording

For the app and the website. Write what an Icelander would say, not English in Icelandic words. Speak to
the viewer and tell them what to do ("Haltu áfram", "Sendu yfir"), rather than describe what the app
does. Leave out what is obvious. On the website each feature is a heading and exactly two short lines.

| Not | But | Why |
| --- | --- | --- |
| Forritið man hvar þú varst. | Haltu áfram þar sem þú hættir. | About the viewer, not the app |
| Þú heldur áfram þar sem þú hættir. | Haltu áfram þar sem þú hættir. | Say it to them, don't describe them |
| Þaðan sendirðu myndina í sjónvarpið með AirPlay. | Sendu yfir í tæki sem styðja AirPlay. | Nobody "sends the picture" |
| Með AirPlay geturðu horft í sjónvarpinu. | Forritið styður AirPlay. | Nobody says "horfa í sjónvarpinu" |
| Þú hækkar og lækkar í forritinu. | (nothing) | Obvious |
| Útgáfa 0.5.3, ókeypis. | Útgáfa 0.5.3. | Obvious beside a download button |
| Dagskrá næst ekki | Ekki er hægt að sækja dagskrána | A whole sentence, clear about what failed |
| Hleð… | Augnablik… | What people say |
| eftir 21 sekúndur | eftir 21 sekúndu | Singular after 1, 21, 31, but not 11 |

Wording the owner has approved stays as it is. When unsure, show two or three choices and ask.
