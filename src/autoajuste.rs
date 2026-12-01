//! «Probar conexión» que se ajusta sola: reconoce en el error qué le falta a la
//! conexión (TLS antiguo, certificado, cifrado, clase del driver, versión de
//! Java…), propone el cambio, la app lo aplica al formulario y vuelve a probar.

use crate::app::{conn_param, tls_choices};

/// Un cambio en la conexión (o en el Java de conector).
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Parámetro de la URL o de «Propiedades» (`None` = quitarlo).
    Param(&'static str, Option<&'static str>),
    /// Marcar «Servidor antiguo (TLS 1.0/1.1)».
    Legacy,
    /// Vaciar la clase del driver (se busca en los jar por la URL).
    ClearDriver,
    /// Usar otro Java (carpeta, descripción).
    Java(String, String),
    /// Cambiar el jar del driver: (texto nuevo de «Jar del driver», jar viejo, jar nuevo).
    Jars(String, String, String),
}

impl Change {
    pub fn text(&self) -> String {
        match self {
            Change::Param(k, Some(v)) => format!("{k}={v}"),
            Change::Param(k, None) => tf!("sin {clave}", clave = k),
            Change::Legacy => t!("«Servidor antiguo (TLS 1.0/1.1)» marcado").into(),
            Change::ClearDriver => t!("clase del driver vacía (se busca en los jar)").into(),
            Change::Java(_, label) => tf!("Java: {java}", java = label),
            Change::Jars(_, old, new) => tf!("jar del driver: {viejo} → {nuevo}", viejo = old, nuevo = new),
        }
    }
}

/// Lo que se cambia y por qué.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    /// Clave para no repetir el mismo arreglo.
    pub key: &'static str,
    pub reason: String,
    pub changes: Vec<Change>,
}

impl Fix {
    /// «motivo → cambio, cambio».
    pub fn text(&self) -> String {
        let c: Vec<String> = self.changes.iter().map(Change::text).collect();
        format!("{} → {}", self.reason, c.join(", "))
    }
}

/// La conexión tal como está en el formulario.
pub struct State<'a> {
    pub template: Option<&'a str>,
    pub url: &'a str,
    pub props: &'a str,
    pub legacy: bool,
    pub driver: &'a str,
    /// Driver de SQL Server mejor que el que se usa (ver `mssql_swap`).
    pub swap: Option<Change>,
}

impl State<'_> {
    /// Cambios de parámetros que de verdad cambian algo.
    fn params(&self, ps: &[(&'static str, Option<&'static str>)]) -> Vec<Change> {
        ps.iter()
            .filter(|(k, v)| conn_param(self.url, self.props, k).map(|x| x.to_lowercase()) != v.map(str::to_lowercase))
            .map(|(k, v)| Change::Param(k, *v))
            .collect()
    }

    /// Opción `i` de «Cifrado (TLS)» (1 = sin cifrar, 2 = sin verificar).
    fn tls(&self, i: usize) -> Vec<Change> {
        self.template.map(tls_choices).and_then(|c| c.get(i)).map(|(_, ps)| self.params(ps)).unwrap_or_default()
    }
}

