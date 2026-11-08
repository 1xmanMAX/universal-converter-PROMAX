#!/usr/bin/env bash
# Descarga la parte pública del corpus de calidad (ver docs/calidad.md) en DESTINO, fuera del repo.
#
#   pruebas/corpus/descargar.sh DESTINO
#
# Deja DESTINO/pdf, DESTINO/office y DESTINO/fuentes (Amiri y ZCOOL XiaoWei, OFL, para
# hacer_corpus.py --fuentes). Lo que no se pueda bajar se salta.
set -uo pipefail
dest=${1:?uso: descargar.sh DESTINO}
mkdir -p "$dest/pdf" "$dest/office" "$dest/fuentes"
bajar() { # carpeta nombre url
  curl -sSfL --max-time 120 -A "Mozilla/5.0" -o "$dest/$1/$2" "$3" || { rm -f "$dest/$1/$2"; echo "no se pudo: $3" >&2; }
}
for p in "attention 1706.03762" "resnet 1512.03385" "bert 1810.04805" "gpt3 2005.14165" "cjk_bert_chinese 2004.13922"; do
  set -- $p; bajar pdf "arxiv_$1.pdf" "https://arxiv.org/pdf/$2"
done
for f in f1040 fw4 fw9 p17 f1040sc i1040gi; do bajar pdf "irs_$f.pdf" "https://www.irs.gov/pub/irs-pdf/$f.pdf"; done
J=https://raw.githubusercontent.com/mozilla/pdf.js/master/test/pdfs
for f in TAMReview alphatrans asciihexdecode canvas sizes rotation ArabicCIDTrueType vertical mixedfonts devicen tracemonkey \
         issue7872 ShowText-ShadingPattern issue4061 issue5334 issue12120_reduced issue7454 issue9915_reduced issue10529 \
         noembed-jis7 noembed-eucjp noembed-sjis issue8823 pr4922; do
  bajar pdf "pdfjs_$f.pdf" "$J/$f.pdf"
done
P=https://raw.githubusercontent.com/py-pdf/sample-files/main
for f in 001-trivial/minimal-document.pdf 002-trivial-libre-office-writer/002-trivial-libre-office-writer.pdf \
         004-pdflatex-4-pages/pdflatex-4-pages.pdf 005-libreoffice-writer-password/libreoffice-writer-password.pdf \
         006-pdflatex-outline/pdflatex-outline.pdf 008-reportlab-inline-image/inline-image.pdf 009-pdflatex-geotopo/GeoTopo.pdf \
         011-google-doc-document/google-doc-document.pdf 012-libreoffice-form/libreoffice-form.pdf 013-reportlab-overlay/reportlab-overlay.pdf \
         015-arabic/habibi.pdf 016-libre-office-link/libre-office-link.pdf 017-unreadable-meta-data/unreadablemetadata.pdf \
         019-grayscale-image/grayscale-image.pdf 020-xmp/output_with_metadata_pymupdf.pdf 021-pdfa/crazyones-pdfa.pdf \
         022-pdfkit/pdfkit.pdf 023-cmyk-image/cmyk-image.pdf 024-annotations/annotated_pdf.pdf 025-attachment/with-attachment.pdf \
         026-latex-multicolumn/multicolumn.pdf; do
  bajar pdf "pypdf_$(basename "$f")" "$P/$f"
done
A=https://raw.githubusercontent.com/apache/poi/trunk/test-data
for f in document/sample.docx document/TestDocument.docx document/ComplexNumberedLists.docx document/Bug55142.docx:nestedtables.docx \
         document/ThreeColHeadFoot.docx:headerfooter.docx document/drawing.docx document/Headers.docx document/bug57031.docx \
         document/EmbeddedDocument.docx slideshow/sample.pptx slideshow/pie-chart.pptx:chart.pptx slideshow/table_test.pptx:table.pptx \
         slideshow/shapes.pptx slideshow/SmartArt.pptx slideshow/themes.pptx slideshow/bar-chart.pptx spreadsheet/sample.xlsx \
         spreadsheet/WithChart.xlsx:chart.xlsx spreadsheet/FormulaEvalTestData_Copy.xlsx:formulas.xlsx spreadsheet/SampleSS.xls:sample.xls \
         spreadsheet/Simple.xls:simple.xls spreadsheet/49966.xlsx spreadsheet/54034.xlsx spreadsheet/ExcelTables.xlsx \
         spreadsheet/SimpleWithComments.xlsx; do
  ruta=${f%%:*}; nombre=${f#*:}; [ "$nombre" = "$f" ] && nombre=$(basename "$ruta")
  bajar office "poi_$nombre" "$A/$ruta"
done
D=https://raw.githubusercontent.com/python-openxml/python-docx/master/tests/test_files
for f in test.docx having-images.docx; do bajar office "pydocx_$f" "$D/$f"; done
G=https://raw.githubusercontent.com/google/fonts/main/ofl
bajar fuentes Amiri-Regular.ttf "$G/amiri/Amiri-Regular.ttf"
bajar fuentes ZCOOLXiaoWei-Regular.ttf "$G/zcoolxiaowei/ZCOOLXiaoWei-Regular.ttf"
# Respuestas de error que llegan con código 200 (muy pequeñas): fuera.
find "$dest" -type f -size -100c -delete
echo "$(find "$dest/pdf" -type f | wc -l) PDF, $(find "$dest/office" -type f | wc -l) Office en $dest"
