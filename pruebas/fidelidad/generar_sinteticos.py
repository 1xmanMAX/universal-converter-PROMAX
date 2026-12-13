"""Genera los PDF sintéticos del banco de fidelidad (estructura conocida).

    python3 -I pruebas/fidelidad/generar_sinteticos.py DIR_CORPUS [--solo id1,id2]

Tres familias:
  sint_*  ReportLab (tablas de muchos estilos, listas, notas al pie, cabeceras/pies, imágenes
          con pie, cuadros de texto, varias columnas, formularios con casillas, apaisado, rotado).
  lo_*    Documentos de oficina (python-docx / openpyxl / python-pptx) pasados a PDF con
          LibreOffice (soffice --headless).
  cr_*    HTML impreso con Google Chrome (--print-to-pdf).
Todo es determinista (semilla fija) para que dos ejecuciones den los mismos PDF.
"""
import io, os, random, shutil, subprocess, sys, tempfile

DEST = sys.argv[1]
SOLO = None
if "--solo" in sys.argv:
    SOLO = set(sys.argv[sys.argv.index("--solo") + 1].split(","))
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.makedirs(DEST, exist_ok=True)
TMP = tempfile.mkdtemp(prefix="sint_")
R = random.Random(1234)

FRASES = [
    "El presente informe resume los resultados obtenidos durante el ejercicio fiscal",
    "La comisión evaluó las propuestas recibidas conforme a los criterios establecidos",
    "Los indicadores de gestión muestran una mejora sostenida respecto al año anterior",
    "Se recomienda revisar los procedimientos internos antes del cierre del trimestre",
    "La información contenida en este documento tiene carácter estrictamente confidencial",
    "El equipo técnico realizó pruebas de campo en las tres sedes regionales",
    "Las cifras se expresan en miles de soles salvo indicación en contrario",
    "Durante el periodo analizado la demanda creció un doce por ciento interanual",
    "El contratista se obliga a entregar los bienes en el plazo pactado",
    "Cualquier controversia será resuelta mediante arbitraje de derecho",
    "La metodología empleada combina encuestas presenciales y registros administrativos",
    "Los resultados preliminares fueron validados por un comité independiente",
]
EN = [
    "The quarterly review covers revenue, operating costs and capital expenditure",
    "All measurements were taken at room temperature unless otherwise noted",
    "Participants were randomly assigned to one of three treatment groups",
    "The proposed method outperforms the baseline on every benchmark considered",
]


def parrafo(n=4, fr=FRASES):
    return ". ".join(R.choice(fr) for _ in range(n)) + "."


def quiere(i):
    return SOLO is None or i in SOLO


# ---------------------------------------------------------------- imágenes de apoyo (PIL)
from PIL import Image, ImageDraw, ImageFont


def fuente(t=18):
    for f in ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]:
        if os.path.exists(f):
            return ImageFont.truetype(f, t)
    return ImageFont.load_default()


def imagen_foto(nombre, w=600, h=400, semilla=0):
    """Imagen tipo «foto»: degradado + formas."""
    r = random.Random(semilla)
    im = Image.new("RGB", (w, h))
    px = im.load()
    c1 = [r.randint(0, 255) for _ in range(3)]
    c2 = [r.randint(0, 255) for _ in range(3)]
    for y in range(h):
        t = y / h
        col = tuple(int(c1[k] * (1 - t) + c2[k] * t) for k in range(3))
        for x in range(w):
            px[x, y] = col
    d = ImageDraw.Draw(im)
    for _ in range(12):
        x, y = r.randint(0, w), r.randint(0, h)
        s = r.randint(20, 120)
        d.ellipse([x, y, x + s, y + s], fill=tuple(r.randint(0, 255) for _ in range(3)))
    p = os.path.join(TMP, nombre)
    im.save(p, quality=85)
    return p


def imagen_grafico(nombre, w=640, h=360, semilla=0):
    """Gráfico de barras rasterizado con ejes y rótulos."""
    r = random.Random(semilla)
    im = Image.new("RGB", (w, h), "white")
    d = ImageDraw.Draw(im)
    d.line([50, 20, 50, h - 40], fill="black", width=2)
    d.line([50, h - 40, w - 20, h - 40], fill="black", width=2)
    n = 8
    for i in range(n):
        v = r.randint(30, h - 80)
        x = 70 + i * (w - 100) // n
        d.rectangle([x, h - 40 - v, x + 40, h - 40], fill=(40, 90 + i * 15, 200))
        d.text((x, h - 35), f"T{i+1}", fill="black", font=fuente(14))
    d.text((60, 2), "Ventas por trimestre", fill="black", font=fuente(16))
    p = os.path.join(TMP, nombre)
    im.save(p)
    return p


# ---------------------------------------------------------------- ReportLab
from reportlab.lib import colors
from reportlab.lib.enums import TA_CENTER, TA_JUSTIFY, TA_RIGHT
from reportlab.lib.pagesizes import A4, landscape, letter
from reportlab.lib.styles import ParagraphStyle, getSampleStyleSheet
from reportlab.lib.units import cm, mm
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.platypus import (BaseDocTemplate, Frame, Image as RLImage, KeepTogether, ListFlowable,
                                ListItem, NextPageTemplate, PageBreak, PageTemplate, Paragraph,
                                SimpleDocTemplate, Spacer, Table, TableStyle, FrameBreak)

