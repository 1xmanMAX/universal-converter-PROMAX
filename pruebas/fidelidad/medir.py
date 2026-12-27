"""Banco de fidelidad: convierte cada PDF del corpus con ucx y mide cuánto se parece el resultado.

    python3 -I pruebas/fidelidad/medir.py --corpus DIR --salida run.json [opciones]
    python3 -I pruebas/fidelidad/medir.py --resumen run.json
    python3 -I pruebas/fidelidad/medir.py --comparar runA.json runB.json [--umbral 0.02]

Opciones de medición:
    --ucx BIN           binario de ucx (o $UCX; por defecto target/release/ucx del repo)
    --formatos LISTA    docx,xlsx,pptx,html (por defecto todos; xlsx solo en documentos con tablas,
                        pptx solo en diapositivas, salvo --todos-los-formatos)
    --solo ids          solo esos documentos (separados por comas)
    --categorias LISTA  solo esas categorías
    --procesos N        procesos en paralelo (4)
    --trabajo DIR       carpeta de trabajo (resultados intermedios; por defecto junto a --salida)
    --timeout S         tiempo máximo por conversión y por renderizado (180)

Ver LEEME.md para la definición de cada métrica.
"""
import argparse, datetime, html, json, os, re, shutil, statistics, subprocess, sys, time, unicodedata, zipfile
from collections import Counter
from multiprocessing import Pool

AQUI = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(AQUI))

# ------------------------------------------------------------------ utilidades


def ejecutar(orden, timeout, env=None, stderr_a=None):
    """Ejecuta sin lanzar excepción. Devuelve (código, segundos, stderr). Código -9 = timeout."""
    t = time.time()
    err = open(stderr_a, "wb") if stderr_a else subprocess.PIPE
    try:
        p = subprocess.run(orden, stdout=subprocess.DEVNULL, stderr=err, timeout=timeout, env=env)
        cod = p.returncode
        txt = p.stderr.decode("utf-8", "replace") if not stderr_a else ""
    except subprocess.TimeoutExpired:
        cod, txt = -9, "timeout"
    except Exception as e:  # binario ausente, etc.
        cod, txt = -1, repr(e)
    finally:
        if stderr_a:
            err.close()
    return cod, time.time() - t, txt


def paginas_pdf(ruta):
    try:
        out = subprocess.run(["pdfinfo", ruta], capture_output=True, timeout=60).stdout.decode("utf-8", "replace")
        m = re.search(r"^Pages:\s+(\d+)", out, re.M)
        return int(m.group(1)) if m else 0
    except Exception:
        return 0


def normalizar(t):
    t = unicodedata.normalize("NFKC", t).replace("­", "").replace("�", "")
    t = re.sub(r"(\w)-\n(\w)", r"\1\2", t)  # guiones de fin de línea
    return " ".join(t.split())


def texto_pdf(ruta):
    try:
        out = subprocess.run(["pdftotext", "-enc", "UTF-8", ruta, "-"], capture_output=True, timeout=120).stdout
        return normalizar(out.decode("utf-8", "replace"))
    except Exception:
        return ""


def palabras(t):
    return re.findall(r"\w+", t.lower())


def levenshtein(a, b):
    """Distancia de edición (Myers/Hyyrö, bit-paralela con enteros grandes): O(len(b)·len(a)/64).
    Sirve para cadenas o listas de símbolos hashables."""
    if len(a) < len(b):
        a, b = b, a
    if not b:
        return len(a)
    # patrón = la más corta (b): menos bits por operación
    peq = {}
    for i, c in enumerate(b):
        peq[c] = peq.get(c, 0) | (1 << i)
    m = len(b)
    mask = (1 << m) - 1
    hb = 1 << (m - 1)
    pv, mv, score = mask, 0, m
    for c in a:
        eq = peq.get(c, 0)
        xv = eq | mv
        xh = (((eq & pv) + pv) ^ pv) | eq
        ph = mv | (~(xh | pv) & mask)
        mh = pv & xh
        if ph & hb:
            score += 1
        elif mh & hb:
            score -= 1
        ph = ((ph << 1) | 1) & mask
        mh = (mh << 1) & mask
        pv = mh | (~(xv | ph) & mask)
        mv = ph & xv
    return score


def inversiones(v):
    """Número de inversiones (merge sort)."""
    if len(v) < 2:
        return v, 0
    m = len(v) // 2
    a, x = inversiones(v[:m])
    b, y = inversiones(v[m:])
    out, i, j, inv = [], 0, 0, x + y
    while i < len(a) and j < len(b):
        if a[i] <= b[j]:
            out.append(a[i]); i += 1
        else:
            out.append(b[j]); j += 1; inv += len(a) - i
    out += a[i:] + b[j:]
    return out, inv


