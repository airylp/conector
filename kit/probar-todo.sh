#!/bin/sh
# Prueba cada conexión de conexiones/ con cada Java de javas/ y cada driver de
# drivers/; deja informe.html. Las contraseñas van en claves.txt.
cd "$(dirname "$0")" || exit 1
CONECTOR_CONFIG="$PWD/.config" ./conector --matriz "$PWD" "$@"
