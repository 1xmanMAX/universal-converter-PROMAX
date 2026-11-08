#!/usr/bin/env bash
# Descarga MPXJ (LGPL-2.1, https://github.com/joniles/mpxj) y sus dependencias en tools/mpxj/lib, para
# que Universal Converter PROMAX lea los .mpp / .mpt originales de MS Project (y lo demás que lee MPXJ).
#
# Uso:  tools/mpxj/obtener.sh [versión]        (por omisión, la 16.10.0)
#
# Cómo: el paquete de Python «mpxj» de PyPI trae el jar de MPXJ con TODAS sus dependencias en
# mpxj/lib/ (es un zip). Se baja con pip (o con curl de PyPI si no hay pip) y se copian los .jar.
# Alternativa con Maven: mvn dependency:copy-dependencies sobre net.sf.mpxj:mpxj:<versión>.
set -euo pipefail

VERSION="${1:-16.10.0}"
AQUI="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESTINO="$AQUI/lib"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Descargando MPXJ $VERSION…"
if command -v pip3 >/dev/null 2>&1 || command -v pip >/dev/null 2>&1; then
    PIP="$(command -v pip3 || command -v pip)"
    "$PIP" download --no-deps --only-binary=:all: --dest "$TMP" "mpxj==$VERSION"
else
    URL="https://files.pythonhosted.org/packages/py3/m/mpxj/mpxj-$VERSION-py3-none-any.whl"
    curl -fsSL -o "$TMP/mpxj-$VERSION-py3-none-any.whl" "$URL"
fi

RUEDA="$(ls "$TMP"/mpxj-*.whl | head -n1)"
mkdir -p "$TMP/x" "$DESTINO"
if command -v unzip >/dev/null 2>&1; then
    unzip -q -o "$RUEDA" 'mpxj/lib/*' -d "$TMP/x"
else
    python3 -I -c "import sys, zipfile; z = zipfile.ZipFile(sys.argv[1]); [z.extract(n, sys.argv[2]) for n in z.namelist() if n.startswith('mpxj/lib/')]" "$RUEDA" "$TMP/x"
fi
# Las bibliotecas de pruebas (JUnit) no hacen falta para leer.
find "$TMP/x/mpxj/lib" -name '*.jar' ! -name 'junit-*' ! -name 'opentest4j-*' ! -name 'apiguardian-*' -exec cp {} "$DESTINO/" \;

echo "Listo: $(ls "$DESTINO"/*.jar | wc -l) jars en $DESTINO"
if command -v java >/dev/null 2>&1; then
    java -version 2>&1 | head -n1
else
    echo "Aviso: no hay «java» en el PATH. Instala Java 11 o posterior (o pon su ruta en UCX_JAVA)."
fi
