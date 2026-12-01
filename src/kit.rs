//! Kit de pruebas dentro de la aplicación: Java portátiles y drivers (varias
//! versiones por base) en una carpeta (`javas/`, `drivers/`). Se descarga desde
//! la aplicación o, en un equipo sin internet, se lee de una carpeta o de un zip
//! copiado a mano (el `conector-kit-…-windows.zip` de GitHub, o la carpeta que
//! esta misma ventana descargó en otro equipo). Lo prueba `matriz`.

use std::path::{Path, PathBuf};

/// Java que se ofrecen (mayores).
pub const JAVAS: [u32; 5] = [8, 11, 17, 21, 25];
/// Drivers por base: (plantilla, grupo, artefacto, versiones). Cada versión es
/// exacta, un prefijo que acaba en «.» (la última estable que empiece así) o «*»
/// (la última estable). Varias por base: los servidores viejos piden drivers viejos.
const DRIVERS: &[(&str, &str, &str, &[&str])] = &[
    // SQL Server: una por versión mayor (jre8 sirve desde Java 8; probadas en el laboratorio).
    ("SQL Server", "com.microsoft.sqlserver", "mssql-jdbc", &["6.4.0.jre8", "7.4.1.jre8", "8.4.1.jre8", "9.4.1.jre8", "10.2.3.jre8", "11.2.3.jre8", "12.10.2.jre8", "12.10.2.jre11", "13.6.3.jre8", "13.6.3.jre11"]),
    // MySQL: 5.1 (servidores 5.x), 8.0, 8.4 y la última.
    ("MySQL", "mysql", "mysql-connector-java", &["5.1.49"]),
    ("MySQL", "com.mysql", "mysql-connector-j", &["8.0.33", "8.4.0", "*"]),
    // MariaDB: 2.x (Java 8, servidores viejos), 3.x y la última.
    ("MariaDB", "org.mariadb.jdbc", "mariadb-java-client", &["2.", "3.", "*"]),
    // PostgreSQL: 42.2 (servidores 8.x/9.x) y la última.
    ("PostgreSQL", "org.postgresql", "postgresql", &["42.2.", "*"]),
    // Oracle: ojdbc6 (Java 6+, Oracle 11g), ojdbc8 19 y última, ojdbc11 última.
    ("Oracle", "com.oracle.database.jdbc", "ojdbc6", &["11.2.0.4"]),
    ("Oracle", "com.oracle.database.jdbc", "ojdbc8", &["19.", "*"]),
    ("Oracle", "com.oracle.database.jdbc", "ojdbc11", &["*"]),
];

/// Bases con drivers en el kit (las demás plantillas: la última versión de su driver).
pub fn bases() -> Vec<&'static str> {
    crate::app::TEMPLATES.iter().map(|t| t.0).filter(|t| DRIVERS.iter().any(|d| d.0 == *t) || crate::javadl::maven_coords(t).is_some()).collect()
}

/// Última versión estable que empieza por `prefix` (sin variantes .jre6/.jre7 de PostgreSQL).
fn pick_prefix(meta: &str, prefix: &str) -> Option<String> {
    let key = |v: &str| v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let unstable = ["preview", "alpha", "beta", "rc", "snapshot", "-m", "jre6", "jre7"];
    meta.split("<version>")
        .skip(1)
        .filter_map(|x| x.split("</version>").next())
        .map(str::trim)
        .filter(|v| v.starts_with(prefix) && !unstable.iter().any(|u| v.to_ascii_lowercase().contains(u)))
        .max_by(|a, b| key(a).cmp(&key(b)))
        .map(String::from)
}