pdfmetrics.registerFont(TTFont("DejaVu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"))
pdfmetrics.registerFont(TTFont("DejaVu-Bold", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"))
pdfmetrics.registerFont(TTFont("DejaVuSerif", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"))
from reportlab.lib.fonts import addMapping
addMapping("DejaVu", 0, 0, "DejaVu"); addMapping("DejaVu", 1, 0, "DejaVu-Bold")
addMapping("DejaVu", 0, 1, "DejaVu"); addMapping("DejaVu", 1, 1, "DejaVu-Bold")

SS = getSampleStyleSheet()
N = ParagraphStyle("n", parent=SS["Normal"], fontName="DejaVu", fontSize=10, leading=13, alignment=TA_JUSTIFY)
H1 = ParagraphStyle("h1", parent=SS["Heading1"], fontName="DejaVu-Bold", fontSize=16, leading=20)
H2 = ParagraphStyle("h2", parent=SS["Heading2"], fontName="DejaVu-Bold", fontSize=13, leading=16)
PIE = ParagraphStyle("pie", parent=N, fontSize=8.5, leading=10, alignment=TA_CENTER, textColor=colors.HexColor("#444444"))


def cab_pie(titulo):
    def f(c, doc):
        c.saveState()
        c.setFont("DejaVu", 8)
        w, h = doc.pagesize
        c.drawString(2 * cm, h - 1.3 * cm, titulo)
        c.drawRightString(w - 2 * cm, h - 1.3 * cm, "Documento de prueba")
        c.line(2 * cm, h - 1.45 * cm, w - 2 * cm, h - 1.45 * cm)
        c.drawCentredString(w / 2, 1.2 * cm, f"Página {doc.page}")
        c.restoreState()
    return f


def doc_simple(nombre, historia, titulo="", tam=A4, **kw):
    p = os.path.join(DEST, nombre + ".pdf")
    d = SimpleDocTemplate(p, pagesize=tam, leftMargin=2 * cm, rightMargin=2 * cm, topMargin=2.2 * cm,
                          bottomMargin=2 * cm, title=titulo or nombre, **kw)
    f = cab_pie(titulo or nombre)
    d.build(historia, onFirstPage=f, onLaterPages=f)
    print("generado", p)


def sint_tablas():
    h = [Paragraph("Tablas de muchos estilos", H1), Paragraph(parrafo(3), N), Spacer(1, 8)]
    datos = [["Región", "Ene", "Feb", "Mar", "Total"]] + [
        [f"Región {i}"] + [f"{R.randint(100, 9999):,}".replace(",", ".") for _ in range(3)] + [f"{R.randint(1000, 30000):,}".replace(",", ".")]
        for i in range(1, 9)]
    # 1. Rejilla completa
    t = Table(datos, hAlign="LEFT")
    t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.5, colors.black), ("FONT", (0, 0), (-1, -1), "DejaVu", 9),
                           ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#1F4E79")), ("TEXTCOLOR", (0, 0), (-1, 0), colors.white),
                           ("ALIGN", (1, 1), (-1, -1), "RIGHT")]))
    h += [Paragraph("1. Rejilla completa con cabecera oscura", H2), t, Spacer(1, 10)]
    # 2. Cebra sin bordes verticales
    t = Table(datos, hAlign="LEFT", colWidths=[4 * cm] + [2.5 * cm] * 4)
    st = [("FONT", (0, 0), (-1, -1), "DejaVu", 9), ("LINEABOVE", (0, 0), (-1, 0), 1.2, colors.black),
          ("LINEBELOW", (0, 0), (-1, 0), 0.6, colors.black), ("LINEBELOW", (0, -1), (-1, -1), 1.2, colors.black),
          ("ALIGN", (1, 0), (-1, -1), "RIGHT")]
    for i in range(1, len(datos)):
        if i % 2 == 0:
            st.append(("BACKGROUND", (0, i), (-1, i), colors.HexColor("#EEF3F8")))
    t.setStyle(TableStyle(st))
    h += [Paragraph("2. Estilo «booktabs» con filas alternas", H2), t, Spacer(1, 10)]
    # 3. Celdas combinadas y cabecera de dos niveles
    d3 = [["Producto", "2023", "", "2024", ""], ["", "Unid.", "Importe", "Unid.", "Importe"]] + [
        [f"Artículo {chr(65 + i)}", str(R.randint(1, 99)), f"{R.randint(100, 999)},00", str(R.randint(1, 99)), f"{R.randint(100, 999)},00"] for i in range(6)]
    d3.append(["Total", "", "4.512,00", "", "5.103,00"])
    t = Table(d3, hAlign="LEFT")
    t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.5, colors.grey), ("FONT", (0, 0), (-1, -1), "DejaVu", 9),
                           ("SPAN", (0, 0), (0, 1)), ("SPAN", (1, 0), (2, 0)), ("SPAN", (3, 0), (4, 0)),
                           ("SPAN", (0, -1), (1, -1)), ("SPAN", (3, -1), (3, -1)),
                           ("BACKGROUND", (0, 0), (-1, 1), colors.HexColor("#D9E2F3")), ("ALIGN", (0, 0), (-1, 1), "CENTER"),
                           ("VALIGN", (0, 0), (-1, -1), "MIDDLE"), ("FONT", (0, -1), (-1, -1), "DejaVu-Bold", 9)]))
    h += [Paragraph("3. Celdas combinadas y cabecera de dos niveles", H2), t, Spacer(1, 10)]
    # 4. Sin bordes (tabla «invisible», alineada solo por columnas)
    d4 = [["Concepto", "Cantidad", "Precio", "Importe"]] + [[f"Servicio de consultoría {i}", str(i), "150,00", f"{150 * i},00"] for i in range(1, 6)]
    t = Table(d4, hAlign="LEFT", colWidths=[7 * cm, 2.5 * cm, 2.5 * cm, 3 * cm])
    t.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "DejaVu", 9), ("FONT", (0, 0), (-1, 0), "DejaVu-Bold", 9), ("ALIGN", (1, 0), (-1, -1), "RIGHT")]))
    h += [Paragraph("4. Tabla sin bordes", H2), t, PageBreak()]
    # 5. Celdas con párrafos largos (texto multilínea)
    d5 = [[Paragraph("<b>Riesgo</b>", N), Paragraph("<b>Descripción</b>", N), Paragraph("<b>Mitigación</b>", N)]] + [
        [Paragraph(f"R{i}", N), Paragraph(parrafo(2), N), Paragraph(parrafo(1), N)] for i in range(1, 6)]
    t = Table(d5, colWidths=[1.5 * cm, 8 * cm, 7.5 * cm], repeatRows=1)
    t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.4, colors.black), ("VALIGN", (0, 0), (-1, -1), "TOP"),
                           ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#FCE4D6"))]))
    h += [Paragraph("5. Celdas con párrafos multilínea", H2), t, Spacer(1, 10)]
    # 6. Tabla larga que cruza de página con cabecera repetida
    d6 = [["#", "Código", "Descripción", "Fecha", "Estado"]] + [
        [str(i), f"EXP-{1000 + i}", f"Expediente administrativo número {i}", f"{R.randint(1, 28):02d}/{R.randint(1, 12):02d}/2024", R.choice(["Abierto", "Cerrado", "En trámite"])]
        for i in range(1, 46)]
    t = Table(d6, repeatRows=1, colWidths=[1 * cm, 2.5 * cm, 7.5 * cm, 2.5 * cm, 3 * cm])
    t.setStyle(TableStyle([("GRID", (0, 0), (-1, -1), 0.3, colors.grey), ("FONT", (0, 0), (-1, -1), "DejaVu", 8),
                           ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#E2EFDA"))]))
    h += [Paragraph("6. Tabla larga con cabecera repetida", H2), t]
    doc_simple("sint_tablas", h, "Informe de tablas")


def sint_listas_notas():
    h = [Paragraph("Listas, notas al pie y cabeceras", H1), Paragraph(parrafo(5), N), Spacer(1, 6)]
    h.append(Paragraph("Lista con viñetas anidada", H2))
    sub = ListFlowable([ListItem(Paragraph(parrafo(1), N)) for _ in range(3)], bulletType="bullet", start="–", leftIndent=18)
    h.append(ListFlowable([ListItem(Paragraph(parrafo(1), N)), ListItem(Paragraph(parrafo(2), N)), sub, ListItem(Paragraph(parrafo(1), N))],
                          bulletType="bullet", start="•", leftIndent=12))
    h.append(Paragraph("Lista numerada", H2))
    h.append(ListFlowable([ListItem(Paragraph(parrafo(1), N)) for _ in range(6)], bulletType="1", leftIndent=14))
    h.append(Paragraph("Lista alfabética", H2))
    h.append(ListFlowable([ListItem(Paragraph(parrafo(1), N)) for _ in range(4)], bulletType="a", leftIndent=14))
    h.append(Paragraph("Texto con llamadas a notas", H2))
    for k in range(1, 4):
        h.append(Paragraph(parrafo(4) + f"<super>{k}</super> " + parrafo(2), N))
    h.append(Spacer(1, 30))
    nota = ParagraphStyle("nota", parent=N, fontSize=7.5, leading=9)
    h.append(Table([[""]], colWidths=[5 * cm], style=[("LINEABOVE", (0, 0), (-1, -1), 0.5, colors.black)], hAlign="LEFT"))
    for k in range(1, 4):
        h.append(Paragraph(f"<super>{k}</super> Nota al pie número {k}: {R.choice(FRASES)}.", nota))
    h.append(PageBreak())
    h.append(Paragraph("Definiciones", H2))
    for t in ["Contratante", "Contratista", "Obra", "Plazo"]:
        h.append(Paragraph(f"<b>{t}:</b> {parrafo(2)}", N))
    h.append(Paragraph("Cita en bloque", H2))
    h.append(Paragraph(parrafo(3), ParagraphStyle("cita", parent=N, leftIndent=40, rightIndent=40, fontName="DejaVu", textColor=colors.HexColor("#333366"))))
    for _ in range(4):
        h.append(Paragraph(parrafo(6), N))
    doc_simple("sint_listas_notas", h, "Memoria anual")


def sint_imagenes():
    h = [Paragraph("Imágenes con pie de figura", H1), Paragraph(parrafo(4), N), Spacer(1, 6)]
    h.append(RLImage(imagen_foto("f1.jpg", semilla=1), width=12 * cm, height=8 * cm))
    h.append(Paragraph("Figura 1. Vista general de la planta de tratamiento.", PIE))
    h.append(Paragraph(parrafo(5), N))
    h.append(RLImage(imagen_grafico("g1.png", semilla=2), width=14 * cm, height=7.9 * cm))
    h.append(Paragraph("Figura 2. Ventas por trimestre (gráfico rasterizado).", PIE))
    h.append(PageBreak())
    # dos imágenes lado a lado en una tabla + texto
    a = RLImage(imagen_foto("f2.jpg", 400, 300, 3), width=7.5 * cm, height=5.6 * cm)
    b = RLImage(imagen_foto("f3.jpg", 400, 300, 4), width=7.5 * cm, height=5.6 * cm)
    t = Table([[a, b], [Paragraph("Figura 3a. Antes.", PIE), Paragraph("Figura 3b. Después.", PIE)]])
    h += [t, Paragraph(parrafo(6), N)]
    # imagen pequeña con texto al lado (envolvente simulado)
    c = RLImage(imagen_foto("f4.jpg", 200, 200, 5), width=4 * cm, height=4 * cm)
    t = Table([[c, Paragraph(parrafo(7), N)]], colWidths=[4.5 * cm, 12.5 * cm])
    t.setStyle(TableStyle([("VALIGN", (0, 0), (-1, -1), "TOP")]))
    h += [Spacer(1, 8), t, Paragraph(parrafo(5), N)]
    doc_simple("sint_imagenes", h, "Informe ilustrado")


def sint_periodico():
    p = os.path.join(DEST, "sint_periodico.pdf")
    W, H = A4
    doc = BaseDocTemplate(p, pagesize=A4, leftMargin=1.5 * cm, rightMargin=1.5 * cm, topMargin=1.5 * cm, bottomMargin=1.5 * cm, title="El Diario de Prueba")
    gap = 0.5 * cm
    cw = (W - 3 * cm - 2 * gap) / 3
    cab = Frame(1.5 * cm, H - 5.5 * cm, W - 3 * cm, 4 * cm, id="cab")
    cols = [Frame(1.5 * cm + i * (cw + gap), 1.5 * cm, cw, H - 7.2 * cm, id=f"c{i}") for i in range(3)]
    cols2 = [Frame(1.5 * cm + i * (cw + gap), 1.5 * cm, cw, H - 3 * cm, id=f"d{i}") for i in range(3)]

    def deco(c, d):
        c.saveState()
        c.setLineWidth(0.4)
        for i in range(1, 3):
            x = 1.5 * cm + i * (cw + gap) - gap / 2
            c.line(x, 1.5 * cm, x, H - (7.2 if d.page == 1 else 1.5) * cm + (5.7 * cm if d.page == 1 else 0))
        c.setFont("DejaVu", 7)
        c.drawCentredString(W / 2, 0.8 * cm, f"EL DIARIO DE PRUEBA — página {d.page}")
        c.restoreState()

    doc.addPageTemplates([PageTemplate("p1", [cab] + cols, onPage=deco), PageTemplate("p2", cols2, onPage=deco)])
    T = ParagraphStyle("t", fontName="DejaVuSerif", fontSize=34, leading=38, alignment=TA_CENTER)
    sub = ParagraphStyle("s", fontName="DejaVu", fontSize=8, alignment=TA_CENTER)
    tit = ParagraphStyle("tit", fontName="DejaVu-Bold", fontSize=14, leading=16)
    col = ParagraphStyle("col", parent=N, fontSize=8.5, leading=10.5, firstLineIndent=8)
    h = [Paragraph("EL DIARIO DE PRUEBA", T), Spacer(1, 4), Paragraph("Lima, viernes 13 de diciembre de 2024 · Año XII · Nº 4.512 · Precio S/ 1,50", sub),
         Spacer(1, 6), Paragraph("El Congreso aprueba la reforma del sistema de pensiones tras un largo debate", ParagraphStyle("g", fontName="DejaVu-Bold", fontSize=17, leading=20, alignment=TA_CENTER)),
         FrameBreak(), NextPageTemplate("p2")]
    for k in range(7):
        h.append(Paragraph(["Economía crece", "Nueva línea de metro", "Lluvias en la sierra", "Récord de exportaciones", "Festival de cine", "Elecciones regionales", "Deportes"][k], tit))
        if k in (0, 3):
            h.append(RLImage(imagen_foto(f"p{k}.jpg", 300, 200, 10 + k), width=cw, height=cw * 2 / 3))
            h.append(Paragraph("Foto: archivo.", PIE))
        for _ in range(R.randint(3, 5)):
            h.append(Paragraph(parrafo(4), col))
        h.append(Spacer(1, 6))
    doc.build(h)
    print("generado", p)


def sint_recibo():
    p = os.path.join(DEST, "sint_recibo.pdf")
    from reportlab.pdfgen import canvas
    W, H = 80 * mm, 200 * mm
    c = canvas.Canvas(p, pagesize=(W, H))
    c.setTitle("Ticket")
    y = H - 10 * mm
    def lin(t, f="DejaVu", s=8, al="l", dy=4 * mm):
        nonlocal y
        c.setFont(f, s)
        if al == "c": c.drawCentredString(W / 2, y, t)
        elif al == "r": c.drawRightString(W - 4 * mm, y, t)
        else: c.drawString(4 * mm, y, t)
        y -= dy
    lin("SUPERMERCADOS LA ECONOMÍA S.A.C.", "DejaVu-Bold", 9, "c")
    lin("RUC 20123456789", al="c"); lin("Av. Arequipa 1234 - Lima", al="c")
    lin("BOLETA DE VENTA ELECTRÓNICA", "DejaVu-Bold", 8, "c"); lin("B001-00045123", al="c")
    lin("Fecha: 13/12/2024   Hora: 18:42:07")
    lin("-" * 44)
    tot = 0
    for i in range(14):
        n = R.choice(["LECHE GLORIA 1L", "PAN FRANCES X6", "ARROZ COSTEÑO 5KG", "ACEITE PRIMOR", "HUEVOS X15", "AZUCAR RUBIA 1KG", "ATUN FLORIDA", "YOGURT 1L"])
        q = R.randint(1, 3); pu = R.randint(150, 2500) / 100
        tot += q * pu
        lin(n, dy=3.2 * mm)
        c.setFont("DejaVu", 8)
        c.drawString(8 * mm, y, f"{q} x {pu:.2f}")
        c.drawRightString(W - 4 * mm, y, f"{q * pu:.2f}")
        y -= 4 * mm
    lin("-" * 44)
    c.setFont("DejaVu-Bold", 9); c.drawString(4 * mm, y, "TOTAL S/"); c.drawRightString(W - 4 * mm, y, f"{tot:.2f}"); y -= 5 * mm
    lin(f"OP. GRAVADA {tot / 1.18:.2f}   IGV {tot - tot / 1.18:.2f}")
    lin("EFECTIVO / VUELTO 0.00")
    lin("Gracias por su compra", al="c")
    # código de barras falso
    x = 10 * mm
    for i in range(60):
        w = R.choice([0.3, 0.6, 0.9]) * mm
        if i % 2 == 0:
            c.rect(x, y - 12 * mm, w, 10 * mm, fill=1, stroke=0)
        x += w + 0.3 * mm
    c.save()
    print("generado", p)


def sint_factura():
    h = []
    logo = RLImage(imagen_foto("logo.png", 200, 120, 21), width=3.5 * cm, height=2.1 * cm)
    emisor = Paragraph("<b>Soluciones Andinas S.A.C.</b><br/>RUC 20601234567<br/>Jr. Huallaga 450, Cercado de Lima<br/>ventas@ejemplo.pe", N)
    caja = Table([["FACTURA ELECTRÓNICA"], ["RUC 20601234567"], ["F001-000873"]], colWidths=[6 * cm])
    caja.setStyle(TableStyle([("BOX", (0, 0), (-1, -1), 1.2, colors.black), ("ALIGN", (0, 0), (-1, -1), "CENTER"),
                              ("FONT", (0, 0), (-1, -1), "DejaVu-Bold", 10)]))
    t = Table([[logo, emisor, caja]], colWidths=[4 * cm, 7 * cm, 6 * cm])
    t.setStyle(TableStyle([("VALIGN", (0, 0), (-1, -1), "TOP")]))
    h += [t, Spacer(1, 12)]
    cli = Table([["Señor(es):", "Comercial Pacífico E.I.R.L.", "Fecha emisión:", "13/12/2024"],
                 ["RUC:", "20456789123", "Moneda:", "SOLES"],
                 ["Dirección:", "Av. Grau 789, Callao", "Forma de pago:", "Crédito 30 días"]], colWidths=[2.6 * cm, 6.4 * cm, 3 * cm, 5 * cm])
    cli.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "DejaVu", 9), ("FONT", (0, 0), (0, -1), "DejaVu-Bold", 9), ("FONT", (2, 0), (2, -1), "DejaVu-Bold", 9),
                             ("BOX", (0, 0), (-1, -1), 0.5, colors.grey)]))
    h += [cli, Spacer(1, 12)]
    items = [["Cant.", "Unidad", "Descripción", "P. Unit.", "Importe"]]
    sub = 0
    for i in range(9):
        q = R.randint(1, 20); pu = R.randint(500, 50000) / 100; sub += q * pu
        items.append([str(q), "UND", f"Producto de catálogo código {R.randint(10000, 99999)}", f"{pu:,.2f}", f"{q * pu:,.2f}"])
    t = Table(items, colWidths=[1.5 * cm, 1.8 * cm, 8.2 * cm, 2.5 * cm, 3 * cm], repeatRows=1)
    t.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "DejaVu", 9), ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#404040")),
                           ("TEXTCOLOR", (0, 0), (-1, 0), colors.white), ("ALIGN", (3, 0), (-1, -1), "RIGHT"),
                           ("LINEBELOW", (0, 1), (-1, -1), 0.25, colors.lightgrey)]))
    h += [t, Spacer(1, 8)]
    tot = Table([["Op. gravada", f"{sub:,.2f}"], ["IGV 18%", f"{sub * 0.18:,.2f}"], ["IMPORTE TOTAL", f"{sub * 1.18:,.2f}"]], colWidths=[4 * cm, 3 * cm], hAlign="RIGHT")
    tot.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "DejaVu", 9), ("FONT", (0, -1), (-1, -1), "DejaVu-Bold", 10), ("ALIGN", (1, 0), (1, -1), "RIGHT"),
                             ("LINEABOVE", (0, -1), (-1, -1), 1, colors.black)]))
    h += [tot, Spacer(1, 14), Paragraph("SON: CUATRO MIL QUINIENTOS DOCE CON 00/100 SOLES", N),
          Paragraph("Representación impresa de la factura electrónica. Consulte su documento en www.sunat.gob.pe", PIE)]
    doc_simple("sint_factura", h, "Factura F001-000873")


