"""Pone lado a lado la página N de dos PDF (izquierda: referencia, derecha: ucx) en un PNG.
python3 comparar.py ref.pdf nuestro.pdf salida.png [pagina]"""
import sys, subprocess, tempfile, os
from PIL import Image
ref, nuestro, salida = sys.argv[1:4]
pag = sys.argv[4] if len(sys.argv) > 4 else "1"
t = tempfile.mkdtemp()
ims = []
for i, f in enumerate([ref, nuestro]):
    subprocess.run(["pdftoppm", "-r", "60", "-f", pag, "-l", pag, "-png", f, f"{t}/{i}"], check=True)
    ims.append(Image.open(sorted(p for p in (f"{t}/{x}" for x in os.listdir(t)) if os.path.basename(p).startswith(str(i)))[0]))
w = sum(i.width for i in ims) + 10; h = max(i.height for i in ims)
o = Image.new("RGB", (w, h), "red"); x = 0
for i in ims:
    o.paste(i, (x, 0)); x += i.width + 10
o.save(salida)
