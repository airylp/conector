#!/bin/sh
# Arma el kit de pruebas de conexión: Java portátiles (Adoptium) y drivers de
# SQL Server y MySQL (Maven Central), todo verificado, más conector y los
# scripts para lanzar la matriz.  Uso:
#
#   sh kit/armar.sh windows DESTINO     kit para Windows x64 (+ DESTINO.zip)
#   sh kit/armar.sh linux DESTINO       kit para Linux x64 (laboratorio)
#
# Variables: JAVAS="8 11 17 21 25", CONECTOR_EXE=ruta (si no, se baja la última
# versión publicada), SIN_ZIP=1.
set -eu

os=${1:?windows|linux}
dest=${2:?carpeta de destino}
JAVAS=${JAVAS:-"8 11 17 21 25"}
here=$(cd "$(dirname "$0")" && pwd)
cache=${KIT_CACHE:-$HOME/.cache/conector-kit}
mkdir -p "$dest/javas" "$dest/drivers" "$dest/conexiones" "$cache"
dest=$(cd "$dest" && pwd)

# Drivers (grupo:artefacto:versión). SQL Server: una por versión mayor (jre8 sirve
# desde Java 8; jre11 desde 11). MySQL: 5.1 (servidores 5.x), 8.0, 8.4 y la última.
MSSQL="6.4.0.jre8 7.4.1.jre8 8.4.1.jre8 9.4.1.jre8 10.2.3.jre8 11.2.3.jre8 12.10.2.jre8 12.10.2.jre11 13.6.3.jre8 13.6.3.jre11"
MYSQL_ULTIMO=$(curl -fsS -m 30 https://repo1.maven.org/maven2/com/mysql/mysql-connector-j/maven-metadata.xml | sed -n 's:.*<release>\(.*\)</release>.*:\1:p') || true
# Sin red hacia Maven: la última que haya en la caché.
[ -n "$MYSQL_ULTIMO" ] || MYSQL_ULTIMO=$(ls "$cache" 2>/dev/null | sed -n 's/^mysql-connector-j-\(.*\)\.jar$/\1/p' | sort -V | tail -1)
[ -n "$MYSQL_ULTIMO" ] || { echo "✖ no se pudo saber la última versión de MySQL Connector/J"; exit 1; }
DRIVERS="mysql:mysql-connector-java:5.1.49 com.mysql:mysql-connector-j:8.0.33 com.mysql:mysql-connector-j:8.4.0 com.mysql:mysql-connector-j:$MYSQL_ULTIMO"
for v in $MSSQL; do DRIVERS="$DRIVERS com.microsoft.sqlserver:mssql-jdbc:$v"; done

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
sha1() { if command -v sha1sum >/dev/null; then sha1sum "$1" | cut -d' ' -f1; else shasum -a 1 "$1" | cut -d' ' -f1; fi; }

echo "== Drivers"
for d in $DRIVERS; do
    g=$(echo "$d" | cut -d: -f1 | tr . /); a=$(echo "$d" | cut -d: -f2); v=$(echo "$d" | cut -d: -f3)
    f="$a-$v.jar"
    url="https://repo1.maven.org/maven2/$g/$a/$v/$f"
    if [ ! -f "$cache/$f" ]; then
        curl -fsSL -o "$cache/$f.part" "$url"
        want=$(curl -fsSL "$url.sha1" | cut -c1-40)
        [ "$(sha1 "$cache/$f.part")" = "$want" ] || { echo "✖ $f: SHA-1 no coincide"; exit 1; }
        mv "$cache/$f.part" "$cache/$f"
    fi
    cp "$cache/$f" "$dest/drivers/"
    echo "✔ $f"
done

echo "== Java ($os)"
for v in $JAVAS; do
    api="https://api.adoptium.net/v3/assets/latest/$v/hotspot?architecture=x64&image_type=jre&os=$os"
    name= link= sum=
    if info=$(curl -fsSL -m 60 "$api"); then
        # Solo el objeto "package" (el zip/tar.gz); "installer" trae otra suma.
        info=$(printf '%s' "$info" | tr -d '\n' | sed -n 's/.*"package" *: *{\([^}]*\)}.*/\1/p')
        info=$(printf '%s' "$info" | tr ',' '\n')
        name=$(printf '%s' "$info" | sed -n 's/.*"name" *: *"\(OpenJDK[^"]*\.\(zip\|tar\.gz\)\)".*/\1/p' | head -1)
        link=$(printf '%s' "$info" | sed -n 's/.*"link" *: *"\(https[^"]*\.\(zip\|tar\.gz\)\)".*/\1/p' | head -1)
        sum=$(printf '%s' "$info" | sed -n 's/.*"checksum" *: *"\([0-9a-f]\{64\}\)".*/\1/p' | head -1)
    fi
    if [ -z "$name" ] || [ -z "$link" ] || [ -z "$sum" ]; then
        # Sin la API de Adoptium: la última versión publicada en GitHub (adoptium/temurinN-binaries).
        case "$os" in windows) ext=zip ;; *) ext=tar.gz ;; esac
        link=$(curl -fsSL -m 60 "https://api.github.com/repos/adoptium/temurin$v-binaries/releases/latest" \
            | sed -n "s/.*\"browser_download_url\" *: *\"\(https[^\"]*jre_x64_${os}_hotspot[^\"]*\.$ext\)\".*/\1/p" | head -1) || true
        name=${link##*/}
        sum=$( [ -n "$link" ] && curl -fsSL -m 60 "$link.sha256.txt" | cut -c1-64) || true
    fi
    [ -n "$name" ] && [ -n "$link" ] && [ -n "$sum" ] || { echo "✖ Java $v: sin datos de Adoptium"; exit 1; }
    if [ ! -f "$cache/$name" ]; then
        curl -fsSL -o "$cache/$name.part" "$link"
        [ "$(sha256 "$cache/$name.part")" = "$sum" ] || { echo "✖ $name: SHA-256 no coincide"; exit 1; }
        mv "$cache/$name.part" "$cache/$name"
    fi
    rm -rf "$dest/javas/java$v"; mkdir -p "$dest/javas/java$v"
    case "$name" in
        *.zip) unzip -q "$cache/$name" -d "$dest/javas/java$v" ;;
        *) tar -xzf "$cache/$name" -C "$dest/javas/java$v" ;;
    esac
    echo "✔ $name"
