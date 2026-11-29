#!/bin/sh
# Makes a release: spot and the ⌥Space launcher built, signed with the Developer ID, notarized,
# zipped together for the Homebrew cask, published on GitHub, and the cask pointed at it.
#
# First: bump the version in Cargo.toml, commit, and tag it with the release notes:
#   git tag -a v2.3.1 --cleanup=verbatim -F notes.md
# Then ./release.sh. It pushes master and the tag, so the release is public when it's done.
#
#   SPOT_SIGN_ID      the signing identity (Developer ID Application: …)
#   SPOT_NOTARY       notarytool's keychain profile (xcrun notarytool store-credentials)
#   SPOT_TAP_DIR      a clone of boopdotpng/homebrew-spot (cloned there if missing)
set -eu
root="$(cd "$(dirname "$0")" && pwd)"
cd "$root"
identity="${SPOT_SIGN_ID:-Developer ID Application: Anuraag Warudkar (7AMV998SSP)}"
profile="${SPOT_NOTARY:-spot-notary}"
tap="${SPOT_TAP_DIR:-$root/../homebrew-spot}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)"
tag="v$version"

# ---------- checks, before minutes of building ----------
[ -z "$(git status --porcelain)" ] || { echo "release: commit everything first" >&2; exit 1; }
[ "$(git cat-file -t "$tag" 2>/dev/null)" = tag ] || { echo "release: tag $tag with its notes first: git tag -a $tag --cleanup=verbatim -F notes.md" >&2; exit 1; }
[ "$(git rev-parse "$tag^{commit}")" = "$(git rev-parse HEAD)" ] || { echo "release: $tag isn't on HEAD" >&2; exit 1; }
security find-identity -v -p codesigning | grep -qF "$identity" || { echo "release: no signing identity '$identity'" >&2; exit 1; }
xcrun notarytool history --keychain-profile "$profile" >/dev/null || { echo "release: no notarytool profile '$profile'" >&2; exit 1; }

# ---------- build and sign ----------
cargo test --locked
# the fully optimized build: a few minutes, only ever for a release
cargo build --profile dist --locked
out="$root/target/release-$version"
rm -rf "$out"
mkdir -p "$out/bundle"
cp target/dist/spot "$out/bundle/spot"
codesign --force --options runtime --timestamp -s "$identity" "$out/bundle/spot"
"$root/mac/build-launcher.sh" "$out/bundle/Spot Launcher.app" "$identity"

# ---------- notarize ----------
# Apple checks the zip's contents; the app gets the ticket stapled (a bare binary can't hold one:
# macOS looks its notarization up online the first time it runs)
ditto -c -k "$out/bundle" "$out/notarize.zip"
xcrun notarytool submit "$out/notarize.zip" --keychain-profile "$profile" --wait --output-format plist > "$out/notary.plist"
status="$(/usr/libexec/PlistBuddy -c 'Print :status' "$out/notary.plist")"
id="$(/usr/libexec/PlistBuddy -c 'Print :id' "$out/notary.plist")"
if [ "$status" != Accepted ]; then
  echo "release: notarization $status" >&2
  xcrun notarytool log "$id" --keychain-profile "$profile" >&2
  exit 1
fi
xcrun stapler staple "$out/bundle/Spot Launcher.app"
spctl --assess --type execute "$out/bundle/Spot Launcher.app"

# ---------- package ----------
# spot-X.zip: both, for the cask. Spot-Launcher.zip: the launcher alone, for install.sh users.
# (without --keepParent: the folder's contents, spot and the app, at the zip's top)
ditto -c -k --sequesterRsrc "$out/bundle" "$out/spot-$version.zip"
ditto -c -k --sequesterRsrc --keepParent "$out/bundle/Spot Launcher.app" "$out/Spot-Launcher.zip"
(cd "$out" && shasum -a 256 "spot-$version.zip" > "spot-$version.zip.sha256" && shasum -a 256 Spot-Launcher.zip > Spot-Launcher.zip.sha256)
sha="$(cut -d' ' -f1 "$out/spot-$version.zip.sha256")"

# ---------- publish ----------
git push origin master "$tag"
gh release create "$tag" "$out/spot-$version.zip" "$out/spot-$version.zip.sha256" "$out/Spot-Launcher.zip" "$out/Spot-Launcher.zip.sha256" \
  --title "spot $tag" --notes-from-tag

[ -d "$tap/.git" ] || git clone git@github.com:boopdotpng/homebrew-spot.git "$tap"
git -C "$tap" pull --ff-only
sed -i '' -e "s/^  version \".*\"/  version \"$version\"/" -e "s/^  sha256 \".*\"/  sha256 \"$sha\"/" "$tap/Casks/spot.rb"
git -C "$tap" commit -qam "spot $version"
git -C "$tap" push
echo "released spot $version: brew upgrade --cask spot"