def unicas(ws):
    c = Counter(ws)
    return {w: i for i, w in enumerate(ws) if c[w] == 1 and len(w) > 2}


def metricas_texto(ref, res):
    """CER, WER, F1 de palabras (bolsa), y orden de lectura (tau de Kendall de palabras únicas)."""
    if not ref:
        return {}
    LIM = 120000  # caracteres; los PDF del banco no suelen pasar de aquí
    r, s = ref[:LIM], res[:LIM]
    cer = min(1.0, levenshtein(r, s) / max(1, len(r)))
    wr, ws = palabras(r), palabras(s)
    ids = {}
    wer = min(1.0, levenshtein([ids.setdefault(w, len(ids)) for w in wr], [ids.setdefault(w, len(ids)) for w in ws]) / max(1, len(wr)))
    cr, cs = Counter(wr), Counter(ws)
    comun = sum((cr & cs).values())
    prec = comun / max(1, sum(cs.values()))
    rec = comun / max(1, sum(cr.values()))
    f1 = 2 * prec * rec / (prec + rec) if prec + rec else 0.0
    ur, us = unicas(wr), unicas(ws)
    comunes = sorted((ur[w], us[w]) for w in ur if w in us)
    tau = None
    if len(comunes) >= 5:
        n = len(comunes)
        _, inv = inversiones([p for _, p in comunes])
        tau = 1 - 2 * inv / (n * (n - 1) / 2)
    return {"cer": round(cer, 4), "wer": round(wer, 4), "f1": round(f1, 4), "prec": round(prec, 4), "rec": round(rec, 4),
            "tau": None if tau is None else round(tau, 4), "palabras_ref": len(wr), "palabras_res": len(ws)}


# ------------------------------------------------------------------ posiciones de palabras


def cajas_palabras(ruta):
    """[(pagina, x_centro, y_centro, palabra)] y tamaños de página, de pdftotext -bbox-layout."""
    try:
        out = subprocess.run(["pdftotext", "-bbox-layout", "-enc", "UTF-8", ruta, "-"], capture_output=True, timeout=180).stdout.decode("utf-8", "replace")
    except Exception:
        return [], []
    res, tams, pag = [], [], -1
    for m in re.finditer(r'<page width="([\d.]+)" height="([\d.]+)">|<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>', out):
        if m.group(1):
            pag += 1
            tams.append((float(m.group(1)), float(m.group(2))))
        else:
            x0, y0, x1, y1 = (float(m.group(k)) for k in range(3, 7))
            for w in palabras(html.unescape(m.group(7))):
                res.append((pag, (x0 + x1) / 2, (y0 + y1) / 2, w))
    return res, tams


def metricas_posicion(ref_pdf, res_pdf):
    a, _ = cajas_palabras(ref_pdf)
    b, _ = cajas_palabras(res_pdf)
    ca, cb = Counter(w for *_, w in a), Counter(w for *_, w in b)
    pa = {w: (p, x, y) for p, x, y, w in a if ca[w] == 1 and len(w) > 2}
    pb = {w: (p, x, y) for p, x, y, w in b if cb[w] == 1 and len(w) > 2}
    comunes = [w for w in pa if w in pb]
    if len(comunes) < 5:
        return {}
    misma = [w for w in comunes if pa[w][0] == pb[w][0]]
    d = [((pa[w][1] - pb[w][1]) ** 2 + (pa[w][2] - pb[w][2]) ** 2) ** 0.5 for w in misma]
    return {"misma_pag": round(len(misma) / len(comunes), 4), "desplaz_pt": round(statistics.mean(d), 1) if d else None,
            "desplaz_mediana_pt": round(statistics.median(d), 1) if d else None, "palabras_situadas": len(comunes)}


# ------------------------------------------------------------------ visual


def renderizar(ruta, dirsal, prefijo, ppp=50):
    os.makedirs(dirsal, exist_ok=True)
    subprocess.run(["pdftoppm", "-r", str(ppp), "-gray", "-png", ruta, os.path.join(dirsal, prefijo)],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=300)
    return sorted((os.path.join(dirsal, f) for f in os.listdir(dirsal) if f.startswith(prefijo + "-") and f.endswith(".png")),
                  key=lambda p: int(re.search(r"-(\d+)\.png$", p).group(1)))


def caja_suma(a, k=7):
    import numpy as np
    p = k // 2
    a = np.pad(a, p, mode="edge")
    c = a.cumsum(0).cumsum(1)
    c = np.pad(c, ((1, 0), (1, 0)))
    return (c[k:, k:] - c[:-k, k:] - c[k:, :-k] + c[:-k, :-k]) / (k * k)


