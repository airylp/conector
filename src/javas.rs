//! Java (JDK o JRE) instalados en el equipo, para elegir con cuál corre el
//! auxiliar (Ajustes → Java). Busca en JAVA_HOME/JDK_HOME, el PATH, el Java
//! portátil de conector y las carpetas habituales de cada sistema (Program
//! Files\{Java, Eclipse Adoptium, Zulu, Corretto…}, C:\java*, /usr/lib/jvm,
//! /Library/Java/JavaVirtualMachines, sdkman, .jdks…). Basado en keyutil/src/java.rs.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Carpeta del Java (la que se escribe en Ajustes).
    pub home: PathBuf,
    /// «21.0.5», del archivo `release` (o del nombre de la carpeta).
    pub version: Option<String>,
    /// «Eclipse Adoptium», «Oracle Corporation»…
    pub vendor: Option<String>,
    /// JDK (trae javac) o solo JRE.
    pub jdk: bool,
    /// De dónde salió: «JAVA_HOME», «PATH», «portátil» o vacío.
    pub origin: &'static str,
}

impl Found {
    /// Versión principal: 8 para «1.8.0_412», 21 para «21.0.5».
    pub fn major(&self) -> Option<u32> {
        let v = self.version.as_deref()?;
        let mut it = v.split(['.', '_', '+', '-']);
        let a: u32 = it.next()?.parse().ok()?;
        if a == 1 { it.next()?.parse().ok() } else { Some(a) }
    }

    /// «Java 21 · JDK · Eclipse Adoptium · 21.0.5».
    pub fn label(&self) -> String {
        let mut p = vec![match self.major() {
            Some(m) => format!("Java {m}"),
            None => "Java".into(),
        }];
        p.push(if self.jdk { "JDK".into() } else { "JRE".into() });
        if let Some(v) = &self.vendor {
            p.push(v.clone());
        }
        if let Some(v) = &self.version {
            p.push(v.clone());
        }
        if !self.origin.is_empty() {
            p.push(self.origin.into());
        }
        p.join(" · ")
    }
}

fn exe() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

/// Carpeta de Java a partir de lo que se escriba o elija: la carpeta misma,
/// su `bin`, el `java(.exe)` o una carpeta con `Contents/Home` (macOS).
pub fn home_of(p: &Path) -> Option<PathBuf> {
    let p = if p.file_name().is_some_and(|n| n == exe() || n == "java") { p.parent()?.parent()? } else { p };
    let p = if p.file_name().is_some_and(|n| n == "bin") { p.parent()? } else { p };
    [p.to_path_buf(), p.join("Contents/Home"), p.join("Home")].into_iter().find(|h| h.join("bin").join(exe()).is_file())
}

fn release_value(text: &str, key: &str) -> Option<String> {
    let l = text.lines().find(|l| l.starts_with(&format!("{key}=")))?;
    Some(l[key.len() + 1..].trim().trim_matches('"').to_owned()).filter(|v| !v.is_empty())
}

pub fn describe(home: &Path, origin: &'static str) -> Found {
    let release = std::fs::read_to_string(home.join("release")).unwrap_or_default();
    let name = home.components().rev().map(|c| c.as_os_str().to_string_lossy().into_owned()).find(|n| !["Home", "Contents", "jre"].contains(&n.as_str())).unwrap_or_default();
    // Sin archivo `release` (Java 8 de Oracle, carpetas copiadas): la versión del nombre.
    let from_name = name.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_')).find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()) && t.len() > 1).map(str::to_owned);
    Found {
        home: home.to_path_buf(),
        version: release_value(&release, "JAVA_VERSION").or(from_name),
        vendor: release_value(&release, "IMPLEMENTOR"),
        jdk: home.join("bin").join(if cfg!(windows) { "javac.exe" } else { "javac" }).is_file(),
        origin,
    }
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    v.sort();
    v
}