def sint_cv():
    p = os.path.join(DEST, "sint_cv.pdf")
    W, H = A4
    doc = BaseDocTemplate(p, pagesize=A4, title="Curriculum vitae")
    lat = Frame(0, 0, 6.5 * cm, H, leftPadding=0.8 * cm, rightPadding=0.5 * cm, topPadding=1.5 * cm, id="lat")
    pri = Frame(6.5 * cm, 0, W - 6.5 * cm, H, leftPadding=0.8 * cm, rightPadding=1.2 * cm, topPadding=1.5 * cm, id="pri")

    def fondo(c, d):
        c.saveState(); c.setFillColor(colors.HexColor("#22313F")); c.rect(0, 0, 6.5 * cm, H, fill=1, stroke=0); c.restoreState()

    doc.addPageTemplates([PageTemplate("cv", [lat, pri], onPage=fondo)])
    B = ParagraphStyle("b", parent=N, textColor=colors.white, fontSize=9, alignment=0)
    BH = ParagraphStyle("bh", parent=H2, textColor=colors.HexColor("#F5B041"))
    h = [RLImage(imagen_foto("foto.jpg", 300, 300, 31), width=4 * cm, height=4 * cm), Spacer(1, 10),
         Paragraph("CONTACTO", BH), Paragraph("+51 999 888 777<br/>maria.quispe@ejemplo.pe<br/>Miraflores, Lima", B),
         Paragraph("IDIOMAS", BH), Paragraph("Español (nativo)<br/>Inglés (C1)<br/>Quechua (intermedio)", B),
         Paragraph("HABILIDADES", BH)] + [Paragraph("• " + s, B) for s in ["Análisis de datos", "Python y SQL", "Gestión de proyectos", "Power BI", "Comunicación"]] + [FrameBreak()]
    h += [Paragraph("MARÍA ELENA QUISPE ROJAS", ParagraphStyle("nm", fontName="DejaVu-Bold", fontSize=22, leading=26)),
          Paragraph("Ingeniera Industrial · Analista de Datos", ParagraphStyle("pp", fontName="DejaVu", fontSize=12, textColor=colors.HexColor("#555555"))),
          Spacer(1, 10), Paragraph("PERFIL", H2), Paragraph(parrafo(3), N), Paragraph("EXPERIENCIA", H2)]
    for emp, f in [("Banco del Sur", "2021 – actualidad"), ("Minera Andina S.A.", "2018 – 2021"), ("Consultora Lima Data", "2016 – 2018")]:
        h.append(Table([[Paragraph(f"<b>{emp}</b>", N), Paragraph(f, ParagraphStyle("r", parent=N, alignment=TA_RIGHT))]], colWidths=[8 * cm, 4.5 * cm]))
        h.append(ListFlowable([ListItem(Paragraph(R.choice(FRASES) + ".", N)) for _ in range(3)], bulletType="bullet", leftIndent=10))
    h += [Paragraph("FORMACIÓN", H2), Paragraph("<b>Universidad Nacional de Ingeniería</b> — Ingeniería Industrial, 2011–2016", N),
          Paragraph("<b>PUCP</b> — Diplomado en Ciencia de Datos, 2020", N)]
    doc.build(h)
    print("generado", p)