def ssim(a, b):
    C1, C2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    ma, mb = caja_suma(a), caja_suma(b)
    saa = caja_suma(a * a) - ma * ma
    sbb = caja_suma(b * b) - mb * mb
    sab = caja_suma(a * b) - ma * mb
    m = ((2 * ma * mb + C1) * (2 * sab + C2)) / ((ma * ma + mb * mb + C1) * (saa + sbb + C2))
    return float(m.mean())


def metricas_visuales(ref_pdf, res_pdf, dirtrab):
    try:
        import numpy as np
        from PIL import Image, ImageFilter
    except Exception:
        return {}
    ra = renderizar(ref_pdf, dirtrab, "ref")
    rb = renderizar(res_pdf, dirtrab, "res")
    if not ra:
        return {}
    ss, ti, tam_dif = [], [], 0
    for i, fa in enumerate(ra):
        if i >= len(rb):
            ss.append(0.0); ti.append(0.0)
            continue
        A = Image.open(fa).convert("L")
        B = Image.open(rb[i]).convert("L")
        if abs(A.width / A.height - B.width / B.height) > 0.03 or abs(A.width - B.width) > 0.03 * A.width:
            tam_dif += 1
        B = B.resize(A.size, Image.BILINEAR)
        A = A.filter(ImageFilter.GaussianBlur(1.5)); B = B.filter(ImageFilter.GaussianBlur(1.5))
        a = np.asarray(A, dtype=np.float64); b = np.asarray(B, dtype=np.float64)
        ss.append(ssim(a, b))
        # «tinta»: zonas con contenido, dilatadas 3x3; IoU entre original y resultado
        ma = np.asarray(Image.fromarray((a < 215).astype(np.uint8) * 255).filter(ImageFilter.MaxFilter(3))) > 0
        mb = np.asarray(Image.fromarray((b < 215).astype(np.uint8) * 255).filter(ImageFilter.MaxFilter(3))) > 0
        u = (ma | mb).sum()
        ti.append(float((ma & mb).sum() / u) if u else 1.0)
    return {"ssim": round(statistics.mean(ss), 4), "tinta_iou": round(statistics.mean(ti), 4), "ssim_min": round(min(ss), 4),
            "tinta_por_pagina": [round(x, 3) for x in ti], "paginas_tam_distinto": tam_dif}


# ------------------------------------------------------------------ estructura de la salida


def leer_zip(ruta, patron):
    try:
        z = zipfile.ZipFile(ruta)
    except Exception:
        return {}
    return {n: z.read(n).decode("utf-8", "replace") for n in z.namelist() if re.fullmatch(patron, n)}


def estructura_docx(ruta):
    partes = leer_zip(ruta, r"word/(document|header\d*|footer\d*|footnotes)\.xml")
    doc = partes.get("word/document.xml", "")
    todo = "".join(partes.values())
    c = lambda pat, t=doc: len(re.findall(pat, t))
    return {"parrafos": c(r"<w:p[ >]"), "tablas": c(r"<w:tbl>"), "filas": c(r"<w:tr[ >]"), "imagenes": c(r"<pic:pic[ >]"),
            "formas": c(r"<wps:wsp[ >]") + c(r"<v:shape[ >]"), "cuadros_texto": c(r"<w:txbxContent"), "marcos": c(r"<w:framePr"),
            "listas": c(r"<w:numPr>"), "ecuaciones": c(r"<m:oMath[ >]"), "secciones": c(r"<w:sectPr"), "saltos_pagina": c(r'w:type="page"'),
            "cabeceras_pies": sum(1 for n in partes if "header" in n or "footer" in n), "notas_pie": c(r"<w:footnoteReference"),
            "anclas": c(r"<wp:anchor"), "en_linea": c(r"<wp:inline"), "bytes_xml": len(todo)}


def estructura_pptx(ruta):
    p = leer_zip(ruta, r"ppt/slides/slide\d+\.xml")
    t = "".join(p.values())
    c = lambda pat: len(re.findall(pat, t))
    return {"diapositivas": len(p), "imagenes": c(r"<p:pic>"), "formas": c(r"<p:sp>"), "tablas": c(r"<a:tbl>"), "graficos": c(r"chart")}


FORMATOS_INTEGRADOS = {1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 9: "0%", 10: "0.00%", 11: "0.00E+00", 14: "mm-dd-yy",
                       15: "d-mmm-yy", 16: "d-mmm", 17: "mmm-yy", 20: "h:mm", 21: "h:mm:ss", 22: "m/d/yy h:mm",
                       37: "#,##0 ;(#,##0)", 38: "#,##0 ;(#,##0)", 39: "#,##0.00;(#,##0.00)", 40: "#,##0.00;(#,##0.00)", 49: "@"}


