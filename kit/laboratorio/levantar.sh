#!/bin/sh
# Laboratorio de conector: levanta los servidores (Docker), arma el kit de Linux
# si falta y lanza la matriz.  Uso:
#   sh kit/laboratorio/levantar.sh [servicio…]   (sin nada: todos los de compose.yml)
#   sh kit/laboratorio/levantar.sh --bajar       para y borra los contenedores
# Resultado: kit/laboratorio/.kit/informe.html
set -eu
cd "$(dirname "$0")"
if [ "${1:-}" = --bajar ]; then docker compose down; exit; fi
# Certificado del «servidor antiguo» (SHA-1, autofirmado).
if [ ! -f tls10/certs/servidor.pem ]; then
    mkdir -p tls10/certs
    openssl req -x509 -newkey rsa:2048 -sha1 -days 3650 -nodes -keyout tls10/certs/servidor.key -out tls10/certs/servidor.pem -subj "/CN=localhost" 2>/dev/null
    chmod 644 tls10/certs/*
fi
docker compose up -d "$@"
services=${*:-$(docker compose config --services)}
echo "Esperando a que arranquen: $services"
for s in $services; do
    # MySQL: el arranque de inicialización y el definitivo dicen «ready for connections».
    case "$s" in
        mssql*) ready="Recovery is complete"; n=1 ;;
        *) ready="ready for connections"; n=2 ;;
    esac
    i=0
    until [ "$(docker compose logs "$s" 2>&1 | grep -c "$ready")" -ge $n ]; do
        i=$((i + 1)); [ $i -gt 120 ] && { echo "✖ $s no arrancó"; exit 1; }
        sleep 2
    done
    echo "✔ $s"
done
sleep 5
# Kit de Linux (Java y drivers) con el conector compilado aquí.
bin=../../target/release/conector
[ -x "$bin" ] || (cd ../.. && cargo build --release)
[ -d .kit/javas ] || CONECTOR_EXE=$bin SIN_ZIP=1 sh ../armar.sh linux .kit
cp "$bin" .kit/conector
rm -f .kit/conexiones/*.conexion
for s in $services; do cp "conexiones/$s.conexion" .kit/conexiones/; done
for s in $services; do echo "$s=Conector.2026!"; done > .kit/claves.txt
CONECTOR_CONFIG="$PWD/.kit/.config" .kit/conector --matriz "$PWD/.kit"