/// Jar a bajar para `bases`: (grupo, artefacto, versión) y los avisos de lo que no se resolvió.
fn jars_for_bases(bases: &[&str]) -> (Vec<(String, String, String)>, Vec<String>) {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut failed = Vec::new();
    let mut specs: Vec<(&str, &str, Vec<&str>)> = Vec::new();
    for b in bases {
        let mine: Vec<_> = DRIVERS.iter().filter(|d| d.0 == *b).collect();
        if mine.is_empty() {
            if let Some((g, a)) = crate::javadl::maven_coords(b) {
                specs.push((g, a, vec!["*"]));
            }
        }
        for d in mine {
            specs.push((d.1, d.2, d.3.to_vec()));
        }
    }
    for (g, a, versions) in specs {
        let needs_meta = versions.iter().any(|v| *v == "*" || v.ends_with('.'));
        let meta = if needs_meta { crate::descarga::texto(&format!("https://repo1.maven.org/maven2/{}/{a}/maven-metadata.xml", g.replace('.', "/")), None).ok() } else { None };
        for v in versions {
            let resolved = if v == "*" {
                meta.as_deref().and_then(|m| crate::javadl::pick_version(m, a, None))
            } else if v.ends_with('.') {
                meta.as_deref().and_then(|m| pick_prefix(m, v))
            } else {
                Some(v.to_owned())
            };
            match resolved {
                Some(r) if !out.iter().any(|(_, x, y)| x == a && *y == r) => out.push((g.to_owned(), a.to_owned(), r)),
                Some(_) => {}
                None => failed.push(format!("{a} {v}: no se pudo saber la versión (¿sin acceso a Maven Central?)")),
            }
        }
    }
    (out, failed)
}

fn saved_file() -> Option<PathBuf> {
    Some(crate::store::config_dir()?.join("kit.txt"))
}

/// Donde se descarga el kit: `<config>/kit`.
pub fn default_dir() -> Option<PathBuf> {
    Some(crate::store::config_dir()?.join("kit"))
}

pub fn is_kit(d: &Path) -> bool {
    d.join("javas").is_dir() || d.join("drivers").is_dir()
}

/// Carpeta del kit: la elegida por última vez, la del ejecutable (conector
/// copiado dentro del kit) o la descargada.
pub fn location() -> Option<PathBuf> {
    let chosen = saved_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| PathBuf::from(s.trim())).filter(|p| !p.as_os_str().is_empty());
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    [chosen, exe, default_dir()].into_iter().flatten().find(|d| is_kit(d))
}

pub fn remember(dir: &Path) {
    if let Some(f) = saved_file() {
        let _ = crate::store::write_atomic(&f, dir.display().to_string().as_bytes(), false);
    }
}

/// Carpeta elegida a mano: ella misma o una de sus subcarpetas si el kit va dentro.
pub fn find_root(dir: &Path) -> Option<PathBuf> {
    if is_kit(dir) {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.is_dir() && is_kit(p))
}

/// Descomprime el zip de un kit en `<config>/kits/<nombre>` y devuelve su raíz.
pub fn import_zip(zip: &Path, progress: &dyn Fn(String)) -> Result<PathBuf, String> {
    let stem = zip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "kit".into());
    let dest = crate::store::config_dir().ok_or("sin carpeta de configuración")?.join("kits").join(crate::store::file_id(&stem));
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    progress(format!("Descomprimiendo {}…", zip.display()));
    let f = std::fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| format!("no es un zip válido: {e}"))?;
    a.extract(&dest).map_err(|e| format!("no se pudo descomprimir: {e}"))?;
    let root = find_root(&dest).ok_or("el zip no trae las carpetas javas/ ni drivers/")?;
    remember(&root);
    Ok(root)
}

