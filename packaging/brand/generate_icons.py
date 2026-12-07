"""Generate every Ultra Display icon from assets/brand/ud-monogram-source.png.

The source is the "UD" monogram: a cyan -> deep blue "U", a diagonal cut, and a
silver "D" with a slanted counter. It may come with a transparent background
(used as is) or on plain white (cut out by flood fill; see `cutout_from_white`).

Outputs:
  assets/brand/ud-icon-1024.png            navy rounded-square app icon, transparent corners
  assets/brand/ud-glyph.png                "UD" glyph alone on transparent (wide)
  windows/crates/ultra-desktop/assets/ultra.ico      16..256 px, per-size frames
  windows/crates/ultra-desktop/assets/icon-256.png   egui window icon
  windows/crates/ultra-desktop/assets/glyph-64.png   top-bar logo (navy tile: the silver D
                                                     would vanish on the light theme)
  android/app/src/main/res/mipmap-*/ic_launcher_foreground.png   glyph, transparent, safe zone
  android/app/src/main/res/mipmap-*/ic_launcher_monochrome.png   white silhouette
  android/app/src/main/res/drawable-nodpi/ud_glyph.png           glyph, transparent
  android/app/src/main/res/drawable-nodpi/splash_icon.png        glyph, transparent

The adaptive icon background is @color/ic_launcher_background (navy) in values/colors.xml.

Run from the repository root:  python packaging/brand/generate_icons.py
"""
from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "assets" / "brand" / "ud-monogram-source.png"
NAVY = (0x06, 0x0A, 0x18)

# Fraction of the tile width taken by the (wide, ~1.9:1) glyph.
TILE_GLYPH_W = 0.76


# ----------------------------------------------------------------- cutout


def _has_alpha(img: Image.Image) -> bool:
    if img.mode not in ("RGBA", "LA", "PA"):
        return False
    a = np.asarray(img.getchannel("A"))
    return (a < 16).mean() > 0.10


def cutout_from_alpha(img: Image.Image) -> Image.Image:
    """Use the source's own alpha. Opaque pixels there sit at ~252-254 and the
    background carries a 1-4 haze, so stretch alpha to a clean 0..255."""
    a = np.asarray(img.getchannel("A")).astype(np.float32)
    a = np.clip((a - 10.0) * 255.0 / (246.0 - 10.0), 0, 255)
    out = img.convert("RGBA")
    out.putalpha(Image.fromarray(a.round().astype(np.uint8)))
    return out


def cutout_from_white(img: Image.Image) -> Image.Image:
    """Cut the monogram out of a plain white background.

    The silver D is nearly white, so no colour key: flood-fill near-white pixels
    (every channel >= 250) from the border, then also flood each enclosed
    near-white region big enough to be the D's counter or the U's bowl. Pixels
    in 240..252 next to the background get a soft alpha ramp (anti-aliasing).
    """
    from scipy import ndimage  # only needed for sources without alpha

    rgb = np.asarray(img.convert("RGB")).astype(np.int16)
    lo = rgb.min(axis=2)
    h, w = lo.shape
    labels, n = ndimage.label(lo >= 250)  # 4-connected near-white regions
    border = np.unique(np.concatenate([labels[0], labels[-1], labels[:, 0], labels[:, -1]]))
    sizes = np.bincount(labels.ravel(), minlength=n + 1)
    # Background = touches the border, or an enclosed region big enough to be a
    # counter (the D's hole). Small near-white specks inside the silver D stay glyph.
    is_bg = sizes >= int(h * w * 0.002)
    is_bg[border] = True
    is_bg[0] = False
    bg = is_bg[labels]
    alpha = np.where(bg, 0.0, 255.0)
    # Soft edge: glyph pixels touching the background with lo in 240..252.
    near_bg = np.asarray(Image.fromarray(bg.astype(np.uint8) * 255).filter(ImageFilter.MaxFilter(5))) > 0
    ramp = np.clip((252.0 - lo) * 255.0 / (252.0 - 240.0), 0, 255)
    edge = near_bg & ~bg
    alpha[edge] = np.minimum(alpha[edge], ramp[edge])
    out = img.convert("RGBA")
    out.putalpha(Image.fromarray(alpha.astype(np.uint8)))
    return out


def load_glyph() -> Image.Image:
    """The monogram on transparent, trimmed to the letters' bounding box."""
    src = Image.open(SRC)
    glyph = cutout_from_alpha(src) if _has_alpha(src) else cutout_from_white(src)
    # Trim to the solid letters and drop stray specks outside them.
    a = np.asarray(glyph.getchannel("A"))
    solid = Image.fromarray(np.where(a > 128, 255, 0).astype(np.uint8))
    x0, y0, x1, y1 = solid.getbbox()
    pad = 4
    box = (max(x0 - pad, 0), max(y0 - pad, 0), min(x1 + pad, glyph.width), min(y1 + pad, glyph.height))
    glyph = glyph.crop(box)
    # Pixels with alpha 0 are black in the source; give them the nearest glyph colour
    # so no dark fringe appears when scaled by tools that don't premultiply.
    return _bleed(glyph)


