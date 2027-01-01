#!/bin/sh
# Builds the Windows app for other people's PCs, signed by Engine: dist/Imbakassinn-<version>.exe.
#
# The key never leaves Certum: sign in to SimplySign Desktop first, with the code from your phone. It
# needs `brew install osslsigncode libp11`, and what scripts/app-windows.sh needs. Run it on the
# version's tag. assets/windows-certificate.pem is what everybody sees in the signed program. The time
# is signed along, so it stays good after the certificate runs out.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -z "$(git status --porcelain)" ] && [ "$(git describe --tags --exact-match 2>/dev/null)" = "v$version" ] || {
  echo "Commit everything and tag it v$version first." >&2; exit 1; }
module=/usr/local/lib/libSimplySignPKCS.dylib
provider=$(brew --prefix libp11)/lib/ossl-modules/pkcs11prov.dylib
for file in "$module" "$provider"; do
  [ -f "$file" ] || { echo "Missing $file." >&2; exit 1; }
done

scripts/app-windows.sh
work=$(mktemp -d); trap 'rm -rf "${work:?}"' EXIT
osslsigncode sign -provider "$provider" -pkcs11module "$module" -key 'pkcs11:type=private' \
  -certs assets/windows-certificate.pem -h sha256 -n Imbakassinn -i https://imbakassinn.app \
  -ts http://time.certum.pl -in dist/Imbakassinn.exe -out "$work/signed.exe" > "$work/said" 2>&1 || {
  cat "$work/said" >&2; echo "Not signed. Is SimplySign Desktop signed in?" >&2; exit 1; }

ours=$(openssl x509 -in assets/windows-certificate.pem -noout -serial | cut -d= -f2)
osslsigncode verify -CAfile /etc/ssl/cert.pem -TSA-CAfile /etc/ssl/cert.pem -in "$work/signed.exe" > "$work/said" 2>&1 &&
  grep -qi "serial *: *$ours" "$work/said" && grep -q "Timestamp time" "$work/said" || {
  tail -20 "$work/said" >&2; echo "It isn't signed as it should be." >&2; exit 1; }
cp "$work/signed.exe" dist/Imbakassinn.exe
cp "$work/signed.exe" "dist/Imbakassinn-$version.exe"
echo "dist/Imbakassinn-$version.exe"
