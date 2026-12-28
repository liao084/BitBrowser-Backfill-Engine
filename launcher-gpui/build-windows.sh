#!/bin/sh
set -eu
cd "$(dirname "$0")"

target=x86_64-pc-windows-gnu

# The preview compiles embedded HLSL at startup on Windows.
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
    cargo rustc --locked --target "$target" -- -C strip=symbols

mkdir -p dist/windows
cp "${CARGO_TARGET_DIR:-target}/$target/debug/launcher-gpui.exe" 'dist/windows/Launcher GPUI.exe'
printf 'Built: %s/dist/windows/Launcher GPUI.exe\n' "$PWD"
