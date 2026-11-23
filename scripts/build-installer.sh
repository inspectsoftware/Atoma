#!/usr/bin/env bash
# Builds the AtomaCode installer for this OS into dist/:
#   macOS: AtomaCode-<version>.dmg, holding AtomaCode.app (unsigned) and an Applications link.
#   Linux: atomacode_<version>_<arch>.deb, installing /usr/bin/atomacode and a desktop entry.
# Both bundle the pinned luau-lsp (installer/luau-lsp.txt) and its licence notices.
# Prints the installer's path, size and SHA-256. Windows: scripts\build-installer.ps1.
#
#   bash scripts/build-installer.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "build-installer: $1" >&2; echo "fix: $2" >&2; exit 1; }

version=$(awk '/^\[workspace\.package\]/ { inside = 1; next }
               /^\[/ { inside = 0 }
               inside && /^version *=/ { gsub(/.*= *"|".*/, ""); print; exit }' "$root/Cargo.toml")
[ -n "$version" ] || fail 'Cargo.toml has no [workspace.package] version' 'add version = "x.y.z" under [workspace.package]'

cargo build --release -p atomacode --manifest-path "$root/Cargo.toml"
bin="${CARGO_TARGET_DIR:-$root/target}/release/atomacode"
[ -x "$bin" ] || fail "no executable at $bin" 'run the cargo build yourself to see why'

# The bundled luau-lsp (ADR 0012 decision 9): the pinned release, checked by SHA-256 before it
# goes in. installer/luau-lsp.txt holds the version and the hashes.
pin() { awk -F= -v k="$1" '$1 == k { print $2 }' "$root/installer/luau-lsp.txt"; }
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
case "$(uname -s)-$(uname -m)" in
Darwin-*) asset=luau-lsp-macos.zip ;; # a universal binary
Linux-x86_64) asset=luau-lsp-linux-x86_64.zip ;;
Linux-aarch64) asset=luau-lsp-linux-arm64.zip ;;
*) fail "no luau-lsp build for $(uname -s) $(uname -m)" 'build on macOS, or Linux x86_64 or arm64' ;;
esac
lsp_version=$(pin version)
want=$(pin "$asset")
lsp_dir="${CARGO_TARGET_DIR:-$root/target}/luau-lsp-$lsp_version"
zip="$lsp_dir/$asset"
mkdir -p "$lsp_dir"
if [ ! -f "$zip" ] || [ "$(sha "$zip")" != "$want" ]; then
    curl -fsSL --retry 2 -o "$zip" "https://github.com/JohnnyMorganz/luau-lsp/releases/download/$lsp_version/$asset"
    [ "$(sha "$zip")" = "$want" ] || fail "$asset does not match its SHA-256 in installer/luau-lsp.txt" 'check the download; never change the pinned hash without reviewing the new release'
fi
unzip -o -q "$zip" -d "$lsp_dir"
luau_lsp="$lsp_dir/luau-lsp"
chmod +x "$luau_lsp"

dist="$root/dist"
assets="$root/ide/atomacode/assets"
stage=$(mktemp -d)
iconset=$(mktemp -d)/AppIcon.iconset
trap 'rm -rf "$stage" "$(dirname "$iconset")"' EXIT
mkdir -p "$dist"

