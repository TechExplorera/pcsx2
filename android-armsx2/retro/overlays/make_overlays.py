#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0+
"""Genera los mandos táctiles de ARMSX2 para RetroArch (SNES y N64).

Estilo de ARMSX2: botones de cristal oscuro translúcido con borde fino claro, texto Inter y los
colores de cada consola. Salida: armsx2/snes.cfg, armsx2/n64.cfg y armsx2/img/*.png (formato de
overlay de RetroArch, coordenadas normalizadas a pantalla completa en horizontal).

Uso: python3 make_overlays.py [carpeta de salida]   (necesita Pillow y la fuente Inter)
Los PNG generados se guardan en el repositorio, así que compilar el APK no necesita Pillow.
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFont

OUT = os.path.join(sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__)), "armsx2")
IMG = os.path.join(OUT, "img")
FONT = os.environ.get("ARMSX2_OVERLAY_FONT", "/usr/share/fonts/opentype/inter/Inter-Bold.otf")
SS = 4                       # supermuestreo para bordes suaves
ASPECT = 2.1667              # móvil apaisado (20:9 aprox.); RetroArch ajusta otros formatos
GLASS = (14, 22, 38, 150)    # relleno: NightBackground translúcido
EDGE = (226, 236, 255, 120)  # borde fino claro
GLYPH = (242, 246, 255, 235)  # NightText


def font(px):
    return ImageFont.truetype(FONT, px)


def canvas(w, h):
    return Image.new("RGBA", (w * SS, h * SS), (0, 0, 0, 0))


def finish(im, name):
    im = im.resize((im.width // SS, im.height // SS), Image.LANCZOS)
    im.save(os.path.join(IMG, name + ".png"), optimize=True)


def centered_text(d, box, text, size, fill):
    f = font(size * SS)
    l, t, r, b = d.textbbox((0, 0), text, font=f)
    x0, y0, x1, y1 = box
    d.text(((x0 + x1 - (r - l)) / 2 - l, (y0 + y1 - (b - t)) / 2 - t), text, font=f, fill=fill)


def circle(name, label="", color=GLYPH, size=160, text=72, ring=None):
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, w = size * SS, 3 * SS
    d.ellipse((w, w, s - w, s - w), fill=GLASS, outline=ring or EDGE, width=w)
    if label:
        centered_text(d, (0, 0, s, s), label, text, color)
    finish(im, name)


def pill(name, label, w=220, h=110, text=48):
    im = canvas(w, h)
    d = ImageDraw.Draw(im)
    ws, hs, b = w * SS, h * SS, 3 * SS
    d.rounded_rectangle((b, b, ws - b, hs - b), radius=hs // 2 - b, fill=GLASS, outline=EDGE, width=b)
    centered_text(d, (0, 0, ws, hs), label, text, GLYPH)
    finish(im, name)


def dpad(name="dpad", size=360):
    """Cruz completa (una sola imagen) con flechas; las zonas táctiles van aparte en el .cfg."""
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    arm = s * 0.34
    r = s * 0.08
    c0, c1 = (s - arm) / 2, (s + arm) / 2
    # contorno de la cruz: dos rectángulos redondeados unidos
    d.rounded_rectangle((b, c0, s - b, c1), radius=r, fill=GLASS)
    d.rounded_rectangle((c0, b, c1, s - b), radius=r, fill=GLASS)
    edge = Image.new("L", im.size, 0)
    e = ImageDraw.Draw(edge)
    e.rounded_rectangle((b, c0, s - b, c1), radius=r, fill=255)
    e.rounded_rectangle((c0, b, c1, s - b), radius=r, fill=255)
    inner = Image.new("L", im.size, 0)
    i = ImageDraw.Draw(inner)
    i.rounded_rectangle((2 * b, c0 + b, s - 2 * b, c1 - b), radius=r - b, fill=255)
    i.rounded_rectangle((c0 + b, 2 * b, c1 - b, s - 2 * b), radius=r - b, fill=255)
    ring = Image.composite(Image.new("L", im.size, 0), edge, inner)
    im.paste(Image.new("RGBA", im.size, EDGE), (0, 0), ring)
    # flechas
    t = s * 0.07
    mid = s / 2
    for (cx, cy, dx, dy) in ((mid, s * 0.16, 0, -1), (mid, s * 0.84, 0, 1), (s * 0.16, mid, -1, 0), (s * 0.84, mid, 1, 0)):
        if dx == 0:
            pts = [(cx - t, cy - dy * t * 0.5), (cx + t, cy - dy * t * 0.5), (cx, cy + dy * t * 0.7)]
        else:
            pts = [(cx - dx * t * 0.5, cy - t), (cx - dx * t * 0.5, cy + t), (cx + dx * t * 0.7, cy)]
        d.polygon(pts, fill=GLYPH)
    finish(im, name)


def stick_base(name="stick_base", size=360):
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    d.ellipse((b, b, s - b, s - b), fill=(14, 22, 38, 110), outline=EDGE, width=b)
    d.ellipse((s * 0.2, s * 0.2, s * 0.8, s * 0.8), outline=(226, 236, 255, 50), width=b)
    finish(im, name)


def stick_knob(name="stick_knob", size=200):
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    d.ellipse((b, b, s - b, s - b), fill=(40, 58, 92, 215), outline=(242, 246, 255, 170), width=b)
    d.ellipse((s * 0.3, s * 0.3, s * 0.7, s * 0.7), fill=(242, 246, 255, 40))
    finish(im, name)


def c_button(name, direction):
    """Botón C de N64: amarillo con flecha."""
    size = 140
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    d.ellipse((b, b, s - b, s - b), fill=GLASS, outline=(255, 205, 64, 200), width=b)
    t, mid = s * 0.17, s / 2
    dx, dy = direction
    if dx == 0:
        pts = [(mid - t, mid - dy * t * 0.45), (mid + t, mid - dy * t * 0.45), (mid, mid + dy * t * 0.8)]
    else:
        pts = [(mid - dx * t * 0.45, mid - t), (mid - dx * t * 0.45, mid + t), (mid + dx * t * 0.8, mid)]
    d.polygon(pts, fill=(255, 205, 64, 240))
    finish(im, name)


def menu_icon(name="menu"):
    size = 120
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    d.ellipse((b, b, s - b, s - b), fill=GLASS, outline=EDGE, width=b)
    for k in (-1, 0, 1):
        y = s / 2 + k * s * 0.13
        d.rounded_rectangle((s * 0.3, y - b * 1.2, s * 0.7, y + b * 1.2), radius=b, fill=GLYPH)
    finish(im, name)


def ffwd_icon(name="ffwd"):
    size = 120
    im = canvas(size, size)
    d = ImageDraw.Draw(im)
    s, b = size * SS, 3 * SS
    d.ellipse((b, b, s - b, s - b), fill=GLASS, outline=EDGE, width=b)
    t = s * 0.14
    for off in (-t * 0.55, t * 0.55):
        cx = s / 2 + off
        d.polygon([(cx - t * 0.6, s / 2 - t), (cx - t * 0.6, s / 2 + t), (cx + t * 0.6, s / 2)], fill=GLYPH)
    finish(im, name)


# ---------------------------------------------------------------- .cfg
def pill_h(rx, w, h):
    """Radio vertical de una píldora de w x h px para que no se deforme."""
    return rx * ASPECT * h / w


def ry(rx):
    """Radio vertical normalizado para que un círculo de radio horizontal rx sea redondo."""
    return rx * ASPECT


class Layout:
    def __init__(self):
        self.lines = []

    def desc(self, kind, x, y, shape, rx, rh=None, img=None, **extra):
        i = len(self.lines)
        rh = ry(rx) if rh is None else rh
        entry = [f'overlay0_desc{i} = "{kind},{x:.5f},{y:.5f},{shape},{rx:.5f},{rh:.5f}"']
        if img:
            entry.append(f'overlay0_desc{i}_overlay = "img/{img}.png"')
        for k, v in extra.items():
            entry.append(f"overlay0_desc{i}_{k} = {v}")
        self.lines.append("\n".join(entry))

    def dpad(self, cx, cy, rx, img=True):
        """Cruz: imagen única + zonas de las 4 direcciones y las 4 diagonales."""
        rh = ry(rx)
        a = rx * 0.36          # media anchura del brazo
        self.desc("dpad_area", cx, cy, "rect", rx, rh, img="dpad" if img else None,
                  reach_x=1.6, reach_y=1.4, range_mod=1.4, range_mod_exclusive="true")
        self.desc("up", cx, cy - rh * 0.62, "rect", a, rh * 0.38)
        self.desc("down", cx, cy + rh * 0.62, "rect", a, rh * 0.38)
        self.desc("left", cx - rx * 0.62, cy, "rect", rx * 0.38, a * ASPECT)
        self.desc("right", cx + rx * 0.62, cy, "rect", rx * 0.38, a * ASPECT)
        for sx, sy, k in ((-1, -1, "left|up"), (1, -1, "right|up"), (-1, 1, "left|down"), (1, 1, "right|down")):
            self.desc(k, cx + sx * rx * 0.68, cy + sy * rh * 0.68, "rect", rx * 0.3, rh * 0.3)

    def write(self, path, name):
        head = f"""# Mando táctil {name} de ARMSX2 (generado por make_overlays.py)
