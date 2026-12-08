#!/usr/bin/env bash
# Build GPUI on Debian/Ubuntu without sudo: download the -dev packages (headers and
# pkg-config files) and unpack them into target/sysroot. The runtime libraries must
# already be installed, as they are on any desktop install.
#
#   scripts/linux-gpui-sysroot.sh && cargo build --workspace
#
# .cargo/config.toml points pkg-config at the sysroot, so cargo finds it without any
# environment setup; target/sysroot/env.sh is there for other tools.
#
# With sudo, prefer installing the packages listed in docs/development.md instead.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)/target/sysroot"
lib="$root/usr/lib/x86_64-linux-gnu"
pkgs=(libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev
      libx11-xcb-dev libvulkan-dev libzstd-dev libxcb1-dev libxcb-xkb-dev libx11-dev libpng-dev
      zlib1g-dev libbrotli-dev libbz2-dev libexpat1-dev libxau-dev libxdmcp-dev x11proto-dev
      libffi-dev libpthread-stubs0-dev)

need=()
for p in "${pkgs[@]}"; do dpkg -s "$p" >/dev/null 2>&1 || need+=("$p"); done
mkdir -p "$root/debs"
if ((${#need[@]})); then
  (cd "$root/debs" && apt-get download "${need[@]}")
  for deb in "$root"/debs/*.deb; do dpkg-deb -x "$deb" "$root"; done
fi

# Point the .pc files at the sysroot, and the dev .so links at the system's runtime libs.
for pc in "$lib"/pkgconfig/*.pc "$root"/usr/share/pkgconfig/*.pc; do
  [ -f "$pc" ] && sed -i "s#^prefix=/usr\$#prefix=$root/usr#; s#=/usr/include#=$root/usr/include#g; s#=/usr/lib#=$root/usr/lib#g" "$pc"
done
# One pkg-config directory (.cargo/config.toml can point at only one): link the
# arch-independent .pc files next to the others.
if [ -d "$root/usr/share/pkgconfig" ]; then
  mkdir -p "$lib/pkgconfig"
  for pc in "$root"/usr/share/pkgconfig/*.pc; do
    [ -f "$pc" ] && ln -sf "$pc" "$lib/pkgconfig/$(basename "$pc")"
  done
fi
if [ -d "$lib" ]; then
  for so in "$lib"/*.so; do
    if [ -L "$so" ] && [ ! -e "$so" ]; then
      target="$(basename "$(readlink "$so")")"
      [ -e "/usr/lib/x86_64-linux-gnu/$target" ] && ln -sf "/usr/lib/x86_64-linux-gnu/$target" "$so"
    fi
  done
fi

cat > "$root/env.sh" <<ENV
# Local GPUI build sysroot (dev headers only; runtime libs come from the system).
export PKG_CONFIG_PATH=$lib/pkgconfig:$root/usr/share/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
export LIBRARY_PATH=$lib\${LIBRARY_PATH:+:\$LIBRARY_PATH}
export C_INCLUDE_PATH=$root/usr/include:$root/usr/include/freetype2\${C_INCLUDE_PATH:+:\$C_INCLUDE_PATH}
export CPLUS_INCLUDE_PATH=\$C_INCLUDE_PATH
ENV
echo "ready: . $root/env.sh"