/// Primer arreglo para `err` (mensaje + detalle) que no esté en `tried` y cambie
/// algo. `java_for(n)` busca un Java ≥ n instalado: (carpeta, descripción).
pub fn diagnose(s: &State, err: &str, tried: &[&'static str], java_for: impl FnOnce(u32) -> Option<(String, String)>) -> Option<Fix> {
    let e = err.to_lowercase();
    let has = |xs: &[&str]| xs.iter().any(|x| e.contains(x));
    let mut out: Vec<Fix> = Vec::new();
    let mut push = |key: &'static str, reason: String, changes: Vec<Change>| {
        if !changes.is_empty() && !tried.contains(&key) {
            out.push(Fix { key, reason, changes });
        }
    };

    // Driver de SQL Server viejo (o para otro Java) y uno mejor a mano: es lo primero.
    if let Some(c) = &s.swap {
        push("jar", t!("el driver de SQL Server no sirve con este Java y hay otro mejor").into(), vec![c.clone()]);
    }

    // Driver compilado para un Java más nuevo.
    let need = regex_num(&e, "necesita java ").or_else(|| regex_num(&e, "class file version ").map(|v| v.saturating_sub(44)));
    if has(&["unsupportedclassversionerror", "necesita java", "class file version"]) {
        if let Some(n) = need.filter(|n| *n > 0) {
            if !tried.contains(&"java") {
                if let Some((home, label)) = java_for(n) {
                    push("java", tf!("el driver necesita Java {n}", n = n), vec![Change::Java(home, label)]);
                }
            }
        }
    }

    // Clase del driver mal escrita o de otro jar.
    if has(&["no se encuentra la clase del driver", "classnotfoundexception"]) && !s.driver.trim().is_empty() {
        push("driver", t!("la clase del driver no está en los jar").into(), vec![Change::ClearDriver]);
    }

    // Certificado en el que Java no confía (o de otro nombre).
    if has(&["pkix path building failed", "unable to find valid certification path", "certificate_unknown", "no subject alternative", "no name matching", "certificateexception"]) {
        push("trust", t!("Java no confía en el certificado del servidor").into(), s.tls(2));
    }

    // TLS: protocolo o cifrados que Java ya no permite. «Unexpected rethrowing»
    // = el driver de SQL Server en Java 8 cuando el servidor corta el saludo TLS.
    if has(&["no appropriate protocol", "protocol_version", "unsupported protocol", "handshake_failure", "protocol is disabled", "unexpected rethrowing", "remote host terminated the handshake", "could not establish a secure connection", "unexpected_message", "conexión segura", "marca «servidor antiguo"]) {
        let sqlserver = s.template == Some("SQL Server");
        if !s.legacy {
            // Los servidores antiguos suelen tener certificado autofirmado: no verificarlo de paso.
            let mut c = vec![Change::Legacy];
            if sqlserver && conn_param(s.url, s.props, "encrypt").is_none_or(|v| !v.eq_ignore_ascii_case("false")) {
                c.extend(s.params(&[("trustServerCertificate", Some("true"))]));
            }
            push("legacy", t!("el servidor solo acepta TLS 1.0/1.1").into(), c);
        }
        if sqlserver {
            push("tlsv1", t!("el servidor solo acepta TLS 1.0").into(), s.params(&[("sslProtocol", Some("TLSv1"))]));
        }
        push("plain", t!("el servidor sigue sin aceptar el cifrado de Java").into(), s.tls(1));
    }

    // El diagnóstico de conector vio que el servidor no cifra.
    if e.contains("encrypt_not_sup") {
        push("nossl", t!("el servidor no admite cifrado").into(), s.tls(1));
    }

    // El servidor no tiene SSL y se le exige.
    if has(&["does not support ssl", "server does not support ssl", "ssl is not enabled", "ssl off", "not supported by server"]) {
        push("nossl", t!("el servidor no admite cifrado").into(), s.tls(1));
    }

    // MySQL 8 con caching_sha2_password sin SSL.
    if e.contains("public key retrieval is not allowed") {
        push("pubkey", t!("MySQL necesita la clave pública del servidor").into(), s.params(&[("allowPublicKeyRetrieval", Some("true"))]));
    }

    // Connector/J antiguo con zona horaria que no entiende.
    if e.contains("server time zone value") {
        push("tz", t!("el driver no reconoce la zona horaria del servidor").into(), s.params(&[("serverTimezone", Some("UTC"))]));
    }

    out.into_iter().next()
}

/// Versión y Java mínimo de un jar del driver de Microsoft por su nombre:
/// `sqljdbc-1.0.jar`, `sqljdbc4.jar`, `sqljdbc42.jar`, `mssql-jdbc-12.8.1.jre8.jar`,
/// `mssql-7.2.2.jre8.jar`. `None` = no es de SQL Server.
pub fn mssql_jar(name: &str) -> Option<(Vec<u32>, u32)> {
    let n = name.to_lowercase();
    let n = n.strip_suffix(".jar")?;
    let nums = |x: &str| -> Vec<u32> { x.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).filter_map(|d| d.parse().ok()).collect() };
    if let Some(rest) = n.strip_prefix("sqljdbc") {
        // sqljdbc4 = 4.0, sqljdbc41 = 4.1, sqljdbc42 = 4.2; sqljdbc-1.0 = 1.0; sqljdbc = 1.x.
        let v = if let Some(r) = rest.strip_prefix(['-', '_']) {
            nums(r)
        } else {
            rest.chars().filter(char::is_ascii_digit).filter_map(|c| c.to_digit(10)).collect()
        };
        return Some((if v.is_empty() { vec![1] } else { v }, 5));
    }
    let rest = n.strip_prefix("mssql-jdbc-").or_else(|| n.strip_prefix("mssql-"))?;
    let (ver, jre) = match rest.find(".jre") {
        Some(i) => (&rest[..i], nums(&rest[i + 4..]).first().copied().unwrap_or(8)),
        None => (rest, 8),
    };
    let v = nums(ver);
    (!v.is_empty()).then_some((v, jre))
}

