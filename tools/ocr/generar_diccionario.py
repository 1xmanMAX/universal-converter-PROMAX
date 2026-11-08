#!/usr/bin/env python3
"""Genera crates/ucx-ocr/src/palabras_es.txt: las palabras con tilde o eñe del castellano para
devolverlas al texto del OCR (el modelo de ocrs no tiene esas letras: las lee como «?» o como la
letra sin tilde).

    pip install wordfreq && python3 tools/ocr/generar_diccionario.py

Datos: wordfreq (https://github.com/rspeer/wordfreq), las 60 000 palabras más frecuentes del
castellano. Los datos de wordfreq tienen licencia CC-BY-SA 4.0 (la misma que los modelos de ocrs).

Formato, una entrada por renglón, separado por tabuladores:

    clave   palabra   marca

* clave con «?»: la palabra con cada letra no ASCII cambiada por «?» («canci?n» → «canción»);
  marca 1 si quitando el «?» final queda otra palabra frecuente («llegar?»: «llegar» existe; el
  «?» puede ser el signo de interrogación).
* clave sin «?»: la palabra sin tildes, solo si la forma con tilde es al menos 10 veces más
  frecuente («cancion» → «canción»; «esta» no está porque «esta» también es palabra).
Por cada clave se queda la más frecuente.
"""
import os
import unicodedata

from wordfreq import top_n_list, zipf_frequency

N = 60000
NO_ASCII = set("áéíóúüñ")


def plegar(p):
    return "".join(c for c in unicodedata.normalize("NFD", p) if unicodedata.category(c) != "Mn")


def main():
    palabras = [p for p in top_n_list("es", N) if p.isalpha()]
    todas = set(palabras)
    con = [p for p in palabras if any(c in NO_ASCII for c in p)]
    salida = []
    vistas = set()
    for p in con:  # ya en orden de frecuencia
        clave = "".join("?" if c in NO_ASCII else c for c in p)
        if clave not in vistas:
            vistas.add(clave)
            marca = 1 if clave.endswith("?") and clave[:-1] in todas else 0
            salida.append(f"{clave}\t{p}\t{marca}")
        sin = plegar(p)
        # Sin tildes, solo si la forma con tilde es al menos 10 veces más frecuente.
        if sin not in vistas and zipf_frequency(p, "es") - zipf_frequency(sin, "es") >= 1.0:
            vistas.add(sin)
            salida.append(f"{sin}\t{p}\t0")
    raiz = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    ruta = os.path.join(raiz, "crates", "ucx-ocr", "src", "palabras_es.txt")
    with open(ruta, "w", encoding="utf-8") as f:
        f.write("# Generado por tools/ocr/generar_diccionario.py con datos de wordfreq (CC-BY-SA 4.0).\n")
        f.write("\n".join(salida) + "\n")
    print(ruta, len(salida), "entradas;", "ej. zipf(canción) =", zipf_frequency("canción", "es"))


if __name__ == "__main__":
    main()