// ---------- descarga ----------

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn file_hash<D: sha2::Digest>(p: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = D::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Descarga con avance («nombre · 42 %») a un temporal; lo verifica con `check` y lo deja en `dest`.
fn fetch_checked(url: &str, dest: &Path, what: &str, progress: &(dyn Fn(String) + Sync), check: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let tmp = dest.with_extension("parte");
    let mut last = String::new();
    let r = crate::descarga::a_archivo(url, &tmp, &mut |done, total| {
        let p = match total {
            Some(t) if t > 0 => format!("{what} · {} %", done * 100 / t),
            _ => format!("{what} · {} MB", done / 1_048_576),
        };
        if p != last {
            progress(p.clone());
            last = p;
        }
    });
    if let Err(e) = r.map_err(|e| format!("{url}: {e}")).and_then(|_| check(&tmp)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

/// `"clave": "valor"` dentro de un trozo de JSON plano.
fn json_str(obj: &str, key: &str) -> Option<String> {
    let at = obj.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = obj[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_owned())
}

/// Objeto `"package": {…}` de la respuesta de Adoptium (no el instalador: otra suma).
fn adoptium_package(json: &str) -> Option<(String, String, String)> {
    let at = json.find("\"package\"")?;
    let obj = &json[at..];
    let obj = &obj[obj.find('{')?..];
    let obj = &obj[..obj.find('}')?];
    Some((json_str(obj, "name")?, json_str(obj, "link")?, json_str(obj, "checksum")?))
}

fn os_arch() -> Result<(&'static str, &'static str), String> {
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
    Ok((os, arch))
}

/// (nombre, enlace, SHA-256) del JRE `v` más reciente: API de Adoptium o, si no
/// responde, la última versión publicada en GitHub (adoptium/temurinN-binaries).
fn jre_asset(v: u32) -> Result<(String, String, String), String> {
    let (os, arch) = os_arch()?;
    let api = format!("https://api.adoptium.net/v3/assets/latest/{v}/hotspot?architecture={arch}&image_type=jre&os={os}");
    if let Some(p) = crate::descarga::texto(&api, None).ok().and_then(|j| adoptium_package(&j)) {
        return Ok(p);
    }
    // Temurin no tiene todo (p. ej. Java 8 para Mac con chip Apple): GitHub y, si no, Azul Zulu.
    temurin_github(v, os, arch).or_else(|e| zulu(v, os, arch).map_err(|z| format!("{e}; Zulu: {z}")))
}

/// JRE de Azul Zulu (API de metadatos de Azul, con su SHA-256).
fn zulu(v: u32, os: &str, arch: &str) -> Result<(String, String, String), String> {
    let os = if os == "mac" { "macos" } else { os };
    let ext = if os == "windows" { "zip" } else { "tar.gz" };
    let list = crate::descarga::texto(
        &format!("https://api.azul.com/metadata/v1/zulu/packages/?java_version={v}&os={os}&arch={arch}&java_package_type=jre&archive_type={ext}&javafx_bundled=false&latest=true&release_status=ga&availability_types=CA&page_size=1"),
        None,
    )?;
    let uuid = json_str(&list, "package_uuid").ok_or(format!("Java {v}: Zulu no tiene JRE para {os}/{arch}"))?;
    let info = crate::descarga::texto(&format!("https://api.azul.com/metadata/v1/zulu/packages/{uuid}"), None)?;
    let link = json_str(&info, "download_url").ok_or("Zulu: sin enlace de descarga")?;
    let sum = json_str(&info, "sha256_hash").filter(|s| s.len() == 64).ok_or("Zulu: sin suma SHA-256")?;
    Ok((json_str(&info, "name").unwrap_or_else(|| link.rsplit('/').next().unwrap_or("jre").to_owned()), link, sum))
}

fn temurin_github(v: u32, os: &str, arch: &str) -> Result<(String, String, String), String> {
    let rel = crate::descarga::texto(&format!("https://api.github.com/repos/adoptium/temurin{v}-binaries/releases/latest"), Some("application/vnd.github+json"))?;
    let ext = if os == "windows" { ".zip" } else { ".tar.gz" };
    let want = format!("jre_{arch}_{os}_hotspot");
    let link = rel
        .split("\"browser_download_url\"")
        .skip(1)
        .filter_map(|s| json_str(&format!("\"u\"{s}"), "u"))
        .find(|u| u.contains(&want) && u.ends_with(ext))
        .ok_or(format!("Java {v}: sin JRE para {os}/{arch}"))?;
    let sum: String = crate::descarga::texto(&format!("{link}.sha256.txt"), None)?.chars().take(64).collect();
    Ok((link.rsplit('/').next().unwrap_or("jre").to_owned(), link, sum))
}

fn download_java(dir: &Path, v: u32, progress: &(dyn Fn(String) + Sync)) -> Result<(), String> {
    progress(format!("Java {v}: buscando…"));
    let (name, link, sum) = jre_asset(v)?;
    let javas = dir.join("javas");
    std::fs::create_dir_all(&javas).map_err(|e| e.to_string())?;
    let archive = javas.join(&name);
    fetch_checked(&link, &archive, &format!("Java {v}"), progress, |p| {
        let got = file_hash::<sha2::Sha256>(p)?;
        if got.eq_ignore_ascii_case(sum.trim()) { Ok(()) } else { Err(format!("{name}: la suma SHA-256 no coincide")) }
    })?;
    progress(format!("Java {v}: descomprimiendo…"));
    let out = javas.join(format!("java{v}"));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let r = crate::javadl::extract(&archive, &out);
    let _ = std::fs::remove_file(&archive);
    r.map_err(|e| format!("Java {v}: no se pudo descomprimir: {e}"))
}

fn download_jar(dir: &Path, g: &str, a: &str, v: &str, progress: &(dyn Fn(String) + Sync)) -> Result<(), String> {
    let drivers = dir.join("drivers");
    std::fs::create_dir_all(&drivers).map_err(|e| e.to_string())?;
    let file = format!("{a}-{v}.jar");
    let dest = drivers.join(&file);
    if dest.is_file() {
        return Ok(());
    }
    let url = format!("https://repo1.maven.org/maven2/{}/{a}/{v}/{file}", g.replace('.', "/"));
    let want: String = crate::descarga::texto(&format!("{url}.sha1"), None)?.trim().chars().take(40).collect();
    fetch_checked(&url, &dest, &file, progress, |p| {
        let got = file_hash::<sha1::Sha1>(p)?;
        if got.eq_ignore_ascii_case(&want) { Ok(()) } else { Err(format!("{file}: la suma SHA-1 no coincide")) }
    })
}

/// Descarga a `dir` los Java `javas` y los drivers de `bases`, varios a la vez.
/// Lo que ya está no se vuelve a bajar. Sigue aunque falle alguno; devuelve el
/// resumen, o error si no quedó nada.
pub fn download(dir: &Path, javas: &[u32], bases: &[&str], progress: &(dyn Fn(String) + Sync)) -> Result<String, String> {
    enum Item {
        Jar(String, String, String),
        Java(u32),
    }
    progress("Buscando versiones…".into());
    let (jars, mut failed) = jars_for_bases(bases);
    let mut items: Vec<Item> = Vec::new();
    let mut already = 0;
    for &v in javas {
        // Ya descargado (y con un Java dentro): no se repite.
        if crate::matriz::find_javas(&dir.join("javas").join(format!("java{v}"))).is_empty() && !dir.join("javas").join(format!("java{v}")).join("bin").is_dir() {
            items.push(Item::Java(v));
        } else {
            already += 1;
        }
    }
    for (g, a, v) in jars {
        if dir.join("drivers").join(format!("{a}-{v}.jar")).is_file() {
            already += 1;
        } else {
            items.push(Item::Jar(g, a, v));
        }
    }
    let total = items.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let ok = std::sync::Mutex::new((0usize, 0usize));
    let errors = std::sync::Mutex::new(Vec::<String>::new());
    let queue = std::sync::Mutex::new(items.into_iter());
    // Varias descargas a la vez (los Java son grandes: no más de 4 en total).
    let report = |what: &str| progress(format!("{} de {total} listos · {what}", done.load(std::sync::atomic::Ordering::Relaxed)));
    std::thread::scope(|sc| {
        for _ in 0..total.clamp(1, 4) {
            sc.spawn(|| {
                loop {
                    let Some(item) = queue.lock().unwrap().next() else { break };
                    let (r, java) = match &item {
                        Item::Jar(g, a, v) => (download_jar(dir, g, a, v, &|m| report(&m)), false),
                        Item::Java(v) => (download_java(dir, *v, &|m| report(&m)), true),
                    };
                    done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    match r {
                        Ok(()) => {
                            let mut o = ok.lock().unwrap();
                            if java { o.0 += 1 } else { o.1 += 1 }
                        }
                        Err(e) => errors.lock().unwrap().push(e),
                    }
                }
            });
        }
    });
    failed.extend(errors.into_inner().unwrap());
    let (nj, nd) = ok.into_inner().unwrap();
    if nj + nd + already == 0 {
        return Err(failed.join("\n"));
    }
    remember(dir);
    let mut msg = format!("{nj} Java y {nd} drivers nuevos en {}", dir.display());
    if already > 0 {
        msg.push_str(&format!(" ({already} ya estaban)"));
    }
    if !failed.is_empty() {
        msg.push_str("\nNo se pudieron bajar:\n");
        msg.push_str(&failed.join("\n"));
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paquete_de_adoptium() {
        let j = r#"[{"binary":{"installer":{"checksum":"1111111111111111111111111111111111111111111111111111111111111111","link":"https://x/a.msi","name":"OpenJDK17U-jre.msi"},
            "package":{"checksum":"739d8f2fd286dc2736d55cc8c9260980baefd275ad48cda242335bb0f08e0795","link":"https://x/OpenJDK17U-jre.zip","name":"OpenJDK17U-jre.zip","size":1}}}]"#;
        let (n, l, s) = adoptium_package(j).unwrap();
        assert_eq!(n, "OpenJDK17U-jre.zip");
        assert_eq!(l, "https://x/OpenJDK17U-jre.zip");
        assert!(s.starts_with("739d8f"));
    }

    #[test]
    fn raiz_del_kit() {
        let d = std::env::temp_dir().join(format!("kit-raiz-{}", std::process::id()));
        std::fs::create_dir_all(d.join("kit-conector-windows/drivers")).unwrap();
        assert_eq!(find_root(&d), Some(d.join("kit-conector-windows")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Descarga real (red): `KIT_RED=1 cargo test --release kit_real -- --nocapture`.
    #[test]
    fn kit_real() {
        if std::env::var_os("KIT_RED").is_none() {
            return;
        }
        let d = std::env::temp_dir().join("kit-real");
        let r = download(&d, &[8], &["PostgreSQL", "MariaDB"], &|m| eprintln!("{m}"));
        eprintln!("{r:?}");
        assert!(r.is_ok());
    }
}

#[cfg(test)]
mod pruebas_zulu {
    /// Java 8 para Mac con chip Apple (Zulu) con red: `KIT_RED=1 cargo test --release zulu_mac -- --nocapture`.
    #[test]
    fn zulu_mac() {
        if std::env::var_os("KIT_RED").is_none() {
            return;
        }
        let (name, link, sum) = super::zulu(8, "mac", "aarch64").unwrap();
        eprintln!("{name}\n{link}\n{sum}");
        let d = std::env::temp_dir().join("kit-zulu");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("javas/java8")).unwrap();
        let a = d.join(&name);
        super::fetch_checked(&link, &a, "zulu", &|_| {}, |p| {
            let got = super::file_hash::<sha2::Sha256>(p)?;
            if got == sum { Ok(()) } else { Err("suma".into()) }
        })
        .unwrap();
        crate::javadl::extract(&a, &d.join("javas/java8")).unwrap();
        let out = std::process::Command::new("find").arg(d.join("javas")).args(["-maxdepth", "5", "-name", "release"]).output().unwrap();
        eprintln!("{}", String::from_utf8_lossy(&out.stdout));
    }
}

#[cfg(test)]
mod pruebas_versiones {
    #[test]
    fn prefijos() {
        let m = "<version>42.2.28</version><version>42.2.29.jre7</version><version>42.2.29</version><version>42.7.15</version><version>3.0.2-rc</version>";
        assert_eq!(super::pick_prefix(m, "42.2.").as_deref(), Some("42.2.29"));
        assert_eq!(super::pick_prefix(m, "42.7.").as_deref(), Some("42.7.15"));
        assert_eq!(super::pick_prefix(m, "3."), None);
        assert!(super::bases().contains(&"PostgreSQL") && super::bases().contains(&"H2"));
    }
}