/// Si el jar de SQL Server en uso es muy viejo (anterior a 6, sin TLS 1.2 ni
/// Java 8 actuales) o pide un Java más nuevo que `java`, el mejor de `candidates`
/// que sirva: (jar viejo, jar nuevo).
pub fn mssql_swap(used: &[std::path::PathBuf], candidates: &[std::path::PathBuf], java: Option<u32>) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let name = |p: &std::path::PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fits = |jre: u32| java.is_none_or(|j| jre <= j);
    let bad = used.iter().find(|p| mssql_jar(&name(p)).is_some_and(|(v, jre)| v < vec![6] || !fits(jre)))?;
    let best = candidates
        .iter()
        .filter(|p| *p != bad)
        .filter_map(|p| mssql_jar(&name(p)).filter(|(v, jre)| *v >= vec![6] && fits(*jre)).map(|(v, jre)| (v, jre, p)))
        .max_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)))?;
    Some((bad.clone(), best.2.clone()))
}

/// Jar de SQL Server viejo en la conexión y otro mejor en las mismas carpetas
/// (o en `<catálogo>/drivers`): el cambio para «Jar del driver».
pub fn jar_change(conn: &crate::store::Conn, catalog: &std::path::Path, java: Option<u32>) -> Option<Change> {
    use std::path::{Path, PathBuf};
    let used = conn.jar_paths(catalog);
    let mut dirs: Vec<PathBuf> = used.iter().filter_map(|p| p.parent().map(Into::into)).collect();
    dirs.push(catalog.join("drivers"));
    dirs.sort();
    dirs.dedup();
    let candidates: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")))
        .collect();
    let (old, new) = mssql_swap(&used, &candidates, java)?;
    let rel = |p: &Path| p.strip_prefix(catalog).map(|r| r.display().to_string()).unwrap_or_else(|_| p.display().to_string());
    // Jar sueltos: se cambia el viejo por el nuevo; con carpetas (o vacío) solo queda el nuevo,
    // para que el viejo no se cargue.
    let lines: Vec<&str> = conn.jars.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let all_files = !lines.is_empty() && lines.iter().all(|l| crate::store::resolve(catalog, l).is_file());
    let text = if all_files {
        lines.iter().map(|l| if crate::store::resolve(catalog, l) == old { rel(&new) } else { (*l).to_owned() }).collect::<Vec<_>>().join("\n")
    } else {
        rel(&new)
    };
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(Change::Jars(text, name(&old), name(&new)))
}

/// Aplica un cambio a una conexión guardada (línea de órdenes). `Java` lo
/// aplica quien llama.
pub fn apply(c: &mut crate::store::Conn, ch: &Change) {
    match ch {
        Change::Param(k, v) => {
            let mut props: String = c.props.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
            crate::app::set_conn_param(&mut c.url, &mut props, k, *v);
            c.props = props.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).filter(|(k, _)| !k.is_empty()).collect();
        }
        Change::Legacy => c.legacy_tls = true,
        Change::ClearDriver => c.driver.clear(),
        Change::Jars(text, _, _) => {
            c.jars = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            c.driver.clear();
        }
        Change::Java(home, _) => c.java = home.clone(),
    }
}

