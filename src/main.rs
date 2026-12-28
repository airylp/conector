// En Windows, sin ventana de consola junto a la app.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Primero: sus macros t!/tf! se usan en los demás módulos.
#[macro_use]
mod i18n;
mod app;
mod autoajuste;
mod bridge;
mod crypto;
mod descarga;
mod estilo;
mod export;
mod icon;
mod icons;
mod javadl;
mod javas;
#[cfg(target_os = "macos")]
mod macmenu;
mod kit;
mod matriz;
mod ordenes;
mod proto;
mod server;
mod sql;
mod store;
mod tls;
mod tunnel;
mod update;
mod urlparts;

use std::process::ExitCode;

/// Identidad de conector para los módulos comunes (logotipo, «Acerca de»…).
pub const APP: icon::Marca = icon::Marca {
    nombre: "conector",
    descripcion: || t!("Probador de conexiones JDBC con consola SQL"),
    letra: icon::LETRA_C,
    color: icon::VERDE,
    hecho_con: "Rust · egui / eframe · Java (JDBC)",
};

const HELP: &str = "conector: prueba conexiones JDBC.

Uso:
  conector                   abre la interfaz
  conector --ayuda           esta ayuda
  conector --listar          conexiones del catálogo (id, nombre, URL)
  conector --probar ID [--ajustar [--guardar]]
                             prueba una conexión (sale con 0 si conecta); con
                             --ajustar corrige sola lo que sepa (TLS, certificado,
                             driver…) y reintenta, como la interfaz; --guardar
                             guarda esos cambios si así conecta
  conector --matriz DIR [--sin-ajustar]
                             prueba cada conexión de DIR/conexiones/*.conexion con
                             cada Java de DIR/javas/ y cada driver de DIR/drivers/
                             (los de su tipo); deja DIR/informe.html e informe.tsv.
                             Contraseñas: DIR/claves.txt (id=clave) o CONECTOR_CLAVE
  conector --crear NOMBRE --url URL [--usuario U] [--clave C] [--grupo G]
                  [--driver CLASE] [--jar RUTA]… [--java RUTA] [--prop k=v]…
                  [--espera S] [--abrir]
                             crea una conexión en el catálogo (la ventana abierta la
                             ve sola; con --abrir la elige y muestra sus datos). La
                             contraseña también puede ir en CONECTOR_CLAVE y se
                             guarda solo en este equipo
  conector --ver ID          datos de una conexión (sin la contraseña)
  conector --abrir ID        la elige y muestra en la ventana abierta
                             (o al abrir conector, si está cerrado)
  conector --catalogo        ruta del catálogo
  conector --frase           crea o desbloquea la frase común del catálogo en este
                             equipo (la lee de CONECTOR_FRASE o de la entrada)
  conector --clave ID        guarda la contraseña de ID compartida y cifrada
                             (de CONECTOR_CLAVE o de la entrada)
  conector --servir [DIR:PUERTO]
                             servicio HTTPS+JSON para otros programas (por defecto
                             el de Ajustes, 0.0.0.0:7470); muestra token y huella

Variables: CONECTOR_CATALOGO (otra carpeta de catálogo), CONECTOR_CLAVE
(contraseña para --probar si no está recordada), JAVA_HOME.
Salida: 0 bien, 1 error, 2 uso incorrecto. Guía completa (también para agentes):
https://github.com/airylp/conector/blob/main/docs/LINEA-DE-ORDENES.md";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => gui(),
        // Para los instaladores: PNG del ícono (macOS/Linux) y .ico (Windows).
        Some("--ayuda" | "--help" | "-h") => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("--iconset") => {
            let dir = std::path::PathBuf::from(args.get(1).map_or("conector.iconset", String::as_str));
            match icon::write_iconset(&dir) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("--ico") => match std::fs::write(args.get(1).map_or("conector.ico", String::as_str), icon::ico()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Some("--listar") => {
            let s = store::Settings::load();
            for e in (store::Catalog { dir: s.catalog_dir() }).load() {
                println!("{}\t{}\t{}", e.conn.id, e.conn.name, e.conn.url);
            }
            ExitCode::SUCCESS
        }
        Some("--crear") => cli_create(&args[1..]),
        Some("--ver") => match args.get(1) {
            Some(id) => cli_show(id),
            None => {
                eprintln!("{HELP}");
                ExitCode::from(2)
            }
        },
        Some("--abrir") => match args.get(1) {
            Some(id) => match find_conn(id) {
                Some((_, e)) => cli_open(&e.conn.id, "abrir"),
                None => {
                    eprintln!("no hay ninguna conexión «{id}» (mira «conector --listar»)");
                    ExitCode::from(2)
                }
            },
            None => {
                eprintln!("{HELP}");
                ExitCode::from(2)
            }
        },
        Some("--catalogo") => {
            println!("{}", store::Settings::load().catalog_dir().display());
            ExitCode::SUCCESS
        }
        Some("--servir") => serve(args.get(1).cloned()),
        Some("--frase") => passphrase(),
        Some("--clave") => match args.get(1) {
            Some(id) => shared_password(id),
            None => {
                eprintln!("{HELP}");
                ExitCode::from(2)
            }
        },
        Some("--matriz") => match args.get(1) {
            Some(dir) => matriz::run(std::path::Path::new(dir), !args.iter().any(|a| a == "--sin-ajustar")),
            None => {
                eprintln!("{HELP}");
                ExitCode::from(2)
            }
        },
        Some("--probar") => match args.get(1) {
            Some(id) => cli_test(id, args.iter().any(|a| a == "--ajustar"), args.iter().any(|a| a == "--guardar")),
            None => {
                eprintln!("{HELP}");
                ExitCode::from(2)
            }
        },
        Some(_) => {
            eprintln!("{HELP}");
            ExitCode::from(2)
        }
    }
}

fn gui() -> ExitCode {
    let testing = std::env::var_os("CONECTOR_CAPTURA").is_some();
    // Reabrir donde estaba (mismo monitor), salvo en pruebas.
    // (CONECTOR_VENTANA=1: también en pruebas.)
    let saved = if testing && std::env::var_os("CONECTOR_VENTANA").is_none() { None } else { store::WindowState::load() };
    let viewport_extra = |v: eframe::egui::ViewportBuilder| match &saved {
        Some(w) => {
            let v = if let Some((x, y)) = w.pos { v.with_position([x, y]) } else { v };
            v.with_maximized(w.maximized)
        }
        None => v,
    };
    let options = eframe::NativeOptions {
        viewport: icon::con_icono(eframe::egui::ViewportBuilder::default()
            .with_active(!testing)
            .with_title("Conector")
            .with_app_id("conector")
            .with_inner_size(saved.as_ref().map_or([1180.0, 820.0], |w| [w.size.0, w.size.1]))
            .with_min_inner_size([760.0, 520.0])
            ),
        ..Default::default()
    };
    let options = eframe::NativeOptions { viewport: viewport_extra(options.viewport), ..options };
    let saved_monitor = saved.as_ref().and_then(|w| w.monitor);
    let (hide_sidebar, hide_form) = saved.as_ref().map_or((false, false), |w| (w.hide_sidebar, w.hide_form));
    match estilo::arrancar("conector", options, Box::new(move |cc| {
        let mut app = app::App::new(cc);
        app.saved_monitor = saved_monitor;
        app.show_sidebar = !hide_sidebar;
        app.show_form = !hide_form;
        Ok(Box::new(app))
    })) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("No se pudo abrir la ventana: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Valor de una variable o, si no está, una línea de la entrada estándar.
fn secret_input(var: &str, prompt: &str) -> String {
    if let Ok(v) = std::env::var(var) {
        return v;
    }
    eprint!("{prompt}: ");
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    s.trim_end_matches(['\n', '\r']).to_owned()
}

fn passphrase() -> ExitCode {
    let s = store::Settings::load();
    let dir = s.catalog_dir();
    let pass = secret_input("CONECTOR_FRASE", "Frase común");
    let mut secrets = store::Secrets::load();
    let key = match crypto::Lock::load(&dir) {
        Some(lock) => match lock.unlock(&pass) {
            Some(k) => k,
            None => {
                eprintln!("La frase no es correcta.");
                return ExitCode::FAILURE;
            }
        },
        None => match crypto::Lock::create(&pass) {
            Ok((lock, k)) => {
                if let Err(e) = lock.save(&dir) {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
                println!("Frase creada en {}", dir.join(crypto::FILE).display());
                k
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        },
    };
    match secrets.set_catalog_key(&dir, Some(&key)) {
        Ok(()) => {
            println!("Este equipo recuerda la frase de {}", dir.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn shared_password(id: &str) -> ExitCode {
    let s = store::Settings::load();
    let cat = store::Catalog { dir: s.catalog_dir() };
    let Some(mut c) = cat.load().into_iter().map(|e| e.conn).find(|c| c.id == id) else {
        eprintln!("No hay ninguna conexión «{id}» en {}", cat.dir.display());
        return ExitCode::from(2);
    };
    let Some(key) = store::Secrets::load().catalog_key(&cat.dir).filter(|k| crypto::Lock::load(&cat.dir).is_some_and(|l| l.verify(k))) else {
        eprintln!("Este equipo no tiene la frase común: usa antes conector --frase");
        return ExitCode::FAILURE;
    };
    let pass = secret_input("CONECTOR_CLAVE", "Contraseña");
    c.secret = crypto::encrypt(&key, &pass);
    match cat.save(&c, None) {
        Ok(_) => {
            println!("Contraseña de «{}» guardada cifrada en el catálogo", c.name);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("No se pudo guardar: {e:?}");
            ExitCode::FAILURE
        }
    }
}

/// Servicio de red sin interfaz (para un servidor o un equipo compartido).
fn serve(addr: Option<String>) -> ExitCode {
    let mut s = store::Settings::load();
    if s.serve_token.trim().len() < 16 {
        s.serve_token = store::new_token();
        if let Err(e) = s.save() {
            eprintln!("No se pudo guardar el token: {e}");
        }
    }
    let tls = if s.serve_tls {
        match tls::load(&s.serve_cert, &s.serve_key) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("TLS: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    let cfg = server::Config {
        tls: tls.as_ref().map(|t| t.config.clone()),
        addr: addr.unwrap_or_else(|| s.serve_addr.clone()),
        token: s.serve_token.clone(),
        share_passwords: s.serve_passwords,
        catalog: s.catalog_dir(),
        java: bridge::Config { java: s.java.clone(), jvm_opts: s.jvm.clone() },
        max_rows: s.max_rows,
    };
    match server::start(cfg.clone()) {
        Ok(srv) => {
            let scheme = if tls.is_some() { "https" } else { "http" };
            println!("Sirviendo {} en {scheme}://{}", cfg.catalog.display(), srv.addr);
            println!("Token: {}", cfg.token);
            match &tls {
                Some(t) => {
                    println!("Certificado: {}", t.cert_path.display());
                    println!("Huella SHA-256: {}", t.fingerprint);
                    println!(
                        "Prueba: curl --cacert '{}' -H 'Authorization: Bearer {}' https://localhost:{}/v1/conexiones",
                        t.cert_path.display(),
                        cfg.token,
                        srv.addr.rsplit(':').next().unwrap_or("7470")
                    );
                }
                None => {
                    println!("AVISO: sin TLS (servir_tls=no): todo viaja en claro.");
                    println!("Prueba: curl -H 'Authorization: Bearer {}' http://{}/v1/conexiones", cfg.token, srv.addr);
                }
            }
            loop {
                std::thread::park();
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Prueba desde la línea de órdenes: útil para scripts y otros programas.
/// `--ajustar`: como «Probar conexión» de la interfaz, aplica los arreglos de
/// `autoajuste` y reintenta (máx. 5); `--guardar`: si así conecta, los guarda.
fn cli_test(id: &str, fix: bool, keep: bool) -> ExitCode {
    let mut s = store::Settings::load();
    let cat = store::Catalog { dir: s.catalog_dir() };
    let entries = cat.load();
    let Some(e) = entries.iter().find(|e| e.conn.id == id).or_else(|| entries.iter().find(|e| e.conn.name.eq_ignore_ascii_case(id))) else {
        eprintln!("No hay ninguna conexión «{id}» en {}", cat.dir.display());
        return ExitCode::from(2);
    };
    let secrets = store::Secrets::load();
    let pass = std::env::var("CONECTOR_CLAVE").ok().or_else(|| secrets.password_for(&e.conn, &cat.dir)).unwrap_or_default();
    let mut conn = e.conn.clone();
    // La conexión puede llevar su propio Java.
    if !conn.java.trim().is_empty() {
        s.java = conn.java.trim().to_owned();
    }
    let mut tried: Vec<&'static str> = Vec::new();
    let mut applied: Vec<String> = Vec::new();
    let new_bridge = |s: &store::Settings| bridge::Bridge::new(bridge::Config { java: s.java.clone(), jvm_opts: s.jvm.clone() }, std::sync::Arc::new(|| {}));
    let mut b = new_bridge(&s);
    loop {
        let (ok, pairs) = cli_attempt(&mut b, &conn, &pass, &cat.dir);
        let next = if ok || !fix || tried.len() >= 5 { None } else { cli_fix(&s, &cat.dir, &conn, &pairs, &tried, true, true) };
        let Some(f) = next else {
            tunnel::close_all();
            println!("{}\t{}", if ok { "OK" } else { "ERROR" }, conn.name);
            for a in &applied {
                println!("ajuste\t{a}");
            }
            for (k, v) in &pairs {
                println!("{k}\t{}", v.replace('\n', " | "));
            }
            if ok && keep && !applied.is_empty() {
                match cat.save(&conn, Some(e.mtime)) {
                    Ok(_) => println!("guardada\tsí"),
                    Err(err) => println!("guardada\tno: {err:?}"),
                }
            }
            return if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE };
        };
        tried.push(f.key);
        for c in &f.changes {
            if let autoajuste::Change::Java(home, _) = c {
                // Queda en la conexión (`apply`), no en los ajustes.
                s.java = home.clone();
                b = new_bridge(&s);
            }
            autoajuste::apply(&mut conn, c);
        }
        eprintln!("ajuste: {}", f.text());
        applied.push(f.text());
    }
}

/// Arreglo de `autoajuste` para el error de un intento.
/// `other_jars`/`other_java`: si puede proponer otro jar u otro Java (la matriz
/// prueba cada combinación tal cual).
pub(crate) fn cli_fix(s: &store::Settings, catalog: &std::path::Path, conn: &store::Conn, pairs: &[(String, String)], tried: &[&'static str], other_jars: bool, other_java: bool) -> Option<autoajuste::Fix> {
    let err: String = pairs.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
    let props: String = conn.props.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let template = app::template_for(&conn.url);
    let java = bridge::java_major(&s.java);
    let swap = if other_jars && template == Some("SQL Server") { autoajuste::jar_change(conn, catalog, java) } else { None };
    let state = autoajuste::State { template, url: &conn.url, props: &props, legacy: conn.legacy_tls, driver: &conn.driver, swap };
    let current = bridge::java_path(&s.java);
    let java_for = |n: u32| {
        if !other_java {
            return None;
        }
        let mut all = javas::find();
        all.retain(|j| j.major().is_some_and(|m| m >= n) && bridge::java_path(&j.home.to_string_lossy()) != current);
        all.sort_by_key(|j| j.major());
        all.first().map(|j| (j.home.to_string_lossy().into_owned(), j.label()))
    };
    autoajuste::diagnose(&state, &err, tried, java_for)
}

/// Un intento de `probar`: (conectó, pares de la respuesta).
pub(crate) fn cli_attempt(b: &mut bridge::Bridge, conn: &store::Conn, pass: &str, catalog: &std::path::Path) -> (bool, Vec<(String, String)>) {
    let fields = match bridge::conn_fields(conn, pass, catalog) {
        Ok(f) => f,
        Err(err) => return (false, vec![("mensaje".into(), err)]),
    };
    let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let req = b.send("probar", &refs);
    // SQL Server: si falla el cifrado, Java hace además su diagnóstico de TLS.
    let limit = std::time::Duration::from_secs(conn.timeout as u64 + 55);
    let start = std::time::Instant::now();
    loop {
        let left = limit.saturating_sub(start.elapsed());
        match b.rx.recv_timeout(left) {
            Ok(bridge::Event::Msg(m)) if m.id == req => {
                return (&*m.kind == "ok", m.pairs().map(|(k, v)| (k.to_owned(), v.to_owned())).collect());
            }
            Ok(bridge::Event::Failed(id, err)) if id == req => return (false, vec![("mensaje".into(), err)]),
            Ok(bridge::Event::Exited(log)) => return (false, vec![("mensaje".into(), format!("Java se cerró\n{log}"))]),
            Ok(_) => {}
            Err(_) => return (false, vec![("mensaje".into(), format!("sin respuesta tras {} s", limit.as_secs()))]),
        }
    }
}

#[cfg(test)]
mod pruebas_mac {
    /// El Info.plist que arma empaquetar-mac.sh debe ser XML bien formado: uno roto (etiquetas
    /// sueltas) hacía que macOS no leyera el paquete y mostrara el ícono genérico.
    #[test]
    fn info_plist_bien_formado() {
        let s = include_str!("../empaquetar-mac.sh");
        let plist = s.split("<<PLIST\n").nth(1).and_then(|r| r.split("\nPLIST").next()).expect("heredoc PLIST");
        for tag in ["dict", "array", "plist"] {
            let open = plist.matches(&format!("<{tag}>")).count() + plist.matches(&format!("<{tag} ")).count();
            let close = plist.matches(&format!("</{tag}>")).count();
            assert_eq!(open, close, "<{tag}> sin cerrar o </{tag}> suelto en el Info.plist");
        }
        assert!(plist.contains("<key>CFBundleIconFile</key><string>conector</string>"));
    }
}

/// Valor de `--opción valor` (la última vez que aparece).
fn opt(args: &[String], name: &str) -> Option<String> {
    args.iter().rposition(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Todos los valores de una opción repetible (`--jar a --jar b`).
fn opts(args: &[String], name: &str) -> Vec<String> {
    args.windows(2).filter(|w| w[0] == name).map(|w| w[1].clone()).collect()
}

/// Conexión por id o por nombre.
fn find_conn(id: &str) -> Option<(store::Catalog, store::Entry)> {
    let s = store::Settings::load();
    let cat = store::Catalog { dir: s.catalog_dir() };
    let all = cat.load();
    let e = all.iter().find(|e| e.conn.id == id).or_else(|| all.iter().find(|e| store::loose(&e.conn.name) == store::loose(id) || store::loose(&e.conn.id) == store::loose(id)))?.clone();
    Some((cat, e))
}

/// Deja la orden para la ventana y dice si hay una abierta.
fn cli_open(id: &str, what: &str) -> ExitCode {
    let Some(dir) = store::config_dir().map(|c| ordenes::carpeta(&c)) else {
        eprintln!("sin carpeta de configuración");
        return ExitCode::FAILURE;
    };
    match ordenes::enviar(&dir, &[(what, id)]) {
        Ok(_) if ordenes::hay_ventana(&dir) => {
            println!("mostrada en la ventana abierta");
            ExitCode::SUCCESS
        }
        Ok(_) => {
            println!("conector no está abierto: se mostrará al abrirlo");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("no se pudo dejar la orden: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `conector --crear NOMBRE --url URL …`: escribe la conexión en el catálogo.
fn cli_create(args: &[String]) -> ExitCode {
    let name = args.first().filter(|n| !n.starts_with("--")).cloned().unwrap_or_default();
    let Some(url) = opt(args, "--url").filter(|u| !u.trim().is_empty()) else {
        eprintln!("falta --url\n\n{HELP}");
        return ExitCode::from(2);
    };
    if name.trim().is_empty() {
        eprintln!("falta el nombre: conector --crear \"Mi base\" --url …\n\n{HELP}");
        return ExitCode::from(2);
    }
    let s = store::Settings::load();
    let cat = store::Catalog { dir: s.catalog_dir() };
    if cat.load().iter().any(|e| e.conn.name.eq_ignore_ascii_case(name.trim())) {
        eprintln!("ya hay una conexión «{}»; elige otro nombre", name.trim());
        return ExitCode::from(2);
    }
    let mut c = store::Conn { name: name.trim().to_string(), url: url.trim().to_string(), ..store::Conn::new() };
    c.user = opt(args, "--usuario").unwrap_or_default();
    c.group = opt(args, "--grupo").unwrap_or_default();
    c.driver = opt(args, "--driver").unwrap_or_default();
    c.java = opt(args, "--java").unwrap_or_default();
    c.jars = opts(args, "--jar");
    c.props = opts(args, "--prop").iter().filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
    if let Some(t) = opt(args, "--espera").and_then(|t| t.parse().ok()) {
        c.timeout = t;
    }
    c.id = cat.free_id(&c.name);
    if let Err(e) = cat.save(&c, None) {
        eprintln!("no se pudo guardar: {e:?}");
        return ExitCode::FAILURE;
    }
    let pass = opt(args, "--clave").or_else(|| std::env::var("CONECTOR_CLAVE").ok()).filter(|p| !p.is_empty());
    if let Some(p) = pass {
        let mut sec = store::Secrets::load();
        if let Err(e) = sec.set(store::Secrets::key(&cat.dir, &c.id), Some(p)) {
            eprintln!("aviso: no se pudo guardar la contraseña: {e}");
        }
    }
    println!("creada\t{}\t{}", c.id, cat.path_of(&c.id).display());
    if args.iter().any(|a| a == "--abrir") {
        return cli_open(&c.id, "abrir");
    }
    ExitCode::SUCCESS
}

/// `conector --ver ID`: la conexión en su formato de archivo (la contraseña no sale).
fn cli_show(id: &str) -> ExitCode {
    let Some((cat, e)) = find_conn(id) else {
        eprintln!("no hay ninguna conexión «{id}»");
        return ExitCode::from(2);
    };
    print!("{}", e.conn.to_text());
    let local = store::Secrets::load().get(&store::Secrets::key(&cat.dir, &e.conn.id)).is_some();
    println!("# contraseña: {}", if local { "guardada en este equipo" } else if e.conn.secret.is_empty() { "no guardada" } else { "compartida (cifrada)" });
    println!("# archivo: {}", cat.path_of(&e.conn.id).display());
    ExitCode::SUCCESS
}
