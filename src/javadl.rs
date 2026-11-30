//! Descargas: Java portátil (JRE de Eclipse Temurin, API de Adoptium) en
//! `<config>/java/` y drivers JDBC desde Maven Central en `<catálogo>/drivers/`.
//! Usa `curl` y `tar` del sistema (Windows 10 1803+ los trae en System32) como
//! buscador: nada de TLS en el binario. En Windows sin ellos (versiones viejas,
//! Server, PATH recortado) se descarga con PowerShell (`Invoke-WebRequest`) y se
//! descomprime con `Expand-Archive`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// Estado de una descarga en curso, compartido con la interfaz.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Running(String),
    Done(String),
    Failed(String),
}

pub type Shared = Arc<Mutex<State>>;

/// Prefijo del error cuando el programa no existe (para probar la alternativa).
const NOT_FOUND: &str = "no encontrado: ";

fn run(cmd: &mut Command) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| {
        let what = format!("{:?}: {e}", cmd.get_program());
        if e.kind() == std::io::ErrorKind::NotFound { format!("{NOT_FOUND}{what}") } else { what }
    })?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Un programa del sistema: en Windows, el de System32 si existe (no depende del PATH).
fn system_tool(name: &str) -> Command {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        let p = PathBuf::from(root).join("System32").join(format!("{name}.exe"));
        if p.is_file() {
            return Command::new(p);
        }
    }
    Command::new(name)
}

/// PowerShell con un script; los datos van en variables de entorno (sin comillas que escapar).
#[cfg(windows)]
fn powershell(script: &str, vars: &[(&str, &std::ffi::OsStr)]) -> Result<(), String> {
    let mut c = system_tool("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]);
    c.arg(format!("$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; {script}"));
    for (k, v) in vars {
        c.env(k, v);
    }
    run(&mut c)
}

/// Descarga `url` a `path` con curl (o PowerShell en Windows si no hay curl).
pub fn download(url: &str, path: &Path, accept: Option<&str>) -> Result<(), String> {
    let mut c = system_tool("curl");
    c.args(["-fsSL", "--retry", "2"]);
    if let Some(a) = accept {
        c.arg("-H").arg(format!("Accept: {a}"));
    }
    c.arg("-o").arg(path).arg(url);
    match run(&mut c) {
        #[cfg(windows)]
        Err(e) if e.starts_with(NOT_FOUND) => powershell(
            "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             $h = @{}; if ($env:CONECTOR_ACCEPT) { $h['Accept'] = $env:CONECTOR_ACCEPT }; \
             Invoke-WebRequest -UseBasicParsing -Headers $h -Uri $env:CONECTOR_URL -OutFile $env:CONECTOR_DEST",
            &[("CONECTOR_URL", url.as_ref()), ("CONECTOR_DEST", path.as_os_str()), ("CONECTOR_ACCEPT", accept.unwrap_or("").as_ref())],
        ),
        r => r,
    }
}

/// Texto de `url` (a través de un temporal, igual con curl que con PowerShell).
pub fn get_text(url: &str, accept: Option<&str>) -> Result<String, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let tmp = std::env::temp_dir().join(format!("conector-{}-{}.txt", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let r = download(url, &tmp, accept).and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    r.map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Descomprime `archive` en `dir` con tar (o Expand-Archive en Windows si no hay tar).
fn extract(archive: &Path, dir: &Path) -> Result<(), String> {
    match run(system_tool("tar").arg("-xf").arg(archive).arg("-C").arg(dir)) {
        #[cfg(windows)]
        Err(e) if e.starts_with(NOT_FOUND) => powershell(
            "Expand-Archive -LiteralPath $env:CONECTOR_ZIP -DestinationPath $env:CONECTOR_DIR -Force",
            &[("CONECTOR_ZIP", archive.as_os_str()), ("CONECTOR_DIR", dir.as_os_str())],
        ),
        r => r,
    }
}

/// Descarga `url` a `dest` (vía temporal: nunca deja un archivo a medias).
pub fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    let tmp = dest.with_extension("descargando");
    let r = download(url, &tmp, None);
    match r.and_then(|_| std::fs::rename(&tmp, dest).map_err(|e| e.to_string())) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("no se pudo descargar {url}: {e}"))
        }
    }
}