/// Número tras `pre` en `s`.
fn regex_num(s: &str, pre: &str) -> Option<u32> {
    let i = s.find(pre)? + pre.len();
    let d: String = s[i..].chars().take_while(char::is_ascii_digit).collect();
    d.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st<'a>(url: &'a str, props: &'a str, legacy: bool) -> State<'a> {
        State { template: Some("SQL Server"), url, props, legacy, driver: "", swap: None }
    }

    #[test]
    fn tls_antiguo_paso_a_paso() {
        let err = "The driver could not establish a secure connection to SQL Server by using Secure Sockets Layer (SSL) encryption. Error: \"No appropriate protocol (protocol is disabled or cipher suites are inappropriate)\".";
        let url = "jdbc:sqlserver://h:1433;encrypt=true";
        let f = diagnose(&st(url, "", false), err, &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Legacy, Change::Param("trustServerCertificate", Some("true"))]);
        // Ya probado con TLS antiguo: solo TLS 1.0 y luego sin cifrar.
        let f = diagnose(&st(url, "", true), err, &["legacy"], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("sslProtocol", Some("TLSv1"))]);
        let f = diagnose(&st(url, "", true), err, &["legacy", "tlsv1"], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("encrypt", Some("false"))]);
        // El error de Java 8.
        let r = "The driver could not establish a secure connection to SQL Server by using Secure Sockets Layer (SSL) encryption. Error: Unexpected rethrowing.";
        assert_eq!(diagnose(&st(url, "", false), r, &[], |_| None).unwrap().key, "legacy");
        // Ya sin cifrar: nada más que hacer.
        assert!(diagnose(&st("jdbc:sqlserver://h;encrypt=false;sslProtocol=TLSv1", "", true), err, &["legacy"], |_| None).is_none());
    }

    #[test]
    fn certificado_y_otros() {
        let f = diagnose(&st("jdbc:sqlserver://h", "", false), "PKIX path building failed: unable to find valid certification path", &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("encrypt", Some("true")), Change::Param("trustServerCertificate", Some("true"))]);
        let my = State { template: Some("MySQL"), url: "jdbc:mysql://h/db", props: "", legacy: false, driver: "", swap: None };
        let f = diagnose(&my, "Public Key Retrieval is not allowed", &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("allowPublicKeyRetrieval", Some("true"))]);
        let pg = State { template: Some("PostgreSQL"), url: "jdbc:postgresql://h/db?sslmode=require", props: "", legacy: false, driver: "", swap: None };
        let f = diagnose(&pg, "The server does not support SSL.", &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("sslmode", Some("disable"))]);
        let d = State { template: None, url: "jdbc:x:", props: "", legacy: false, driver: "com.Malo", swap: None };
        assert_eq!(diagnose(&d, "no se encuentra la clase del driver: com.Malo", &[], |_| None).unwrap().changes, vec![Change::ClearDriver]);
    }

    #[test]
    fn driver_viejo_de_sql_server() {
        assert_eq!(mssql_jar("sqljdbc-1.0.jar"), Some((vec![1, 0], 5)));
        assert_eq!(mssql_jar("sqljdbc4.jar"), Some((vec![4], 5)));
        assert_eq!(mssql_jar("sqljdbc42.jar"), Some((vec![4, 2], 5)));
        assert_eq!(mssql_jar("mssql-7.2.2.jre8.jar"), Some((vec![7, 2, 2], 8)));
        assert_eq!(mssql_jar("mssql-jdbc-12.8.1.jre11.jar"), Some((vec![12, 8, 1], 11)));
        assert_eq!(mssql_jar("postgresql-42.7.4.jar"), None);
        let p = |n: &str| std::path::PathBuf::from(format!("/d/{n}"));
        let all = [p("sqljdbc-1.0.jar"), p("mssql-7.2.2.jre8.jar"), p("mssql-jdbc-12.8.1.jre11.jar"), p("h2.jar")];
        // Java 8: el jre11 no sirve; queda el 7.2.2.
        assert_eq!(mssql_swap(&[p("sqljdbc-1.0.jar")], &all, Some(8)), Some((p("sqljdbc-1.0.jar"), p("mssql-7.2.2.jre8.jar"))));
        assert_eq!(mssql_swap(&[p("sqljdbc-1.0.jar")], &all, Some(17)).unwrap().1, p("mssql-jdbc-12.8.1.jre11.jar"));
        // jre11 en Java 8 también se cambia; uno bueno no.
        assert_eq!(mssql_swap(&[p("mssql-jdbc-12.8.1.jre11.jar")], &all, Some(8)).unwrap().1, p("mssql-7.2.2.jre8.jar"));
        assert_eq!(mssql_swap(&[p("mssql-7.2.2.jre8.jar")], &all, Some(8)), None);
        assert_eq!(mssql_swap(&[p("sqljdbc-1.0.jar")], &[p("sqljdbc-1.0.jar")], Some(8)), None);
        // Va primero.
        let s = State { swap: Some(Change::Jars("x".into(), "a".into(), "b".into())), ..st("jdbc:sqlserver://h", "", false) };
        assert_eq!(diagnose(&s, "Unexpected rethrowing", &[], |_| None).unwrap().key, "jar");
    }

    #[test]
    fn java_mas_nuevo() {
        let err = "el driver necesita Java 11 o posterior y conector usa Java 1.8.0_402";
        let f = diagnose(&st("jdbc:sqlserver://h", "", false), err, &[], |n| (n == 11).then(|| ("/j17".into(), "Java 17".into()))).unwrap();
        assert_eq!(f.changes, vec![Change::Java("/j17".into(), "Java 17".into())]);
        assert!(diagnose(&st("jdbc:sqlserver://h", "", false), err, &[], |_| None).is_none());
    }
}
