#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ -n "$(git status --porcelain)" ]]; then
  echo "error: commit or stash changes before releasing" >&2
  exit 1
fi

branch="$(git branch --show-current)"
if [[ "$branch" != "main" ]]; then
  git checkout main
  git merge --no-ff "$branch" -m "Merge ${branch}"
fi

version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/wu/Cargo.toml | head -1)"
channel="$(tr -d '[:space:]' < crates/wu/RELEASE_CHANNEL)"
target="aarch64-apple-darwin"
app_template="/Applications/Wu.app"

if [[ ! -d "$app_template" ]]; then
  echo "error: $app_template is missing, so the release bundle has no app shell" >&2
  exit 1
fi

unset CARGO_TARGET_DIR
export ZED_RELEASE_CHANNEL="$channel"
export ZED_BUNDLE=true

cargo --config .cargo/bundle-config.toml rustc --release --package wu --bin wu --target "$target" -- -C 'link-arg=-Wl,-unexported_symbol,__R*'

stage="$(mktemp -d /tmp/wu-release-XXXX)"
mkdir -p "$stage/dmg"
ditto "$app_template" "$stage/dmg/Wu.app"
cp "target/${target}/release/wu" "$stage/wu"
strip -x "$stage/wu"
cp "$stage/wu" "$stage/dmg/Wu.app/Contents/MacOS/wu"
chmod +x "$stage/dmg/Wu.app/Contents/MacOS/wu"
plutil -replace CFBundleShortVersionString -string "$version" "$stage/dmg/Wu.app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$(date +%Y%m%d.%H%M%S)" "$stage/dmg/Wu.app/Contents/Info.plist"
sed '/com.apple.developer.associated-domains/,+1d' crates/wu/resources/zed.entitlements > "$stage/entitlements.plist"
codesign --force --sign - --entitlements "$stage/entitlements.plist" "$stage/dmg/Wu.app/Contents/MacOS/wu"
codesign --force --sign - --entitlements "$stage/entitlements.plist" "$stage/dmg/Wu.app"
ln -s /Applications "$stage/dmg/Applications"
hdiutil create -volname Wu -srcfolder "$stage/dmg" -ov -format UDZO "$stage/Wu-aarch64.dmg"

git push origin main
if gh release view "v${version}" >/dev/null 2>&1; then
  gh release upload "v${version}" "$stage/Wu-aarch64.dmg" --clobber
else
  gh release create "v${version}" "$stage/Wu-aarch64.dmg" --target main --title "Wu ${version}" --notes "macOS release ${version}."
fi

echo "https://github.com/khoavd001/wu-but-more-tool/releases/tag/v${version}"
