"""Prepara el corpus del banco de fidelidad a partir de corpus.tsv.

    python3 -I pruebas/fidelidad/preparar_corpus.py DIR_CORPUS [--forzar] [--solo id1,id2] [--manifiesto otro.tsv]

- url:      descarga (curl) a DIR_CORPUS/_descargas/ y recorta a las páginas pedidas (pypdf).
- repo:/pdfs: copia desde el repo o desde $UCX_PDFS (por defecto <scratchpad>/pdfs).
- sintetico: llama a generar_sinteticos.py.
- escaneo:  rasteriza el PDF de origen (pdftoppm, gris) con giro, ruido, desenfoque y JPEG
            (PIL + numpy) y lo envuelve en un PDF solo-imagen. Guarda <id>.verdad.pdf con las
            páginas de origen: es la referencia de texto para las métricas.
Descargas y PDF son datos no confiables: viven en DIR_CORPUS, los scripts aquí.
"""
import os, random, shutil, subprocess, sys

AQUI = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(AQUI))
# Se fijan en main() (el módulo también se importa desde medir.py solo por leer_manifiesto).
DEST = DESC = SOLO = None
FORZAR = False
# Carpeta con PDF locales de referencia (origen «pdfs:»).
PDFS = os.environ.get("UCX_PDFS", "/tmp/claude-0/s/130501729666/scratchpad/pdfs")


def leer_manifiesto(ruta=os.path.join(AQUI, "corpus.tsv")):
    filas = []
    cab = None
    for l in open(ruta, encoding="utf-8"):
        if l.startswith("#") or not l.strip():
            continue
        c = l.rstrip("\n").split("\t")
        if cab is None:
            cab = c
            continue
        c += [""] * (len(cab) - len(c))
        filas.append(dict(zip(cab, c)))
    return filas


def rango(txt, n):
    if not txt:
        return list(range(n))
    out = []
    for parte in txt.split(","):
        if "-" in parte:
            a, b = parte.split("-")
            out += list(range(int(a) - 1, min(int(b), n)))
        else:
            if int(parte) <= n:
                out.append(int(parte) - 1)
    return out


def recortar(src, dst, paginas):
    from pypdf import PdfReader, PdfWriter
    r = PdfReader(src)
    if r.is_encrypted:
        r.decrypt("")
    idx = rango(paginas, len(r.pages))
    if not paginas:
        shutil.copy(src, dst)
        return
    w = PdfWriter()
    for i in idx:
        w.add_page(r.pages[i])
    with open(dst, "wb") as f:
        w.write(f)


def descargar(url, dst):
    if os.path.exists(dst) and os.path.getsize(dst) > 0 and not FORZAR:
        return True
    r = subprocess.run(["curl", "-sL", "--fail", "--max-time", "180", "-A", "Mozilla/5.0", "-o", dst, url])
    if r.returncode != 0 or not open(dst, "rb").read(5).startswith(b"%PDF"):
        print("  FALLÓ la descarga", url)
        if os.path.exists(dst):
            os.remove(dst)
        return False
    return True


def escanear(src, dst, verdad, paginas, notas):
    import numpy as np
    from PIL import Image, ImageFilter
    p = dict(kv.split("=") for kv in notas.split(";") if "=" in kv)
    dpi, rot, ruido, q = int(p.get("dpi", 200)), float(p.get("rot", 0)), float(p.get("ruido", 6)), int(p.get("jpeg", 60))
    recortar(src, verdad, paginas)
    tmp = dst + ".d"
    shutil.rmtree(tmp, ignore_errors=True)
    os.makedirs(tmp)
    subprocess.run(["pdftoppm", "-r", str(dpi), "-gray", "-png", verdad, os.path.join(tmp, "p")], check=True, timeout=300)
    rnd = np.random.default_rng(7)
    ims = []
    for f in sorted(os.listdir(tmp)):
        im = Image.open(os.path.join(tmp, f)).convert("L")
        im = im.rotate(rot, resample=Image.BICUBIC, expand=False, fillcolor=255)
        im = im.filter(ImageFilter.GaussianBlur(0.6 * dpi / 200))
        a = np.asarray(im).astype(np.float32)
        a = a * 0.92 + 10 + rnd.normal(0, ruido, a.shape)  # papel algo gris + ruido
        a[rnd.random(a.shape) < 0.0005] = 0  # motas
        im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
        j = os.path.join(tmp, f + ".jpg")
        im.save(j, quality=q)
        ims.append(Image.open(j))
    ims[0].save(dst, "PDF", resolution=dpi, save_all=True, append_images=ims[1:])
    shutil.rmtree(tmp, ignore_errors=True)