def sint_carta():
    h = [Paragraph("Lima, 13 de diciembre de 2024", ParagraphStyle("f", parent=N, alignment=TA_RIGHT)), Spacer(1, 20),
         Paragraph("Señor<br/>Juan Pérez García<br/>Gerente General<br/>Empresa Constructora del Norte S.A.<br/><u>Presente</u>.-", ParagraphStyle("d", parent=N, alignment=0)),
         Spacer(1, 14), Paragraph("<b>Asunto: Solicitud de ampliación de plazo contractual</b>", N), Spacer(1, 10),
         Paragraph("De mi especial consideración:", N), Spacer(1, 6)]
    for _ in range(5):
        h += [Paragraph(parrafo(4), N), Spacer(1, 6)]
    h += [Paragraph("Sin otro particular, me despido de usted.", N), Spacer(1, 10), Paragraph("Atentamente,", N), Spacer(1, 40),
          Paragraph("______________________________<br/>Ana Lucía Torres Medina<br/>Jefa de Logística", ParagraphStyle("fi", parent=N, alignment=TA_CENTER))]
    doc_simple("sint_carta", h, "Carta")


def sint_contrato():
    h = [Paragraph("CONTRATO DE ARRENDAMIENTO DE LOCAL COMERCIAL", ParagraphStyle("c", parent=H1, alignment=TA_CENTER)), Spacer(1, 8),
         Paragraph("Conste por el presente documento el contrato de arrendamiento que celebran de una parte " + parrafo(3), N)]
    for i, t in enumerate(["PRIMERA: DE LAS PARTES", "SEGUNDA: DEL OBJETO", "TERCERA: DE LA RENTA", "CUARTA: DEL PLAZO", "QUINTA: DE LAS OBLIGACIONES",
                           "SEXTA: DE LA RESOLUCIÓN", "SÉPTIMA: DE LA JURISDICCIÓN", "OCTAVA: DISPOSICIONES FINALES"]):
        h.append(Paragraph(f"<b>CLÁUSULA {t}</b>", N))
        h.append(Paragraph(parrafo(R.randint(3, 6)), N))
        if i == 4:
            h.append(ListFlowable([ListItem(Paragraph(R.choice(FRASES) + ".", N)) for _ in range(5)], bulletType="a", leftIndent=20))
        h.append(Spacer(1, 6))
    h.append(Spacer(1, 30))
    t = Table([["_________________________", "_________________________"], ["EL ARRENDADOR", "EL ARRENDATARIO"], ["DNI 12345678", "DNI 87654321"]], colWidths=[8 * cm, 8 * cm])
    t.setStyle(TableStyle([("ALIGN", (0, 0), (-1, -1), "CENTER"), ("FONT", (0, 0), (-1, -1), "DejaVu", 9)]))
    h.append(t)
    doc_simple("sint_contrato", h, "Contrato de arrendamiento")


