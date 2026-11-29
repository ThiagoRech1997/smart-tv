#!/usr/bin/env python3
"""Gera as artes do Smart TV para a biblioteca da Steam (assets/steam/).

Uso: python3 tools/steam_art.py   (precisa do Pillow e da fonte Noto Sans)
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = Path(__file__).resolve().parent.parent / "assets" / "steam"
FONT_DIRS = ["/usr/share/fonts/google-noto", "/usr/share/fonts/noto", "/usr/share/fonts/truetype/noto"]

BASE = (10, 12, 17)
PINK = (255, 51, 102)
BLUE = (76, 125, 255)
MUTED = (170, 178, 196)
TILES = [(229, 9, 20), (0, 168, 225), (14, 58, 140), (58, 43, 216), (242, 41, 91), (29, 185, 84), (145, 70, 255)]


def font(weight: str, size: int) -> ImageFont.FreeTypeFont:
    for d in FONT_DIRS:
        p = Path(d) / f"NotoSans-{weight}.ttf"
        if p.exists():
            return ImageFont.truetype(str(p), size)
    raise SystemExit("Fonte Noto Sans não encontrada")


def glow(img: Image.Image, center, radius: int, color, alpha: int) -> None:
    layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
    x, y = center
    ImageDraw.Draw(layer).ellipse([x - radius, y - radius, x + radius, y + radius], fill=(*color, alpha))
    img.alpha_composite(layer.filter(ImageFilter.GaussianBlur(radius * 0.55)))


def background(w: int, h: int) -> Image.Image:
    img = Image.new("RGBA", (w, h), (*BASE, 255))
    glow(img, (int(w * 0.1), int(-h * 0.05)), int(max(w, h) * 0.55), PINK, 120)
    glow(img, (int(w * 0.95), int(h * 1.0)), int(max(w, h) * 0.5), BLUE, 110)
    return img


def gradient(w: int, h: int, a, b) -> Image.Image:
    g = Image.new("RGBA", (w, h))
    px = g.load()
    for y in range(h):
        for x in range(w):
            t = (x / max(w - 1, 1) + y / max(h - 1, 1)) / 2
            px[x, y] = tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3)) + (255,)
    return g


def tv_icon(img: Image.Image, cx: int, cy: int, w: int) -> None:
    """Uma TV: tela com degradê e botão de play, mais o pé."""
    h = int(w * 0.62)
    r = int(w * 0.11)
    x0, y0 = cx - w // 2, cy - h // 2 - int(w * 0.04)
    shadow = Image.new("RGBA", img.size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([x0, y0 + w * 0.04, x0 + w, y0 + h + w * 0.04], r, fill=(0, 0, 0, 150))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(w * 0.06)))

    mask = Image.new("L", (w, h), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, w - 1, h - 1], r, fill=255)
    img.paste(gradient(w, h, PINK, BLUE), (x0, y0), mask)
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([x0, y0, x0 + w - 1, y0 + h - 1], r, outline=(255, 255, 255, 235), width=max(2, int(w * 0.045)))
    # play
    s = w * 0.17
    px, py = cx + s * 0.12, y0 + h / 2
    d.polygon([(px - s * 0.55, py - s * 0.65), (px - s * 0.55, py + s * 0.65), (px + s * 0.6, py)], fill=(255, 255, 255, 245))
    # pé
    sw, sh = int(w * 0.34), max(2, int(w * 0.05))
    sy = y0 + h + int(w * 0.07)
    d.rounded_rectangle([cx - sw // 2, sy, cx + sw // 2, sy + sh], sh // 2, fill=(255, 255, 255, 235))


def tiles_strip(img: Image.Image, y: int, tile_w: int, gap: int, alpha: int, blur: float = 0) -> None:
    layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    th = int(tile_w * 0.5625)
    x = -tile_w // 3
    i = 0
    while x < img.width:
        d.rounded_rectangle([x, y, x + tile_w, y + th], int(tile_w * 0.07), fill=(*TILES[i % len(TILES)], alpha))
        x += tile_w + gap
        i += 1
    if blur:
        layer = layer.filter(ImageFilter.GaussianBlur(blur))
    img.alpha_composite(layer)


def fade_bottom(img: Image.Image, start: float, strength: int) -> None:
    w, h = img.size
    layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    y0 = int(h * start)
    for y in range(y0, h):
        a = int(strength * (y - y0) / max(h - y0, 1))
        d.line([(0, y), (w, y)], fill=(*BASE, a))
    img.alpha_composite(layer)


def text_center(img, cy, text, fnt, fill):
    d = ImageDraw.Draw(img)
    bbox = d.textbbox((0, 0), text, font=fnt)
    d.text(((img.width - (bbox[2] - bbox[0])) / 2 - bbox[0], cy - (bbox[3] - bbox[1]) / 2 - bbox[1]), text, font=fnt, fill=fill)


def capsule() -> Image.Image:  # 600x900, capa vertical
    img = background(600, 900)
    tiles_strip(img, 640, 220, 24, 170, blur=1.5)
    fade_bottom(img, 0.62, 230)
    tv_icon(img, 300, 250, 300)
    text_center(img, 500, "Smart TV", font("Bold", 92), (255, 255, 255, 255))
    text_center(img, 572, "Central de mídia", font("Regular", 36), (*MUTED, 255))
    return img


def wide() -> Image.Image:  # 920x430, capa horizontal
    img = background(920, 430)
    tv_icon(img, 220, 215, 250)
    d = ImageDraw.Draw(img)
    d.text((395, 120), "Smart TV", font=font("Bold", 104), fill=(255, 255, 255, 255))
    d.text((400, 262), "Central de mídia", font=font("Regular", 40), fill=(*MUTED, 255))
    return img


def hero() -> Image.Image:  # 1920x620, banner de fundo (sem texto; a Steam põe o logo por cima)
    img = background(1920, 620)
    glow(img, (1400, 120), 520, PINK, 70)
    tiles_strip(img, 300, 420, 40, 200, blur=6)
    fade_bottom(img, 0.35, 255)
    return img


def logo() -> Image.Image:  # 1200x360, fundo transparente
    img = Image.new("RGBA", (1200, 360), (0, 0, 0, 0))
    tv_icon(img, 170, 180, 260)
    d = ImageDraw.Draw(img)
    f = font("Bold", 150)
    shadow = Image.new("RGBA", img.size, (0, 0, 0, 0))
    ImageDraw.Draw(shadow).text((362, 88), "Smart TV", font=f, fill=(0, 0, 0, 170))
    img.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(8)))
    d.text((355, 78), "Smart TV", font=f, fill=(255, 255, 255, 255))
    return img


def icon() -> Image.Image:  # 256x256
    img = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
    bg = background(256, 256)
    mask = Image.new("L", (256, 256), 0)
    ImageDraw.Draw(mask).rounded_rectangle([8, 8, 247, 247], 52, fill=255)
    img.paste(bg, (0, 0), mask)
    tv_icon(img, 128, 132, 170)
    return img


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for name, make in [("capsule", capsule), ("wide", wide), ("hero", hero), ("logo", logo), ("icon", icon)]:
        path = OUT / f"{name}.png"
        make().save(path, optimize=True)
        print(path)