def main():
    global DEST, DESC, SOLO, FORZAR
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    DEST = os.path.abspath(sys.argv[1])
    FORZAR = "--forzar" in sys.argv
    SOLO = set(sys.argv[sys.argv.index("--solo") + 1].split(",")) if "--solo" in sys.argv else None
    DESC = os.path.join(DEST, "_descargas")
    os.makedirs(DESC, exist_ok=True)
    filas = leer_manifiesto(sys.argv[sys.argv.index("--manifiesto") + 1]) if "--manifiesto" in sys.argv else leer_manifiesto()
    sint = [f["id"] for f in filas if f["origen"] == "sintetico" and (SOLO is None or f["id"] in SOLO)
            and (FORZAR or not os.path.exists(os.path.join(DEST, f["id"] + ".pdf")))]
    # Texto del Quijote para lo_quijote (Gutenberg, dominio público)
    if "lo_quijote" in sint:
        descargar_txt = os.path.join(DEST, "_quijote.txt")
        if not os.path.exists(descargar_txt):
            subprocess.run(["curl", "-sL", "--max-time", "120", "-o", descargar_txt, "https://www.gutenberg.org/cache/epub/2000/pg2000.txt"])
    if sint:
        subprocess.run([sys.executable, "-I", os.path.join(AQUI, "generar_sinteticos.py"), DEST, "--solo", ",".join(sint)])
    for f in filas:
        i, o = f["id"], f["origen"]
        if SOLO is not None and i not in SOLO:
            continue
        dst = os.path.join(DEST, i + ".pdf")
        if os.path.exists(dst) and not FORZAR:
            continue
        try:
            if o == "url":
                bruto = os.path.join(DESC, i + ".pdf")
                if descargar(f["fuente"], bruto):
                    recortar(bruto, dst, f["paginas"])
            elif o.startswith("repo:"):
                recortar(os.path.join(REPO, o[5:]), dst, f["paginas"])
            elif o.startswith("pdfs:"):
                recortar(os.path.join(PDFS, o[5:]), dst, f["paginas"])
        except Exception as e:
            print("  FALLÓ", i, repr(e))
            continue
        if os.path.exists(dst):
            print("listo", i)
    # Escaneos al final: necesitan su origen.
    for f in filas:
        i, o = f["id"], f["origen"]
        if not o.startswith("escaneo:") or (SOLO is not None and i not in SOLO):
            continue
        dst = os.path.join(DEST, i + ".pdf")
        if os.path.exists(dst) and not FORZAR:
            continue
        src = os.path.join(DEST, o[8:] + ".pdf")
        if not os.path.exists(src):
            print("  falta el origen de", i)
            continue
        try:
            escanear(src, dst, os.path.join(DEST, i + ".verdad.pdf"), f["paginas"], f["notas"])
            print("escaneado", i)
        except Exception as e:
            print("  FALLÓ", i, repr(e))
    faltan = [f["id"] for f in filas if not os.path.exists(os.path.join(DEST, f["id"] + ".pdf"))]
    print(f"{len(filas) - len(faltan)}/{len(filas)} documentos listos" + (f"; faltan: {', '.join(faltan)}" if faltan else ""))


if __name__ == "__main__":
    main()