def formatos_xlsx(ruta):
    """El código de formato de número de cada estilo de celda (índice de `cellXfs`)."""
    est = leer_zip(ruta, r"xl/styles\.xml").get("xl/styles.xml", "")
    propios = {int(m.group(1)): html.unescape(m.group(2)) for m in re.finditer(r'<numFmt\b[^>]*numFmtId="(\d+)"[^>]*formatCode="([^"]*)"', est)}
    xfs = re.search(r"<cellXfs\b[^>]*>(.*?)</cellXfs>", est, re.S)
    out = []
    for m in re.finditer(r"<xf\b([^>]*)", xfs.group(1) if xfs else ""):
        n = re.search(r'numFmtId="(\d+)"', m.group(1))
        i = int(n.group(1)) if n else 0
        out.append(propios.get(i) or FORMATOS_INTEGRADOS.get(i) or "General")
    return out


def numero_con_formato(v, codigo):
    """El texto que muestra Excel para el número `v` con el formato `codigo` (lo más común:
    miles, decimales, porcentaje, moneda entre comillas, negativos entre paréntesis, fechas)."""
    if not codigo or codigo in ("General", "@"):
        return ("%.10g" % v) if abs(v) < 1e15 else repr(v)
    secciones = re.split(r";(?=(?:[^\"]*\"[^\"]*\")*[^\"]*$)", codigo)
    sec = secciones[1] if v < 0 and len(secciones) > 1 else secciones[0]
    signo = "-" if v < 0 and len(secciones) == 1 else ""
    sec = re.sub(r"\[\$([^\]-]*)(?:-[^\]]*)?\]", lambda m: '"' + m.group(1) + '"', sec)
    sec = re.sub(r"\[[^\]]*\]", "", sec)
    sin_lit = re.sub(r'"[^"]*"|\\.', "", sec)
    if re.search(r"[dmyhs]", sin_lit, re.I) and not re.search(r"[0#]", sin_lit):
        try:
            f = datetime.datetime(1899, 12, 30) + datetime.timedelta(days=float(v))
        except Exception:
            return str(v)
        trad = [("yyyy", "%Y"), ("yy", "%y"), ("mmmm", "%B"), ("mmm", "%b"), ("mm", "%m"), ("m", "%-m"), ("dddd", "%A"),
                ("ddd", "%a"), ("dd", "%d"), ("d", "%-d"), ("hh", "%H"), ("h", "%-H"), ("ss", "%S")]
        out, i, t = "", 0, sec.replace('"', "")
        while i < len(t):
            for k, pf in trad:
                if t[i:i + len(k)].lower() == k:
                    out += f.strftime(pf)
                    i += len(k)
                    break
            else:
                out += t[i]
                i += 1
        return out
    m = re.search(r"[#0?][#0?,]*(?:\.[0?#]+)?%?", sin_lit)
    if not m:
        return str(v)
    patron = m.group(0)
    x = abs(v) * (100 if "%" in sec else 1)
    dec = len(patron.split(".")[1].rstrip("%")) if "." in patron else 0
    num = f"{x:,.{dec}f}" if "," in patron else f"{x:.{dec}f}"
    # El patrón en el código original (con sus literales alrededor).
    lit = lambda t: re.sub(r'"([^"]*)"|\\(.)', lambda q: q.group(1) if q.group(1) is not None else q.group(2), t)
    m2 = re.search(r"[#0?][#0?,]*(?:\.[0?#]+)?", sec)
    a, b = (m2.start(), m2.end()) if m2 else (0, 0)
    return signo + lit(sec[:a]) + num + lit(sec[b:])


def texto_xlsx(ruta):
    z = leer_zip(ruta, r"xl/(sharedStrings|worksheets/sheet\d+)\.xml")
    comp = re.findall(r"<t[^>]*>([^<]*)</t>", z.get("xl/sharedStrings.xml", ""))
    try:
        formatos = formatos_xlsx(ruta)
    except Exception:
        formatos = []
    hojas = [v for k, v in z.items() if "worksheets" in k]
    celdas, txt = 0, []
    for h in hojas:
        for m in re.finditer(r"<c\b([^>]*?)(?:/>|>(.*?)</c>)", h, re.S):
            cuerpo = m.group(2) or ""
            tipo = re.search(r'\bt="(\w+)"', m.group(1))
            v = re.search(r"<v>([^<]*)</v>", cuerpo)
            t = re.findall(r"<t[^>]*>([^<]*)</t>", cuerpo)
            if tipo and tipo.group(1) == "s" and v:
                try:
                    txt.append(comp[int(v.group(1))])
                except (ValueError, IndexError):
                    pass
            elif t:
                txt += t
            elif v:
                # Un número se compara como se ve (con su formato: «3,765.00», «12%»), no como
                # se guarda («3765»).
                est = re.search(r'\bs="(\d+)"', m.group(1))
                codigo = formatos[int(est.group(1))] if est and int(est.group(1)) < len(formatos) else "General"
                try:
                    txt.append(numero_con_formato(float(v.group(1)), codigo) if not tipo or tipo.group(1) == "n" else v.group(1))
                except (ValueError, OverflowError):
                    txt.append(v.group(1))
            else:
                continue
            celdas += 1
    une = "".join(hojas)
    return normalizar(html.unescape(" ".join(txt))), {"hojas": len(hojas), "celdas": celdas, "combinadas": len(re.findall(r"<mergeCell ", une)),
                                                      "imagenes": len(leer_zip(ruta, r"xl/media/.*"))}


