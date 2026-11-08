"""Genera vendor/pixpin-hojas/tests/muestras/pequeno.xls (la muestra que esperan las pruebas de
pixpin-hojas): se escribe un .xlsx con openpyxl y LibreOffice lo guarda como Excel 97 (BIFF8)."""
import datetime, os, subprocess, sys, tempfile
import openpyxl
from openpyxl.styles import Font, PatternFill
d = tempfile.mkdtemp()
wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Ventas"
ws["A1"] = "Producto"; ws["B1"] = "Precio"
ws["A2"] = "Café ñandú"; ws["B2"] = 1234.5; ws["B2"].number_format = "#,##0.00"
ws["B2"].font = Font(bold=True); ws["B2"].fill = PatternFill("solid", fgColor="FFFF00")
ws["A3"] = "Té"; ws["B3"] = 9.99; ws["B3"].number_format = "0.00"
ws["A4"] = datetime.date(2026, 3, 15); ws["A4"].number_format = "dd/mm/yyyy"
ws["A6"] = "Nota combinada"; ws.merge_cells("A6:C6")
wb.create_sheet("Notas")["A1"] = "otra hoja"
x = os.path.join(d, "pequeno.xlsx"); wb.save(x)
subprocess.run(["soffice", "--headless", "--convert-to", "xls:MS Excel 97", "--outdir", d, x], check=True, capture_output=True)
dest = sys.argv[1] if len(sys.argv) > 1 else "vendor/pixpin-hojas/tests/muestras/pequeno.xls"
os.makedirs(os.path.dirname(dest), exist_ok=True)
os.replace(os.path.join(d, "pequeno.xls"), dest)
print("listo:", dest)
