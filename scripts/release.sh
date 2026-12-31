#!/bin/zsh
# Builds the app for other people's Macs: signed by Engine, notarized by Apple, and zipped in dist.
#
# Copy .env.example to .env first and fill in the App Store Connect key. Git leaves .env out. The Developer
# ID certificate is the one in this Mac's keychain. Run it on the version's tag, then publish with
#
#   gh release create v1.2.3 dist/Imbakassinn-1.2.3.zip
set -euo pipefail
cd "${0:A:h}/.."
[[ -f .env ]] && source ./.env
: "${ASC_KEY_PATH:?See .env.example}" "${ASC_KEY_ID:?See .env.example}" "${ASC_ISSUER_ID:?See .env.example}"
notary=(--key "${ASC_KEY_PATH/#\~/$HOME}" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[[ -z "$(git status --porcelain)" && "$(git describe --tags --exact-match 2>/dev/null)" == "v$version" ]] || {
  echo "Commit everything and tag it v$version first." >&2; exit 1; }

SIGN_IDENTITY="Developer ID Application: Engine ehf. (MY7DY8QYX5)" scripts/bundle.sh
app=dist/Imbakassinn.app
package=dist/Imbakassinn-$version.zip

ditto -c -k --sequesterRsrc --keepParent "$app" dist/notary.zip
xcrun notarytool submit dist/notary.zip "${notary[@]}" --wait --timeout 30m --output-format json > dist/notary.json || true
if [[ "$(plutil -extract status raw dist/notary.json 2>/dev/null)" != Accepted ]]; then
  cat dist/notary.json >&2
  xcrun notarytool log "$(plutil -extract id raw dist/notary.json)" "${notary[@]}" >&2 || true
  exit 1
fi
rm dist/notary.zip dist/notary.json
xcrun stapler staple -q "$app"
spctl --assess --type execute "$app"
rm -f "$package"
ditto -c -k --sequesterRsrc --keepParent "$app" "$package"
echo "$package"