fn fetch_text(url: &str) -> Result<String, String> {
    get_text(url, None).map_err(|e| format!("no se pudo leer {url}: {e}"))
}

fn spawn(state: &Shared, wake: Arc<dyn Fn() + Send + Sync>, job: impl FnOnce(&dyn Fn(String)) -> Result<String, String> + Send + 'static) {
    let st = state.clone();
    std::thread::spawn(move || {
        let progress = |m: String| {
            *st.lock().unwrap() = State::Running(m);
            wake();
        };
        let r = job(&progress);
        *st.lock().unwrap() = match r {
            Ok(m) => State::Done(m),
            Err(e) => State::Failed(e),
        };
        wake();
    });
}

// ---------- Java portátil ----------

fn java_dir() -> Option<PathBuf> {
    Some(crate::store::config_dir()?.join("java"))
}

/// `bin/java` del Java portátil, si está descargado.
pub fn installed() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(java_dir()?).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs.into_iter().rev().find_map(|d| {
        [d.join("bin").join(exe), d.join("Contents/Home/bin").join(exe)].into_iter().find(|p| p.is_file())
    })
}

fn adoptium_url() -> Result<String, String> {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "mac",
        "windows" => "windows",
        o => return Err(format!("sistema sin Java portátil: {o}")),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "aarch64",
        a => return Err(format!("arquitectura sin Java portátil: {a}")),
    };
    Ok(format!("https://api.adoptium.net/v3/binary/latest/21/ga/{os}/{arch}/jre/hotspot/normal/eclipse"))
}

/// Descarga y descomprime un JRE 21 (unos 50 MB) en `<config>/java/`.
pub fn download_java(state: &Shared, wake: Arc<dyn Fn() + Send + Sync>) {
    *state.lock().unwrap() = State::Running("Preparando…".into());
    spawn(state, wake, |progress| {
        let dir = java_dir().ok_or("sin carpeta de configuración")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let url = adoptium_url()?;
        let archive = dir.join(if cfg!(windows) { "jre.zip" } else { "jre.tar.gz" });
        progress("Descargando Java (Temurin 21 JRE, ~50 MB)…".into());
        fetch(&url, &archive)?;
        progress("Descomprimiendo…".into());
        let r = extract(&archive, &dir);
        let _ = std::fs::remove_file(&archive);
        r.map_err(|e| format!("no se pudo descomprimir: {e}"))?;
        let java = installed().ok_or("no se encontró bin/java en lo descargado")?;
        // Quedarse solo con el recién descargado (descargas anteriores o a medias).
        let keep = std::fs::read_dir(&dir).ok().and_then(|_| java.ancestors().find(|a| a.parent() == Some(dir.as_path())).map(|a| a.to_path_buf()));
        if let Some(keep) = keep {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p != keep && p.is_dir() {
                    let _ = std::fs::remove_dir_all(p);
                }
            }
        }
        Ok(java.display().to_string())
    });
}

// ---------- drivers desde Maven Central ----------

/// Grupo y artefacto en Maven Central de cada plantilla (nombre de `app::TEMPLATES`).
pub fn maven_coords(template: &str) -> Option<(&'static str, &'static str)> {
    Some(match template {
        "PostgreSQL" => ("org.postgresql", "postgresql"),
        "MySQL" => ("com.mysql", "mysql-connector-j"),
        "MariaDB" => ("org.mariadb.jdbc", "mariadb-java-client"),
        "Oracle" => ("com.oracle.database.jdbc", "ojdbc11"),
        "SQL Server" => ("com.microsoft.sqlserver", "mssql-jdbc"),
        "DB2" => ("com.ibm.db2", "jcc"),
        "Firebird" => ("org.firebirdsql.jdbc", "jaybird"),
        "H2 (memoria)" => ("com.h2database", "h2"),
        "SQLite" => ("org.xerial", "sqlite-jdbc"),
        _ => return None,
    })
}

/// Texto que lleva en el nombre el jar del driver de cada plantilla (para saber
/// si entre los jar de la conexión ya está el suyo).
pub fn jar_hint(template: &str) -> Option<&'static str> {
    Some(match template {
        "PostgreSQL" => "postgresql",
        "MySQL" => "mysql",
        "MariaDB" => "mariadb",
        "Oracle" => "ojdbc",
        "SQL Server" => "mssql",
        "DB2" => "jcc",
        "Firebird" => "jaybird",
        "H2 (memoria)" => "h2",
        "SQLite" => "sqlite",
        _ => return None,
    })
}

