#!/bin/sh
# scripts/stage.sh <folder for the program> <folder for its libraries>
# Copies the finished release build. The libraries are what `ldd` can't know:
# one engine module for each kind of processor, and one for Vulkan.
# YAPPR_PROFILE=debug takes the debug build, to try what comes after this.
set -eu
cd "$(dirname "$0")/.."

program="$1"
libraries="$2"
target="${CARGO_TARGET_DIR:-target}/${YAPPR_PROFILE:-release}"
# The newest one belongs to the build that just ended.
native="$(find "$target/build" -name native-libs -exec ls -t {} + | head -n 1)"
[ -n "$native" ] || {
    echo "stage.sh: build first" >&2
    exit 1
}

mkdir -p "$program" "$libraries"
install -m 755 "$target/yappr" "$program/yappr"
sort -u "$native" | while read -r folder; do
    for library in "$folder"/*.so*; do
        [ -e "$library" ] || continue
        cp -P "$library" "$libraries/"
    done
done
find "$libraries" -type f -exec strip --strip-unneeded {} +