def _bleed(img: Image.Image) -> Image.Image:
    rgba = np.asarray(img).copy()
    a = rgba[..., 3]
    solid = Image.fromarray(np.where(a > 0, 255, 0).astype(np.uint8))
    rgb = Image.fromarray(rgba[..., :3])
    filled = rgb.copy()
    known = np.asarray(solid) > 0
    for _ in range(6):
        grown = filled.filter(ImageFilter.MaxFilter(3))
        k = Image.fromarray(known.astype(np.uint8) * 255).filter(ImageFilter.MaxFilter(3))
        newly = (np.asarray(k) > 0) & ~known
        f = np.asarray(filled).copy()
        f[newly] = np.asarray(grown)[newly]
        filled = Image.fromarray(f)
        known = known | newly
    out = np.asarray(filled).copy()
    out = np.dstack([out, a])
    return Image.fromarray(out.astype(np.uint8), "RGBA")


# ----------------------------------------------------------------- compositing


def rounded_mask(size: int, radius_frac: float) -> Image.Image:
    ss = 4
    big = Image.new("L", (size * ss, size * ss), 0)
    ImageDraw.Draw(big).rounded_rectangle(
        (0, 0, size * ss - 1, size * ss - 1), radius=int(size * ss * radius_frac), fill=255
    )
    return big.resize((size, size), Image.LANCZOS)


def fit_center(glyph: Image.Image, canvas: int, max_w_frac: float) -> Image.Image:
    w = max(1, round(canvas * max_w_frac))
    h = max(1, round(glyph.height * w / glyph.width))
    g = glyph.resize((w, h), Image.LANCZOS)
    out = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    out.alpha_composite(g, ((canvas - w) // 2, (canvas - h) // 2))
    return out


def tile_icon(glyph: Image.Image, size: int, glyph_w: float = TILE_GLYPH_W) -> Image.Image:
    """Glyph centred on a navy rounded square with transparent corners.

    Rendered at 1024 and downscaled so small sizes stay crisp and evenly weighted."""
    big = 1024
    base = Image.new("RGBA", (big, big), NAVY + (255,))
    base.alpha_composite(fit_center(glyph, big, glyph_w))
    base.putalpha(rounded_mask(big, 0.205))
    return base if size == big else base.resize((size, size), Image.LANCZOS)


def monochrome(img: Image.Image) -> Image.Image:
    out = Image.new("RGBA", img.size, (255, 255, 255, 0))
    out.putalpha(img.getchannel("A"))
    return out


def ico_glyph_w(size: int) -> float:
    # Tiny frames: let the letters fill more of the tile so the U and D stay readable.
    if size <= 24:
        return 0.90
    if size <= 48:
        return 0.84
    return TILE_GLYPH_W


def main() -> None:
    glyph = load_glyph()
    brand = ROOT / "assets" / "brand"
    icon = tile_icon(glyph, 1024)
    icon.save(brand / "ud-icon-1024.png")
    glyph.save(brand / "ud-glyph.png")

    # Windows
    win = ROOT / "windows" / "crates" / "ultra-desktop" / "assets"
    win.mkdir(parents=True, exist_ok=True)
    icon.resize((256, 256), Image.LANCZOS).save(win / "icon-256.png")
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    frames = [tile_icon(glyph, s, ico_glyph_w(s)) for s in sizes]
    frames[-1].save(win / "ultra.ico", sizes=[(s, s) for s in sizes], append_images=frames[:-1])
    # Top-bar logo: drawn straight on the light or dark sidebar, so keep it on its navy tile.
    tile_icon(glyph, 64, 0.84).save(win / "glyph-64.png")

    # Android adaptive icon: 108dp canvas, safe zone is a 66dp circle. A 56dp-wide
    # ~1.9:1 glyph has a ~63dp diagonal, inside the circle.
    res = ROOT / "android" / "app" / "src" / "main" / "res"
    densities = {"mdpi": 1.0, "hdpi": 1.5, "xhdpi": 2.0, "xxhdpi": 3.0, "xxxhdpi": 4.0}
    for name, scale in densities.items():
        d = res / f"mipmap-{name}"
        d.mkdir(parents=True, exist_ok=True)
        fg = fit_center(glyph, int(108 * scale), 56 / 108)
        fg.save(d / "ic_launcher_foreground.png")
        monochrome(fg).save(d / "ic_launcher_monochrome.png")
    nodpi = res / "drawable-nodpi"
    nodpi.mkdir(parents=True, exist_ok=True)
    gh = 192
    glyph.resize((int(glyph.width * gh / glyph.height), gh), Image.LANCZOS).save(nodpi / "ud_glyph.png")
    # Splash: Android 12 splash icon is 240dp with a 160dp visible circle -> same proportions.
    fit_center(glyph, 432, 56 / 108).save(nodpi / "splash_icon.png")
    print("icons written")


if __name__ == "__main__":
    main()
