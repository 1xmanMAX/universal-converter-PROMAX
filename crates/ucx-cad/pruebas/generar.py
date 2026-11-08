"""Genera los planos de prueba de ucx-cad con ezdxf (pip install ezdxf).

    python3 -I crates/ucx-cad/pruebas/generar.py <carpeta>

Salen: completo.dxf (R2013 ASCII: de todo), completo-bin.dxf (el mismo en DXF binario),
r12.dxf (R12, lo mínimo), presentacion.dxf (un plano con una presentación y dos ventanas) y
grande.dxf (100 000 entidades, para medir).
"""
import math
import sys
from pathlib import Path

import ezdxf
from ezdxf.enums import TextEntityAlignment

salida = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
salida.mkdir(parents=True, exist_ok=True)


def completo():
    doc = ezdxf.new("R2013", setup=True)
    doc.header["$INSUNITS"] = 4  # mm
    doc.header["$LTSCALE"] = 50.0
    msp = doc.modelspace()
    doc.layers.add("MUROS", color=1, lineweight=50)
    doc.layers.add("EJES", color=5, linetype="DASHDOT")
    doc.layers.add("OCULTA", color=3, linetype="DASHED")
    doc.layers.add("TEXTOS", color=7)
    doc.layers.add("COTAS", color=4)
    doc.layers.add("SOMBREADO", color=8)
    doc.layers.add("APAGADA", color=2).off()
    doc.layers.add("CONGELADA", color=6).freeze()
    doc.layers.add("MOBILIARIO", color=30)

    # Muros: un rectángulo de 10 x 6 m (en mm) con polilínea gruesa por capa.
    msp.add_lwpolyline([(0, 0), (10000, 0), (10000, 6000), (0, 6000)], close=True, dxfattribs={"layer": "MUROS"})
    msp.add_lwpolyline([(200, 200), (9800, 200), (9800, 5800), (200, 5800)], close=True, dxfattribs={"layer": "MUROS"})
    # Polilínea con bulges: una ventana en arco y un óvalo de pista.
    msp.add_lwpolyline([(1000, 1000, 0, 0, 1), (3000, 1000, 0, 0, 0), (3000, 1500, 0, 0, 1), (1000, 1500, 0, 0, 0)],
                       format="xyseb", close=True, dxfattribs={"layer": "0", "color": 2})
    msp.add_lwpolyline([(4000, 1000, 0, 0, -0.4142), (5000, 1000, 0, 0, 0), (5000, 2000)], format="xyseb",
                       dxfattribs={"color": 6, "lineweight": 35})
    # Ejes (DASHDOT por capa) y una oculta (DASHED).
    msp.add_line((5000, -1000), (5000, 7000), dxfattribs={"layer": "EJES"})
    msp.add_line((-1000, 3000), (11000, 3000), dxfattribs={"layer": "EJES"})
    msp.add_line((500, 5000), (9500, 5000), dxfattribs={"layer": "OCULTA", "ltscale": 2.0})
    # Arcos, círculos y elipse.
    msp.add_circle((7500, 4000), 800, dxfattribs={"layer": "0", "color": 1})
    msp.add_arc((7500, 4000), 1200, 30, 150, dxfattribs={"color": 3})
    msp.add_ellipse((2500, 4000), major_axis=(1000, 300), ratio=0.4, dxfattribs={"color": 5})
    msp.add_ellipse((2500, 4000), major_axis=(0, 600), ratio=0.5, start_param=0, end_param=math.pi, dxfattribs={"color": 1})
    # Spline por puntos de control.
    msp.add_spline_control_frame([(6000, 500), (6500, 1500), (7500, 0), (8500, 1500), (9200, 600)], degree=3,
                                 dxfattribs={"color": 140})
    msp.add_spline([(6000, 2000), (6800, 2600), (7600, 2000), (8400, 2600)], dxfattribs={"color": 210})
    # Sólido (SOLID) y sombreados: liso con hueco y con patrón ANSI31.
    msp.add_solid([(8200, 4800), (9200, 4800), (8200, 5500), (9200, 5500)], dxfattribs={"color": 3})
    h = msp.add_hatch(color=4, dxfattribs={"layer": "SOMBREADO"})
    h.paths.add_polyline_path([(300, 300), (1800, 300), (1800, 900), (300, 900)], is_closed=True)
    h.paths.add_polyline_path([(600, 450), (900, 450), (900, 750), (600, 750)], is_closed=True)
    h2 = msp.add_hatch(color=256, dxfattribs={"layer": "SOMBREADO"})
    h2.set_pattern_fill("ANSI31", scale=20)
    h2.paths.add_polyline_path([(3500, 2500), (4800, 2500), (4800, 3500), (3500, 3500)], is_closed=True)
    ep = h2.paths.add_edge_path()
    ep.add_arc((4150, 3000), 250, 0, 360)
    h3 = msp.add_hatch(color=1, dxfattribs={"layer": "SOMBREADO"})
    h3.set_pattern_fill("BRICK", scale=10)
    ep = h3.paths.add_edge_path()
    ep.add_line((6200, 3300), (7000, 3300))
    ep.add_arc((7000, 3700), 400, -90, 90)
    ep.add_line((7000, 4100), (6200, 4100))
    ep.add_line((6200, 4100), (6200, 3300))
    # Textos: TEXT con alineaciones, giro, ancho y estilo TrueType; MTEXT con formato.
    doc.styles.add("ARIAL", font="arial.ttf")
    doc.styles.add("ROMANS", font="romans.shx")
    doc.styles.add("ESTRECHA", font="romans.shx").dxf.width = 0.7
    msp.add_text("PLANTA BAJA", height=350, dxfattribs={"layer": "TEXTOS", "style": "ARIAL"}).set_placement((300, 6300))
    msp.add_text("Centrado", height=200, dxfattribs={"style": "ROMANS", "color": 1}).set_placement((5000, 6300), align=TextEntityAlignment.BOTTOM_CENTER)
    msp.add_text("Derecha", height=150, dxfattribs={"style": "ROMANS"}).set_placement((9800, 6300), align=TextEntityAlignment.BOTTOM_RIGHT)
    msp.add_text("Girado 30°", height=180, rotation=30, dxfattribs={"style": "ARIAL", "color": 3}).set_placement((6000, 600))
    msp.add_text("Medio-centro", height=120, dxfattribs={"style": "ESTRECHA"}).set_placement((7500, 4000), align=TextEntityAlignment.MIDDLE_CENTER)
    msp.add_text("Ø25 ±0.1 %%c", height=120, dxfattribs={"style": "ROMANS"}).set_placement((300, 2000))
    mt = msp.add_mtext("Nota: {\\fArial|b1;negrita} y {\\C1;roja}\\Psegunda línea larga que se parte sola por palabras", dxfattribs={"layer": "TEXTOS", "style": "ARIAL"})
    mt.dxf.char_height = 150
    mt.dxf.width = 2500
    mt.set_location((600, 4800), attachment_point=1)
    mt2 = msp.add_mtext("Abajo derecha\\Pdos renglones", dxfattribs={"color": 5})
    mt2.dxf.char_height = 120
    mt2.set_location((9700, 400), attachment_point=9)
    # Bloque con atributo, insertado girado, escalado, en espejo y en matriz (MINSERT).
    blk = doc.blocks.new("SILLA", base_point=(250, 250))
    blk.add_lwpolyline([(0, 0), (500, 0), (500, 500), (0, 500)], close=True)
    blk.add_circle((250, 250), 150, dxfattribs={"color": 0})  # ByBlock
    blk.add_line((0, 500), (500, 600), dxfattribs={"color": 256})
    blk.add_attdef("NUM", (50, 50), dxfattribs={"height": 80})
    msp.add_blockref("SILLA", (1500, 2500), dxfattribs={"layer": "MOBILIARIO"}).add_auto_attribs({"NUM": "1"})
    msp.add_blockref("SILLA", (2500, 2500), dxfattribs={"layer": "MOBILIARIO", "rotation": 45, "xscale": 1.5, "yscale": 1.5, "color": 1}).add_auto_attribs({"NUM": "2"})
    msp.add_blockref("SILLA", (3200, 2500), dxfattribs={"layer": "MOBILIARIO", "xscale": -1})
    ins = msp.add_blockref("SILLA", (6500, 4700), dxfattribs={"layer": "MOBILIARIO", "color": 3})
    ins.grid(size=(2, 3), spacing=(600, 700))
    # Cotas (con su bloque anónimo).
    dimstyle = doc.dimstyles.get("EZDXF")
    dimstyle.dxf.dimtxt = 150
    dimstyle.dxf.dimlfac = 1
    dimstyle.dxf.dimasz = 120
    d = msp.add_linear_dim(base=(0, -600), p1=(0, 0), p2=(10000, 0), dimstyle="EZDXF", dxfattribs={"layer": "COTAS"})
    d.render()
    d = msp.add_linear_dim(base=(10600, 0), p1=(10000, 0), p2=(10000, 6000), angle=90, dimstyle="EZDXF", dxfattribs={"layer": "COTAS"})
    d.render()
    d = msp.add_radius_dim(center=(7500, 4000), radius=800, angle=45, dimstyle="EZDXF", dxfattribs={"layer": "COTAS"})
    d.render()
    # Multilínea (MLINE): dos paralelas.
    ml = msp.add_mline([(2200, 5300), (4000, 5300), (4000, 5650)], dxfattribs={"color": 5})
    ml.dxf.scale_factor = 60
    ml.update_geometry()
    # Capas apagada y congelada: no deben salir.
    msp.add_circle((5000, 3000), 2500, dxfattribs={"layer": "APAGADA"})
    msp.add_line((0, 0), (10000, 6000), dxfattribs={"layer": "CONGELADA"})
    # Color verdadero y punto.
    msp.add_line((300, 5500), (2000, 5500), dxfattribs={"true_color": ezdxf.colors.rgb2int((255, 128, 0)), "lineweight": 100})
    msp.add_point((5000, 3000))
    doc.saveas(salida / "completo.dxf")
    doc.saveas(salida / "completo-bin.dxf", fmt="bin")
    return doc