case "$(uname -s)" in
Darwin)
    app="$stage/AtomaCode.app/Contents"
    mkdir -p "$app/MacOS" "$app/Resources/third-party"
    cp "$bin" "$app/MacOS/atomacode"
    cp "$luau_lsp" "$app/MacOS/luau-lsp"
    cp "$root/LICENSE" "$app/Resources/LICENSE"
    cp "$root"/installer/third-party/*.txt "$app/Resources/third-party/"
    # The chrome mark: each size and its @2x from the PNGs in assets/.
    mkdir -p "$iconset"
    for s in 16 32 128 256 512; do
        cp "$assets/mark-$s.png" "$iconset/icon_${s}x${s}.png"
        cp "$assets/mark-$((s * 2)).png" "$iconset/icon_${s}x${s}@2x.png"
    done
    iconutil -c icns "$iconset" -o "$app/Resources/AppIcon.icns"
    cat > "$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Atoma Code</string>
    <key>CFBundleDisplayName</key><string>Atoma Code</string>
    <key>CFBundleIdentifier</key><string>com.inspectsoftware.atomacode</string>
    <key>CFBundleExecutable</key><string>atomacode</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    plutil -lint "$app/Info.plist"
    # Developer ID signing and notarisation (ADR 0019), only when an identity is given:
    # MACOS_SIGN_IDENTITY ("Developer ID Application: ..."), and for notarisation
    # APPLE_ID, APPLE_TEAM_ID and APPLE_APP_PASSWORD. Without them the .dmg is unsigned.
    if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
        for f in "$app/MacOS/luau-lsp" "$app/MacOS/atomacode" "$stage/AtomaCode.app"; do
            codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$f"
        done
        codesign --verify --strict --verbose=2 "$stage/AtomaCode.app"
    fi
    ln -s /Applications "$stage/Applications"
    out="$dist/AtomaCode-$version.dmg"
    rm -f "$out"
    hdiutil create -volname "Atoma Code" -srcfolder "$stage" -ov -format UDZO "$out"
    if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
        codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$out"
        if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
            xcrun notarytool submit "$out" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
                --password "$APPLE_APP_PASSWORD" --wait
            xcrun stapler staple "$out"
        fi
    fi
    sum=$(shasum -a 256 "$out" | cut -d' ' -f1)
    ;;
Linux)
    command -v dpkg-deb >/dev/null || fail 'dpkg-deb was not found' 'build the .deb on Debian or Ubuntu'
    arch=$(dpkg --print-architecture)
    pkg="$stage/pkg"
    install -Dm755 "$bin" "$pkg/usr/bin/atomacode"
    strip "$pkg/usr/bin/atomacode"
    # Not in /usr/bin, so it never shadows a luau-lsp the user installed themselves.
    install -Dm755 "$luau_lsp" "$pkg/usr/lib/atomacode/luau-lsp"
    install -d "$pkg/usr/share/doc/atomacode/third-party"
    install -m644 "$root/LICENSE" "$pkg/usr/share/doc/atomacode/LICENSE"
    install -m644 "$root"/installer/third-party/*.txt "$pkg/usr/share/doc/atomacode/third-party/"
    for s in 16 32 48 64 128 256 512; do
        install -Dm644 "$assets/mark-$s.png" "$pkg/usr/share/icons/hicolor/${s}x${s}/apps/atomacode.png"
    done
    install -d "$pkg/usr/share/applications"
    cat > "$pkg/usr/share/applications/atomacode.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Atoma Code
Comment=Edit the Luau files of a rustudio project and watch its Output live
Exec=atomacode
Icon=atomacode
Terminal=false
Categories=Development;IDE;
EOF
    # The newest glibc symbol version the binary uses is the oldest libc6 it runs on.
    glibc=$(objdump -T "$pkg/usr/bin/atomacode" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n1)
    size=$(du -sk "$pkg/usr" | cut -f1)
    install -d "$pkg/DEBIAN"
    # Window and GPU libraries are loaded at run time (winit, wgpu, glow), so they are listed
    # here rather than found by the linker. The portal serves the folder picker (rfd).
    cat > "$pkg/DEBIAN/control" <<EOF
Package: atomacode
Version: $version
Section: devel
Priority: optional
Architecture: $arch
Maintainer: inspectsoftware
Installed-Size: $size
Depends: libc6 (>= $glibc), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libegl1
Recommends: libvulkan1, libgl1, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2, xdg-desktop-portal, git
Description: Atoma Code, the Atoma IDE
 Edits the Luau files of a rustudio project and shows rustudio's Output live.
EOF
    out="$dist/atomacode_${version}_${arch}.deb"
    dpkg-deb --build --root-owner-group "$pkg" "$out"
    sum=$(sha256sum "$out" | cut -d' ' -f1)
    ;;
*)
    fail "unsupported OS $(uname -s)" 'build on macOS or Linux, or use scripts\build-installer.ps1 on Windows'
    ;;
esac

echo "built $out"
echo "size  $(du -h "$out" | cut -f1)"
echo "sha256 $sum"