/// Última versión estable de `maven-metadata.xml` (sin preview/alpha/beta/rc;
/// en SQL Server, la de Java 11: `.jre11`).
pub fn pick_version(metadata: &str, artifact: &str) -> Option<String> {
    let versions: Vec<&str> = metadata
        .split("<version>")
        .skip(1)
        .filter_map(|s| s.split("</version>").next())
        .map(str::trim)
        .collect();
    let unstable = ["preview", "alpha", "beta", "rc", "snapshot", "-m"];
    versions
        .into_iter()
        .filter(|v| !unstable.iter().any(|u| v.to_ascii_lowercase().contains(u)))
        .filter(|v| artifact != "mssql-jdbc" || v.ends_with(".jre11"))
        .max_by(|a, b| version_key(a).cmp(&version_key(b)))
        .map(String::from)
}

fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect()
}

/// Descarga el jar del driver a `<catálogo>/drivers/`.
pub fn download_driver(state: &Shared, wake: Arc<dyn Fn() + Send + Sync>, template: String, catalog: PathBuf) {
    *state.lock().unwrap() = State::Running(format!("Buscando el driver de {template}…"));
    spawn(state, wake, move |progress| {
        let (g, a) = maven_coords(&template).ok_or("sin driver conocido para esta plantilla")?;
        let base = format!("https://repo1.maven.org/maven2/{}/{a}", g.replace('.', "/"));
        let meta = fetch_text(&format!("{base}/maven-metadata.xml"))?;
        let v = pick_version(&meta, a).ok_or("no hay versión estable publicada")?;
        let dir = catalog.join("drivers");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = format!("{a}-{v}.jar");
        let dest = dir.join(&name);
        if !dest.exists() {
            progress(format!("Descargando {name}…"));
            fetch(&format!("{base}/{v}/{name}"), &dest)?;
        }
        Ok(format!("drivers/{name}"))
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn descarga_y_texto_locales() {
        let dir = std::env::temp_dir().join(format!("conector-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("origen.txt");
        std::fs::write(&src, "hola ñ").unwrap();
        let url = format!("file://{}", src.display());
        assert_eq!(super::get_text(&url, Some("text/plain")).unwrap(), "hola ñ");
        let dest = dir.join("copia.txt");
        super::fetch(&url, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "hola ñ");
        assert!(super::fetch(&format!("file://{}/no-existe", dir.display()), &dir.join("x")).is_err());
        assert!(!dir.join("x.descargando").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    fn wait(st: &Shared) -> State {
        loop {
            let s = st.lock().unwrap().clone();
            if !matches!(s, State::Running(_)) {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Descargas reales (red): `cargo test --release descargas -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn descargas_reales() {
        let dir = crate::store::temp_dir("descargas");
        // SAFETY: test que se ejecuta solo (ignored).
        unsafe { std::env::set_var("CONECTOR_CONFIG", dir.join("config")) };
        let st: Shared = Arc::new(Mutex::new(State::Running(String::new())));
        download_driver(&st, Arc::new(|| {}), "PostgreSQL".into(), dir.join("cat"));
        let r = wait(&st);
        println!("driver: {r:?}");
        assert!(matches!(&r, State::Done(p) if p.starts_with("drivers/postgresql-") && dir.join("cat").join(p).is_file()));
        download_java(&st, Arc::new(|| {}));
        let r = wait(&st);
        println!("java: {r:?}");
        let State::Done(java) = r else { panic!("{r:?}") };
        let out = Command::new(&java).arg("-version").output().unwrap();
        println!("{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success());
        assert_eq!(installed().as_deref(), Some(Path::new(&java)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn versions() {
        let m = "<metadata><versioning><versions><version>42.7.4</version><version>42.10.0</version>\
                 <version>43.0.0-rc1</version><version>42.9.1</version></versions></versioning></metadata>";
        assert_eq!(pick_version(m, "postgresql").as_deref(), Some("42.10.0"));
        let ms = "<version>12.8.1.jre11</version><version>12.8.1.jre8</version><version>13.1.0.jre11-preview</version><version>12.10.0.jre11</version>";
        assert_eq!(pick_version(ms, "mssql-jdbc").as_deref(), Some("12.10.0.jre11"));
    }
}
