#!/bin/sh
# collect.sh <folder with the program> <folder for the system>
# Collects what the program needs to run, and nothing else: the libraries it
# and the graphics drivers are linked to. Runs while the image is built.
set -eu
program="$1"
system="$2"
libraries=usr/lib/x86_64-linux-gnu
drivers="intel intel_hasvk radeon"

mkdir -p "$system/$libraries" "$system/usr/lib64" "$system/usr/share/vulkan/icd.d" \
    "$system/usr/share/libdrm" "$system/etc/ssl/certs" "$system/tmp" /data
ln -s usr/lib "$system/lib"
ln -s usr/lib64 "$system/lib64"
ln -s usr/bin "$system/bin"
chmod 1777 "$system/tmp"
chmod 700 /data

# llvmpipe isn't among them: it would only pretend to be a graphics card.
# The driver of NVIDIA comes from the host and needs the two for X11.
set -- "$program/usr/bin/yappr" "$program"/usr/lib/yappr/*.so* \
    "/$libraries/libvulkan.so.1" "/$libraries/libX11.so.6" "/$libraries/libXext.so.6"
for driver in $drivers; do
    set -- "$@" "/$libraries/libvulkan_$driver.so"
    cp "/usr/share/vulkan/icd.d/${driver}_icd"*.json "$system/usr/share/vulkan/icd.d/"
done

work="$(mktemp -d)"
for file in "$@"; do
    LC_ALL=C ldd "$file" >"$work/linked" 2>&1 || true
    if grep "not found" "$work/linked" >&2; then
        echo "collect.sh: $file can't run with these libraries" >&2
        exit 1
    fi
    echo "$file" >>"$work/all"
    # The kernel's own one has no path.
    sed -n 's|^[^/]*\(/[^ ]*\) (0x.*|\1|p' "$work/linked" >>"$work/all"
done
grep -v "^$program/" "$work/all" | sort -u >"$work/needed"

while read -r file; do
    case "$file" in
    /lib64/*) cp -L "$file" "$system/usr/lib64/" ;;
    *) cp -L "$file" "$system/$libraries/" ;;
    esac
    dpkg -S "$(readlink -f "$file")" >>"$work/owners"
done <"$work/needed"
cut -d: -f1 "$work/owners" | sort -u >"$work/packages"
# Their licences ask for it.
while read -r package; do
    install -D -m 644 "/usr/share/doc/$package/copyright" "$system/usr/share/doc/$package/copyright"
done <"$work/packages"

cp -L /usr/share/libdrm/amdgpu.ids "$system/usr/share/libdrm/"
cp -L /etc/ssl/certs/ca-certificates.crt "$system/etc/ssl/certs/"
install -D -m 644 /usr/share/doc/ca-certificates/copyright \
    "$system/usr/share/doc/ca-certificates/copyright"
echo "yappr:x:1000:1000:Yappr:/data:/usr/bin/yappr" >"$system/etc/passwd"
echo "yappr:x:1000:" >"$system/etc/group"
echo "hosts: files dns" >"$system/etc/nsswitch.conf"
