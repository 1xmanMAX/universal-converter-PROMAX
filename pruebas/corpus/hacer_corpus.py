"""Genera el corpus sintético de calidad (casos límite) para el arnés de `crates/ucx/tests/corpus.rs`.

    python3 pruebas/corpus/hacer_corpus.py DESTINO [--fuentes DIR] [--pdf-base ARCHIVO.pdf] [--rapido]

* `--fuentes DIR`: carpeta con Amiri-Regular.ttf (árabe) y ZCOOLXiaoWei-Regular.ttf (chino) para
  PDF con letras CJK/árabes incrustadas (ver `pruebas/corpus/descargar.sh`).
* `--pdf-base`: un PDF real del que sacar páginas escaneadas, giradas, cifradas y truncadas.
* `--rapido`: sin los archivos enormes (100 000 filas, 500 páginas).

Nada de esto va al repositorio: el corpus se guarda fuera (ver docs/calidad.md).
"""
import io, os, random, subprocess, sys, tempfile, zipfile

from docx import Document
from docx.enum.section import WD_ORIENT
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Pt, Cm, Inches
from pptx import Presentation
from pptx.chart.data import CategoryChartData, XyChartData
from pptx.enum.chart import XL_CHART_TYPE
from pptx.enum.shapes import MSO_SHAPE
from pptx.util import Inches as PI, Pt as PP
import openpyxl
from openpyxl.chart import BarChart, LineChart, PieChart, Reference
from openpyxl.styles import Alignment, Font, PatternFill
from pypdf import PdfReader, PdfWriter
from reportlab.lib.pagesizes import A4, landscape
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen import canvas

args = sys.argv[1:]
if not args:
    sys.exit(__doc__)
dest = args[0]
fuentes = args[args.index("--fuentes") + 1] if "--fuentes" in args else None
pdf_base = args[args.index("--pdf-base") + 1] if "--pdf-base" in args else None
rapido = "--rapido" in args
os.makedirs(dest, exist_ok=True)
random.seed(1234)
ruta = lambda n: os.path.join(dest, n)

LOREM = ("El hormigón armado se vierte en capas de treinta centímetros y se vibra hasta que deja de salir aire. "
         "La resistencia a los veintiocho días debe superar la de proyecto; si no, se extraen testigos. ")
ARABE = "مرحبا بالعالم. هذا نص عربي من اليمين إلى اليسار مع أرقام ١٢٣ و 456."
HEBREO = "שלום עולם, זהו טקסט בעברית."
CHINO = "统一码转换器测试：中文段落，包含标点符号。日本語のテキストも少し。한국어 문장."
EMOJI = "Emoji: 😀 👩‍👩‍👧‍👦 🇵🇪 🏗️ ✅ 🔥 — fin."


# ---------------------------------------------------------------- PDF
def pdf_texto(nombre, paginas, tam=A4, rot=0):
    c = canvas.Canvas(ruta(nombre), pagesize=tam)
    for p in range(paginas):
        c.setFont("Helvetica-Bold", 16)
        c.drawString(50, tam[1] - 60, f"Página {p + 1} de {paginas}")
        c.setFont("Times-Roman", 10)
        y = tam[1] - 90
        for i in range(40):
            c.drawString(50, y, (LOREM * 2)[i % 50: i % 50 + 95])
            y -= 14
        if rot:
            c.setPageRotation(rot)
        c.showPage()
    c.save()


pdf_texto("muchas_paginas.pdf", 60 if rapido else 500)
# Páginas extremas: la mayor que admite PDF (200 in = 14 400 pt) y una diminuta.
c = canvas.Canvas(ruta("pagina_enorme.pdf"), pagesize=(14400, 14400))
c.setFont("Helvetica", 400)
c.drawString(500, 7000, "Página enorme 200 x 200 pulgadas")
for i in range(0, 14400, 600):
    c.line(i, 0, i, 14400)
c.showPage()
c.save()
c = canvas.Canvas(ruta("pagina_diminuta.pdf"), pagesize=(3, 3))
c.setFont("Helvetica", 2)
c.drawString(0, 1, "x")
c.showPage()
c.save()
# Columnas: dos columnas de texto corrido.
c = canvas.Canvas(ruta("dos_columnas.pdf"), pagesize=A4)
for p in range(3):
    for col, x in enumerate((50, 310)):
        t = c.beginText(x, 780)
        t.setFont("Times-Roman", 9)
        for i in range(70):
            t.textLine((LOREM * 3)[(i * 7) % 120:(i * 7) % 120 + 48])
        c.drawText(t)
    c.showPage()
