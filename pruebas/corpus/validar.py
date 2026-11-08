"""Comprueba que una salida del conversor se abre con una herramienta ajena.

    python3 -I pruebas/corpus/validar.py TIPO ARCHIVO      → una línea: "OK detalle" o "ERR motivo"
    python3 -I pruebas/corpus/validar.py --lote LISTA.tsv   → TIPO\tARCHIVO por línea; responde una línea por entrada

TIPO es la extensión de destino: pdf, docx, xlsx, pptx, html, svg, png, csv, md, txt, xml.
* pdf: `pdfinfo` (poppler) y el número de páginas.
* docx/xlsx/pptx: python-docx / openpyxl / python-pptx.
* html: html.parser, con etiquetas sin cerrar contadas (no exige XHTML).
* svg/xml: xml.etree.
* png: Pillow `verify()`; un ZIP de PNG (varias páginas) se comprueba entrada a entrada.
"""
import html.parser, io, subprocess, sys, zipfile, xml.etree.ElementTree as ET

VACIAS = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "param", "path",
          "rect", "circle", "line", "polyline", "polygon", "ellipse", "use", "stop", "image", "feblend", "tspan"}


class Html(html.parser.HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.pila, self.malas, self.n = [], 0, 0

    def handle_starttag(self, t, a):
        self.n += 1
        if t not in VACIAS:
            self.pila.append(t)

    def handle_startendtag(self, t, a):
        self.n += 1

    def handle_endtag(self, t):
        if t in VACIAS:
            return
        if t in self.pila:
            while self.pila and self.pila.pop() != t:
                pass  # p, li, td... se cierran solos en HTML
        else:
            self.malas += 1


def validar(tipo, ruta):
    datos = open(ruta, "rb").read()
    if not datos:
        # Un documento vacío da un Markdown, texto o CSV vacío: es correcto.
        return "OK vacío" if tipo in ("csv", "md", "txt") else "ERR vacío"
    if tipo == "pdf":
        r = subprocess.run(["pdfinfo", ruta], capture_output=True, text=True, timeout=60)
        if r.returncode:
            return "ERR pdfinfo: " + (r.stderr.strip().splitlines() or ["?"])[-1][:200]
        pags = next((l.split()[-1] for l in r.stdout.splitlines() if l.startswith("Pages:")), "?")
        aviso = " avisos" if "Syntax Error" in r.stderr else ""
        return f"OK paginas={pags}{aviso}"
    if tipo == "docx":
        import docx
        d = docx.Document(io.BytesIO(datos))
        return f"OK parrafos={len(d.paragraphs)} tablas={len(d.tables)}"
    if tipo == "xlsx":
        import openpyxl
        wb = openpyxl.load_workbook(io.BytesIO(datos), read_only=True)
        celdas = sum(1 for ws in wb.worksheets for fila in ws.iter_rows(values_only=True) for v in fila if v is not None)
        return f"OK hojas={len(wb.worksheets)} celdas={celdas}"
    if tipo == "pptx":
        import pptx
        p = pptx.Presentation(io.BytesIO(datos))
        return f"OK diapositivas={len(p.slides)}"
    if tipo == "html":
        h = Html()
        h.feed(datos.decode("utf-8"))
        h.close()
        if h.n == 0:
            return "ERR sin etiquetas"
        if h.malas > 5:
            return f"ERR {h.malas} cierres sin apertura"
        return f"OK etiquetas={h.n} sin_cerrar={len(h.pila)} cierres_huerfanos={h.malas}"
    if tipo in ("svg", "xml", "mspdi"):
        ET.fromstring(datos)
        return "OK xml"
    if tipo == "png":
        from PIL import Image
        if datos.startswith(b"PK"):
            z = zipfile.ZipFile(io.BytesIO(datos))
            n = 0
            for nombre in z.namelist():
                Image.open(io.BytesIO(z.read(nombre))).verify()
                n += 1
            return f"OK zip_png={n}"
        im = Image.open(io.BytesIO(datos))
        tam = im.size
        im.verify()
        return f"OK {tam[0]}x{tam[1]}"
    if tipo in ("csv", "md", "txt"):
        datos.decode("utf-8")
        return f"OK utf8 lineas={datos.count(b'\n')}"
    return "OK sin validador"


def seguro(tipo, ruta):
    try:
        return validar(tipo, ruta)
    except Exception as e:  # noqa: BLE001 — cualquier fallo del lector es un fallo de la salida
        return f"ERR {type(e).__name__}: {str(e)[:200]}".replace("\n", " ")


if __name__ == "__main__":
    if sys.argv[1] == "--lote":
        for l in open(sys.argv[2]):
            if l.strip():
                t, r = l.rstrip("\n").split("\t")
                print(seguro(t, r), flush=True)
    else:
        print(seguro(sys.argv[1], sys.argv[2]))