def texto_html(ruta):
    try:
        t = open(ruta, encoding="utf-8", errors="replace").read()
    except Exception:
        return "", {}
    est = {"tablas": len(re.findall(r"<table", t, re.I)), "imagenes": len(re.findall(r"<img", t, re.I)), "bytes": len(t)}
    t = re.sub(r"(?is)<(script|style)[^>]*>.*?</\1>", " ", t)
    t = re.sub(r"(?s)<[^>]+>", " ", t)
    return normalizar(html.unescape(t)), est


def imagenes_pdf(ruta):
    try:
        out = subprocess.run(["pdfimages", "-list", ruta], capture_output=True, timeout=60).stdout.decode("utf-8", "replace").splitlines()[2:]
        return sum(1 for l in out if len(l.split()) > 3 and l.split()[2] in ("image", "stencil"))
    except Exception:
        return None


# ------------------------------------------------------------------ una tarea (documento × formato)

OPC = {}


def soffice_pdf(entrada, dirsal, timeout):
    perfil = os.path.join(OPC["trabajo"], "_perfiles", f"lo_{os.getpid()}")
    orden = ["soffice", f"-env:UserInstallation=file://{perfil}", "--headless", "--norestore", "--convert-to", "pdf", "--outdir", dirsal, entrada]
    cod, seg, err = ejecutar(orden, timeout)
    sal = os.path.join(dirsal, os.path.splitext(os.path.basename(entrada))[0] + ".pdf")
    if cod == -9:
        subprocess.run(["pkill", "-f", f"lo_{os.getpid()}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return (sal if os.path.exists(sal) else None), seg, cod


def tarea(arg):
    doc, formato = arg
    r = {"id": doc["id"], "categoria": doc["categoria"], "formato": formato, "ok": False}
    try:
        _tarea(doc, formato, r)
    except Exception as e:
        r["error"] = "excepción del banco: " + repr(e)[:300]
    return r


def _tarea(doc, formato, r):
    corpus, trabajo, ucx, to = OPC["corpus"], OPC["trabajo"], OPC["ucx"], OPC["timeout"]
    pdf = os.path.join(corpus, doc["id"] + ".pdf")
    verdad = os.path.join(corpus, doc["id"] + ".verdad.pdf")
    ref_txt_pdf = verdad if os.path.exists(verdad) else pdf
    d = os.path.join(trabajo, doc["id"], formato)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    sal = os.path.join(d, f"{doc['id']}.{formato}")
    env = dict(os.environ, UCX_DEPURAR="1")
    errf = os.path.join(d, "ucx.stderr")
    cod, seg, _ = ejecutar([ucx, pdf, sal], to, env=env, stderr_a=errf)
    r["t_conv"] = round(seg, 2)
    r["paginas_orig"] = paginas_pdf(pdf)
    if cod != 0 or not os.path.exists(sal) or os.path.getsize(sal) == 0:
        cola = open(errf, "rb").read()[-400:].decode("utf-8", "replace") if os.path.exists(errf) else ""
        r["error"] = ("timeout" if cod == -9 else f"ucx salió con {cod}") + ": " + cola.strip().splitlines()[-1:][0] if cola.strip() else ("timeout" if cod == -9 else f"ucx salió con {cod}")
        return
    r["bytes"] = os.path.getsize(sal)
    ref = texto_pdf(ref_txt_pdf)
    r["texto_ref"] = "verdad" if ref_txt_pdf == verdad else ("capa_texto" if ref else "sin_texto")
    if formato == "docx":
        est = estructura_docx(sal)
        est["imagenes_orig"] = imagenes_pdf(pdf)
        stderr = open(errf, encoding="utf-8", errors="replace").read()
        exactas = set(re.findall(r"^hoja (\d+): EXACTA", stderr, re.M))
        formul = set(re.findall(r"^hoja (\d+): formulario", stderr, re.M))
        est["hojas_exactas"] = len(exactas | formul)
        est["hojas_formulario"] = len(formul)
        est["hojas_riesgo"] = len(re.findall(r"^hoja \d+: flujo.* con riesgo", stderr, re.M))
        r["estructura"] = est
    elif formato == "pptx":
        r["estructura"] = estructura_pptx(sal)
    if formato in ("docx", "pptx"):
        rpdf, seg, cod = soffice_pdf(sal, d, to)
        r["t_render"] = round(seg, 2)
        if not rpdf:
            r["error"] = "LibreOffice no pudo renderizar" + (" (timeout)" if cod == -9 else "")
            return
        r["paginas_res"] = paginas_pdf(rpdf)
        r.update(metricas_texto(ref, texto_pdf(rpdf)))
        r.update(metricas_posicion(ref_txt_pdf, rpdf))
        r.update(metricas_visuales(pdf, rpdf, os.path.join(d, "png")))
        if not OPC.get("conservar_png"):
            shutil.rmtree(os.path.join(d, "png"), ignore_errors=True)
    elif formato == "xlsx":
        t, est = texto_xlsx(sal)
        r["estructura"] = est
        m = metricas_texto(ref, t)
        r.update({k: m[k] for k in ("f1", "prec", "rec", "palabras_ref", "palabras_res") if k in m})  # el orden no aplica a celdas
    elif formato == "html":
        t, est = texto_html(sal)
        r["estructura"] = est
        r.update(metricas_texto(ref, t))
    r["ok"] = True
    r["puntuacion"] = puntuacion(r)


def puntuacion(r):
    """0–100: media de (1−CER), F1, max(τ,0), IoU de tinta y concordancia de páginas (lo que exista)."""
    v = []
    if r.get("cer") is not None:
        v.append(1 - r["cer"])
    if r.get("f1") is not None:
        v.append(r["f1"])
    if r.get("tau") is not None:
        v.append(max(0.0, r["tau"]))
    if r.get("tinta_iou") is not None:
        v.append(r["tinta_iou"])
    if r.get("paginas_res"):
        a, b = r["paginas_orig"], r["paginas_res"]
        v.append(min(a, b) / max(a, b) if max(a, b) else 1.0)
    return round(100 * statistics.mean(v), 1) if v else None


# ------------------------------------------------------------------ manifiesto y tareas


def manifiesto(ruta=None):
    sys.path.insert(0, AQUI)
    from preparar_corpus import leer_manifiesto
    return leer_manifiesto(ruta) if ruta else leer_manifiesto()


def formatos_para(doc, pedidos, todos):
    out = []
    for f in pedidos:
        if f == "xlsx" and not todos and not (doc["categoria"] in ("hoja_calculo", "estructura") or "tabla" in doc["notas"].lower()):
            continue
        if f == "pptx" and not todos and doc["categoria"] != "diapositivas":
            continue
        out.append(f)
    return out


METRICAS = [("puntuacion", +1), ("cer", -1), ("wer", -1), ("f1", +1), ("tau", +1), ("ssim", +1), ("tinta_iou", +1),
            ("misma_pag", +1), ("desplaz_pt", -1), ("t_conv", -1)]


def media(v):
    v = [x for x in v if isinstance(x, (int, float))]
    return statistics.mean(v) if v else None


def fmt(x, nd=3):
    if x is None:
        return "—"
    if isinstance(x, float):
        return f"{x:.{nd}f}"
    return str(x)


def resumen(datos, salida=sys.stdout):
    filas = datos["docs"]
    for formato in sorted({r["formato"] for r in filas}):
        sub = [r for r in filas if r["formato"] == formato]
        cols = ["n", "fallos", "pág=", "punt", "cer", "wer", "f1", "tau", "ssim", "tinta", "misma_pág", "despl_pt", "exactas%", "imgs res/orig", "t_conv"]
        print(f"\n## {formato} ({len(sub)} documentos)", file=salida)
        lineas = []
        cats = sorted({r["categoria"] for r in sub}) + ["TOTAL"]
        for c in cats:
            g = sub if c == "TOTAL" else [r for r in sub if r["categoria"] == c]
            ok = [r for r in g if r["ok"]]
            pag = [1.0 if r.get("paginas_res") == r.get("paginas_orig") else 0.0 for r in ok if r.get("paginas_res")]
            ex = [r["estructura"]["hojas_exactas"] / max(1, r["paginas_orig"]) for r in ok if "estructura" in r and "hojas_exactas" in r["estructura"]]
            io = sum(r["estructura"].get("imagenes", 0) for r in ok if "estructura" in r)
            ioo = sum(r["estructura"].get("imagenes_orig") or 0 for r in ok if "estructura" in r)
            lineas.append([c, str(len(g)), str(len(g) - len(ok)), fmt(media(pag), 2), fmt(media(r.get("puntuacion") for r in ok), 1)] +
                          [fmt(media(r.get(k) for r in ok)) for k in ("cer", "wer", "f1", "tau", "ssim", "tinta_iou", "misma_pag")] +
                          [fmt(media(r.get("desplaz_pt") for r in ok), 1), fmt(100 * media(ex), 0) if ex else "—",
                           f"{io}/{ioo}" if formato == "docx" else "—", fmt(media(r.get("t_conv") for r in ok), 2)])
        anchos = [max(len(x) for x in col) for col in zip(["categoría"] + cols, *lineas)]
        print("  ".join(h.ljust(a) for h, a in zip(["categoría"] + cols, anchos)), file=salida)
        for l in lineas:
            print("  ".join(x.ljust(a) for x, a in zip(l, anchos)), file=salida)
    fallos = [r for r in filas if not r["ok"]]
    if fallos:
        print("\nFallos:", file=salida)
        for r in fallos:
            print(f"  {r['id']}.{r['formato']}: {r.get('error')}", file=salida)
    docx = sorted((r for r in filas if r["formato"] == "docx" and r["ok"] and r.get("puntuacion") is not None), key=lambda r: r["puntuacion"])
    if docx:
        print("\nPeores en docx (puntuación):", file=salida)
        for r in docx[:15]:
            print(f"  {r['puntuacion']:5.1f}  {r['id']:22s} pág {r['paginas_orig']}→{r.get('paginas_res')}  cer {fmt(r.get('cer'),2)}  f1 {fmt(r.get('f1'),2)}  "
                  f"tau {fmt(r.get('tau'),2)}  tinta {fmt(r.get('tinta_iou'),2)}  exactas {r['estructura'].get('hojas_exactas')}  "
                  f"tablas {r['estructura'].get('tablas')}  imgs {r['estructura'].get('imagenes')}/{r['estructura'].get('imagenes_orig')}", file=salida)


def comparar(a_ruta, b_ruta, umbral):
    A = {(r["id"], r["formato"]): r for r in json.load(open(a_ruta))["docs"]}
    B = {(r["id"], r["formato"]): r for r in json.load(open(b_ruta))["docs"]}
    claves = sorted(set(A) & set(B))
    print(f"Comparando {a_ruta} (A) → {b_ruta} (B): {len(claves)} pares documento×formato")
    for k in sorted(set(A) ^ set(B)):
        print(f"  solo en {'A' if k in A else 'B'}: {k[0]}.{k[1]}")
    for k in claves:
        if A[k]["ok"] != B[k]["ok"]:
            print(f"  {'ARREGLADO' if B[k]['ok'] else 'ROTO'}: {k[0]}.{k[1]}  {B[k].get('error') or A[k].get('error') or ''}")
    print(f"\n{'métrica':12s} {'media A':>9s} {'media B':>9s} {'mejoran':>8s} {'empeoran':>9s}")
    cambios = []
    for m, sentido in METRICAS:
        va, vb, mej, emp = [], [], 0, 0
        for k in claves:
            x, y = A[k].get(m), B[k].get(m)
            if not isinstance(x, (int, float)) or not isinstance(y, (int, float)):
                continue
            va.append(x); vb.append(y)
            esc = 100 if m == "puntuacion" else (max(abs(x), 1.0) if m in ("desplaz_pt", "t_conv") else 1)
            d = (y - x) * sentido / esc
            if m == "t_conv":
                d = d if abs(y - x) > 0.5 else 0
            if d > umbral:
                mej += 1; cambios.append((d, m, k, x, y))
            elif d < -umbral:
                emp += 1; cambios.append((d, m, k, x, y))
        if va:
            print(f"{m:12s} {statistics.mean(va):9.3f} {statistics.mean(vb):9.3f} {mej:8d} {emp:9d}")
    for titulo, lista in (("Empeoran", sorted(c for c in cambios if c[0] < 0)), ("Mejoran", sorted((c for c in cambios if c[0] > 0), reverse=True))):
        print(f"\n{titulo}:")
        por_doc = {}
        for d, m, k, x, y in lista:
            por_doc.setdefault(k, []).append(f"{m} {fmt(x)}→{fmt(y)}")
        for k, v in list(por_doc.items())[:40]:
            print(f"  {k[0]}.{k[1]}: " + ", ".join(v))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--corpus")
    ap.add_argument("--salida")
    ap.add_argument("--manifiesto", help="otro corpus.tsv (p. ej. corpus_web.tsv)")
    ap.add_argument("--ucx", default=os.environ.get("UCX", os.path.join(REPO, "target", "release", "ucx")))
    ap.add_argument("--formatos", default="docx,xlsx,pptx,html")
    ap.add_argument("--todos-los-formatos", action="store_true")
    ap.add_argument("--solo")
    ap.add_argument("--categorias")
    ap.add_argument("--procesos", type=int, default=4)
    ap.add_argument("--trabajo")
    ap.add_argument("--timeout", type=int, default=180)
    ap.add_argument("--conservar-png", action="store_true")
    ap.add_argument("--resumen")
    ap.add_argument("--comparar", nargs=2)
    ap.add_argument("--umbral", type=float, default=0.02)
    a = ap.parse_args()
    if a.resumen:
        return resumen(json.load(open(a.resumen)))
    if a.comparar:
        return comparar(a.comparar[0], a.comparar[1], a.umbral)
    if not a.corpus or not a.salida:
        ap.error("hace falta --corpus y --salida (o --resumen / --comparar)")
    ucx = os.path.abspath(a.ucx)
    if not os.path.exists(ucx):
        sys.exit(f"no existe el binario {ucx} (compílalo con cargo build --release -p ucx-cli o usa --ucx)")
    salida = os.path.abspath(a.salida)
    trabajo = os.path.abspath(a.trabajo or os.path.splitext(salida)[0] + "_trabajo")
    os.makedirs(trabajo, exist_ok=True)
    OPC.update(corpus=os.path.abspath(a.corpus), trabajo=trabajo, ucx=ucx, timeout=a.timeout, conservar_png=a.conservar_png)
    docs = [d for d in manifiesto(a.manifiesto) if os.path.exists(os.path.join(OPC["corpus"], d["id"] + ".pdf"))]
    if a.solo:
        s = set(a.solo.split(","))
        docs = [d for d in docs if d["id"] in s]
    if a.categorias:
        s = set(a.categorias.split(","))
        docs = [d for d in docs if d["categoria"] in s]
    tareas = [(d, f) for d in docs for f in formatos_para(d, a.formatos.split(","), a.todos_los_formatos)]
    # Lo más lento (docx/pptx con renderizado) primero, para repartir mejor.
    tareas.sort(key=lambda t: (t[1] not in ("docx", "pptx"), -os.path.getsize(os.path.join(OPC["corpus"], t[0]["id"] + ".pdf"))))
    version = subprocess.run([ucx, "--version"], capture_output=True).stdout.decode().strip()
    print(f"{len(docs)} documentos, {len(tareas)} tareas, {a.procesos} procesos; {version}", file=sys.stderr)
    t0 = time.time()
    res = []
    with Pool(a.procesos, initializer=OPC.update, initargs=(dict(OPC),)) as pool:
        for i, r in enumerate(pool.imap_unordered(tarea, tareas), 1):
            res.append(r)
            print(f"[{i}/{len(tareas)}] {r['id']}.{r['formato']}: " + (f"punt {r.get('puntuacion')}" if r["ok"] else f"FALLO {r.get('error')}"), file=sys.stderr)
    shutil.rmtree(os.path.join(trabajo, "_perfiles"), ignore_errors=True)
    res.sort(key=lambda r: (r["categoria"], r["id"], r["formato"]))
    datos = {"meta": {"fecha": time.strftime("%Y-%m-%d %H:%M"), "ucx": ucx, "version": version, "corpus": OPC["corpus"], "trabajo": trabajo,
                      "segundos": round(time.time() - t0, 1), "formatos": a.formatos}, "docs": res}
    json.dump(datos, open(salida, "w"), ensure_ascii=False, indent=1)
    claves = ["id", "categoria", "formato", "ok", "puntuacion", "paginas_orig", "paginas_res", "cer", "wer", "f1", "prec", "rec", "tau", "ssim", "tinta_iou",
              "misma_pag", "desplaz_pt", "t_conv", "t_render", "texto_ref", "error"]
    ek = ["parrafos", "tablas", "imagenes", "imagenes_orig", "formas", "marcos", "listas", "ecuaciones", "hojas_exactas", "hojas_formulario"]
    with open(os.path.splitext(salida)[0] + ".tsv", "w") as f:
        f.write("\t".join(claves + ek) + "\n")
        for r in res:
            f.write("\t".join(fmt(r.get(k), 4) for k in claves) + "\t" + "\t".join(fmt(r.get("estructura", {}).get(k)) for k in ek) + "\n")
    with open(os.path.splitext(salida)[0] + ".resumen.txt", "w") as f:
        resumen(datos, f)
    resumen(datos)
    print(f"\nGuardado: {salida} (+ .tsv, .resumen.txt); trabajo en {trabajo}", file=sys.stderr)


if __name__ == "__main__":
    main()