/// Carpetas donde cada hija puede ser un Java.
fn roots() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let mut r = vec![
        home.join(".sdkman/candidates/java"),
        home.join(".jdks"),
        home.join(".gradle/jdks"),
        home.join(".asdf/installs/java"),
        home.join(".local/share/mise/installs/java"),
        home.join(".m2/jdks"),
    ];
    if cfg!(target_os = "macos") {
        r.push("/Library/Java/JavaVirtualMachines".into());
        r.push(home.join("Library/Java/JavaVirtualMachines"));
        r.push("/opt/homebrew/opt".into());
        r.push("/usr/local/opt".into());
    } else if cfg!(windows) {
        let vendors = ["Java", "Eclipse Adoptium", "Eclipse Foundation", "Microsoft", "Zulu", "Amazon Corretto", "BellSoft", "Semeru", "AdoptOpenJDK", "RedHat", "OpenJDK", "IBM", "SapMachine", "Oracle"];
        for pf in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(p) = std::env::var_os(pf).map(PathBuf::from) {
                for v in vendors {
                    r.push(p.join(v));
                }
            }
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            r.push(l.join("Programs"));
            for v in vendors {
                r.push(l.join("Programs").join(v));
            }
        }
        // C:\java, C:\jdk-11, D:\herramientas\java… : carpetas de la raíz de cada disco con «java/jdk/jre» en el nombre.
        for d in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", d as char));
            for c in children(&root) {
                let n = c.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                if ["java", "jdk", "jre", "openjdk", "tools", "herramientas", "dev", "programas", "apps"].iter().any(|k| n.contains(k)) {
                    r.push(c.clone());
                }
            }
        }
    } else {
        r.extend(["/usr/lib/jvm", "/usr/java", "/opt", "/opt/java", "/usr/local", "/usr/local/java"].map(PathBuf::from));
    }
    r
}

/// Todos los Java del equipo, sin repetir (por ruta real del ejecutable).
pub fn find() -> Vec<Found> {
    let mut cands: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(p) = crate::javadl::installed() {
        cands.push((p, "portátil"));
    }
    for var in ["JAVA_HOME", "JDK_HOME"] {
        if let Some(h) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            cands.push((h.into(), "JAVA_HOME"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let j = d.join(exe());
            if j.is_file() {
                // /usr/bin/java → enlace al de verdad; javapath de Oracle → idem.
                cands.push((std::fs::canonicalize(&j).unwrap_or(j), "PATH"));
            }
        }
    }
    for root in roots() {
        cands.push((root.clone(), ""));
        for c in children(&root) {
            cands.push((c.clone(), ""));
            // C:\java\jdk-11, /opt/java/openjdk… (un nivel más)
            if c.join("bin").is_dir() {
                continue;
            }
            for cc in children(&c) {
                cands.push((cc, ""));
            }
        }
    }
    let mut out: Vec<Found> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for (p, origin) in cands {
        let Some(home) = home_of(&p) else { continue };
        let real = std::fs::canonicalize(home.join("bin").join(exe())).unwrap_or_else(|_| home.join("bin").join(exe()));
        if let Some(i) = seen.iter().position(|s| *s == real) {
            if out[i].origin.is_empty() {
                out[i].origin = origin;
            }
            continue;
        }
        seen.push(real);
        out.push(describe(&home, origin));
    }
    // Los más nuevos primero.
    out.sort_by(|a, b| b.major().cmp(&a.major()).then_with(|| a.home.cmp(&b.home)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encuentra_y_describe() {
        let base = std::env::temp_dir().join(format!("conector-javas-{}", std::process::id()));
        let jdk = base.join("jdk-11.0.22+7");
        let jre = base.join("jre1.8.0_401");
        for (h, javac) in [(&jdk, true), (&jre, false)] {
            std::fs::create_dir_all(h.join("bin")).unwrap();
            std::fs::write(h.join("bin").join(exe()), "").unwrap();
            if javac {
                std::fs::write(h.join("bin").join(if cfg!(windows) { "javac.exe" } else { "javac" }), "").unwrap();
            }
        }
        std::fs::write(jdk.join("release"), "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"11.0.22\"\n").unwrap();
        // Lo que se elija: la carpeta, su bin o el ejecutable.
        assert_eq!(home_of(&jdk).as_deref(), Some(jdk.as_path()));
        assert_eq!(home_of(&jdk.join("bin")).as_deref(), Some(jdk.as_path()));
        assert_eq!(home_of(&jdk.join("bin").join(exe())).as_deref(), Some(jdk.as_path()));
        assert_eq!(home_of(&base), None);
        let a = describe(&jdk, "");
        assert_eq!((a.major(), a.jdk, a.vendor.as_deref()), (Some(11), true, Some("Eclipse Adoptium")));
        let b = describe(&jre, "");
        assert_eq!((b.major(), b.jdk), (Some(8), false));
        assert!(b.label().starts_with("Java 8 · JRE"), "{}", b.label());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `cargo test --release javas_del_equipo -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn javas_del_equipo() {
        for j in find() {
            println!("{} — {}", j.label(), j.home.display());
        }
    }
}
