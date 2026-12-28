# conector desde la línea de órdenes

Todo lo que se puede hacer sin abrir la interfaz: crear y ver conexiones, mostrarlas en la
ventana abierta y probarlas. Sirve para scripts y para asistentes o agentes (como Claude).

- Las órdenes imprimen texto simple: **una línea por resultado, campos separados por tabulador** (en las tablas, `⇥` = tabulador).
- **Códigos de salida:** `0` bien · `1` error (no se pudo guardar, sin conexión…) · `2` uso
  incorrecto (falta un dato, no existe la conexión). Los mensajes de error van a la salida de error.
- `conector --ayuda` muestra el resumen.

## Órdenes

| Orden | Qué hace | Imprime |
|---|---|---|
| `conector --listar` | Conexiones del catálogo | `id⇥nombre⇥url` por conexión |
| `conector --crear NOMBRE --url URL [opciones]` | Crea una conexión | `creada⇥id⇥archivo` |
| `conector --ver ID` | Datos de una conexión (sin la contraseña) | El archivo `.conexion` y dos líneas `# contraseña:` y `# archivo:` |
| `conector --abrir ID` | La elige y muestra en la ventana abierta | `mostrada en la ventana abierta` o `conector no está abierto: se mostrará al abrirlo` |
| `conector --probar ID [--ajustar [--guardar]]` | Prueba la conexión | `OK⇥nombre` o `ERROR⇥nombre`, y detalles `clave⇥valor` |
| `conector --catalogo` | Carpeta del catálogo | La ruta |

`ID` acepta el id o el nombre de la conexión, sin importar mayúsculas, espacios, guiones ni acentos
(`"MySQL ventas"`, `mysql-ventas` y `mysqlventas` encuentran la misma).

### `--crear`

```
conector --crear "Ventas" --url jdbc:postgresql://db.local:5432/ventas \
  --usuario app --clave 's3cr3to' --grupo Producción --abrir
```

| Opción | Para qué |
|---|---|
| `--url URL` | URL JDBC (obligatoria). Ejemplos: `jdbc:postgresql://host:5432/base`, `jdbc:mysql://host:3306/base`, `jdbc:sqlserver://host:1433;databaseName=base`, `jdbc:oracle:thin:@//host:1521/servicio` |
| `--usuario U` | Usuario |
| `--clave C` | Contraseña. Se guarda **solo en este equipo** (nunca en el catálogo compartido). También puede ir en la variable `CONECTOR_CLAVE` |
| `--grupo G` | Grupo en la lista |
| `--driver CLASE` | Clase del driver (vacío = la busca según la URL) |
| `--jar RUTA` | Jar del driver (se puede repetir). Sin jar se usan los de la carpeta `drivers` del catálogo |
| `--java RUTA` | Java propio de esta conexión (carpeta del JDK/JRE); sin él, el de Ajustes |
| `--prop clave=valor` | Propiedad JDBC (se puede repetir), p. ej. `--prop sslmode=disable` |
| `--espera S` | Segundos de espera al conectar |
| `--abrir` | Además, mostrarla en la ventana abierta |

Si ya hay una conexión con ese nombre, no la pisa: sale con `2`.

### `--probar`

```
conector --probar ventas --ajustar
```

Sale con `0` si conecta. Con `--ajustar` corrige sola lo que sepa (TLS antiguo, certificado,
driver, Java…) y reintenta, como la interfaz; cada cambio sale como `ajuste⇥…`. Con `--guardar`,
si así conecta, guarda esos cambios en la conexión. La contraseña es la guardada en este equipo o
`CONECTOR_CLAVE`.

## La ventana abierta

`--crear` escribe la conexión en el catálogo: la ventana abierta la ve sola en la lista (en unos
segundos). `--abrir` (o `--crear … --abrir`) además la elige y abre sus datos.

Por dentro, la orden se deja en `<config>/ordenes/` y la ventana la recoge cada segundo; si conector
está cerrado, la orden espera y se aplica al abrirlo. `<config>` es `~/.config/conector` (Linux),
`~/Library/Application Support/conector` (macOS) o `%APPDATA%\conector` (Windows).

## Guía para agentes

1. **Mira lo que hay:** `conector --listar`.
2. **Crea:** `conector --crear "NOMBRE" --url … --usuario …`. La contraseña, mejor en
   `CONECTOR_CLAVE` que en la línea de órdenes (no queda en el historial). Lee el id de la línea
   `creada⇥id⇥archivo`.
3. **Comprueba:** `conector --probar ID --ajustar` (código `0` = conecta) o `conector --ver ID`.
4. **Muéstrasela a la persona:** `conector --abrir ID`.

Reglas:

- No escribas contraseñas en archivos ni en el catálogo: usa `--clave` o `CONECTOR_CLAVE`.
- Comprueba el código de salida de cada orden; los errores dicen qué falta.
- Para cambiar una conexión existente, edita su archivo (`--ver` dice cuál) o usa la interfaz.

## Formato de un archivo `.conexion`

Texto `clave=valor`, una por línea (es lo que escribe `--crear` y muestra `--ver`):

```
nombre=Ventas
grupo=Producción
url=jdbc:postgresql://db.local:5432/ventas
usuario=app
timeout=15
prop.sslmode=disable
```

Otras claves: `driver`, `java`, `jar` (repetible), `notas`, `tls_antiguo=si` (servidores que solo
hablan TLS 1.0/1.1), `ssh`, `ssh_clave`, `ssh_destino`, `ssh_opciones` (túnel SSH). Los saltos de
línea en un valor se escriben como `\n`.
