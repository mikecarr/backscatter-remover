#!/bin/sh
# Builds Backscatter.app. Usage: mac/make-app.sh [PORT] [OUTPUT.app]
set -eu
cd "$(dirname "$0")/.."
port=${1:-7980}
app=${2:-Backscatter.app}
case $port in *[!0-9]* | '') echo "the port is a number" >&2; exit 2 ;; esac
if [ -e "$app" ] && [ ! -f "$app/Contents/Resources/backscatter" ]; then
  echo "$app exists and isn't this app: move it away first" >&2
  exit 1
fi
cargo build --release
script=$(mktemp -t backscatter)
trap 'rm -f "$script"' EXIT
sed "s/@PORT@/$port/" mac/Backscatter.applescript >"$script"
osacompile -o "$app" "$script"
cp -f target/release/backscatter "$app/Contents/Resources/backscatter"
plist="$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string "local.lightcraft-backscatter.$port" "$plist"
plutil -replace CFBundleName -string Backscatter "$plist"
# (signed for this Mac only: the files above were added after osacompile signed it)
codesign --force --sign - "$app/Contents/Resources/backscatter"
codesign --force --sign - "$app"
echo "Made $(cd "$(dirname "$app")" && pwd)/$(basename "$app")"
