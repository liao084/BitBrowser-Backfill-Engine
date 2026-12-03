#!/bin/sh
set -eu
cd "$(dirname "$0")"

target=x86_64-pc-windows-gnu
resource_dir=$(mktemp -d /tmp/launcher-gpui-resource.XXXXXX)
trap 'rm -f "$resource_dir/launcher.o"; rmdir "$resource_dir"' EXIT
printf '%s\n' '1 ICON "assets/launcher.ico"' |
    x86_64-w64-mingw32-windres --input-format=rc --output-format=coff \
        --input=- --output="$resource_dir/launcher.o"

# The preview compiles embedded HLSL at startup on Windows.
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
    cargo rustc --locked --target "$target" -- -C "link-arg=$resource_dir/launcher.o" -C strip=symbols

mkdir -p dist/windows
cp "${CARGO_TARGET_DIR:-target}/$target/debug/launcher-gpui.exe" 'dist/windows/Launcher GPUI.exe'
printf 'Built: %s/dist/windows/Launcher GPUI.exe\n' "$PWD"