done

echo "== conector"
if [ -n "${CONECTOR_EXE:-}" ]; then
    cp "$CONECTOR_EXE" "$dest/"
else
    tag=$(curl -fsSL https://api.github.com/repos/airylp/conector/releases/latest | sed -n 's/.*"tag_name" *: *"\([^"]*\)".*/\1/p' | head -1)
    ver=${tag#v}
    case "$os" in
        windows) asset="conector-$ver-windows-x86_64.zip" ;;
        *) asset="conector-$ver-linux-x86_64.tar.gz" ;;
    esac
    curl -fsSL -o "$cache/$asset" "https://github.com/airylp/conector/releases/download/$tag/$asset"
    tmp=$(mktemp -d)
    case "$asset" in
        *.zip) unzip -q "$cache/$asset" -d "$tmp" ;;
        *) tar -xzf "$cache/$asset" -C "$tmp" ;;
    esac
    find "$tmp" -type f \( -name conector.exe -o -name conector \) -exec cp {} "$dest/" \;
    rm -rf "$tmp"
fi
echo "✔ conector"

# Ejemplos de conexión (se editan) y los lanzadores.
cp "$here/conexiones/"*.conexion "$dest/conexiones/" 2>/dev/null || true
cp "$here/LEEME.txt" "$dest/"
cp "$here/claves-ejemplo.txt" "$dest/claves.txt"
if [ "$os" = windows ]; then
    cp "$here/probar-todo.cmd" "$dest/"
else
    cp "$here/probar-todo.sh" "$dest/"; chmod +x "$dest/probar-todo.sh"
fi

if [ "$os" = windows ] && [ -z "${SIN_ZIP:-}" ]; then
    (cd "$(dirname "$dest")" && rm -f "$(basename "$dest").zip" && zip -qr "$(basename "$dest").zip" "$(basename "$dest")")
    echo "✔ $(dirname "$dest")/$(basename "$dest").zip ($(du -h "$dest.zip" | cut -f1))"
fi
echo "Kit listo en $dest"
