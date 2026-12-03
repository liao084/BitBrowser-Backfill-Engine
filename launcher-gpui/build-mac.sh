#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --locked
bundle="dist/Launcher GPUI.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "${CARGO_TARGET_DIR:-target}/debug/launcher-gpui" "$bundle/Contents/MacOS/"
cp Launcher.Info.plist "$bundle/Contents/Info.plist"
cp assets/launcher.icns "$bundle/Contents/Resources/"
codesign --force --sign - "$bundle"

for mode in dailyfill backfill; do
    for suffix in '' _by_week _by_month; do
        mkdir -p "dist/${mode}${suffix}/_release"
    done
    config="dist/$mode/_release/${mode}_launcher_config.json"
    if [ ! -e "$config" ]; then
        cp "../${mode}_launcher_config.example.json" "$config"
    fi
done
printf 'Built: %s/%s\n' "$PWD" "$bundle"
