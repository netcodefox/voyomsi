#!/bin/sh
# Render the application icons from assets/icons/app/*.svg (written by scripts/make-logo.py):
# voyomsi.icns (macOS), voyomsi.ico (Windows), the PNG window icons, the Android launcher
# icons, the Apple asset catalog's AppIcon and AppLogo and the Discord application's logo
# and the website's apple-touch-icon (assets/icon.png).
# Also the pictures of the Windows installer and of the macOS disk image (in the launcher's
# Inter). Needs resvg (cargo install resvg) and Python 3 with Pillow and fontTools.
set -eu
root="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$root/assets/icons/app"
tmp=$(mktemp -d)
for n in 16 32 64 128 256 512 1024; do resvg -w "$n" voyomsi-macos.svg "$tmp/m$n.png"; done
for n in 16 24 32 48 64 72 96 128 144 192 256 512 1024; do resvg -w "$n" voyomsi.svg "$tmp/w$n.png"; done
for n in 240 360 1024; do resvg -w "$n" voyomsi-ios.svg "$tmp/i$n.png"; done
cp "$tmp/w256.png" voyomsi-256.png
cp "$tmp/w512.png" voyomsi-512.png
resvg -w 1024 ../../logos/voyomsi-mark.svg voyomsi-logo.png
resvg -w 328 installer-sidebar.svg "$tmp/sidebar.png"
resvg -w 300 installer-header.svg "$tmp/header.png"
python3 -c 'import sys; from fontTools.ttLib import TTFont; f = TTFont(sys.argv[1]); f.flavor = None; f.save(sys.argv[2])' ../../../launcher/ui/fonts/InterVariable.woff2 "$tmp/Inter.ttf"
resvg --use-font-file "$tmp/Inter.ttf" -w 540 dmg-background.svg dmg-background.png
resvg --use-font-file "$tmp/Inter.ttf" -w 1080 dmg-background.svg dmg-background@2x.png
python3 - "$tmp" "$root" <<'PY'
import shutil, sys
from PIL import Image
t, root = sys.argv[1], sys.argv[2]
ims = [Image.open(f"{t}/w{n}.png") for n in (256, 128, 64, 48, 32, 24, 16)]
ims[0].save("voyomsi.ico", sizes=[i.size for i in ims], append_images=ims[1:])
mac = [Image.open(f"{t}/m{n}.png") for n in (1024, 512, 256, 128, 64, 32, 16)]
mac[0].save("voyomsi.icns", append_images=mac[1:])
for n in ("sidebar", "header"):
    Image.open(f"{t}/{n}.png").convert("RGB").quantize(256).save(f"installer-{n}.bmp")
for d, n in (("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)):
    shutil.copy(f"{t}/w{n}.png", f"{root}/android/res/mipmap-{d}/ic_launcher.png")
xc = f"{root}/apple/Resources/Assets.xcassets"
for n in (16, 32, 64, 128, 256, 512, 1024):
    shutil.copy(f"{t}/m{n}.png", f"{xc}/AppIcon.appiconset/mac-{n}.png")
Image.open(f"{t}/i1024.png").convert("RGB").save(f"{xc}/AppIcon.appiconset/ios-1024.png")
for s, n in (("2x", 240), ("3x", 360)):
    Image.open(f"{t}/i{n}.png").convert("RGB").save(f"{xc}/AppLogo.imageset/app-logo@{s}.png")
shutil.copy(f"{t}/w1024.png", f"{root}/assets/discord/logo.png")
Image.open(f"{t}/i1024.png").convert("RGB").resize((180, 180), Image.LANCZOS).save(f"{root}/assets/icon.png")  # apple-touch-icon
PY
rm -rf "$tmp"
echo "icons written"