c.save()
# Tabla con rejilla y sin rejilla.
c = canvas.Canvas(ruta("tablas.pdf"), pagesize=landscape(A4))
c.setFont("Helvetica", 8)
for f in range(30):
    for k in range(10):
        x, y = 40 + k * 75, 540 - f * 16
        c.rect(x, y, 75, 16)
        c.drawString(x + 3, y + 4, f"{f * 10 + k:,}.{k}5" if k else f"Partida {f}")
c.showPage()
for f in range(40):
    for k in range(6):
        c.drawRightString(120 + k * 110, 560 - f * 12, f"S/ {random.randint(1, 99999):,}.{random.randint(0, 99):02d}")
c.showPage()
c.save()
# CJK sin incrustar (fuentes CID estándar de Adobe), como muchos PDF asiáticos antiguos.
for cid in ("STSong-Light", "HeiseiMin-W3", "HYSMyeongJo-Medium"):
    pdfmetrics.registerFont(UnicodeCIDFont(cid))
c = canvas.Canvas(ruta("cjk_cid_sin_incrustar.pdf"), pagesize=A4)
c.setFont("STSong-Light", 14)
c.drawString(50, 780, "统一码转换器测试：中文段落，包含标点符号。")
c.setFont("HeiseiMin-W3", 14)
c.drawString(50, 750, "日本語のテキスト、ひらがなとカタカナ。")
c.setFont("HYSMyeongJo-Medium", 14)
c.drawString(50, 720, "한국어 문장입니다.")
c.showPage()
c.save()
if fuentes and os.path.isdir(fuentes):
    zc = os.path.join(fuentes, "ZCOOLXiaoWei-Regular.ttf")
    am = os.path.join(fuentes, "Amiri-Regular.ttf")
    if os.path.exists(zc):
        pdfmetrics.registerFont(TTFont("ZCOOL", zc))
        c = canvas.Canvas(ruta("cjk_incrustado.pdf"), pagesize=A4)
        c.setFont("ZCOOL", 12)
        for i in range(50):
            c.drawString(40, 800 - i * 15, (CHINO[:24] + "中华人民共和国统计局年度报告") * 1)
        c.showPage()
        c.save()
    if os.path.exists(am):
        pdfmetrics.registerFont(TTFont("Amiri", am))
        c = canvas.Canvas(ruta("arabe_incrustado.pdf"), pagesize=A4)
        c.setFont("Amiri", 14)
        for i in range(30):
            c.drawRightString(550, 800 - i * 22, ARABE)
        c.showPage()
        c.save()

