//! `conector --matriz DIR`: prueba cada conexión con cada Java y cada driver
//! de un kit y deja un informe (HTML y TSV). Sirve para el kit de campo (equipo
//! sin internet, servidor real) y para el laboratorio con Docker.
//!
//! DIR/conexiones/*.conexion  conexiones (mismo formato que el catálogo)
//! DIR/javas/*                Java portátiles (JRE o JDK descomprimidos)
//! DIR/drivers/*.jar          drivers; a cada conexión le tocan los de su tipo
//! DIR/claves.txt             opcional: id=contraseña (si no, CONECTOR_CLAVE)

use crate::{app, autoajuste, bridge, javadl, javas, store};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

/// Resultado de una combinación.
#[derive(Clone, Debug)]
pub struct Cell {
    pub conn: usize,
    pub java: usize,
    pub jar: usize,
    /// `None` = no aplica (el driver pide un Java más nuevo).
    pub ok: Option<bool>,
    pub ms: String,
    /// Ajustes aplicados (texto) y los cambios para repetirlos.
    pub fixes: Vec<String>,
    pub changes: Vec<autoajuste::Change>,
    pub msg: String,
    pub product: String,
    /// Usuario o contraseña incorrectos: la matriz se detiene (no bloquear la cuenta).
    pub auth: bool,
}

/// Error de autenticación (no de Java, driver ni red): SQL Server 18456, MySQL 1045,
/// Oracle ORA-01017, PostgreSQL 28P01, SQLSTATE 28xxx.
pub fn is_auth_error(pairs: &[(String, String)]) -> bool {
    let get = |k: &str| pairs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()).unwrap_or("");
    let code = get("codigo").trim();
    let state = get("sqlstate").trim();
    let msg = get("mensaje").to_lowercase();
    ["18456", "1045", "1017"].contains(&code)
        || state.starts_with("28")
        || ["login failed for user", "error de inicio de sesión del usuario", "access denied for user", "ora-01017", "password authentication failed", "invalid username/password", "échec de l'ouverture de session"].iter().any(|p| msg.contains(p))
}

