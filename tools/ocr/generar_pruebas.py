#!/usr/bin/env python3
"""Genera las imágenes de prueba del OCR (crates/ucx-ocr/tests/ocr.rs).

    python3 tools/ocr/generar_pruebas.py [carpeta]   # por defecto target/agente-ocr/pruebas-ocr

Escribe, junto a cada imagen, un .txt con el texto exacto que contiene (la «verdad»), para
medir la tasa de error de caracteres (CER):

* es_300.png   – párrafo en español (tildes, ñ, ¿?, ¡!) a 300 ppp, Liberation Serif 11 pt.
* en_300.png   – párrafo en inglés a 300 ppp, Liberation Sans 11 pt.
* es_ruido.jpg – el español girado 2,5°, con ruido y JPEG de calidad 60 (un escaneo regular).
* es_150.png   – el español a 150 ppp (un escaneo barato).
* escaneo.pdf  – PDF solo de imágenes (dos páginas: español e inglés), como el de un escáner.

Solo necesita Pillow. Las letras se buscan en las carpetas habituales de Linux; si no hay
Liberation, usa DejaVu.
"""
import os
import random
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ES = (
    "Informe técnico de la reunión anual\n"
    "La construcción del puente comenzó en enero y terminará el próximo año.\n"
    "El niño señaló que la canción más difícil fue la última. ¿Cuándo llegará\n"
    "el camión con los materiales? ¡Qué sorpresa tan agradable! La compañía\n"
    "pagó 1.250,75 euros por el diseño de la señalización del área pública.\n"
    "Según el análisis, la información crítica está en la página número 12.\n"
    "También se revisó la ubicación, la dirección y el teléfono de contacto.\n"
    "Mañana a las 9:30 habrá una sesión sobre educación y investigación."
)
EN = (
    "Quarterly Engineering Report\n"
    "The bridge construction started in January and will finish next year.\n"
    "Our team reviewed 42 proposals, approved 17 of them and rejected the rest.\n"
    "Total cost: $1,250.75 (including taxes). Contact: info@example.com\n"
    "The quick brown fox jumps over the lazy dog near the riverbank.\n"
    "Please send the signed forms before Friday, March 3rd, at 5:00 PM.\n"
    "Section 4.2 describes the testing procedure and acceptance criteria."
)

CARPETAS = ["/usr/share/fonts/truetype/liberation", "/usr/share/fonts/liberation", "/usr/share/fonts/truetype/dejavu", "/Library/Fonts", "C:/Windows/Fonts"]


def letra(nombres, tam_px):
    for c in CARPETAS:
        for n in nombres:
            p = os.path.join(c, n)
            if os.path.exists(p):
                return ImageFont.truetype(p, tam_px)
    return ImageFont.load_default(tam_px)


def pagina(texto, ppp, serif, puntos=11):
    """Una hoja A4 blanca con el texto (el primer renglón como título, más grande)."""
    ancho, alto = int(8.27 * ppp), int(11.69 * ppp)
    im = Image.new("L", (ancho, alto), 255)
    d = ImageDraw.Draw(im)
    nombres = ["LiberationSerif-Regular.ttf", "DejaVuSerif.ttf"] if serif else ["LiberationSans-Regular.ttf", "DejaVuSans.ttf"]
    titulo = letra(["LiberationSans-Bold.ttf", "DejaVuSans-Bold.ttf"], int(16 * ppp / 72))
    cuerpo = letra(nombres, int(puntos * ppp / 72))
    x, y = int(ppp), int(ppp)
    for i, renglon in enumerate(texto.split("\n")):
        f = titulo if i == 0 else cuerpo
        d.text((x, y), renglon, font=f, fill=0)
        y += int((24 if i == 0 else puntos * 1.5) * ppp / 72)
    return im


def ensuciar(im, grados, semilla=7):
    random.seed(semilla)
    im = im.rotate(grados, resample=Image.BICUBIC, expand=False, fillcolor=255)
    im = im.filter(ImageFilter.GaussianBlur(0.6))
    px = im.load()
    w, h = im.size
    for _ in range(w * h // 150):
        x, y = random.randrange(w), random.randrange(h)
        px[x, y] = random.choice((0, 90, 170))
    return im


def main():
    raiz = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    sal = sys.argv[1] if len(sys.argv) > 1 else os.path.join(raiz, "target", "agente-ocr", "pruebas-ocr")
    os.makedirs(sal, exist_ok=True)

    def guardar(nombre, im, texto, **kw):
        im.save(os.path.join(sal, nombre), dpi=kw.pop("dpi", (300, 300)), **kw)
        with open(os.path.join(sal, os.path.splitext(nombre)[0] + ".txt"), "w", encoding="utf-8") as f:
            f.write(texto)

    es = pagina(ES, 300, serif=True)
    en = pagina(EN, 300, serif=False)
    guardar("es_300.png", es, ES)
    guardar("en_300.png", en, EN)
    guardar("es_ruido.jpg", ensuciar(es, 2.5).convert("RGB"), ES, quality=60)
    guardar("es_150.png", pagina(ES, 150, serif=True), ES, dpi=(150, 150))
    # Un PDF de escáner: cada página es solo una imagen (JPEG) a 200 ppp.
    p1 = ensuciar(pagina(ES, 200, serif=True), 0.8).convert("RGB")
    p2 = pagina(EN, 200, serif=False).convert("RGB")
    p1.save(os.path.join(sal, "escaneo.pdf"), save_all=True, append_images=[p2], resolution=200.0)
    with open(os.path.join(sal, "escaneo.txt"), "w", encoding="utf-8") as f:
        f.write(ES + "\n\u000c" + EN)
    print(sal)


if __name__ == "__main__":
    main()