def sint_formulario():
    """Formulario con casillas dibujadas, campos AcroForm (texto, casilla, radio) y rejilla de caracteres."""
    p = os.path.join(DEST, "sint_formulario.pdf")
    from reportlab.pdfgen import canvas
    c = canvas.Canvas(p, pagesize=A4)
    c.setTitle("Formulario de solicitud")
    W, H = A4
    c.setFont("DejaVu-Bold", 14); c.drawString(2 * cm, H - 2 * cm, "FORMULARIO 0621 — SOLICITUD DE INSCRIPCIÓN")
    c.setFont("DejaVu", 8); c.drawString(2 * cm, H - 2.5 * cm, "Llene con letra de imprenta. Marque con X la opción que corresponda.")
    y = H - 3.5 * cm
    c.setFont("DejaVu-Bold", 9)
    c.setFillColor(colors.HexColor("#DDDDDD")); c.rect(2 * cm, y - 2, W - 4 * cm, 14, fill=1, stroke=0); c.setFillColor(colors.black)
    c.drawString(2.2 * cm, y + 2, "SECCIÓN I — DATOS DEL SOLICITANTE")
    y -= 1 * cm
    c.setFont("DejaVu", 9)
    for et, ancho in [("Apellidos y nombres", 12), ("Número de documento", 6), ("Domicilio fiscal", 12), ("Correo electrónico", 10)]:
        c.drawString(2 * cm, y, et)
        c.acroForm.textfield(name=et.replace(" ", "_"), x=7 * cm, y=y - 4, width=ancho * cm, height=14, borderWidth=0.5, fontSize=9)
        y -= 0.9 * cm
    c.drawString(2 * cm, y, "RUC (11 dígitos)")
    for i in range(11):
        c.rect(7 * cm + i * 0.6 * cm, y - 4, 0.55 * cm, 0.55 * cm)
    y -= 1.2 * cm
    c.setFont("DejaVu-Bold", 9); c.drawString(2.2 * cm, y + 2, "SECCIÓN II — TIPO DE CONTRIBUYENTE"); y -= 0.8 * cm
    c.setFont("DejaVu", 9)
    for i, op in enumerate(["Persona natural", "Sociedad anónima", "E.I.R.L.", "Asociación sin fines de lucro", "Otro"]):
        col, fila = i % 2, i // 2
        x = 2 * cm + col * 8 * cm; yy = y - fila * 0.7 * cm
        c.acroForm.checkbox(name=f"tipo{i}", x=x, y=yy - 3, size=10, checked=(i == 1), buttonStyle="cross", borderWidth=0.6)
        c.drawString(x + 0.6 * cm, yy, op)
    y -= 2.6 * cm
    c.setFont("DejaVu-Bold", 9); c.drawString(2.2 * cm, y + 2, "SECCIÓN III — RÉGIMEN (dibujadas, no AcroForm)"); y -= 0.8 * cm
    c.setFont("DejaVu", 9)
    for i, op in enumerate(["Nuevo RUS", "Régimen Especial", "Régimen MYPE", "Régimen General"]):
        c.rect(2 * cm, y - 2, 9, 9)
        if i == 2:
            c.line(2 * cm, y - 2, 2 * cm + 9, y + 7); c.line(2 * cm, y + 7, 2 * cm + 9, y - 2)
        c.drawString(2.6 * cm, y, op); y -= 0.6 * cm
    y -= 0.4 * cm
    c.setFont("DejaVu-Bold", 9); c.drawString(2.2 * cm, y + 2, "SECCIÓN IV — ACTIVIDADES"); y -= 0.5 * cm
    c.setFont("DejaVu", 8)
    xs = [2 * cm, 4 * cm, 13 * cm, W - 2 * cm]
    for r in range(6):
        yy = y - r * 0.6 * cm
        c.line(xs[0], yy, xs[-1], yy)
        if r == 0:
            for x, t in zip(xs, ["CIIU", "Descripción de la actividad", "Inicio"]):
                c.drawString(x + 3, yy - 12, t)
    yb = y - 6 * 0.6 * cm + 0.6 * cm
    c.line(xs[0], yb - 0.6 * cm, xs[-1], yb - 0.6 * cm)
    for x in xs:
        c.line(x, y, x, yb - 0.6 * cm)
    y = yb - 1.6 * cm
    c.drawString(2 * cm, y, "Declaro bajo juramento que los datos consignados son verdaderos.")
    c.line(12 * cm, y - 1.5 * cm, W - 2 * cm, y - 1.5 * cm); c.drawCentredString(15.5 * cm, y - 1.9 * cm, "Firma del solicitante")
    c.showPage(); c.save()
    print("generado", p)


