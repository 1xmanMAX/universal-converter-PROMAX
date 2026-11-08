"""Compara el texto que saca `ucx` de cada PDF con el de `pdftotext` (poppler), como referencia.

    python3 -I pruebas/corpus/comparar_texto.py UCX_BIN CARPETA_DE_PDF [--contrasena qa]

Para cada PDF: cobertura = qué parte de las palabras de pdftotext aparece en la salida `.txt` de
ucx (bolsa de palabras, sin mayúsculas ni puntuación), y al revés. Una cobertura baja señala texto
perdido (CJK, árabe, fuentes sin ToUnicode, páginas giradas) o inventado.
"""
import collections, os, re, subprocess, sys, tempfile

ucx, carpeta = sys.argv[1], sys.argv[2]
PAL = re.compile(r"\w+", re.UNICODE)


def bolsa(t):
    return collections.Counter(p.lower() for p in PAL.findall(t))


def cobertura(ref, otro):
    total = sum(ref.values())
    return 1.0 if total == 0 else sum(min(n, otro[p]) for p, n in ref.items()) / total


print("| PDF | palabras (poppler) | palabras (ucx) | cobertura de poppler | cobertura de ucx | ms |")
print("|---|---:|---:|---:|---:|---:|")
with tempfile.TemporaryDirectory() as tmp:
    for n in sorted(os.listdir(carpeta)):
        if not n.endswith(".pdf"):
            continue
        p = os.path.join(carpeta, n)
        pw = ["-upw", "qa"] if "usuario_qa" in n else []
        r = subprocess.run(["pdftotext", *pw, "-enc", "UTF-8", p, "-"], capture_output=True, timeout=120)
        if r.returncode:
            continue
        ref = bolsa(r.stdout.decode("utf-8", "replace"))
        salida = os.path.join(tmp, "s.txt")
        import time
        t0 = time.time()
        r2 = subprocess.run([ucx, p, salida, *(["--contrasena", "qa"] if pw else [])], capture_output=True, timeout=300)
        ms = int((time.time() - t0) * 1000)
        if r2.returncode or not os.path.exists(salida):
            print(f"| {n} | {sum(ref.values())} | ERR | | | {ms} |")
            continue
        mio = bolsa(open(salida, encoding="utf-8", errors="replace").read())
        os.remove(salida)
        print(f"| {n} | {sum(ref.values())} | {sum(mio.values())} | {100 * cobertura(ref, mio):.0f} % | {100 * cobertura(mio, ref):.0f} % | {ms} |")
