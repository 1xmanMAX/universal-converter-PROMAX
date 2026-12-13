# Genera rtl_arabe_hebreo.pdf (pruebas/corpus/fijos, lo usa crates/ucx/tests/rtl.rs): una hoja con
# párrafos de derecha a izquierda escritos por LibreOffice (que pinta los glifos en orden visual,
# ya con su forma): un título árabe a la derecha, un párrafo árabe de dos renglones con números,
# un párrafo hebreo y un renglón latino con una palabra árabe dentro.
#
#   python3 pruebas/corpus/hacer_rtl.py pruebas/corpus/fijos/rtl_arabe_hebreo.pdf
import os, shutil, subprocess, sys, tempfile
from docx import Document
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml.ns import qn
from docx.shared import Pt

salida = os.path.abspath(sys.argv[1])
tmp = tempfile.mkdtemp()


def rtl(p, fuente="DejaVu Sans"):
    ppr = p._p.get_or_add_pPr()
    ppr.append(ppr.makeelement(qn("w:bidi"), {}))
    for r in p.runs:
        rpr = r._element.get_or_add_rPr()
        rpr.append(rpr.makeelement(qn("w:rtl"), {}))
        r.font.name = fuente
        r._element.rPr.rFonts.set(qn("w:cs"), fuente)


d = Document()
t = d.add_paragraph()
t.add_run("تقرير المبيعات السنوي").font.size = Pt(20)
rtl(t)
t.alignment = WD_ALIGN_PARAGRAPH.LEFT  # en un párrafo bidi: el comienzo (la derecha)
p = d.add_paragraph("بلغت المبيعات في عام 2024 حوالي 125 مليون دينار، بزيادة قدرها 12 في المئة عن العام السابق، "
                    "وتعود هذه الزيادة إلى افتتاح فروع جديدة في القاهرة والإسكندرية.")
rtl(p)
p.alignment = WD_ALIGN_PARAGRAPH.LEFT
h = d.add_paragraph("שלום עולם, זהו מסמך בדיקה בעברית עם מספר 42.")
rtl(h)
h.alignment = WD_ALIGN_PARAGRAPH.LEFT
d.add_paragraph("Texto latino con la palabra مرحبا dentro y el número 7.")
src = os.path.join(tmp, "rtl_arabe_hebreo.docx")
d.save(src)
subprocess.run(["soffice", f"-env:UserInstallation=file://{tmp}/perfil", "--headless", "--convert-to", "pdf", "--outdir", tmp, src],
               check=True, capture_output=True)
shutil.copy(os.path.join(tmp, "rtl_arabe_hebreo.pdf"), salida)
shutil.rmtree(tmp)
