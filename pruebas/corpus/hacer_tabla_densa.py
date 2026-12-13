# Genera tabla_densa.pdf (pruebas/corpus/fijos, lo usa crates/ucx/tests/tabla_densa.rs): dos hojas
# con una tabla de datos densa como las de retenciones de Hacienda (IRS Pub. 15-T): 50 filas × 9
# columnas de números pequeños, una raya cada 5 filas, rayas verticales solo entre los grupos de
# columnas, las columnas pares sombreadas fila a fila (cebra) y una cabecera de dos filas con
# rótulos que abarcan dos columnas.
#
#   python3 pruebas/corpus/hacer_tabla_densa.py pruebas/corpus/fijos/tabla_densa.pdf
import sys
from reportlab.lib.pagesizes import letter
from reportlab.pdfgen import canvas
from reportlab.lib.colors import HexColor, black

W, H = letter
c = canvas.Canvas(sys.argv[1], pagesize=letter, invariant=1)
c.setTitle("Tabla densa")
X0, X1 = 42, 570
# 9 columnas: «Desde», «Hasta» y 7 importes.
xs = [X0, 95, 145, 205, 265, 325, 385, 445, 505, X1]
grupos = [X0, 145, 265, 385, 505, X1]  # rayas verticales: entre grupos
FILA = 8.6
for hoja in range(2):
    c.setFont("Helvetica-Bold", 11)
    c.drawString(X0, H - 45, "Tabla densa de prueba, hoja %d" % (hoja + 1))
    top = H - 70
    # Cabecera: dos filas; la primera con rótulos sobre dos columnas.
    c.setLineWidth(0.5)
    c.line(X0, top, X1, top)
    c.setFont("Helvetica-Bold", 8)
    rot = ["Importe", "Grupo A", "Grupo B", "Grupo C", "Grupo D"]
    for g in range(5):
        c.drawCentredString((grupos[g] + grupos[g + 1]) / 2, top - 10, rot[g])
    c.line(X0, top - 14, X1, top - 14)
    c.setFont("Helvetica", 8)
    sub = ["Desde", "Hasta", "Normal", "Casilla", "Normal", "Casilla", "Normal", "Casilla", "Extra"]
    for k in range(9):
        c.drawRightString(xs[k + 1] - 3, top - 24, sub[k])
    y = top - 28
    c.line(X0, y, X1, y)
    cab = y
    for f in range(50):
        y0 = y - FILA
        # Cebra: columnas pares sombreadas fila a fila.
        c.setFillColor(HexColor("#E6E7E7"))
        for k in (3, 5, 7):
            c.rect(xs[k], y0, xs[k + 1] - xs[k], FILA, stroke=0, fill=1)
        c.setFillColor(black)
        base = y0 + 2.2
        desde = 1000 + (hoja * 50 + f) * 10
        vals = ["$%s" % format(desde, ","), "$%s" % format(desde + 10, ",")]
        for k in range(7):
            vals.append("$%d" % max(0, (desde - 1000) // (7 + k * 3) - k))
        c.setFont("Helvetica-Bold", 8)
        for k, v in enumerate(vals):
            if k == 2:
                c.setFont("Helvetica", 8)
            c.drawRightString(xs[k + 1] - 3, base, v)
        y = y0
        if f % 5 == 4:
            c.line(X0, y, X1, y)
    for gx in grupos:
        c.line(gx, top, gx, y)
    c.setFont("Helvetica", 8)
    c.drawString(X0, 40, "%d" % (hoja + 1))
    c.drawRightString(X1, 40, "Tabla densa (prueba)")
    c.showPage()
c.save()