def sint_apaisado():
    h = [Paragraph("Cuadro estadístico apaisado", H1), Paragraph(parrafo(2), N), Spacer(1, 6)]
    meses = ["Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Set", "Oct", "Nov", "Dic"]
    d = [["Departamento"] + meses + ["Total"]]
    for dep in ["Amazonas", "Áncash", "Apurímac", "Arequipa", "Ayacucho", "Cajamarca", "Callao", "Cusco", "Huancavelica", "Huánuco", "Ica", "Junín",
                "La Libertad", "Lambayeque", "Lima", "Loreto", "Madre de Dios", "Moquegua", "Pasco", "Piura", "Puno", "San Martín", "Tacna", "Tumbes", "Ucayali"]:
        v = [R.randint(100, 9999) for _ in meses]
        d.append([dep] + [f"{x:,}".replace(",", " ") for x in v] + [f"{sum(v):,}".replace(",", " ")])
    t = Table(d, repeatRows=1)
    t.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "DejaVu", 7.5), ("GRID", (0, 0), (-1, -1), 0.25, colors.grey),
                           ("BACKGROUND", (0, 0), (-1, 0), colors.HexColor("#BDD7EE")), ("ALIGN", (1, 0), (-1, -1), "RIGHT"),
                           ("FONT", (-1, 0), (-1, -1), "DejaVu-Bold", 7.5)]))
    h += [t, Paragraph("Fuente: elaboración propia con datos ficticios.", PIE)]
    doc_simple("sint_apaisado", h, "Cuadro apaisado", tam=landscape(A4))


def sint_cajas():
    """Cuadros de texto, sombreados, texto girado, texto en color y formas vectoriales con rótulos."""
    p = os.path.join(DEST, "sint_cajas.pdf")
    from reportlab.pdfgen import canvas
    c = canvas.Canvas(p, pagesize=letter)
    c.setTitle("Cuadros de texto")
    W, H = letter
    c.setFont("DejaVu-Bold", 18); c.drawString(72, H - 72, "Boletín informativo — cuadros y formas")
    st = ParagraphStyle("x", parent=N, fontSize=9.5, leading=12)
    def caja(x, y, w, h, fondo, texto, borde=colors.black):
        c.setFillColor(fondo); c.setStrokeColor(borde); c.roundRect(x, y, w, h, 6, fill=1, stroke=1); c.setFillColor(colors.black)
        P = Paragraph(texto, st); P.wrapOn(c, w - 12, h - 12); P.drawOn(c, x + 6, y + h - 6 - P.height)
    caja(72, H - 260, 220, 160, colors.HexColor("#FFF2CC"), "<b>Recuadro destacado.</b> " + parrafo(3))
    caja(320, H - 230, 220, 130, colors.HexColor("#DEEBF7"), "<b>Dato clave:</b> " + parrafo(2), colors.HexColor("#2E75B6"))
    P = Paragraph(parrafo(8), st); P.wrapOn(c, 468, 300); P.drawOn(c, 72, H - 290 - P.height)
    # diagrama de flujo vectorial con rótulos
    y0 = 200
    for i, t in enumerate(["Solicitud", "Revisión", "Aprobación", "Archivo"]):
        x = 72 + i * 125
        c.setFillColor(colors.HexColor("#E2F0D9")); c.rect(x, y0, 95, 40, fill=1); c.setFillColor(colors.black)
        c.setFont("DejaVu", 10); c.drawCentredString(x + 47, y0 + 16, t)
        if i < 3:
            c.line(x + 95, y0 + 20, x + 125, y0 + 20); c.line(x + 118, y0 + 25, x + 125, y0 + 20); c.line(x + 118, y0 + 15, x + 125, y0 + 20)
    # texto girado en el margen
    c.saveState(); c.translate(40, 300); c.rotate(90); c.setFont("DejaVu", 9); c.setFillColor(colors.grey)
    c.drawString(0, 0, "Texto girado 90° en el margen izquierdo"); c.restoreState()
    c.setFont("DejaVu", 9); c.setFillColor(colors.HexColor("#C00000")); c.drawString(72, 150, "Texto en rojo: aviso importante para el lector.")
    c.setFillColor(colors.black)
    c.showPage()
    # página 2: texto en dos columnas manuales con una caja que las cruza
    for col in range(2):
        P = Paragraph(parrafo(14), st); P.wrapOn(c, 220, 600); P.drawOn(c, 72 + col * 248, H - 80 - P.height)
    caja(150, 300, 312, 90, colors.HexColor("#F2F2F2"), "<b>Cuadro flotante que cruza las dos columnas.</b> " + parrafo(2))
    c.showPage(); c.save()
    print("generado", p)


def sint_rotada():
    """Documento con páginas vertical, apaisada (MediaBox ancho) y /Rotate 90 y 270."""
    from pypdf import PdfReader, PdfWriter
    tmp = os.path.join(TMP, "rot.pdf")
    h = [Paragraph("Página vertical normal", H1), Paragraph(parrafo(10), N), PageBreak(),
         Paragraph("Página que se girará 90°", H1), Paragraph(parrafo(10), N), PageBreak(),
         Paragraph("Página que se girará 270°", H1), Paragraph(parrafo(10), N)]
    d = SimpleDocTemplate(tmp, pagesize=A4); d.build(h)
    r = PdfReader(tmp); w = PdfWriter()
    for i, pg in enumerate(r.pages):
        if i == 1: pg.rotate(90)
        if i == 2: pg.rotate(270)
        w.add_page(pg)
    out = os.path.join(DEST, "sint_rotada.pdf")
    with open(out, "wb") as f:
        w.write(f)
    print("generado", out)


# ---------------------------------------------------------------- Oficina → PDF (LibreOffice)
PERFIL = os.path.join(TMP, "perfil_lo")


def soffice_pdf(src, nombre):
    subprocess.run(["soffice", f"-env:UserInstallation=file://{PERFIL}", "--headless", "--convert-to", "pdf", "--outdir", TMP, src],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=180)
    base = os.path.splitext(os.path.basename(src))[0] + ".pdf"
    shutil.move(os.path.join(TMP, base), os.path.join(DEST, nombre + ".pdf"))
    print("generado", nombre)


def lo_desde_repo():
    for src, nombre in [("pruebas/archivos/informe.docx", "lo_informe"), ("pruebas/archivos/presupuesto.xlsx", "lo_presupuesto"),
                        ("pruebas/archivos/avance.pptx", "lo_avance")]:
        if quiere(nombre):
            soffice_pdf(os.path.join(REPO, src), nombre)


def lo_quijote():
    from docx import Document
    from docx.shared import Pt, Cm
    from docx.enum.text import WD_ALIGN_PARAGRAPH
    txt = os.path.join(DEST, "_quijote.txt")
    if not os.path.exists(txt):
        print("falta", txt, "(lo descarga preparar_corpus.py)"); return
    t = open(txt, encoding="utf-8", errors="replace").read()
    i = t.find("Capítulo primero")
    if i < 0:
        i = t.find("CAPÍTULO")
    trozo = t[i:i + 38000]
    d = Document()
    sec = d.sections[0]; sec.page_width = Cm(14.8); sec.page_height = Cm(21); sec.left_margin = sec.right_margin = Cm(1.8)
    st = d.styles["Normal"]; st.font.name = "Liberation Serif"; st.font.size = Pt(10.5)
    d.add_heading("El ingenioso hidalgo don Quijote de la Mancha", 0)
    for blo in trozo.split("\n\n"):
        blo = " ".join(blo.split())
        if not blo:
            continue
        if blo.lower().startswith("capítulo"):
            d.add_heading(blo[:120], 1)
        else:
            p = d.add_paragraph(blo); p.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY; p.paragraph_format.first_line_indent = Cm(0.6)
    sec.footer.paragraphs[0].text = "Miguel de Cervantes — Don Quijote"
    src = os.path.join(TMP, "quijote.docx"); d.save(src)
    soffice_pdf(src, "lo_quijote")


