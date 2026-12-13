"""Imagen lado a lado: original (izquierda) y resultado de ucx renderizado por LibreOffice (derecha).

    python3 -I pruebas/fidelidad/lado_a_lado.py run.json ID [--formato docx] [--paginas 1,3] [--ppp 60] [--salida X.png]
    python3 -I pruebas/fidelidad/lado_a_lado.py run.json --peores 10 [--dir DIR]

Lee el corpus y la carpeta de trabajo de run.json. Por defecto elige las 3 páginas con menos
«tinta» común (las más distintas). Una fila por página; banda roja si falta la página en el resultado.
"""
import argparse, json, os, subprocess, tempfile
from PIL import Image, ImageDraw, ImageFont


def pagina_png(pdf, n, ppp, tmp, et):
    base = os.path.join(tmp, f"{et}{n}")
    subprocess.run(["pdftoppm", "-r", str(ppp), "-f", str(n), "-l", str(n), "-singlefile", "-png", pdf, base],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
    return Image.open(base + ".png").convert("RGB") if os.path.exists(base + ".png") else None


def componer(orig, res, paginas, ppp, salida, titulo):
    tmp = tempfile.mkdtemp(prefix="lal_")
    try:
        f = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 14)
    except Exception:
        f = ImageFont.load_default()
    filas = []
    for n in paginas:
        a = pagina_png(orig, n, ppp, tmp, "a")
        b = pagina_png(res, n, ppp, tmp, "b") if res else None
        if a is None:
            continue
        if b is None:
            b = Image.new("RGB", a.size, (255, 200, 200))
            ImageDraw.Draw(b).text((10, 10), "FALTA LA PÁGINA", fill="red", font=f)
        h = max(a.height, b.height)
        fila = Image.new("RGB", (a.width + b.width + 12, h + 20), "white")
        fila.paste(a, (0, 20)); fila.paste(b, (a.width + 12, 20))
        d = ImageDraw.Draw(fila)
        d.rectangle([a.width + 2, 0, a.width + 9, h + 20], fill=(220, 0, 0))
        d.text((4, 2), f"original p.{n}", fill="black", font=f)
        d.text((a.width + 16, 2), f"ucx → LibreOffice p.{n}", fill="black", font=f)
        filas.append(fila)
    if not filas:
        return None
    W = max(x.width for x in filas)
    H = sum(x.height for x in filas) + 24
    img = Image.new("RGB", (W, H), (235, 235, 235))
    ImageDraw.Draw(img).text((4, 4), titulo, fill="black", font=f)
    y = 24
    for x in filas:
        img.paste(x, (0, y)); y += x.height
    img.save(salida)
    return salida


def para(datos, id_, formato, paginas, ppp, salida):
    r = next(r for r in datos["docs"] if r["id"] == id_ and r["formato"] == formato)
    corpus, trabajo = datos["meta"]["corpus"], datos["meta"]["trabajo"]
    orig = os.path.join(corpus, id_ + ".pdf")
    res = os.path.join(trabajo, id_, formato, id_ + ".pdf")
    res = res if os.path.exists(res) else None
    if not paginas:
        t = r.get("tinta_por_pagina") or []
        paginas = sorted(sorted(range(1, len(t) + 1), key=lambda i: t[i - 1])[:3]) if t else [1, 2, 3][: r.get("paginas_orig", 1)]
    tit = (f"{id_} [{r['categoria']}] {formato}: punt {r.get('puntuacion')}  pág {r.get('paginas_orig')}→{r.get('paginas_res')}  "
           f"cer {r.get('cer')}  f1 {r.get('f1')}  tau {r.get('tau')}  tinta {r.get('tinta_iou')}")
    return componer(orig, res, paginas, ppp, salida, tit)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("run")
    ap.add_argument("id", nargs="?")
    ap.add_argument("--formato", default="docx")
    ap.add_argument("--paginas")
    ap.add_argument("--ppp", type=int, default=60)
    ap.add_argument("--salida")
    ap.add_argument("--peores", type=int)
    ap.add_argument("--dir")
    a = ap.parse_args()
    datos = json.load(open(a.run))
    pag = [int(x) for x in a.paginas.split(",")] if a.paginas else None
    if a.peores:
        d = a.dir or os.path.join(os.path.dirname(os.path.abspath(a.run)), "lado_a_lado")
        os.makedirs(d, exist_ok=True)
        rs = sorted((r for r in datos["docs"] if r["formato"] == a.formato and r["ok"] and r.get("puntuacion") is not None), key=lambda r: r["puntuacion"])
        for r in rs[: a.peores]:
            print(para(datos, r["id"], a.formato, pag, a.ppp, os.path.join(d, f"{r['id']}.{a.formato}.png")))
    else:
        print(para(datos, a.id, a.formato, pag, a.ppp, a.salida or f"{a.id}.{a.formato}.png"))


if __name__ == "__main__":
    main()