if pdf_base and os.path.exists(pdf_base):
    lector = PdfReader(pdf_base)
    # Giradas: /Rotate 90 en todas, y 0/90/180/270 mezcladas.
    w = PdfWriter()
    for pg in lector.pages[:4]:
        w.add_page(pg)
    for pg in w.pages:
        pg.rotate(90)
    w.write(ruta("rotado_90.pdf"))
    w = PdfWriter()
    for i, pg in enumerate(lector.pages[:4]):
        w.add_page(pg)
        w.pages[-1].rotate(90 * i)
    w.write(ruta("rotado_mixto.pdf"))
    # Cifrados: RC4 de 128 bits con contraseña de usuario "qa", AES-256 y solo de propietario.
    for nombre, alg, usuario in (("cifrado_rc4_usuario_qa.pdf", "RC4-128", "qa"), ("cifrado_aes256_usuario_qa.pdf", "AES-256", "qa"),
                                 ("cifrado_aes128_propietario.pdf", "AES-128", "")):
        w = PdfWriter()
        for pg in lector.pages[:3]:
            w.add_page(pg)
        w.encrypt(user_password=usuario, owner_password="propietario", algorithm=alg)
        w.write(ruta(nombre))
    # Escaneado: páginas rasterizadas metidas como imagen (sin capa de texto).
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["pdftoppm", "-r", "110", "-gray", "-f", "1", "-l", "3", "-jpeg", pdf_base, os.path.join(tmp, "p")], check=True)
        from PIL import Image
        imgs = [Image.open(os.path.join(tmp, f)).convert("L") for f in sorted(os.listdir(tmp))]
        imgs[0].save(ruta("escaneado.pdf"), save_all=True, append_images=imgs[1:], resolution=110)
        imgs[0].rotate(1.5, expand=True, fillcolor=255).convert("1").save(ruta("escaneado_torcido_1bit.pdf"), resolution=110)
    # Mal formados.
    datos = open(pdf_base, "rb").read()
    open(ruta("truncado_mitad.pdf"), "wb").write(datos[: len(datos) // 2])
    open(ruta("truncado_sin_xref.pdf"), "wb").write(datos[: len(datos) - 2000])
    open(ruta("xref_roto.pdf"), "wb").write(datos.replace(b"startxref", b"startxrex").replace(b"xref", b"xxxx"))

open(ruta("basura_con_cabecera.pdf"), "wb").write(b"%PDF-1.7\n" + bytes(random.getrandbits(8) for _ in range(5000)))
open(ruta("solo_cabecera.pdf"), "wb").write(b"%PDF-1.4\n")
open(ruta("vacio.pdf"), "wb").write(b"")
# Un PDF mínimo escrito a mano con un /Count mentiroso y un árbol de páginas que se apunta a sí mismo.
open(ruta("arbol_ciclico.pdf"), "wb").write(
    b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[2 0 R 3 0 R]/Count 999999999>>endobj\n"
    b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n")
open(ruta("mediabox_raro.pdf"), "wb").write(
    b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n"
    b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 0 -5]/Contents 4 0 R>>endobj\n"
    b"4 0 obj<</Length 44>>stream\nBT /F1 12 Tf 10 10 Td (Hola) Tj ET 1e308 0 0 1e308 0 0 cm\nendstream endobj\n"
    b"trailer<</Root 1 0 R>>\n%%EOF\n")


# ---------------------------------------------------------------- Word
def rtl(p):
    pPr = p._p.get_or_add_pPr()
    b = OxmlElement("w:bidi")
    pPr.append(b)
    for r in p.runs:
        rPr = r._r.get_or_add_rPr()
        rPr.append(OxmlElement("w:rtl"))


d = Document()
d.add_heading("Tablas anidadas y celdas combinadas", 1)
t = d.add_table(rows=3, cols=3)
t.style = "Table Grid"
t.cell(0, 0).merge(t.cell(0, 2)).text = "Celda combinada horizontal"
t.cell(1, 0).merge(t.cell(2, 0)).text = "Vertical"
interior = t.cell(1, 1).add_table(rows=2, cols=2)
interior.style = "Table Grid"
interior.cell(0, 0).text = "Nivel 2"
nivel3 = interior.cell(1, 1).add_table(rows=2, cols=2)
nivel3.style = "Table Grid"
nivel3.cell(0, 0).text = "Nivel 3 ✅"
nivel3.cell(1, 1).add_table(rows=1, cols=1).cell(0, 0).text = "Nivel 4"
t.cell(2, 2).text = EMOJI
d.add_heading("Texto de derecha a izquierda", 1)
rtl(d.add_paragraph(ARABE))
rtl(d.add_paragraph(HEBREO))
d.add_paragraph(CHINO)
d.add_paragraph(EMOJI)
d.add_paragraph("Muy largo sin espacios: " + "A" * 3000)
d.save(ruta("anidadas_rtl_emoji.docx"))

d = Document()
for i in range(60):
    if i:
        s = d.add_section()
        if i % 2:
            s.orientation = WD_ORIENT.LANDSCAPE
            s.page_width, s.page_height = s.page_height, s.page_width
        s.left_margin = Cm(1 + i % 5)
        cols = s._sectPr.xpath("./w:cols")
        el = cols[0] if cols else OxmlElement("w:cols")
        el.set(qn("w:num"), str(1 + i % 3))
        if not cols:
            s._sectPr.append(el)
    d.add_heading(f"Sección {i + 1}", 2)
    d.add_paragraph(LOREM * 6)
d.save(ruta("muchas_secciones.docx"))

d = Document()
for i in range(120 if rapido else 1500):
    if i % 25 == 0:
        d.add_heading(f"Capítulo {i // 25 + 1}", 1)
    p = d.add_paragraph(LOREM * 3)
    p.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
    if i % 40 == 0:
        tb = d.add_table(rows=12, cols=6)
        tb.style = "Table Grid"
        for r in tb.rows:
            for k, cc in enumerate(r.cells):
                cc.text = str(random.randint(1, 10**6))
d.save(ruta("docx_largo.docx"))

Document().save(ruta("vacio.docx"))
d = Document()
d.add_table(rows=200, cols=12).style = "Table Grid"
d.save(ruta("solo_tabla_vacia.docx"))
d = Document()
sec = d.sections[0]
sec.header.paragraphs[0].text = "Encabezado " + EMOJI
sec.footer.paragraphs[0].text = "Pie de página"
d.add_paragraph("Imagen enorme:")
from PIL import Image
buf = io.BytesIO()
Image.new("RGB", (6000, 4000), (200, 30, 30)).save(buf, "PNG")
buf.seek(0)
d.add_picture(buf, width=Inches(20))  # más ancha que la página
d.add_paragraph("Fuente 0.5 pt y 400 pt").runs[0].font.size = Pt(0.5)
d.add_paragraph("GRANDE").runs[0].font.size = Pt(400)
d.save(ruta("imagen_enorme_fuentes_raras.docx"))


# ---------------------------------------------------------------- PowerPoint
pr = Presentation()
s = pr.slides.add_slide(pr.slide_layouts[5])
s.shapes.title.text = "Gráficos"
cd = CategoryChartData()
cd.categories = ["Ene", "Feb", "Mar", "Abr"]
cd.add_series("Avance", (10, 35, 60, 92))
cd.add_series("Plan", (20, 40, 60, 80))
for i, tipo in enumerate((XL_CHART_TYPE.COLUMN_CLUSTERED, XL_CHART_TYPE.LINE, XL_CHART_TYPE.PIE, XL_CHART_TYPE.BAR_STACKED)):
    s.shapes.add_chart(tipo, PI(0.2 + (i % 2) * 4.8), PI(1.5 + (i // 2) * 2.9), PI(4.6), PI(2.8), cd)
s = pr.slides.add_slide(pr.slide_layouts[6])
tb = s.shapes.add_table(8, 6, PI(0.3), PI(0.3), PI(9), PI(5)).table
tb.cell(0, 0).merge(tb.cell(1, 2))
for r in range(8):
    for k in range(6):
        if not tb.cell(r, k).is_spanned:
            tb.cell(r, k).text = f"{r},{k} {EMOJI[:8]}"
s = pr.slides.add_slide(pr.slide_layouts[6])
grupo = s.shapes.add_group_shape()
for i in range(30):
    sh = grupo.shapes.add_shape(MSO_SHAPE.OVAL if i % 2 else MSO_SHAPE.STAR_5_POINT, PI(i % 10), PI(i // 10 * 2), PI(1), PI(1))
    sh.rotation = i * 12
    sh.text = str(i)
caja = s.shapes.add_textbox(PI(1), PI(6), PI(8), PI(1))
caja.text_frame.text = ARABE + " " + HEBREO
s.shapes.add_textbox(PI(-3), PI(-2), PI(20), PI(1)).text_frame.text = "Fuera de la diapositiva " * 5
pr.save(ruta("graficos_tabla_grupos.pptx"))

pr = Presentation()
for i in range(40 if rapido else 250):
    s = pr.slides.add_slide(pr.slide_layouts[1])
    s.shapes.title.text = f"Diapositiva {i + 1}"
    s.placeholders[1].text_frame.text = LOREM
    s.notes_slide.notes_text_frame.text = "Notas " * 20
pr.save(ruta("muchas_diapositivas.pptx"))
Presentation().save(ruta("vacio.pptx"))
pr = Presentation()
pr.slide_width, pr.slide_height = PI(56), PI(1)  # casi el máximo de ancho y muy baja
pr.slides.add_slide(pr.slide_layouts[6]).shapes.add_textbox(PI(1), PI(0), PI(50), PI(1)).text_frame.text = "Pancarta"
pr.save(ruta("diapositiva_pancarta.pptx"))


# ---------------------------------------------------------------- Excel
wb = openpyxl.Workbook(write_only=True)
ws = wb.create_sheet("Datos")
ws.append(["id", "fecha", "importe", "texto", "pct"])
import datetime
base = datetime.date(2020, 1, 1)
for i in range(5000 if rapido else 100_000):
    ws.append([i, base + datetime.timedelta(days=i % 2000), i * 1.25, f"fila {i}", (i % 100) / 100])
wb.save(ruta("hoja_100k_filas.xlsx"))

wb = openpyxl.Workbook()
ws = wb.active
ws.title = "Combinadas ñ ✅"
for r in range(1, 40):
    for k in range(1, 15):
        ws.cell(r, k, r * k if (r + k) % 3 else f"T{r}{k}")
ws.merge_cells("A1:F3")
ws["A1"] = "Título combinado"
ws["A1"].alignment = Alignment(horizontal="center", vertical="center", wrap_text=True)
ws["A1"].font = Font(bold=True, size=20)
ws["A1"].fill = PatternFill("solid", fgColor="FFCC00")
ws.merge_cells("H5:H30")
ws.merge_cells("B10:E12")
ws["J1"] = "=SUM(A4:A39)"
ws["J2"] = "=1/0"
ws["J3"] = ARABE
ws["J4"] = CHINO
ws["J5"] = EMOJI
ws["J6"] = "x" * 32000
ws.column_dimensions["C"].width = 0.1
ws.row_dimensions[7].height = 400
bar = BarChart()
bar.add_data(Reference(ws, min_col=2, min_row=4, max_row=20), titles_from_data=False)
ws.add_chart(bar, "L5")
ws2 = wb.create_sheet("Gráficos")
for i in range(1, 13):
    ws2.append([f"M{i}", i * 3, i * i])
for ch, pos in ((LineChart(), "E2"), (PieChart(), "E20")):
    ch.add_data(Reference(ws2, min_col=2, min_row=1, max_row=12))
    ch.set_categories(Reference(ws2, min_col=1, min_row=1, max_row=12))
    ws2.add_chart(ch, pos)
for i in range(40):
    wb.create_sheet(f"H{i}")["A1"] = i
wb.save(ruta("combinadas_graficos_hojas.xlsx"))
# Dos celdas en las esquinas de la hoja (XFD1 y A1048576): el rango usado es la hoja entera.
# Pasa en archivos reales con una celda con formato perdida al final.
wb = openpyxl.Workbook()
wb.active.cell(1, 16384, "última columna XFD")
wb.active.cell(1048576, 1, "última fila")
wb.save(ruta("hoja_esquinas.xlsx"))
openpyxl.Workbook().save(ruta("vacio.xlsx"))


# ---------------------------------------------------------------- MS Project, CSV y texto
def mspdi(n):
    x = ['<?xml version="1.0" encoding="UTF-8" standalone="yes"?>', '<Project xmlns="http://schemas.microsoft.com/project">',
         "<Name>Obra QA</Name><Title>Cronograma de prueba</Title><StartDate>2026-01-05T08:00:00</StartDate><MinutesPerDay>480</MinutesPerDay><Tasks>"]
    for i in range(1, n + 1):
        ini = datetime.datetime(2026, 1, 5, 8) + datetime.timedelta(days=i % 300)
        dur = 0 if i % 17 == 0 else 1 + i % 9
        fin = ini + datetime.timedelta(days=dur)
        x.append(f"<Task><UID>{i}</UID><ID>{i}</ID><Name>Tarea {i} {'ñ' if i % 2 else '✅'}</Name><OutlineLevel>{1 + (i % 3 != 0)}</OutlineLevel>"
                 f"<Start>{ini:%Y-%m-%dT%H:%M:%S}</Start><Finish>{fin:%Y-%m-%dT%H:%M:%S}</Finish><Duration>PT{dur * 8}H0M0S</Duration>"
                 f"<Milestone>{int(dur == 0)}</Milestone><Summary>{int(i % 3 == 1)}</Summary><Critical>{int(i % 5 == 0)}</Critical><PercentComplete>{i % 101}</PercentComplete>")
        if i > 1:
            x.append(f"<PredecessorLink><PredecessorUID>{i - 1}</PredecessorUID><Type>1</Type></PredecessorLink>")
        if i > 10 and i % 7 == 0:
            x.append(f"<PredecessorLink><PredecessorUID>{n + 50}</PredecessorUID><Type>1</Type></PredecessorLink>")  # predecesora inexistente
        x.append("</Task>")
    x.append("</Tasks><Resources><Resource><UID>1</UID><Name>Cuadrilla</Name></Resource></Resources></Project>")
    return "\n".join(x)


open(ruta("proyecto_pequeno.xml"), "w").write(mspdi(25))
open(ruta("proyecto_grande.xml"), "w").write(mspdi(300 if rapido else 3000))
open(ruta("proyecto_vacio.xml"), "w").write('<?xml version="1.0"?><Project xmlns="http://schemas.microsoft.com/project"></Project>')
open(ruta("proyecto_ciclico.xml"), "w").write(mspdi(5).replace("<Task><UID>1</UID>", "<Task><UID>1</UID><PredecessorLink><PredecessorUID>5</PredecessorUID></PredecessorLink>"))
open(ruta("proyecto.mpx"), "w", encoding="latin-1").write(
    "MPX,Microsoft Project for Windows,4.0,ANSI\n30,Obra MPX\n60,Name,Duration,Start,Finish,Unique ID,ID,Outline Level\n"
    "61,1,40,50,51,98,90,3\n70,Excavación,5d,03/02/2026,07/02/2026,1,1,1\n70,Losa,3d,10/02/2026,12/02/2026,2,2,1\n"
    "70,Hito,0d,12/02/2026,12/02/2026,3,3,2\n")
open(ruta("proyecto_incompleto.mpx"), "w", encoding="latin-1").write("MPX,Microsoft Project for Windows,4.0,ANSI\n70,1,1,Excavación\n")
open(ruta("cronograma.xer"), "w").write(
    "ERMHDR\t19.12\t2026-01-01\tProject\tadmin\n%T\tPROJECT\n%F\tproj_id\tproj_short_name\n%R\t1\tQA\n%T\tTASK\n%F\ttask_id\tproj_id\ttask_name\ttarget_start_date\ttarget_end_date\n"
    "%R\t10\t1\tCimientos\t2026-01-05 08:00\t2026-01-20 17:00\n%R\t11\t1\tMuros\t2026-01-21 08:00\t2026-02-10 17:00\n%E\n")
with open(ruta("tabla.csv"), "w") as f:
    f.write("a;b;c\n1;\"dos; con \"\"comillas\"\"\";3\n" + "\n".join(f"{i};{i * 2};x" for i in range(2000)))
open(ruta("notas.md"), "w").write("# Título\n\n* uno\n* dos\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<script>alert(1)</script>\n\n```rust\nfn main(){}\n```\n" + EMOJI)
open(ruta("datos.json"), "w").write('{"a":[1,2,{"b":"' + "x" * 1000 + '"}],"c":null}' )
open(ruta("texto.txt"), "w").write((ARABE + "\n" + CHINO + "\n") * 50)
open(ruta("presupuesto.bc3"), "w", encoding="latin-1").write(
    "~V|SOFT S.A.|FIEBDC-3/2016|Prueba|\n~C|OBRA##||Obra de prueba|1000|010126|0|\n~C|CAP1#||Capítulo 1|500|010126|0|\n"
    "~D|OBRA##|CAP1#\\1\\2\\|\n~C|P1|m3|Excavación|25.5|010126|0|\n~D|CAP1#|P1\\1\\10\\|\n")

# ---------------------------------------------------------------- reproducciones mínimas de fallos
# B2: un MediaBox muy ancho (200 000 pt) hace entrar en pánico al rasterizador (vello_common).
open(ruta("mediabox_ancho.pdf"), "wb").write(
    b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n"
    b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200000 50]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n")
# B3: w:gridSpan enorme en una celda de Word: reserva 400 GB (aborta) o agota la memoria.
d = Document()
t = d.add_table(rows=1, cols=2)
t.cell(0, 0).text = "a"
d.save(ruta("gridspan_enorme.docx"))
with zipfile.ZipFile(ruta("gridspan_enorme.docx")) as z:
    partes = {n: z.read(n) for n in z.namelist()}
partes["word/document.xml"] = partes["word/document.xml"].replace(b"<w:tcPr>", b'<w:tcPr><w:gridSpan w:val="99999999999"/>', 1)
with zipfile.ZipFile(ruta("gridspan_enorme.docx"), "w", zipfile.ZIP_DEFLATED) as z:
    for n, b in partes.items():
        z.writestr(n, b)
# B7: una página de Word de ancho negativo (w:pgSz w:w="-1") → pánico de f32::clamp en el análisis.
d = Document()
d.add_paragraph("hola")
d.save(ruta("pgsz_negativo.docx"))
with zipfile.ZipFile(ruta("pgsz_negativo.docx")) as z:
    partes = {n: z.read(n) for n in z.namelist()}
import re
partes["word/document.xml"] = re.sub(rb'<w:pgSz w:w="\d+"', b'<w:pgSz w:w="-1"', partes["word/document.xml"])
with zipfile.ZipFile(ruta("pgsz_negativo.docx"), "w", zipfile.ZIP_DEFLATED) as z:
    for n, b in partes.items():
        z.writestr(n, b)
print("corpus en", dest, ":", len(os.listdir(dest)), "archivos")