def lo_word_estilos():
    """Documento Word típico: estilos de título, tabla con estilo, imagen, listas, cabecera/pie, dos secciones (una apaisada)."""
    from docx import Document
    from docx.shared import Pt, Cm, RGBColor
    from docx.enum.section import WD_ORIENT
    d = Document()
    d.add_heading("Informe de gestión 2024", 0)
    d.sections[0].header.paragraphs[0].text = "Dirección de Planeamiento — Uso interno"
    d.sections[0].footer.paragraphs[0].text = "Informe de gestión 2024"
    d.add_heading("1. Resumen ejecutivo", 1)
    for _ in range(3):
        d.add_paragraph(parrafo(5))
    d.add_heading("2. Objetivos", 1)
    for _ in range(4):
        d.add_paragraph(R.choice(FRASES) + ".", style="List Bullet")
    d.add_heading("2.1 Metas cuantitativas", 2)
    for _ in range(4):
        d.add_paragraph(R.choice(FRASES) + ".", style="List Number")
    d.add_picture(imagen_grafico("gw.png", semilla=41), width=Cm(14))
    d.add_paragraph("Figura 1. Evolución trimestral.", style="Caption")
    d.add_heading("3. Presupuesto", 1)
    t = d.add_table(rows=1, cols=4); t.style = "Light Grid Accent 1"
    for i, x in enumerate(["Partida", "Asignado", "Ejecutado", "%"]):
        t.rows[0].cells[i].text = x
    for k in range(8):
        a = R.randint(10000, 99999); e = R.randint(5000, a)
        for i, x in enumerate([f"Partida {k + 1}", f"{a:,}", f"{e:,}", f"{100 * e / a:.1f}"]):
            t.add_row() if i == 0 else None
            t.rows[-1].cells[i].text = x
    p = d.add_paragraph(); r = p.add_run("Texto en negrita, "); r.bold = True
    r = p.add_run("cursiva, "); r.italic = True
    r = p.add_run("color"); r.font.color.rgb = RGBColor(0xC0, 0, 0)
    p.add_run(" y " ); r = p.add_run("subrayado."); r.underline = True
    s = d.add_section(); s.orientation = WD_ORIENT.LANDSCAPE; s.page_width, s.page_height = s.page_height, s.page_width
    d.add_heading("Anexo A. Cuadro detallado", 1)
    t = d.add_table(rows=1, cols=9); t.style = "Table Grid"
    for i in range(9):
        t.rows[0].cells[i].text = f"Col {i + 1}"
    for k in range(12):
        row = t.add_row()
        for i in range(9):
            row.cells[i].text = str(R.randint(1, 9999))
    src = os.path.join(TMP, "estilos.docx"); d.save(src)
    soffice_pdf(src, "lo_word_estilos")


def lo_hoja_ancha():
    import openpyxl
    from openpyxl.styles import Font, PatternFill, Border, Side, Alignment
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Ventas"
    cab = ["Código", "Cliente", "Vendedor", "Región"] + [f"{m}-24" for m in ["Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Set", "Oct", "Nov", "Dic"]] + ["Total", "Meta", "% Cump."]
    ws.append(cab)
    for c in ws[1]:
        c.font = Font(bold=True, color="FFFFFF"); c.fill = PatternFill("solid", fgColor="305496"); c.alignment = Alignment(horizontal="center", wrap_text=True)
    th = Side(style="thin", color="999999")
    for i in range(60):
        v = [R.randint(0, 9000) for _ in range(12)]
        ws.append([f"C{1000 + i}", f"Cliente {R.choice(['Alfa', 'Beta', 'Gamma', 'Delta'])} {i}", R.choice(["Rosa", "Luis", "Pedro", "Ana"]), R.choice(["Norte", "Sur", "Centro", "Oriente"])] + v + [sum(v), 60000, round(sum(v) / 600, 1)])
    for row in ws.iter_rows(min_row=1, max_row=ws.max_row):
        for c in row:
            c.border = Border(top=th, bottom=th, left=th, right=th)
    ws.column_dimensions["B"].width = 18
    ws.page_setup.orientation = "landscape"; ws.page_setup.fitToWidth = 1; ws.page_setup.fitToHeight = 0
    ws.sheet_properties.pageSetUpPr.fitToPage = True
    ws.print_title_rows = "1:1"
    ws2 = wb.create_sheet("Resumen")
    ws2.append(["Región", "Total"]); [ws2.append([r, R.randint(10 ** 5, 10 ** 6)]) for r in ["Norte", "Sur", "Centro", "Oriente"]]
    src = os.path.join(TMP, "hoja_ancha.xlsx"); wb.save(src)
    soffice_pdf(src, "lo_hoja_ancha")


def lo_diapos():
    from pptx import Presentation
    from pptx.util import Inches, Pt
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE
    pr = Presentation(); pr.slide_width = Inches(13.333); pr.slide_height = Inches(7.5)
    s = pr.slides.add_slide(pr.slide_layouts[0]); s.shapes.title.text = "Plan estratégico 2025"; s.placeholders[1].text = "Gerencia de Operaciones · Diciembre 2024"
    s = pr.slides.add_slide(pr.slide_layouts[1]); s.shapes.title.text = "Agenda"
    tf = s.placeholders[1].text_frame; tf.text = "Contexto"
    for x in ["Resultados 2024", "Objetivos 2025", "Presupuesto", "Próximos pasos"]:
        tf.add_paragraph().text = x
    s = pr.slides.add_slide(pr.slide_layouts[5]); s.shapes.title.text = "Resultados por región"
    cd = CategoryChartData(); cd.categories = ["Norte", "Sur", "Centro", "Oriente"]; cd.add_series("2023", (12, 15, 9, 7)); cd.add_series("2024", (14, 17, 11, 9))
    s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(1), Inches(1.6), Inches(7), Inches(5), cd)
    s.shapes.add_picture(imagen_foto("dp.jpg", 400, 400, 51), Inches(8.5), Inches(2), Inches(4), Inches(4))
    s = pr.slides.add_slide(pr.slide_layouts[5]); s.shapes.title.text = "Presupuesto"
    t = s.shapes.add_table(6, 4, Inches(1), Inches(1.8), Inches(11), Inches(4)).table
    for i, x in enumerate(["Rubro", "2024", "2025", "Var."]):
        t.cell(0, i).text = x
    for r in range(1, 6):
        a, b = R.randint(100, 900), R.randint(100, 900)
        for i, x in enumerate([f"Rubro {r}", str(a), str(b), f"{100 * (b - a) / a:+.0f}%"]):
            t.cell(r, i).text = x
    s = pr.slides.add_slide(pr.slide_layouts[6])
    tb = s.shapes.add_textbox(Inches(1), Inches(1), Inches(11), Inches(1.5)); tb.text_frame.text = "Próximos pasos"; tb.text_frame.paragraphs[0].runs[0].font.size = Pt(40)
    for i, x in enumerate(["Aprobar", "Ejecutar", "Medir"]):
        sh = s.shapes.add_shape(1, Inches(1 + i * 4), Inches(3), Inches(3.3), Inches(2)); sh.text = x
    src = os.path.join(TMP, "diapos.pptx"); pr.save(src)
    soffice_pdf(src, "lo_diapos")


