#!/usr/bin/env python3
"""Genera los iconos de la app (app/src-tauri/icons) con Pillow, sin archivos de partida.

Uso:  python3 app/scripts/generar_iconos.py
(Alternativa: `cargo tauri icon una-imagen-1024.png`, que también crea los de Android/iOS.)
"""
from pathlib import Path
from PIL import Image, ImageDraw

DESTINO = Path(__file__).resolve().parent.parent / "src-tauri" / "icons"
S = 1024  # se dibuja grande y se reduce


def dibujar() -> Image.Image:
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    # Fondo: cuadrado redondeado con degradado vertical índigo -> violeta.
    fondo = Image.new("RGBA", (S, S))
    fd = ImageDraw.Draw(fondo)
    for y in range(S):
        t = y / (S - 1)
        c = (int(79 + (147 - 79) * t), int(70 + (51 - 70) * t), int(229 + (234 - 229) * t), 255)
        fd.line([(0, y), (S, y)], fill=c)
    mascara = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mascara).rounded_rectangle([40, 40, S - 40, S - 40], radius=220, fill=255)
    im.paste(fondo, (0, 0), mascara)
    # Dos hojas: la de atrás (origen) y la de delante (destino).
    d.rounded_rectangle([230, 200, 600, 680], radius=48, fill=(255, 255, 255, 110))
    d.rounded_rectangle([420, 340, 790, 820], radius=48, fill=(255, 255, 255, 255))
    for i, ancho in enumerate([260, 220, 260, 180]):
        y = 440 + i * 80
        d.rounded_rectangle([480, y, 480 + ancho, y + 30], radius=15, fill=(99, 72, 232, 255))
    # Flecha de conversión.
    d.line([(270, 760), (360, 760)], fill=(255, 255, 255, 255), width=46)
    d.polygon([(350, 700), (420, 760), (350, 820)], fill=(255, 255, 255, 255))
    return im


def main() -> None:
    DESTINO.mkdir(parents=True, exist_ok=True)
    grande = dibujar()
    def tam(n: int) -> Image.Image:
        return grande.resize((n, n), Image.LANCZOS)
    tam(32).save(DESTINO / "32x32.png")
    tam(128).save(DESTINO / "128x128.png")
    tam(256).save(DESTINO / "128x128@2x.png")
    tam(512).save(DESTINO / "icon.png")
    for n in (30, 44, 71, 89, 107, 142, 150, 284, 310):  # Tienda de Windows
        tam(n).save(DESTINO / f"Square{n}x{n}Logo.png")
    tam(50).save(DESTINO / "StoreLogo.png")
    tam(256).save(DESTINO / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    tam(1024).save(DESTINO / "icon.icns")
    print("iconos en", DESTINO)


if __name__ == "__main__":
    main()
