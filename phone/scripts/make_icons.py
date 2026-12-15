"""Draw Piron's app icons: a P whose counter is a text cursor.

Run: uv run --with pillow --with resvg-py python phone/scripts/make_icons.py phone/src/icons assets site
"""

import io
import subprocess
import sys
import tempfile
from pathlib import Path

import resvg_py
from PIL import Image

PLATE = "#111318"
CURSOR = "#3B82F6"


def glyph(ink: str, cursor: str) -> str:
    """The P mark, optically centered on the 1024 canvas."""
    return f"""<path d="M363 734 L363 290 L519 290 A142 142 0 0 1 519 574 L363 574" stroke="{ink}" stroke-width="96" stroke-linecap="round" stroke-linejoin="round"/>
    <rect x="481" y="380" width="56" height="104" rx="8" fill="{cursor}"/>"""


def app_svg() -> str:
    """Home screen and desktop app icon: 80.5% squircle plate matching macOS conventions."""
    # The faint rim keeps the dark plate from melting into dark docks and pages.
    return f"""<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">
  <rect x="100" y="100" width="824" height="824" rx="185" fill="{PLATE}"/>
  <rect x="104" y="104" width="816" height="816" rx="181" stroke="#FFFFFF" stroke-opacity="0.16" stroke-width="8"/>
  {glyph("#FFFFFF", CURSOR)}
</svg>
"""


def maskable_svg() -> str:
    """Full-bleed icon for Android/PWA maskable launchers, glyph inside the safe zone."""
    return f"""<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">
  <rect width="1024" height="1024" fill="{PLATE}"/>
  <g transform="translate(512 512) scale(0.86) translate(-512 -512)">
    {glyph("#FFFFFF", CURSOR)}
  </g>
</svg>
"""


def badge_svg() -> str:
    """Monochrome alpha silhouette for Android push notification badges."""
    return f"""<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">
  <g transform="translate(512 512) scale(1.4) translate(-512 -512)">
    {glyph("#FFFFFF", "#FFFFFF")}
  </g>
</svg>
"""


def render(svg_text: str, size: int) -> Image.Image:
    """Rasterize `svg_text` to an RGBA Pillow image at `size`x`size` via resvg."""
    png = resvg_py.svg_to_bytes(svg_string=svg_text, width=size, height=size)
    return Image.open(io.BytesIO(png)).convert("RGBA")


def icns(svg_text: str, path: Path) -> None:
    """Write the Mac app's icon to `path`, each size rasterized directly for `iconutil`."""
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "Piron.iconset"
        iconset.mkdir()
        for size in (16, 32, 128, 256, 512):
            render(svg_text, size).save(iconset / f"icon_{size}x{size}.png")
            render(svg_text, size * 2).save(iconset / f"icon_{size}x{size}@2x.png")
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(path)], check=True)


def main() -> None:
    """Write phone icons into argv[1], desktop icons into argv[2], and optional site icons into argv[3]."""
    out, desktop = Path(sys.argv[1]), Path(sys.argv[2])
    site = Path(sys.argv[3]) if len(sys.argv) > 3 else None

    home_svg = app_svg()
    for size in (192, 512):
        render(home_svg, size).save(out / f"icon-{size}.png")
    (out / "icon.svg").write_text(home_svg)
    render(maskable_svg(), 512).save(out / "icon-maskable.png")
    render(badge_svg(), 96).save(out / "badge.png")

    if site is not None:
        (site / "icon.svg").write_text(home_svg)
        render(home_svg, 512).save(site / "icon.png")

    icns(home_svg, desktop / "macos" / "Piron.icns")
    sizes = (16, 24, 32, 48, 64, 128, 256)
    *smaller, largest = [render(home_svg, size) for size in sizes]
    # Bitmap resources avoid loading Windows image codecs before the first frame.
    largest.save(desktop / "windows" / "Piron.ico", sizes=[(size, size) for size in sizes], append_images=smaller, bitmap_format="bmp")


if __name__ == "__main__":
    main()
