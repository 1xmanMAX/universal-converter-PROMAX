#!/usr/bin/env python3
"""Compara, glifo a glifo, el carácter que lee ucx con el de pdfium y el de poppler (pdftotext).

    python3 -I auditar_caracteres.py --ucx BIN CARPETA_O_PDF... [--todo]

ucx escribe sus glifos con UCX_PDF_GLIFOS=1; los de pdfium se buscan en el mismo origen; donde
discrepan se mira qué da pdftotext en la palabra de ese sitio. Una línea por (fuente, código,
ucx, pdfium): cuántas veces, en cuántos PDF y a cuál de los dos da la razón pdftotext. Quién la
tiene de verdad se decide mirando el nombre del glifo o su dibujo.
"""
import argparse, collections, ctypes, glob, html, os, re, subprocess, sys, tempfile, unicodedata


def igual(a, b):
    n = lambda s: unicodedata.normalize("NFKC", s).strip()
    return n(a) == n(b)


def glifos_ucx(ucx, pdf):
    with tempfile.TemporaryDirectory() as d:
        r = subprocess.run([ucx, pdf, os.path.join(d, "s.txt")], capture_output=True, env={**os.environ, "UCX_PDF_GLIFOS": "1"}, timeout=600)
    out = collections.defaultdict(list)
    for l in r.stderr.decode("utf-8", "replace").split("\n"):
        c = l.split("\t")
        if len(c) == 9 and c[0] == "glifo":
            out[int(c[1])].append((c[2], int(c[3]), c[4], float(c[5]), float(c[6]), float(c[7]), float(c[8])))
    return out


def glifos_pdfium(pdf):
    import pypdfium2 as p
    import pypdfium2.raw as r
    d = p.PdfDocument(pdf)
    for i in range(len(d)):
        pg = d[i]
        t = pg.get_textpage()
        x0, y0, x1, y1 = pg.get_cropbox()
        giro = pg.get_rotation()
        rej = collections.defaultdict(list)
        x, y = ctypes.c_double(), ctypes.c_double()
        for k in range(r.FPDFText_CountChars(t.raw)):
            if r.FPDFText_IsGenerated(t.raw, k) == 1:
                continue
            r.FPDFText_GetCharOrigin(t.raw, k, x, y)
            X, Y = x.value - x0, y1 - y.value
            if giro == 90:
                X, Y = y.value - y0, x.value - x0
            elif giro == 180:
                X, Y = x1 - x.value, y.value - y0
            elif giro == 270:
                X, Y = y1 - y.value, x1 - x.value
            rej[(round(X), round(Y))].append((X, Y, chr(r.FPDFText_GetUnicode(t.raw, k))))
        yield i + 1, rej


def palabras_poppler(pdf):
    t = subprocess.run(["pdftotext", "-bbox", pdf, "-"], capture_output=True).stdout.decode("utf-8", "replace")
    out = []
    for pg in t.split("<page ")[1:]:
        out.append([(float(a), float(b), float(c), float(d), html.unescape(w)) for a, b, c, d, w in
                    re.findall(r'<word xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="([-\d.]+)">(.*?)</word>', pg)])
    return out


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--ucx", required=True)
    a.add_argument("rutas", nargs="+")
    o = a.parse_args()
    pdfs = [f for r in o.rutas for f in (sorted(glob.glob(os.path.join(r, "*.pdf"))) if os.path.isdir(r) else [r])]
    dis = collections.Counter()
    docs = collections.defaultdict(set)
    voto = collections.defaultdict(collections.Counter)
    donde = {}
    total = sin_par = 0
    for pdf in pdfs:
        n = os.path.basename(pdf)[:-4]
        try:
            pop = palabras_poppler(pdf)
            if sum(map(len, pop)) < 20:
                continue  # un escaneo: no hay capa de texto que comparar
            mios = glifos_ucx(o.ucx, pdf)
            for pag, rej in glifos_pdfium(pdf):
                for ps, cod, c, x, y, tam, ancho in mios.get(pag, []):
                    if not c.strip():
                        continue
                    total += 1
                    cand = [g for dx in (-1, 0, 1) for dy in (-1, 0, 1) for g in rej.get((round(x) + dx, round(y) + dy), []) if abs(g[0] - x) < 0.6 and abs(g[1] - y) < 0.6]
                    cand = [g for g in cand if g[2].strip()] or cand
                    if not cand:
                        sin_par += 1
                        continue
                    if any(igual(g[2], c) or c.startswith(g[2]) for g in cand):
                        continue
                    p = min(cand, key=lambda g: abs(g[0] - x) + abs(g[1] - y))[2]
                    k = (ps, cod, c, p)
                    dis[k] += 1
                    docs[k].add(n)
                    donde.setdefault(k, f"{n} p{pag} ({x:.0f},{y:.0f})")
                    cx, cy = x + ancho / 2, y - 0.25 * tam
                    w = next((w[4] for w in (pop[pag - 1] if pag <= len(pop) else []) if w[0] - 0.5 <= cx <= w[2] + 0.5 and w[1] - 1 <= cy <= w[3] + 1), "")
                    W = unicodedata.normalize("NFKC", w)
                    voto[k]["ucx" if unicodedata.normalize("NFKC", c) in W else "pdfium" if p.strip() and p in W else "otro:" + w[:12]] += 1
        except Exception as e:
            print("#", n, repr(e), file=sys.stderr)
    print(f"# {total} glifos, {sum(dis.values())} discrepan, {sin_par} sin par en pdfium")
    for k, v in sorted(dis.items(), key=lambda x: (x[0][0], x[0][1])):
        ps, cod, c, p = k
        u = "+".join(f"U+{ord(z):04X}" for z in c)
        print(f"{ps}\t{cod}\tucx={c!r} {u}\tpdfium={p!r} U+{ord(p):04X}\t{v}\t{len(docs[k])} pdf\t{dict(voto[k].most_common(3))}\t{donde[k]}")


main()
