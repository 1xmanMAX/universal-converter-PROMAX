# Genera formas_vectoriales.pdf (pruebas/corpus/fijos, lo usa crates/ucx/tests/formas.rs): viñetas
# dibujadas (círculos, cuadrados y rombos de color), una banda de cabecera con el título en blanco,
# cajas redondeadas con flechas de punta rellena, una flecha diagonal de punta abierta, un trozo de
# tarta y, en la segunda hoja, rayas horizontales y una discontinua.
#
#   python3 pruebas/corpus/hacer_formas.py pruebas/corpus/fijos/formas_vectoriales.pdf
import sys, math
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas
from reportlab.lib.colors import HexColor, white, black

W, H = A4
c = canvas.Canvas(sys.argv[1], pagesize=A4, invariant=1)
c.setTitle("Formas vectoriales")
# Página 1
c.setFillColor(HexColor("#2E7D32")); c.rect(0, H - 110, W, 110, stroke=0, fill=1)
c.setFillColor(white); c.setFont("Helvetica-Bold", 24); c.drawString(50, H - 65, "Formas vectoriales")
c.setFont("Helvetica", 12); c.drawString(50, H - 90, "Una prueba de cajas, flechas, rayas y viñetas dibujadas.")
c.setFillColor(black); c.setFont("Helvetica", 12)
y = H - 150
items = [("c", "#E53935", "Primera viñeta: un círculo rojo dibujado."),
         ("c", "#E53935", "Segunda viñeta, también un círculo rojo."),
         ("s", "#1E88E5", "Tercera viñeta: un cuadrado azul."),
         ("s", "#1E88E5", "Cuarta viñeta: otro cuadrado azul."),
         ("d", "#8E24AA", "Quinta viñeta: un rombo morado."),
         ("d", "#8E24AA", "Sexta viñeta: otro rombo morado.")]
for k, col, txt in items:
    c.setFillColor(HexColor(col))
    cy = y + 4
    if k == "c":
        c.circle(57, cy, 3.5, stroke=0, fill=1)
    elif k == "s":
        c.rect(53.5, cy - 3.5, 7, 7, stroke=0, fill=1)
    else:
        p = c.beginPath(); p.moveTo(57, cy + 4); p.lineTo(61, cy); p.lineTo(57, cy - 4); p.lineTo(53, cy); p.close()
        c.drawPath(p, stroke=0, fill=1)
    c.setFillColor(black); c.drawString(72, y, txt)
    y -= 22
# Cajas redondeadas con flechas (punta rellena)
c.setStrokeColor(HexColor("#0A84FF")); c.setLineWidth(1.5)
yb = y - 70
for i, t in enumerate(["Leer", "Analizar", "Escribir"]):
    x = 60 + i * 170
    c.roundRect(x, yb, 120, 50, 8, stroke=1, fill=0)
    c.setFillColor(black); c.setFont("Helvetica-Bold", 13); c.drawCentredString(x + 60, yb + 20, t)
    if i < 2:
        x0, x1 = x + 125, x + 165
        c.line(x0, yb + 25, x1 - 7, yb + 25)
        c.setFillColor(HexColor("#0A84FF"))
        p = c.beginPath(); p.moveTo(x1, yb + 25); p.lineTo(x1 - 8, yb + 29); p.lineTo(x1 - 8, yb + 21); p.close()
        c.drawPath(p, stroke=0, fill=1)
# Flecha diagonal con punta abierta
c.setStrokeColor(HexColor("#FB8C00")); c.setLineWidth(2)
ax0, ay0, ax1, ay1 = 80, yb - 120, 200, yb - 40
c.line(ax0, ay0, ax1, ay1)
ang = math.atan2(ay1 - ay0, ax1 - ax0)
for s in (1, -1):
    a = ang + math.pi - s * 0.45
    c.line(ax1, ay1, ax1 + 10 * math.cos(a), ay1 + 10 * math.sin(a))
# Trozo de tarta
c.setFillColor(HexColor("#FDD835")); c.setStrokeColor(HexColor("#5D4037")); c.setLineWidth(1)
p = c.beginPath(); p.moveTo(400, yb - 80); p.arcTo(350, yb - 130, 450, yb - 30, startAng=20, extent=110); p.close()
c.drawPath(p, stroke=1, fill=1)
c.setFillColor(black); c.setFont("Helvetica", 11)
c.drawString(50, 90, "Pie de la primera hoja.")
c.showPage()
# Página 2: rayas horizontales y una discontinua
c.setFont("Helvetica-Bold", 16); c.drawString(50, H - 70, "Notas")
c.setStrokeColor(HexColor("#9E9E9E")); c.setLineWidth(0.8)
for i in range(10):
    yy = H - 110 - i * 28
    c.line(50, yy, W - 50, yy)
c.setDash(6, 4); c.setStrokeColor(HexColor("#D32F2F")); c.setLineWidth(1.2)
c.line(50, H - 420, W - 50, H - 420)
c.setDash()
c.setFont("Helvetica", 11); c.setFillColor(black); c.drawString(50, H - 440, "Debajo de la raya discontinua roja.")
c.showPage()
c.save()
