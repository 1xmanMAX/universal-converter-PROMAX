"""Genera los documentos de prueba del conversor (Word, PowerPoint, Excel y PDF).

python3 pruebas/generar/hacer_archivos.py pruebas/archivos
"""
import sys, os, io, struct, zlib
from docx import Document
from docx.shared import Pt, RGBColor, Inches, Cm
from docx.enum.text import WD_ALIGN_PARAGRAPH
from pptx import Presentation
from pptx.util import Inches as PI, Pt as PP
from pptx.dml.color import RGBColor as PRGB
from pptx.chart.data import CategoryChartData
from pptx.enum.chart import XL_CHART_TYPE
import openpyxl
from openpyxl.styles import Font, PatternFill, Border, Side, Alignment

dest = sys.argv[1] if len(sys.argv) > 1 else "pruebas/archivos"
os.makedirs(dest, exist_ok=True)

def png(w, h):
    raw = b"".join(b"\x00" + bytes(v for x in range(w) for v in (x * 255 // w, y * 255 // h, 160)) for y in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")

img = os.path.join(dest, "degradado.png")
open(img, "wb").write(png(120, 80))

# --- Word ---
d = Document()
d.core_properties.title = "Informe de prueba"
d.add_heading("Informe técnico de obra", 0)
d.add_heading("1. Introducción", 1)
p = d.add_paragraph("Este documento comprueba la conversión de alta fidelidad. Tiene texto en ")
r = p.add_run("negrita"); r.bold = True
p.add_run(", en ")
r = p.add_run("cursiva"); r.italic = True
p.add_run(", ")
r = p.add_run("en color"); r.font.color.rgb = RGBColor(0xC0, 0x20, 0x20)
p.add_run(" y con acentos: áéíóú ñ ü ¿¡ € — fin.")
p2 = d.add_paragraph("Un párrafo justificado y largo para que se parta en varios renglones y se vea dónde corta la maquetación. " * 4)
p2.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
d.add_heading("2. Lista de partidas", 1)
for t in ["Movimiento de tierras", "Concreto armado f'c=210", "Encofrado y desencofrado"]:
    d.add_paragraph(t, style="List Bullet")
for t in ["Primero", "Segundo", "Tercero"]:
    d.add_paragraph(t, style="List Number")
d.add_heading("3. Presupuesto", 1)
tabla = d.add_table(rows=1, cols=4)
tabla.style = "Table Grid"
for c, t in zip(tabla.rows[0].cells, ["Ítem", "Descripción", "Metrado", "Parcial (S/)"]):
    c.text = t
    c.paragraphs[0].runs[0].bold = True
filas = [("01.01", "Excavación manual", "125.50", "3,765.00"), ("01.02", "Relleno compactado", "80.00", "2,400.00"), ("02.01", "Concreto en zapatas", "32.75", "14,737.50"), ("", "TOTAL", "", "20,902.50")]
for f in filas:
    cs = tabla.add_row().cells
    for c, t in zip(cs, f):
        c.text = t
d.add_paragraph()
d.add_picture(img, width=Inches(2.5))
q = d.add_paragraph("Texto centrado al pie de la imagen.")
q.alignment = WD_ALIGN_PARAGRAPH.CENTER
d.add_page_break()
d.add_heading("4. Segunda página", 1)
d.add_paragraph("Contenido de la segunda página con un enlace y números 1.234,56.")
d.save(os.path.join(dest, "informe.docx"))

# --- PowerPoint ---
pr = Presentation()
s = pr.slides.add_slide(pr.slide_layouts[0])
s.shapes.title.text = "Avance de obra"
s.placeholders[1].text = "Semana 12 — Residencia"
s = pr.slides.add_slide(pr.slide_layouts[1])
s.shapes.title.text = "Hitos"
tf = s.placeholders[1].text_frame
tf.text = "Cimentación terminada"
for t in ["Estructura al 60 %", "Instalaciones en curso"]:
    tf.add_paragraph().text = t
s = pr.slides.add_slide(pr.slide_layouts[5])
s.shapes.title.text = "Gráfico y forma"
cd = CategoryChartData(); cd.categories = ["Ene", "Feb", "Mar"]; cd.add_series("Avance", (20, 45, 70))
s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, PI(0.5), PI(1.5), PI(5), PI(4), cd)
sh = s.shapes.add_shape(1, PI(6), PI(2), PI(3), PI(1.5))
sh.text = "Forma con texto"
sh.fill.solid(); sh.fill.fore_color.rgb = PRGB(0x2F, 0x9E, 0x44)
s.shapes.add_picture(img, PI(6), PI(4), PI(2))
pr.save(os.path.join(dest, "avance.pptx"))

# --- Excel ---
wb = openpyxl.Workbook()
ws = wb.active; ws.title = "Presupuesto"
ws.append(["Ítem", "Descripción", "Unidad", "Metrado", "P.U.", "Parcial"])
for c in ws[1]:
    c.font = Font(bold=True, color="FFFFFF"); c.fill = PatternFill("solid", fgColor="1971C2")
datos = [("01.01", "Excavación", "m3", 125.5, 30), ("01.02", "Relleno", "m3", 80, 30), ("02.01", "Concreto", "m3", 32.75, 450)]
for i, f in enumerate(datos, start=2):
    ws.append(list(f) + [f"=D{i}*E{i}"])
    ws.cell(i, 6).value = f[3] * f[4]
    ws.cell(i, 6).number_format = "#,##0.00"
ws.append(["", "TOTAL", "", "", "", sum(f[3] * f[4] for f in datos)])
ws.cell(5, 6).font = Font(bold=True)
thin = Side(style="thin", color="000000")
for row in ws.iter_rows(min_row=1, max_row=5, max_col=6):
    for c in row:
        c.border = Border(top=thin, bottom=thin, left=thin, right=thin)
ws.column_dimensions["B"].width = 28
ws.merge_cells("A7:F7"); ws["A7"] = "Nota: precios sin IGV"; ws["A7"].alignment = Alignment(horizontal="center")
ws2 = wb.create_sheet("Cronograma")
ws2.append(["Semana", "Avance %"])
for i in range(1, 9):
    ws2.append([i, i * 12.5])
wb.save(os.path.join(dest, "presupuesto.xlsx"))
print("listo:", dest)