pub fn run(dir: &Path, fix: bool) -> ExitCode {
    let conns = load_conns(dir);
    let javas = find_javas(&dir.join("javas"));
    let jars = find_jars(&dir.join("drivers"));
    if conns.is_empty() || javas.is_empty() {
        eprintln!("Faltan conexiones en {} o Java en {}", dir.join("conexiones").display(), dir.join("javas").display());
        return ExitCode::from(2);
    }
    let pass = load_passwords(dir);
    // Trabajo: conexión × Java × driver de su tipo.
    let work = plan(&conns, javas.len(), &jars);
    eprintln!("{} conexiones × {} Java × drivers = {} pruebas", conns.len(), javas.len(), work.len());
    let password = |c: &store::Conn| pass.iter().find(|(k, _)| *k == c.id || k.eq_ignore_ascii_case(&c.name)).map(|(_, v)| v.clone()).or_else(|| std::env::var("CONECTOR_CLAVE").ok()).unwrap_or_default();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let cells = run_cells(dir, &conns, &javas, &jars, work, &password, fix, &stop, &|cell: &Cell| {
        let mark = match cell.ok {
            Some(true) if cell.fixes.is_empty() => "OK",
            Some(true) => "OK+ajuste",
            Some(false) => "ERROR",
            None => "n/a",
        };
        eprintln!("{mark:9} {} · {} · {}", conns[cell.conn].name, javas[cell.java].label(), name(&jars[cell.jar]));
    });
    let tsv = dir.join("informe.tsv");
    let html = dir.join("informe.html");
    let mut t = String::from("conexion\tjava\tdriver\tresultado\tms\tajustes\tservidor\tmensaje\n");
    for c in &cells {
        let r = match c.ok {
            Some(true) => "OK",
            Some(false) => "ERROR",
            None => "n/a",
        };
        t.push_str(&format!("{}\t{}\t{}\t{r}\t{}\t{}\t{}\t{}\n", conns[c.conn].name, javas[c.java].label(), name(&jars[c.jar]), c.ms, c.fixes.join(" | "), c.product, c.msg.replace(['\n', '\t'], " ")));
    }
    let _ = std::fs::write(&tsv, t);
    let _ = std::fs::write(&html, report(&conns, &javas, &jars, &cells, fix));
    if cells.iter().any(|c| c.auth) {
        println!("Usuario o contraseña incorrectos: se detuvo para no bloquear la cuenta.");
    }
    println!("Informe: {}", html.display());
    let ok = cells.iter().filter(|c| c.ok == Some(true)).count();
    println!("{ok} de {} combinaciones conectan", cells.iter().filter(|c| c.ok.is_some()).count());
    if ok > 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Trabajo: conexión × Java × driver de su tipo.
pub fn plan(conns: &[store::Conn], javas: usize, jars: &[PathBuf]) -> Vec<(usize, usize, usize)> {
    let mut work = Vec::new();
    for (ci, c) in conns.iter().enumerate() {
        for ji in 0..javas {
            for ki in jars_for(&c.url, jars) {
                work.push((ci, ji, ki));
            }
        }
    }
    work
}

/// Prueba `work` en 4 hilos (JVM nueva por combinación); `stop` corta lo que falte.
#[allow(clippy::too_many_arguments)]
pub fn run_cells(
    dir: &Path,
    conns: &[store::Conn],
    javas: &[javas::Found],
    jars: &[PathBuf],
    work: Vec<(usize, usize, usize)>,
    password: &(dyn Fn(&store::Conn) -> String + Sync),
    fix: bool,
    stop: &std::sync::atomic::AtomicBool,
    on_cell: &(dyn Fn(&Cell) + Sync),
) -> Vec<Cell> {
    let mut work = work.into_iter();
    let cells = Mutex::new(Vec::<Cell>::new());
    // La primera combinación va sola: si el usuario o la contraseña están mal, un solo intento fallido.
    if let Some((ci, ji, ki)) = work.next() {
        let cell = probe(dir, &conns[ci], ci, &javas[ji], ji, &jars[ki], ki, &password(&conns[ci]), fix);
        on_cell(&cell);
        let auth = cell.auth;
        cells.lock().unwrap().push(cell);
        if auth {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let queue = Mutex::new(work);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
    std::thread::scope(|sc| {
        for _ in 0..threads {
            let (queue, cells) = (&queue, &cells);
            sc.spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let Some((ci, ji, ki)) = queue.lock().unwrap().next() else { break };
                    let cell = probe(dir, &conns[ci], ci, &javas[ji], ji, &jars[ki], ki, &password(&conns[ci]), fix);
                    if cell.auth {
                        stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    on_cell(&cell);
                    cells.lock().unwrap().push(cell);
                }
            });
        }
    });
    let mut cells = cells.into_inner().unwrap();
    cells.sort_by_key(|c| (c.conn, c.jar, c.java));
    cells
}

pub fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn load_conns(dir: &Path) -> Vec<store::Conn> {
    let mut v: Vec<store::Conn> = std::fs::read_dir(dir.join("conexiones"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "conexion"))
        .filter_map(|p| {
            let id = p.file_stem()?.to_string_lossy().into_owned();
            Some(store::Conn::from_text(&id, &std::fs::read_to_string(&p).ok()?))
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn load_passwords(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("claves.txt"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

/// Java portátiles: cada carpeta de `javas/` o hasta tres niveles por debajo
/// (Zulu para Mac: `zulu…/zulu-8.jre/Contents/Home`).
pub fn find_javas(dir: &Path) -> Vec<javas::Found> {
    fn walk(d: &Path, depth: u32, out: &mut Vec<javas::Found>) {
        if let Some(h) = javas::home_of(d) {
            if !out.iter().any(|j| j.home == h) {
                out.push(javas::describe(&h, "kit"));
            }
            return;
        }
        if depth == 0 {
            return;
        }
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        v.sort();
        for x in v {
            walk(&x, depth - 1, out);
        }
    }
    let mut out: Vec<javas::Found> = Vec::new();
    let mut tops: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    tops.sort();
    for d in tops {
        walk(&d, 3, &mut out);
    }
    out.sort_by_key(|j| (j.major(), j.version.clone()));
    out
}

pub fn find_jars(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")) {
                v.push(p);
            }
        }
    }
    sort_jars(&mut v);
    v
}

/// Por familia y versión (mysql-connector-java-5.1 antes que mysql-connector-j-8).
pub fn sort_jars(v: &mut [PathBuf]) {
    v.sort_by_key(|p| {
        let n = name(p).to_lowercase();
        let family = ["mssql", "sqljdbc", "mysql", "mariadb"].iter().position(|f| n.contains(f)).unwrap_or(9);
        let (ver, jre) = autoajuste::mssql_jar(&n).unwrap_or_else(|| (version_of(&n), 0));
        (family, ver, jre, n)
    });
}

fn version_of(n: &str) -> Vec<u32> {
    n.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).filter_map(|d| d.parse().ok()).collect()
}

/// Drivers del tipo de la URL (por el nombre del jar).
pub fn jars_for(url: &str, jars: &[PathBuf]) -> Vec<usize> {
    let Some(t) = app::template_for(url) else { return (0..jars.len()).collect() };
    let hints: &[&str] = match t {
        "SQL Server" => &["mssql", "sqljdbc"],
        "MySQL" => &["mysql"],
        _ => &[],
    };
    let hint = javadl::jar_hint(t);
    (0..jars.len())
        .filter(|&i| {
            let n = name(&jars[i]).to_lowercase();
            hints.iter().any(|h| n.contains(h)) || hint.is_some_and(|h| n.contains(h))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn probe(dir: &Path, conn: &store::Conn, ci: usize, java: &javas::Found, ji: usize, jar: &Path, ki: usize, password: &str, fix: bool) -> Cell {
    let mut cell = Cell { conn: ci, java: ji, jar: ki, auth: false, ok: None, ms: String::new(), fixes: Vec::new(), changes: Vec::new(), msg: String::new(), product: String::new() };
    // Driver para un Java más nuevo: ni se intenta.
    if let (Some((_, jre)), Some(m)) = (autoajuste::mssql_jar(&name(jar)), java.major()) {
        if jre > m {
            cell.msg = format!("el driver necesita Java {jre}");
            return cell;
        }
    }
    let mut c = conn.clone();
    c.jars = vec![jar.display().to_string()];
    c.driver.clear();
    c.timeout = c.timeout.clamp(3, 15);
    let settings = store::Settings { java: java.home.display().to_string(), ..store::Settings::default() };
    let mut b = bridge::Bridge::new(bridge::Config { java: settings.java.clone(), jvm_opts: String::new() }, Arc::new(|| {}));
    let mut tried: Vec<&'static str> = Vec::new();
    loop {
        let (ok, pairs) = crate::cli_attempt(&mut b, &c, password, dir);
        let get = |k: &str| pairs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default();
        if ok {
            cell.ok = Some(true);
            cell.ms = get("ms");
            cell.product = format!("{} {}", get("producto"), get("version")).trim().to_owned();
            return cell;
        }
        // Usuario o contraseña mal: ni ajustes ni más intentos (cada uno cuenta para el bloqueo).
        let auth = is_auth_error(&pairs);
        let next = if fix && !auth && tried.len() < 5 { crate::cli_fix(&settings, dir, &c, &pairs, &tried, false, false) } else { None };
        // Driver compilado para un Java más nuevo: no aplica (como los mssql .jre11 con Java 8).
        let msg = get("mensaje");
        if msg.contains("UnsupportedClassVersionError") || msg.contains("class file version") {
            let need = msg.split("class file version ").nth(1).and_then(|r| r.split(['.', ')', ' ']).next()).and_then(|v| v.parse::<u32>().ok()).map(|cf| cf.saturating_sub(44));
            cell.msg = need.map_or_else(|| "el driver necesita un Java más nuevo".to_owned(), |n| format!("el driver necesita Java {n}"));
            return cell;
        }
        let Some(f) = next else {
            cell.ok = Some(false);
            cell.auth = auth;
            let diag = get("diagnostico_tls");
            cell.msg = get("mensaje");
            if !diag.is_empty() {
                cell.msg.push_str("\n\nDiagnóstico de TLS:\n");
                cell.msg.push_str(&diag);
            }
            return cell;
        };
        tried.push(f.key);
        for ch in &f.changes {
            autoajuste::apply(&mut c, ch);
        }
        cell.fixes.push(f.text());
        cell.changes.extend(f.changes);
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn report(conns: &[store::Conn], javas: &[javas::Found], jars: &[PathBuf], cells: &[Cell], fix: bool) -> String {
    let mut h = String::from(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Matriz de conexiones</title><style>
:root{color-scheme:light dark;--bg:#fafafa;--fg:#18181b;--mut:#71717a;--line:#e4e4e7;--ok:#16a34a;--okbg:#dcfce7;--fx:#ca8a04;--fxbg:#fef9c3;--er:#dc2626;--erbg:#fee2e2;--na:#a1a1aa;--nabg:#f4f4f5}
@media (prefers-color-scheme:dark){:root{--bg:#18181b;--fg:#f4f4f5;--mut:#a1a1aa;--line:#3f3f46;--okbg:#14532d;--fxbg:#713f12;--erbg:#7f1d1d;--nabg:#27272a;--ok:#4ade80;--fx:#facc15;--er:#f87171}}
body{font:14px system-ui,sans-serif;background:var(--bg);color:var(--fg);margin:24px 16px}h1{font-size:20px}h2{font-size:16px;margin-top:28px}
p.m{color:var(--mut)}.w{overflow-x:auto}table{border-collapse:collapse}th,td{border:1px solid var(--line);padding:6px 8px;text-align:left;vertical-align:top}
th{font-weight:600;white-space:nowrap}th small{font-weight:400;color:var(--mut)}td.c{text-align:center;white-space:nowrap;cursor:help}.ok{background:var(--okbg);color:var(--ok)}.fx{background:var(--fxbg);color:var(--fx)}
.er{background:var(--erbg);color:var(--er)}.na{background:var(--nabg);color:var(--na)}details{margin:6px 0}pre{white-space:pre-wrap;font-size:12px;color:var(--mut)}
</style></head><body><h1>Matriz de conexiones</h1>"#,
    );
    h.push_str(&format!(
        "<p class=m>conector {} · {} · {} · ✔ conecta · ✔* conecta tras ajustar (pasa el ratón para ver qué) · ✖ falla · — no aplica</p>",
        esc(crate::update::current_version().unwrap_or(env!("CARGO_PKG_VERSION"))),
        esc(std::env::consts::OS),
        if fix { "con ajuste automático" } else { "sin ajuste automático" }
    ));
    if cells.iter().any(|c| c.auth) {
        h.push_str("<p><b>✖ Usuario o contraseña incorrectos: se detuvo para no bloquear la cuenta.</b></p>");
    }
    for (ci, c) in conns.iter().enumerate() {
        h.push_str(&format!("<h2>{}</h2><p class=m>{}</p><div class=w><table><tr><th>Driver</th>", esc(&c.name), esc(&c.url)));
        for j in javas {
            let short = j.major().map_or_else(|| "Java ?".to_owned(), |m| format!("Java {m}"));
            h.push_str(&format!("<th title=\"{}\">{short}<br><small>{}</small></th>", esc(&j.label()), esc(j.version.as_deref().unwrap_or(""))));
        }
        h.push_str("</tr>");
        let mut jar_ids: Vec<usize> = cells.iter().filter(|x| x.conn == ci).map(|x| x.jar).collect();
        jar_ids.dedup();
        for ki in jar_ids {
            h.push_str(&format!("<tr><th>{}</th>", esc(&name(&jars[ki]))));
            for ji in 0..javas.len() {
                let Some(x) = cells.iter().find(|x| x.conn == ci && x.java == ji && x.jar == ki) else {
                    h.push_str("<td></td>");
                    continue;
                };
                let (class, text) = match x.ok {
                    Some(true) if x.fixes.is_empty() => ("ok", format!("✔ {} ms", x.ms)),
                    Some(true) => ("fx", format!("✔* {} ms", x.ms)),
                    Some(false) => ("er", "✖".to_owned()),
                    None => ("na", "—".to_owned()),
                };
                let mut tip = x.product.clone();
                for f in &x.fixes {
                    tip.push_str("\nAjuste: ");
                    tip.push_str(f);
                }
                if !x.msg.is_empty() {
                    tip.push('\n');
                    tip.push_str(&x.msg);
                }
                h.push_str(&format!("<td class=\"c {class}\" title=\"{}\">{text}</td>", esc(tip.trim())));
            }
            h.push_str("</tr>");
        }
        h.push_str("</table></div>");
        // Errores distintos, una vez cada uno.
        let mut seen: Vec<&str> = Vec::new();
        for x in cells.iter().filter(|x| x.conn == ci && x.ok == Some(false)) {
            let first = x.msg.lines().next().unwrap_or("");
            if seen.contains(&first) {
                continue;
            }
            seen.push(first);
            let who: Vec<String> = cells
                .iter()
                .filter(|y| y.conn == ci && y.ok == Some(false) && y.msg.lines().next().unwrap_or("") == first)
                .map(|y| format!("{} + {}", javas[y.java].label(), name(&jars[y.jar])))
                .collect();
            h.push_str(&format!("<details><summary>✖ {}</summary><pre>{}\n\nCombinaciones: {}</pre></details>", esc(first), esc(&x.msg), esc(&who.join(" · "))));
        }
    }
    h.push_str("</body></html>\n");
    h
}

#[cfg(test)]
mod tests {
    use super::is_auth_error;

    fn p(code: &str, state: &str, msg: &str) -> Vec<(String, String)> {
        vec![("codigo".into(), code.into()), ("sqlstate".into(), state.into()), ("mensaje".into(), msg.into())]
    }

    #[test]
    fn errores_de_autenticacion() {
        assert!(is_auth_error(&p("18456", "S0001", "Login failed for user 'sa'.")));
        assert!(is_auth_error(&p("18456", "S0001", "Error de inicio de sesión del usuario 'sa'.")));
        assert!(is_auth_error(&p("1045", "28000", "Access denied for user 'root'@'x' (using password: YES)")));
        assert!(is_auth_error(&p("1017", "72000", "ORA-01017: invalid username/password; logon denied")));
        assert!(is_auth_error(&p("0", "28P01", "FATAL: password authentication failed for user")));
        assert!(!is_auth_error(&p("0", "08S01", "The driver could not establish a secure connection")));
        assert!(!is_auth_error(&p("0", "08001", "Connection refused")));
    }
}
