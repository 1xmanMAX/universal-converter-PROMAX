#!/usr/bin/env python3
"""Genera el escaneo fijo de las pruebas de OCR (crates/ucx-ocr/tests/fijos/escaneo_informe.pdf).

Compone con reportlab un informe en español (título, lista con viñetas, tabla con rejilla y
texto), rasteriza la primera página a 200 ppp, la gira 0,9°, le añade ruido y motas y la guarda
en 1 bit (así pesa unos 18 KB). La verdad es el pdftotext del original.

Uso: python3 tools/ocr/generar_escaneo_fijo.py [carpeta_destino]
Necesita reportlab, Pillow, numpy, pdftoppm/pdftotext (poppler) y las fuentes Liberation.
"""
import io, os, subprocess, sys, tempfile
from PIL import Image
import numpy as np

AQUI = os.path.dirname(os.path.abspath(__file__))
DESTINO = sys.argv[1] if len(sys.argv) > 1 else os.path.join(AQUI, "..", "..", "crates", "ucx-ocr", "tests", "fijos")


def es_doc(path):
    from reportlab.lib.pagesizes import A4
    from reportlab.platypus import (SimpleDocTemplate, Paragraph, Spacer, Table, TableStyle, ListFlowable,
                                    ListItem, PageBreak, BaseDocTemplate, Frame, PageTemplate, NextPageTemplate)
    from reportlab.lib.styles import getSampleStyleSheet, ParagraphStyle
    from reportlab.lib import colors
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    L = "/usr/share/fonts/truetype/liberation/"
    pdfmetrics.registerFont(TTFont("Serif", L + "LiberationSerif-Regular.ttf"))
    pdfmetrics.registerFont(TTFont("SerifB", L + "LiberationSerif-Bold.ttf"))
    pdfmetrics.registerFont(TTFont("Sans", L + "LiberationSans-Regular.ttf"))
    pdfmetrics.registerFont(TTFont("SansB", L + "LiberationSans-Bold.ttf"))
    ss = getSampleStyleSheet()
    cuerpo = ParagraphStyle("c", fontName="Serif", fontSize=11, leading=14, spaceAfter=6)
    h1 = ParagraphStyle("h1", fontName="SansB", fontSize=18, leading=22, spaceAfter=10)
    h2 = ParagraphStyle("h2", fontName="SansB", fontSize=13, leading=16, spaceBefore=8, spaceAfter=6)
    doc = BaseDocTemplate(path, pagesize=A4, leftMargin=60, rightMargin=60, topMargin=60, bottomMargin=60)
    W, H = A4
    f1 = Frame(60, 60, W - 120, H - 120, id="uno")
    fa = Frame(60, 60, (W - 120) / 2 - 10, H - 120, id="a")
    fb = Frame(60 + (W - 120) / 2 + 10, 60, (W - 120) / 2 - 10, H - 120, id="b")
    doc.addPageTemplates([PageTemplate(id="Una", frames=[f1]), PageTemplate(id="Dos", frames=[fa, fb])])
    s = []
    s.append(Paragraph("Informe anual de la Fundación Río Claro", h1))
    s.append(Paragraph(
        "Durante el ejercicio de 2025 la fundación consolidó sus programas de educación ambiental, "
        "amplió la red de voluntarios y mejoró la gestión económica. Este documento resume las "
        "actividades principales, los resultados obtenidos y las cuentas del año.", cuerpo))
    s.append(Paragraph("1. Objetivos cumplidos", h2))
    items = ["Reforestación de 42 hectáreas en la cuenca alta del río.",
             "Formación de 1.350 alumnos en centros públicos de la región.",
             "Publicación de tres guías sobre biodiversidad y agua.",
             "Apertura de una oficina nueva en la ciudad de Logroño."]
    s.append(ListFlowable([ListItem(Paragraph(t, cuerpo), leftIndent=18) for t in items], bulletType="bullet", start="•"))
    s.append(Paragraph("2. Resumen económico", h2))
    datos = [["Concepto", "2024", "2025", "Variación"],
             ["Donaciones", "182.400", "205.900", "+12,9 %"],
             ["Subvenciones", "96.000", "88.500", "-7,8 %"],
             ["Gastos de personal", "121.300", "130.750", "+7,8 %"],
             ["Proyectos", "140.200", "151.600", "+8,1 %"],
             ["Resultado", "16.900", "12.050", "-28,7 %"]]
    t = Table(datos, colWidths=[160, 90, 90, 90])
    t.setStyle(TableStyle([("FONT", (0, 0), (-1, -1), "Serif", 10.5), ("FONT", (0, 0), (-1, 0), "SerifB", 10.5),
                           ("GRID", (0, 0), (-1, -1), 0.8, colors.black), ("ALIGN", (1, 0), (-1, -1), "RIGHT"),
                           ("BOTTOMPADDING", (0, 0), (-1, -1), 4)]))
    s.append(t)
    s.append(Spacer(1, 10))
    s.append(Paragraph(
        "Las cuentas fueron auditadas por una empresa independiente, que no encontró salvedades. "
        "El patronato aprobó el informe en la reunión del 14 de marzo y acordó destinar el "
        "excedente a la reserva para proyectos futuros.", cuerpo))
    s.append(NextPageTemplate("Dos"))
    s.append(PageBreak())
    s.append(Paragraph("3. Actividades en el territorio", h2))
    textos = [
        "El programa de escuelas visitó cuarenta y dos centros. Cada visita incluyó una charla, "
        "un taller práctico y una salida al campo para observar aves y plantas de ribera.",
        "Los voluntarios dedicaron más de nueve mil horas a tareas de limpieza, plantación y "
        "seguimiento de especies. La participación creció un veinte por ciento respecto al año anterior.",
        "En colaboración con la universidad se instalaron sensores de calidad del agua en seis puntos "
        "del río. Los datos se publican cada semana en la página web de la fundación.",
        "La campaña de sensibilización llegó a más de cien mil personas a través de la radio, la "
        "prensa local y las redes sociales, con especial atención a la población rural.",
        "Se firmaron acuerdos con cinco ayuntamientos para recuperar caminos tradicionales y "
        "señalizar rutas a pie que unen los pueblos del valle.",
        "El vivero de la fundación produjo veinte mil plantones de especies autóctonas, que se "
        "repartieron entre los proyectos de reforestación y los colegios participantes.",
        "Para el próximo año se prevé ampliar el programa a la comarca vecina, contratar a dos "
        "técnicos de campo y renovar el vehículo eléctrico de la oficina.",
        "La memoria completa, con las cuentas detalladas y el informe de auditoría, está disponible "
        "en la sede de la fundación para cualquier persona interesada.",
    ]
    for i, tx in enumerate(textos):
        if i == 4:
            s.append(Paragraph("4. Perspectivas", h2))
        s.append(Paragraph(tx, cuerpo))
    doc.build(s)


