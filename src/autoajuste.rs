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
}

impl Change {
    pub fn text(&self) -> String {
        match self {
            Change::Param(k, Some(v)) => format!("{k}={v}"),
            Change::Param(k, None) => tf!("sin {clave}", clave = k),
            Change::Legacy => t!("«Servidor antiguo (TLS 1.0/1.1)» marcado").into(),
            Change::ClearDriver => t!("clase del driver vacía (se busca en los jar)").into(),
            Change::Java(_, label) => tf!("Java: {java}", java = label),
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
        State { template: Some("SQL Server"), url, props, legacy, driver: "" }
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
        let my = State { template: Some("MySQL"), url: "jdbc:mysql://h/db", props: "", legacy: false, driver: "" };
        let f = diagnose(&my, "Public Key Retrieval is not allowed", &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("allowPublicKeyRetrieval", Some("true"))]);
        let pg = State { template: Some("PostgreSQL"), url: "jdbc:postgresql://h/db?sslmode=require", props: "", legacy: false, driver: "" };
        let f = diagnose(&pg, "The server does not support SSL.", &[], |_| None).unwrap();
        assert_eq!(f.changes, vec![Change::Param("sslmode", Some("disable"))]);
        let d = State { template: None, url: "jdbc:x:", props: "", legacy: false, driver: "com.Malo" };
        assert_eq!(diagnose(&d, "no se encuentra la clase del driver: com.Malo", &[], |_| None).unwrap().changes, vec![Change::ClearDriver]);
    }

    #[test]
    fn java_mas_nuevo() {
        let err = "el driver necesita Java 11 o posterior y conector usa Java 1.8.0_402";
        let f = diagnose(&st("jdbc:sqlserver://h", "", false), err, &[], |n| (n == 11).then(|| ("/j17".into(), "Java 17".into()))).unwrap();
        assert_eq!(f.changes, vec![Change::Java("/j17".into(), "Java 17".into())]);
        assert!(diagnose(&st("jdbc:sqlserver://h", "", false), err, &[], |_| None).is_none());
    }
}