def r12():
    doc = ezdxf.new("R12")
    msp = doc.modelspace()
    doc.layers.add("A", color=1)
    msp.add_line((0, 0), (100, 50), dxfattribs={"layer": "A"})
    msp.add_circle((50, 25), 20, dxfattribs={"color": 3})
    msp.add_arc((50, 25), 30, 0, 90)
    msp.add_text("R12", height=8).set_placement((5, 60))
    p = msp.add_polyline2d([(0, 70), (40, 70), (40, 90)], dxfattribs={"color": 5})
    p[0].dxf.bulge = 0.5
    doc.saveas(salida / "r12.dxf")


def presentacion():
    doc = ezdxf.new("R2013", setup=True)
    doc.header["$INSUNITS"] = 4
    msp = doc.modelspace()
    doc.layers.add("PIEZA", color=1)
    msp.add_lwpolyline([(0, 0), (200, 0), (200, 100), (0, 100)], close=True, dxfattribs={"layer": "PIEZA"})
    msp.add_circle((60, 50), 30, dxfattribs={"layer": "PIEZA"})
    msp.add_circle((150, 50), 15, dxfattribs={"color": 5})
    msp.add_text("DETALLE", height=10).set_placement((10, 110))
    lay = doc.layouts.new("Hoja A4")
    lay.page_setup(size=(297, 210), margins=(10, 10, 10, 10), units="mm")
    # Ventana 1: toda la pieza a escala 1:1. Ventana 2: el círculo a 3:1.
    lay.add_viewport(center=(110, 110), size=(200, 150), view_center_point=(100, 50), view_height=150)
    lay.add_viewport(center=(250, 140), size=(60, 60), view_center_point=(85, 70), view_height=40)
    lay.add_lwpolyline([(5, 5), (292, 5), (292, 205), (5, 205)], close=True)
    lay.add_line((5, 25), (292, 25))
    lay.add_text("CAJETIN - PIEZA DE PRUEBA", height=6).set_placement((10, 12))
    doc.saveas(salida / "presentacion.dxf")


def grande():
    doc = ezdxf.new("R2013")
    msp = doc.modelspace()
    for i in range(20):
        doc.layers.add(f"C{i}", color=(i % 7) + 1)
    n = 0
    for i in range(250):
        for j in range(100):
            capa = f"C{(i + j) % 20}"
            x, y = i * 40.0, j * 40.0
            msp.add_line((x, y), (x + 30, y + 10), dxfattribs={"layer": capa})
            msp.add_circle((x + 15, y + 20), 8, dxfattribs={"layer": capa})
            msp.add_lwpolyline([(x, y + 30), (x + 10, y + 35), (x + 20, y + 30), (x + 30, y + 35)], dxfattribs={"layer": capa})
            msp.add_arc((x + 30, y + 30), 5, 0, 180, dxfattribs={"layer": capa})
            n += 4
    doc.saveas(salida / "grande.dxf")
    print("grande:", n, "entidades")


completo()
r12()
presentacion()
grande()
print("hecho en", salida)