def degradar(im, rng, rot=0.9, ruido=6):
    im = im.convert("L").rotate(rot, resample=Image.BICUBIC, expand=False, fillcolor=255)
    a = np.asarray(im).astype(np.float32) + rng.normal(0, ruido, (im.height, im.width))
    n = int(a.size * 0.00005)
    a[rng.integers(0, a.shape[0], n), rng.integers(0, a.shape[1], n)] = 0
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8), "L")
    return im.point(lambda p: 255 if p > 150 else 0).convert("1")


def main():
    os.makedirs(DESTINO, exist_ok=True)
    rng = np.random.default_rng(7)
    with tempfile.TemporaryDirectory() as tmp:
        orig = os.path.join(tmp, "informe.pdf")
        es_doc(orig)
        pref = os.path.join(tmp, "p1")
        subprocess.run(["pdftoppm", "-r", "200", "-gray", "-png", "-f", "1", "-l", "1", "-singlefile", orig, pref], check=True)
        im = degradar(Image.open(pref + ".png"), rng)
        im.save(os.path.join(DESTINO, "escaneo_informe.pdf"), "PDF", resolution=200)
        txt = subprocess.run(["pdftotext", "-f", "1", "-l", "1", orig, "-"], capture_output=True, text=True, check=True).stdout
        with open(os.path.join(DESTINO, "escaneo_informe.txt"), "w") as f:
            f.write(txt)


if __name__ == "__main__":
    main()