overlays = 1

overlay0_name = "landscape"
overlay0_full_screen = true
overlay0_normalized = true
overlay0_aspect_ratio = {ASPECT}
overlay0_auto_x_separation = true
overlay0_block_y_separation = true
overlay0_range_mod = 1.5
overlay0_alpha_mod = 2.0
overlay0_descs = {len(self.lines)}
"""
        with open(path, "w", encoding="utf-8") as f:
            f.write(head + "\n" + "\n\n".join(self.lines) + "\n")


def snes():
    lo = Layout()
    lo.dpad(0.125, 0.70, 0.088)
    # A B X Y en rombo, colores de la SNES PAL/japonesa
    cx, cy, r, step = 0.872, 0.70, 0.036, 0.062
    lo.desc("a", cx + step, cy, "radial", r, img="snes_a", reach_x=1.25, reach_y=1.25)
    lo.desc("b", cx, cy + ry(step), "radial", r, img="snes_b", reach_x=1.25, reach_y=1.25)
    lo.desc("x", cx, cy - ry(step), "radial", r, img="snes_x", reach_x=1.25, reach_y=1.25)
    lo.desc("y", cx - step, cy, "radial", r, img="snes_y", reach_x=1.25, reach_y=1.25)
    lo.desc("l", 0.08, 0.12, "rect", 0.06, pill_h(0.06, 220, 110), img="l", reach_y=1.6)
    lo.desc("r", 0.92, 0.12, "rect", 0.06, pill_h(0.06, 220, 110), img="r", reach_y=1.6)
    lo.desc("select", 0.43, 0.93, "rect", 0.04, pill_h(0.04, 200, 80), img="select", reach_y=1.6)
    lo.desc("start", 0.57, 0.93, "rect", 0.04, pill_h(0.04, 200, 80), img="start", reach_y=1.6)
    lo.desc("menu_toggle", 0.5, 0.075, "radial", 0.019, img="menu", reach_x=1.5, reach_y=1.5)
    lo.desc("toggle_fast_forward", 0.2, 0.12, "radial", 0.019, img="ffwd", reach_x=1.4, reach_y=1.4)
    lo.write(os.path.join(OUT, "snes.cfg"), "SNES")


def n64():
    # Mapeo de Mupen64Plus-Next con el RetroPad (igual que common-overlays/gamepads/n64):
    # A = b, B = y, Z = l2, C = stick derecho, stick = analog_left.
    lo = Layout()
    sx, sy, sr = 0.13, 0.66, 0.085
    lo.desc("analog_left", sx, sy, "radial", sr, img="stick_base", saturate_pct=1000000.0, reach_x=0)
    lo.desc("analog_left", sx, sy, "radial", sr * 0.52, img="stick_knob", movable="true",
            reach_x=1.75, reach_y=1.75, range_mod=4.0, range_mod_exclusive="true")
    lo.dpad(0.27, 0.86, 0.045)
    lo.desc("b", 0.80, 0.80, "radial", 0.04, img="n64_a", reach_x=1.25, reach_y=1.25)
    lo.desc("y", 0.725, 0.64, "radial", 0.034, img="n64_b", reach_x=1.25, reach_y=1.25)
    cx, cy, cr, step = 0.915, 0.53, 0.025, 0.045
    lo.desc("r_y_minus", cx, cy - ry(step), "radial", cr, img="c_up", reach_x=1.2, reach_y=1.2)
    lo.desc("r_y_plus", cx, cy + ry(step), "radial", cr, img="c_down", reach_x=1.2, reach_y=1.2)
    lo.desc("r_x_minus", cx - step, cy, "radial", cr, img="c_left", reach_x=1.2, reach_y=1.2)
    lo.desc("r_x_plus", cx + step, cy, "radial", cr, img="c_right", reach_x=1.2, reach_y=1.2)
    lo.desc("l", 0.08, 0.12, "rect", 0.06, pill_h(0.06, 220, 110), img="l", reach_y=1.6)
    lo.desc("r", 0.92, 0.12, "rect", 0.06, pill_h(0.06, 220, 110), img="r", reach_y=1.6)
    lo.desc("l2", 0.08, 0.32, "rect", 0.05, pill_h(0.05, 220, 110), img="z", reach_y=1.6)
    lo.desc("start", 0.5, 0.925, "radial", 0.026, img="n64_start", reach_x=1.4, reach_y=1.4)
    lo.desc("menu_toggle", 0.5, 0.075, "radial", 0.019, img="menu", reach_x=1.5, reach_y=1.5)
    lo.desc("toggle_fast_forward", 0.61, 0.925, "radial", 0.019, img="ffwd", reach_x=1.4, reach_y=1.4)
    lo.write(os.path.join(OUT, "n64.cfg"), "N64")


def main():
    os.makedirs(IMG, exist_ok=True)
    dpad()
    # SNES: letras con los colores de los botones
    circle("snes_a", "A", (240, 70, 70, 255))
    circle("snes_b", "B", (250, 196, 50, 255))
    circle("snes_x", "X", (80, 140, 255, 255))
    circle("snes_y", "Y", (70, 200, 110, 255))
    pill("l", "L")
    pill("r", "R")
    pill("z", "Z")
    pill("select", "SELECT", w=200, h=80, text=30)
    pill("start", "START", w=200, h=80, text=30)
    menu_icon()
    ffwd_icon()
    # N64
    circle("n64_a", "A", GLYPH, ring=(76, 141, 255, 230))
    circle("n64_b", "B", GLYPH, ring=(70, 200, 110, 230))
    circle("n64_start", "START", ring=(240, 70, 70, 220), size=120, text=24)
    stick_base()
    stick_knob()
    for n, d in (("c_up", (0, -1)), ("c_down", (0, 1)), ("c_left", (-1, 0)), ("c_right", (1, 0))):
        c_button(n, d)
    snes()
    n64()
    print("Overlays en", OUT)


if __name__ == "__main__":
    main()