def lo_cjk_arabe():
    from docx import Document
    from docx.shared import Pt
    from docx.enum.text import WD_ALIGN_PARAGRAPH
    from docx.oxml.ns import qn
    zh = "北京是中华人民共和国的首都，也是全国的政治中心、文化中心。北京历史悠久，有三千多年的建城史。故宫、长城和颐和园都是世界文化遗产。"
    ja = "東京は日本の首都であり、世界有数の大都市である。江戸時代から政治の中心地として発展してきた。浅草寺や明治神宮など多くの名所がある。"
    d = Document(); d.add_heading("中文与日本語のテスト文書", 0)
    for k in range(6):
        p = d.add_paragraph(zh if k % 2 == 0 else ja)
        for r in p.runs:
            r.font.name = "WenQuanYi Zen Hei"; r._element.rPr.rFonts.set(qn("w:eastAsia"), "WenQuanYi Zen Hei")
    t = d.add_table(rows=4, cols=3); t.style = "Table Grid"
    for i, row in enumerate([["城市", "人口（万）", "面积"], ["北京", "2189", "16410"], ["上海", "2487", "6340"], ["東京", "1404", "2194"]]):
        for j, x in enumerate(row):
            t.cell(i, j).text = x
    src = os.path.join(TMP, "cjk.docx"); d.save(src); soffice_pdf(src, "lo_cjk")
    ar = "القاهرة هي عاصمة جمهورية مصر العربية وأكبر مدنها، وتعد من أكبر المدن في أفريقيا والشرق الأوسط. تقع على ضفاف نهر النيل وتضم العديد من المعالم التاريخية."
    d = Document(); h = d.add_heading("وثيقة اختبار باللغة العربية", 0); h.alignment = WD_ALIGN_PARAGRAPH.RIGHT
    for k in range(6):
        p = d.add_paragraph(ar); p.alignment = WD_ALIGN_PARAGRAPH.RIGHT
        pPr = p._p.get_or_add_pPr(); b = pPr.makeelement(qn("w:bidi"), {}); pPr.append(b)
        for r in p.runs:
            rPr = r._element.get_or_add_rPr(); rPr.append(rPr.makeelement(qn("w:rtl"), {}))
            r.font.name = "DejaVu Sans"
    p = d.add_paragraph("Texto mixto: el precio es 125 دينار y la fecha 13/12/2024.")
    src = os.path.join(TMP, "arabe.docx"); d.save(src); soffice_pdf(src, "lo_arabe")


# ---------------------------------------------------------------- Chrome
def chrome_pdf(html, nombre):
    src = os.path.join(TMP, nombre + ".html"); open(src, "w", encoding="utf-8").write(html)
    out = os.path.join(DEST, nombre + ".pdf")
    subprocess.run(["google-chrome", "--headless=new", "--no-sandbox", "--disable-gpu", "--no-pdf-header-footer", f"--user-data-dir={TMP}/chr",
                    f"--print-to-pdf={out}", "file://" + src], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
    print("generado" if os.path.exists(out) else "FALLÓ", out)


def cr_articulo():
    img = imagen_foto("cr.jpg", 800, 400, 61)
    filas = "".join(f"<tr><td>{p}</td><td>{R.randint(1, 40)} M</td><td>{R.randint(100, 2000)} km²</td><td>{R.choice(['Sí', 'No'])}</td></tr>"
                    for p in ["Lima", "Bogotá", "Santiago", "Quito", "Caracas", "La Paz", "Asunción", "Montevideo"])
    html = f"""<!doctype html><html lang=es><meta charset=utf-8><title>Artículo web</title>
<style>body{{font-family:'Liberation Sans',Arial;max-width:780px;margin:30px auto;line-height:1.45;color:#222}}
nav{{background:#003366;color:#fff;padding:8px 14px}} nav a{{color:#fff;margin-right:14px}}
h1{{font-size:30px}} .meta{{color:#777;font-size:13px}} figure{{margin:0}} figcaption{{font-size:12px;color:#555}}
table{{border-collapse:collapse;width:100%}} th,td{{border:1px solid #ccc;padding:4px 8px}} th{{background:#f0f0f0}}
aside{{float:right;width:220px;background:#fff8dc;border-left:4px solid #e0a800;padding:10px;margin:0 0 10px 14px;font-size:13px}}
code,pre{{background:#f4f4f4;font-family:'Liberation Mono'}} pre{{padding:10px}}</style>
<nav><a>Inicio</a><a>Noticias</a><a>Economía</a><a>Cultura</a></nav>
<h1>Las capitales sudamericanas crecen hacia la periferia</h1><p class=meta>Por Redacción · 13 de diciembre de 2024 · Lectura de 6 minutos</p>
<figure><img src="file://{img}" width=780><figcaption>Vista aérea de una ciudad (imagen sintética).</figcaption></figure>
<aside><b>En cifras</b><br>{parrafo(2)}</aside>
<p>{parrafo(5)}</p><h2>Datos comparados</h2><table><tr><th>Ciudad</th><th>Población</th><th>Superficie</th><th>Metro</th></tr>{filas}</table>
<h2>Claves del fenómeno</h2><ol>{''.join(f'<li>{R.choice(FRASES)}.</li>' for _ in range(5))}</ol>
<blockquote>{parrafo(2)}</blockquote><p>{parrafo(6)}</p><pre>curl -s https://api.ejemplo.pe/v1/ciudades | jq '.[] | .nombre'</pre>
<p>{parrafo(6)}</p><p>{parrafo(6)}</p><footer class=meta>© 2024 Diario Digital. Todos los derechos reservados.</footer></html>"""
    chrome_pdf(html, "cr_articulo")


def cr_tabla_cjk():
    html = """<!doctype html><meta charset=utf-8><title>多言語</title><style>body{font-family:'WenQuanYi Zen Hei','DejaVu Sans';margin:40px}
td,th{border:1px solid #888;padding:6px}table{border-collapse:collapse}</style>
<h1>多言語の表 · Multilingual table · جدول</h1><table><tr><th>English</th><th>中文</th><th>日本語</th><th>العربية</th><th>Español</th></tr>
<tr><td>Welcome</td><td>欢迎</td><td>ようこそ</td><td dir=rtl>أهلا وسهلا</td><td>Bienvenido</td></tr>
<tr><td>Thank you</td><td>谢谢</td><td>ありがとう</td><td dir=rtl>شكرا</td><td>Gracias</td></tr>
<tr><td>Library</td><td>图书馆</td><td>図書館</td><td dir=rtl>مكتبة</td><td>Biblioteca</td></tr></table>
<p>""" + "東京は日本の首都であり、世界有数の大都市である。" * 8 + """</p><p dir=rtl style="text-align:right">""" + "القاهرة هي عاصمة جمهورية مصر العربية وأكبر مدنها. " * 6 + "</p>"
    chrome_pdf(html, "cr_tabla_cjk")


TAREAS = [sint_tablas, sint_listas_notas, sint_imagenes, sint_periodico, sint_recibo, sint_factura, sint_cv, sint_carta, sint_contrato,
          sint_formulario, sint_apaisado, sint_cajas, sint_rotada, lo_quijote, lo_word_estilos, lo_hoja_ancha, lo_diapos, cr_articulo, cr_tabla_cjk]
for f in TAREAS:
    if quiere(f.__name__):
        try:
            f()
        except Exception as e:
            print("FALLÓ", f.__name__, repr(e))
lo_desde_repo()
if SOLO is None or SOLO & {"lo_cjk", "lo_arabe"}:
    try:
        lo_cjk_arabe()
    except Exception as e:
        print("FALLÓ lo_cjk_arabe", repr(e))
shutil.rmtree(TMP, ignore_errors=True)
