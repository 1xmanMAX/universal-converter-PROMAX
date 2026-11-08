"""Resume el TSV del arnés (`crates/ucx/tests/corpus.rs`) en tablas Markdown para docs/calidad.md.

    python3 -I pruebas/corpus/resumen.py resultados.tsv [--lentas 2.0]

* Tasa de aciertos por conversión (origen → destino): BIEN / total, y cuántas fueron FALLO
  (Err), INVALIDO (la salida no la abre otra herramienta), PANICO y TIEMPO.
* Rendimiento: páginas por segundo de PDF→DOCX (páginas de entrada), DOCX→PDF y XLSX→PDF
  (páginas de la salida según pdfinfo), y las conversiones de más de N s por página.
* Los casos graves (PANICO, TIEMPO, INVALIDO) con su mensaje.
"""
import collections, csv, re, sys

ruta = sys.argv[1]
lentas = float(sys.argv[sys.argv.index("--lentas") + 1]) if "--lentas" in sys.argv else 2.0
filas = [f for f in csv.DictReader(open(ruta, encoding="utf-8"), delimiter="\t", quoting=csv.QUOTE_NONE) if f["destino"] != "-"]


def paginas(f):
    """Páginas de la conversión: las de entrada (PDF) o las de la salida PDF."""
    if f["paginas_entrada"]:
        return int(f["paginas_entrada"])
    m = re.search(r"paginas=(\d+)", f["validacion"])
    return int(m.group(1)) if m else None


por = collections.defaultdict(collections.Counter)
for f in filas:
    por[(f["origen"], f["destino"])][f["estado"]] += 1
print("## Tasa de aciertos por conversión\n")
print("| Conversión | Total | Bien | Err | Inválido | Pánico | Tiempo | % bien |")
print("|---|---:|---:|---:|---:|---:|---:|---:|")
tot = collections.Counter()
for (o, d), c in sorted(por.items()):
    n = sum(c.values())
    tot.update(c)
    print(f"| {o} → {d} | {n} | {c['BIEN']} | {c['FALLO']} | {c['INVALIDO']} | {c['PANICO']} | {c['TIEMPO']} | {100 * c['BIEN'] / n:.0f} % |")
n = sum(tot.values())
print(f"| **Todas** | **{n}** | **{tot['BIEN']}** | **{tot['FALLO']}** | **{tot['INVALIDO']}** | **{tot['PANICO']}** | **{tot['TIEMPO']}** | **{100 * tot['BIEN'] / max(n, 1):.0f} %** |\n")

print("## Rendimiento\n")
print("| Conversión | Archivo | Páginas | Tiempo (s) | Páginas/s | Memoria pico (MB) |")
print("|---|---|---:|---:|---:|---:|")
for o, d in (("pdf", "docx"), ("docx", "pdf"), ("xlsx", "pdf"), ("pptx", "pdf"), ("pdf", "pdf"), ("pdf", "xlsx")):
    sel = [f for f in filas if f["origen"] == o and f["destino"] == d and f["estado"] in ("BIEN", "INVALIDO") and paginas(f)]
    sel.sort(key=lambda f: -paginas(f))
    for f in sel[:6]:
        p, s = paginas(f), int(f["ms"]) / 1000
        mem = f"{int(f['vmhwm_kb']) / 1024:.0f}" if f["vmhwm_kb"] else ""
        print(f"| {o} → {d} | {f['archivo']} | {p} | {s:.2f} | {p / max(s, 1e-3):.1f} | {mem} |")
    if sel:
        ps, ss = sum(paginas(f) for f in sel), sum(int(f["ms"]) for f in sel) / 1000
        print(f"| {o} → {d} | *todas ({len(sel)})* | {ps} | {ss:.1f} | **{ps / max(ss, 1e-3):.1f}** | |")
print()
lentos = [f for f in filas if paginas(f) and int(f["ms"]) / 1000 / paginas(f) > lentas]
if lentos:
    print(f"### Más de {lentas} s por página\n")
    for f in sorted(lentos, key=lambda f: -int(f["ms"]) / paginas(f)):
        print(f"* {f['archivo']} {f['origen']} → {f['destino']}: {int(f['ms']) / 1000:.1f} s, {paginas(f)} pág. ({int(f['ms']) / 1000 / paginas(f):.1f} s/pág.) {f['estado']}")
    print()
mem = sorted((f for f in filas if f["vmhwm_kb"]), key=lambda f: -int(f["vmhwm_kb"]))[:10]
print("### Mayor memoria pico\n")
for f in mem:
    print(f"* {f['archivo']} {f['origen']} → {f['destino']}: {int(f['vmhwm_kb']) / 1024:.0f} MB ({f['estado']}, {int(f['ms']) / 1000:.1f} s)")
print()
print("## Casos graves\n")
for e in ("PANICO", "TIEMPO", "INVALIDO"):
    sel = [f for f in filas if f["estado"] == e]
    if sel:
        print(f"### {e} ({len(sel)})\n")
        for f in sel:
            print(f"* `{f['archivo']}` {f['origen']} → {f['destino']} ({int(f['ms']) / 1000:.1f} s): {(f['mensaje'] or f['validacion'])[:300]}")
        print()
print("## Errores (Err) más frecuentes\n")
c = collections.Counter(re.sub(r"/\S+", "…", f["mensaje"])[:140] for f in filas if f["estado"] == "FALLO")
for m, k in c.most_common(25):
    print(f"* {k} × {m}")
