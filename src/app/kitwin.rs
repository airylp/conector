//! Ventana «Kit de pruebas»: prueba la conexión del formulario con cada Java y
//! cada driver del kit (ver `crate::kit` y `crate::matriz`). El kit se descarga
//! desde aquí o se abre de una carpeta o un zip (equipos sin internet).

use super::*;
use crate::javadl::State as Job;
use crate::kit;
use crate::matriz::{self, Cell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Una pasada de la matriz (la rellena el hilo).
#[derive(Default)]
pub(super) struct Run {
    conn: Conn,
    javas: Vec<crate::javas::Found>,
    jars: Vec<PathBuf>,
    cells: Vec<Cell>,
    total: usize,
    finished: bool,
    report: Option<PathBuf>,
    /// El servidor no responde por TCP (no se prueba nada más).
    unreachable: Option<String>,
}

/// Un Java o un driver del kit.
pub(super) struct Item {
    /// Grupo: «Java» o la base del driver.
    group: String,
    label: String,
    /// Lo que se borra: la carpeta `javas/<x>` o el jar.
    path: PathBuf,
    size: u64,
}

fn dir_size(p: &std::path::Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| dir_size(&e.path())).sum()
}

fn human(b: u64) -> String {
    match b {
        0..1_048_576 => format!("{} KB", b.div_ceil(1024)),
        _ => format!("{:.1} MB", b as f64 / 1_048_576.0),
    }
}

/// Base de un jar por su nombre (como los ve la matriz).
fn base_of(jar: &std::path::Path) -> String {
    let n = matriz::name(jar).to_lowercase();
    if n.contains("sqljdbc") {
        return "SQL Server".into();
    }
    super::TEMPLATES.iter().map(|t| t.0).find(|t| crate::javadl::jar_hint(t).is_some_and(|h| n.contains(h))).map_or_else(|| t!("Otros").to_owned(), str::to_owned)
}

pub(super) struct KitWin {
    pub open: bool,
    dir: Option<PathBuf>,
    javas: usize,
    jars: Vec<PathBuf>,
    want: [bool; 5],
    /// Bases cuyos drivers se descargan (marcada la de la conexión).
    bases: Vec<(&'static str, bool)>,
    system_javas: bool,
    fix: bool,
    pub show_download: bool,
    job: Option<javadl::Shared>,
    /// El kit ya se volvió a leer tras terminar `job`.
    job_read: bool,
    picked: Arc<Mutex<Option<PathBuf>>>,
    run: Option<Arc<Mutex<Run>>>,
    pub stop: Arc<AtomicBool>,
    /// Lo que hay en el kit (para gestionarlo: ver y borrar) y su tamaño total.
    items: Vec<Item>,
    total: u64,
    pub show_contents: bool,
    /// Elemento con el borrado pedido (segundo clic = borrar).
    confirm: Option<PathBuf>,
    /// Contenido del kit para el formulario (ver `kit_contents`).
    cache: Option<(Instant, Vec<crate::javas::Found>, Vec<PathBuf>)>,
}

impl Default for KitWin {
    fn default() -> Self {
        KitWin {
            open: false,
            dir: None,
            javas: 0,
            jars: Vec::new(),
            want: [true; 5],
            bases: Vec::new(),
            system_javas: true,
            fix: true,
            show_download: false,
            job: None,
            job_read: false,
            picked: Arc::default(),
            run: None,
            stop: Arc::default(),
            cache: None,
            items: Vec::new(),
            total: 0,
            show_contents: false,
            confirm: None,
        }
    }
}

impl KitWin {
    fn reload(&mut self) {
        self.cache = None;
        self.dir = kit::location();
        let d = self.dir.clone().unwrap_or_default();
        let javas = if self.dir.is_some() { matriz::find_javas(&d.join("javas")) } else { Vec::new() };
        self.javas = javas.len();
        self.jars = if self.dir.is_some() { matriz::find_jars(&d.join("drivers")) } else { Vec::new() };
        // Para gestionar: cada Java es su carpeta de primer nivel en javas/ (lo que se borra).
        self.items.clear();
        for j in &javas {
            let top = j.home.strip_prefix(d.join("javas")).ok().and_then(|r| r.components().next()).map(|c| d.join("javas").join(c.as_os_str()));
            if let Some(top) = top.filter(|t| !self.items.iter().any(|i| i.path == *t)) {
                self.items.push(Item { group: "Java".into(), label: j.label(), size: dir_size(&top), path: top });
            }
        }
        for p in &self.jars {
            self.items.push(Item { group: base_of(p), label: matriz::name(p), size: dir_size(p), path: p.clone() });
        }
        self.items.sort_by(|a, b| (a.group != "Java", &a.group).cmp(&(b.group != "Java", &b.group)));
        self.total = self.items.iter().map(|i| i.size).sum();
        self.confirm = None;
    }

    pub(super) fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| matches!(*j.lock().unwrap(), Job::Running(_))) || self.run.as_ref().is_some_and(|r| !r.lock().unwrap().finished)
    }
}

/// Aplica un cambio del ajuste automático al formulario; devuelve el Java a usar si lo cambia.
pub(super) fn apply_to_form(f: &mut Form, c: &crate::autoajuste::Change) -> Option<String> {
    use crate::autoajuste::Change;
    match c {
        Change::Param(k, v) => set_conn_param(&mut f.conn.url, &mut f.props, k, *v),
        Change::Legacy => f.conn.legacy_tls = true,
        Change::ClearDriver => f.conn.driver.clear(),
        Change::Java(home, _) => return Some(home.clone()),
        Change::Jars(text, _, _) => {
            f.jars = text.clone();
            // La clase la pone el jar nuevo (la del viejo puede no existir).
            f.conn.driver.clear();
        }
    }
    None
}

impl App {
    pub(super) fn open_kit(&mut self) {
        self.kit.open = true;
        self.kit.reload();
        // Solo los drivers de la base de esta conexión (se pueden marcar más).
        let mine = self.form.as_ref().and_then(|f| template_for(&f.conn.url));
        self.kit.bases = kit::bases().into_iter().map(|b| (b, Some(b) == mine)).collect();
        if mine.is_none() {
            for b in &mut self.kit.bases {
                b.1 = matches!(b.0, "SQL Server" | "MySQL");
            }
        }
        self.kit.show_download = self.kit.dir.is_none();
    }

    fn kit_pick(&self, ctx: &Context, zip: bool) {
        let slot = self.kit.picked.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new().set_title(t!("Kit de pruebas"));
            let r = if zip { d.add_filter("Zip", &["zip"]).pick_file() } else { d.pick_folder() };
            if let Some(p) = r {
                *slot.lock().unwrap() = Some(p);
                ctx.request_repaint();
            }
        });
    }

    fn kit_job(&mut self, ctx: &Context, work: impl FnOnce(&(dyn Fn(String) + Sync)) -> Result<String, String> + Send + 'static) {
        let st: javadl::Shared = Arc::new(Mutex::new(Job::Running(t!("Preparando…").to_owned())));
        self.kit.job = Some(st.clone());
        self.kit.job_read = false;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let progress = |m: String| {
                *st.lock().unwrap() = Job::Running(m);
                ctx.request_repaint();
            };
            let r = work(&progress);
            *st.lock().unwrap() = match r {
                Ok(m) => Job::Done(m),
                Err(e) => Job::Failed(e),
            };
            ctx.request_repaint();
        });
    }

    pub(super) fn kit_start(&mut self, ctx: &Context) {
        let Some(f) = &self.form else { return };
        let conn = f.built();
        let pass = f.password.clone();
        let catalog = self.catalog.dir.clone();
        let kit_dir = self.kit.dir.clone();
        let current = crate::javas::home_of(&bridge::java_path(&self.settings.java));
        let (system, fix) = (self.kit.system_javas, self.kit.fix);
        let st = Arc::new(Mutex::new(Run { conn: conn.clone(), ..Default::default() }));
        self.kit.run = Some(st.clone());
        self.kit.stop = Arc::default();
        let stop = self.kit.stop.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Java: los del kit, el que usa conector y (si se pide) los del equipo.
            let mut javas = kit_dir.as_ref().map(|d| matriz::find_javas(&d.join("javas"))).unwrap_or_default();
            let mut extra: Vec<crate::javas::Found> = current.iter().map(|h| crate::javas::describe(h, "")).collect();
            if system {
                extra.extend(crate::javas::find());
            }
            // Sin versión (p. ej. el /usr/bin/java de macOS sin Java instalado): no es un Java de verdad.
            for j in extra.into_iter().filter(|j| j.major().is_some()) {
                let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                // La misma instalación o la misma versión (otra copia): una sola columna.
                let same = |k: &crate::javas::Found| canon(&k.home) == canon(&j.home) || (k.version.is_some() && k.version == j.version && k.vendor == j.vendor);
                if !javas.iter().any(same) {
                    javas.push(j);
                }
            }
            javas.sort_by_key(|j| (j.major(), j.version.clone()));
            // Drivers: los del kit, los del catálogo y los de la conexión (sin repetir nombre).
            let mut jars = kit_dir.as_ref().map(|d| matriz::find_jars(&d.join("drivers"))).unwrap_or_default();
            for p in matriz::find_jars(&catalog.join("drivers")).into_iter().chain(conn.jar_paths(&catalog).into_iter().filter(|p| p.is_file())) {
                if !jars.iter().any(|k| matriz::name(k) == matriz::name(&p)) {
                    jars.push(p);
                }
            }
            matriz::sort_jars(&mut jars);
            // Servidor que no responde: no es cosa de Java ni de drivers (y no hace falta probar 60 veces).
            if conn.ssh.trim().is_empty() {
                if let Some(p) = crate::urlparts::parse(&conn.url).filter(|p| !p.host.is_empty()) {
                    let port = if p.port.is_empty() { crate::urlparts::default_port(&p).to_owned() } else { p.port.clone() };
                    let addr = format!("{}:{port}", p.host);
                    let reach = std::net::ToSocketAddrs::to_socket_addrs(addr.as_str())
                        .map_err(|e| e.to_string())
                        .and_then(|mut a| a.next().ok_or_else(|| "sin dirección".to_owned()))
                        .and_then(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(5)).map(|_| ()).map_err(|e| e.to_string()));
                    if let Err(e) = reach {
                        let mut r = st.lock().unwrap();
                        r.unreachable = Some(format!("{addr}: {e}"));
                        r.finished = true;
                        ctx.request_repaint();
                        return;
                    }
                }
            }
            let conns = vec![conn];
            let work = matriz::plan(&conns, javas.len(), &jars);
            {
                let mut r = st.lock().unwrap();
                r.javas = javas.clone();
                r.jars = jars.clone();
                r.total = work.len();
            }
            ctx.request_repaint();
            let on_cell = |c: &Cell| {
                st.lock().unwrap().cells.push(c.clone());
                ctx.request_repaint();
            };
            let cells = matriz::run_cells(&catalog, &conns, &javas, &jars, work, &|_| pass.clone(), fix, &stop, &on_cell);
            let report = crate::store::config_dir().map(|d| d.join("informes")).and_then(|d| {
                std::fs::create_dir_all(&d).ok()?;
                let f = d.join(format!("{}.html", crate::store::file_id(&conns[0].name)));
                std::fs::write(&f, matriz::report(&conns, &javas, &jars, &cells, fix)).ok()?;
                Some(f)
            });
            let mut r = st.lock().unwrap();
            r.cells = cells;
            r.report = report;
            r.finished = true;
            ctx.request_repaint();
        });
    }

    /// Usa la combinación (driver, Java y ajustes) en la conexión del formulario y la prueba.
    /// El Java queda en la conexión (no cambia el de Ajustes).
    fn kit_use(&mut self, java: &crate::javas::Found, jar: &std::path::Path, changes: &[crate::autoajuste::Change]) {
        let Some(f) = &mut self.form else { return };
        f.jars = jar.display().to_string();
        f.conn.driver.clear();
        for c in changes {
            apply_to_form(f, c);
        }
        f.conn.java = java.home.display().to_string();
        self.show_form = true;
        self.test();
        self.avisos.info(&tf!("Conexión ajustada: {driver} con {java}. Guárdala si conecta.", driver = matriz::name(jar), java = java.label()));
    }

    /// Java y drivers del kit (releídos cada 10 s como mucho: se usan al dibujar el formulario).
    pub(super) fn kit_contents(&mut self) -> (Vec<crate::javas::Found>, Vec<PathBuf>) {
        let fresh = self.kit.cache.as_ref().is_some_and(|(t, _, _)| t.elapsed() < Duration::from_secs(10));
        if !fresh {
            let (j, d) = match kit::location() {
                Some(d) => (matriz::find_javas(&d.join("javas")), matriz::find_jars(&d.join("drivers"))),
                None => (Vec::new(), Vec::new()),
            };
            self.kit.cache = Some((Instant::now(), j, d));
        }
        let (_, j, d) = self.kit.cache.as_ref().unwrap();
        (j.clone(), d.clone())
    }

    pub(super) fn kit_window(&mut self, ctx: &Context) {
        let picked = self.kit.picked.lock().unwrap().take();
        if let Some(p) = picked {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                self.kit_job(ctx, move |progress| kit::import_zip(&p, progress).map(|d| tf!("✔ Kit listo en {ruta}", ruta = d.display().to_string())));
            } else {
                match kit::find_root(&p) {
                    Some(d) => {
                        kit::remember(&d);
                        self.kit.reload();
                    }
                    None => self.avisos.auto(tf!("✖ En {ruta} no hay carpetas javas ni drivers.", ruta = p.display().to_string())),
                }
            }
        }
        let job_state = self.kit.job.as_ref().map(|j| j.lock().unwrap().clone());
        if matches!(job_state, Some(Job::Done(_) | Job::Failed(_))) && !self.kit.job_read {
            // Al terminar una descarga o importación, volver a leer el kit (una vez).
            self.kit.job_read = true;
            self.kit.reload();
        }
        let mut open = self.kit.open;
        let mut start = false;
        let mut stop = false;
        let mut pick: Option<bool> = None;
        let mut download = false;
        let mut use_cell: Option<(crate::javas::Found, PathBuf, Vec<crate::autoajuste::Change>)> = None;
        let name = self.form.as_ref().map(|f| f.conn.name.trim().to_owned()).unwrap_or_default();
        let url = self.form.as_ref().map(|f| f.conn.url.clone()).unwrap_or_default();
        let busy = self.kit.busy();
        Window::new(tf!("Kit de pruebas: {nombre}", nombre = name)).id(win_id(Win::Kit)).open(&mut open).collapsible(false).resizable(true).default_width(720.0).show(ctx, |ui| {
            crate::estilo::tarjeta(ui, t!("Kit"), |ui| {
                match &self.kit.dir {
                    Some(d) => {
                        ui.horizontal_wrapped(|ui| {
                            let r = crate::estilo::etiqueta(ui, Icon::Open, RichText::new(d.display().to_string()).small());
                            if r.on_hover_text(t!("Abrir la carpeta")).clicked() {
                                let _ = open_in_file_manager(d);
                            }
                            if ui.add(IconButton::new(Icon::Open, Tone::File).label(t!("Mostrar en el explorador")).small()).clicked() {
                                let _ = open_in_file_manager(d);
                            }
                        });
                        let mine = matriz::jars_for(&url, &self.kit.jars).len();
                        ui.label(tf!("{j} Java · {d} drivers ({m} para esta conexión)", j = self.kit.javas, d = self.kit.jars.len(), m = mine).to_string() + &format!(" · {}", human(self.kit.total)));
                    }
                    None => {
                        ui.label(t!("No hay kit todavía: descárgalo o ábrelo de una carpeta o un zip."));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!busy, IconButton::new(Icon::Open, Tone::File).label(t!("Usar otra carpeta…"))).on_hover_text(t!("Un kit copiado a mano (carpeta con javas y drivers)")).clicked() {
                        pick = Some(false);
                    }
                    if ui.add_enabled(!busy, IconButton::new(Icon::Open, Tone::File).label(t!("Usar un zip…"))).on_hover_text(t!("Por ejemplo el conector-kit de GitHub: se descomprime y se usa")).clicked() {
                        pick = Some(true);
                    }
                    if ui.add(IconButton::new(Icon::Download, Tone::Live).label(t!("Descargar…")).selected(self.kit.show_download)).clicked() {
                        self.kit.show_download = !self.kit.show_download;
                    }
                    if !self.kit.items.is_empty() && ui.add(IconButton::new(Icon::Detail, Tone::Neutral).label(t!("Contenido")).selected(self.kit.show_contents)).on_hover_text(t!("Ver y quitar Java y drivers del disco")).clicked() {
                        self.kit.show_contents = !self.kit.show_contents;
                    }
                });
                if self.kit.show_contents && !self.kit.items.is_empty() {
                    ui.add_space(4.0);
                    let mut delete: Option<PathBuf> = None;
                    ScrollArea::vertical().id_salt("kit-contenido").max_height(240.0).show(ui, |ui| {
                        let mut last = String::new();
                        for it in &self.kit.items {
                            if it.group != last {
                                ui.add_space(4.0);
                                ui.label(RichText::new(it.group.to_uppercase()).size(10.5).strong().color(Paleta::de(ui).apagado));
                                last = it.group.clone();
                            }
                            ui.horizontal(|ui| {
                                let asking = self.kit.confirm.as_ref() == Some(&it.path);
                                let b = if asking { IconButton::new(Icon::Trash, Tone::Neutral).label(t!("¿Borrar?")) } else { IconButton::new(Icon::Trash, Tone::Neutral) };
                                if ui.add_enabled(!busy, b.small()).on_hover_text(it.path.display().to_string()).clicked() {
                                    if asking {
                                        delete = Some(it.path.clone());
                                    } else {
                                        self.kit.confirm = Some(it.path.clone());
                                    }
                                }
                                ui.label(RichText::new(&it.label).small());
                                ui.weak(RichText::new(human(it.size)).small());
                            });
                        }
                    });
                    if let Some(p) = delete {
                        // Solo dentro de la carpeta del kit.
                        let inside = self.kit.dir.as_ref().is_some_and(|d| p.starts_with(d.join("javas")) || p.starts_with(d.join("drivers")));
                        let r = if !inside {
                            Err(std::io::Error::other("fuera del kit"))
                        } else if p.is_dir() {
                            std::fs::remove_dir_all(&p)
                        } else {
                            std::fs::remove_file(&p)
                        };
                        match r {
                            Ok(()) => self.avisos.info(&tf!("Quitado del disco: {ruta}", ruta = p.display().to_string())),
                            Err(e) => self.avisos.auto(tf!("✖ No se pudo borrar {ruta}: {e}", ruta = p.display().to_string(), e = e.to_string())),
                        }
                        self.kit.reload();
                    }
                }
                if self.kit.show_download {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t!("Drivers:"));
                        for (b, on) in &mut self.kit.bases {
                            ui.checkbox(on, *b);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t!("Java:"));
                        for (i, v) in kit::JAVAS.iter().enumerate() {
                            ui.checkbox(&mut self.kit.want[i], v.to_string());
                        }
                        let any = self.kit.want.iter().any(|w| *w) || self.kit.bases.iter().any(|b| b.1);
                        if ui.add_enabled(!busy && any, IconButton::new(Icon::Download, Tone::Live).label(t!("Descargar")).framed()).on_hover_text(t!("Java portátiles y varias versiones de driver de las bases marcadas, verificados; lo que ya está no se vuelve a bajar")).clicked() {
                            download = true;
                        }
                    });
                    ui.weak(t!("Sin internet: copia a este equipo la carpeta del kit (o el zip conector-kit de las versiones de conector en GitHub) y ábrela aquí."));
                }
                match &job_state {
                    Some(Job::Running(m)) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(m);
                        });
                    }
                    Some(Job::Done(m)) => crate::estilo::alerta(ui, crate::estilo::Tipo::Exito, m),
                    Some(Job::Failed(m)) => crate::estilo::alerta(ui, crate::estilo::Tipo::Error, m),
                    None => {}
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.kit.system_javas, t!("Incluir los Java de este equipo"));
                ui.checkbox(&mut self.kit.fix, t!("Ajuste automático"));
            });
            ui.horizontal(|ui| {
                let ready = self.form.is_some() && !busy;
                if ui.add_enabled(ready, IconButton::new(Icon::Live, Tone::Live).label(t!("Probar todas las combinaciones")).primary()).clicked() {
                    start = true;
                }
                if self.kit.run.as_ref().is_some_and(|r| !r.lock().unwrap().finished) && ui.add(IconButton::new(Icon::Stop, Tone::Neutral).label(t!("Detener"))).clicked() {
                    stop = true;
                }
            });
            let Some(run) = self.kit.run.clone() else { return };
            let r = run.lock().unwrap();
            if let Some(e) = &r.unreachable {
                crate::estilo::alerta(ui, crate::estilo::Tipo::Error, &tf!("El servidor no responde ({e}). Revisa la dirección, el puerto, que esté encendido y el cortafuegos: no es problema de Java ni de drivers.", e = e));
                return;
            }
            if r.total == 0 && !r.finished {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("Buscando Java y drivers…"));
                });
                return;
            }
            if r.total == 0 {
                crate::estilo::alerta(ui, crate::estilo::Tipo::Aviso, t!("No hay combinaciones: faltan Java o drivers de este tipo de base."));
                return;
            }
            let done = r.cells.len();
            let ok = r.cells.iter().filter(|c| c.ok == Some(true)).count();
            let tried = r.cells.iter().filter(|c| c.ok.is_some()).count();
            if r.cells.iter().any(|c| c.auth) {
                crate::estilo::alerta(ui, crate::estilo::Tipo::Error, t!("Usuario o contraseña incorrectos: se detuvo para no bloquear la cuenta. Corrígelos y vuelve a probar."));
            } else if !r.finished {
                ui.label(tf!("Probando {n} de {total}…", n = done, total = r.total));
                crate::estilo::barra_progreso(ui, Some(done as f32 / r.total as f32), ui.visuals().selection.bg_fill);
            } else {
                let tipo = if ok > 0 { crate::estilo::Tipo::Exito } else { crate::estilo::Tipo::Error };
                crate::estilo::alerta(ui, tipo, &tf!("{ok} de {n} combinaciones conectan.", ok = ok, n = tried));
            }
            ui.add_space(4.0);
            let dark = ui.visuals().dark_mode;
            let color = |c: &Cell| -> (Color32, Color32, String) {
                let (bg, fg) = match (c.ok, c.fixes.is_empty(), dark) {
                    (Some(true), true, false) => ((220, 252, 231), (22, 101, 52)),
                    (Some(true), true, true) => ((20, 83, 45), (187, 247, 208)),
                    (Some(true), false, false) => ((254, 249, 195), (133, 77, 14)),
                    (Some(true), false, true) => ((113, 63, 18), (254, 240, 138)),
                    (Some(false), _, false) => ((254, 226, 226), (153, 27, 27)),
                    (Some(false), _, true) => ((127, 29, 29), (254, 202, 202)),
                    (None, _, false) => ((244, 244, 245), (113, 113, 122)),
                    (None, _, true) => ((39, 39, 42), (161, 161, 170)),
                };
                let text = match c.ok {
                    Some(true) if c.fixes.is_empty() => format!("✔ {} ms", c.ms),
                    Some(true) => format!("✔* {} ms", c.ms),
                    Some(false) => "✖".to_owned(),
                    None => "—".to_owned(),
                };
                (Color32::from_rgb(bg.0, bg.1, bg.2), Color32::from_rgb(fg.0, fg.1, fg.2), text)
            };
            let rows = matriz::jars_for(&r.conn.url, &r.jars);
            ScrollArea::both().max_height((ctx.content_rect().height() * 0.55).max(160.0)).show(ui, |ui| {
                egui::Grid::new("kit-matriz").striped(false).spacing([4.0, 4.0]).show(ui, |ui| {
                    ui.strong(t!("Driver"));
                    for j in &r.javas {
                        let short = j.major().map_or_else(|| "Java ?".to_owned(), |m| format!("Java {m}"));
                        ui.vertical(|ui| {
                            ui.strong(short).on_hover_text(j.label());
                            ui.weak(RichText::new(j.version.clone().unwrap_or_default()).small());
                        });
                    }
                    ui.end_row();
                    for &ki in &rows {
                        ui.label(RichText::new(matriz::name(&r.jars[ki])).monospace().small());
                        for ji in 0..r.javas.len() {
                            let Some(c) = r.cells.iter().find(|c| c.jar == ki && c.java == ji) else {
                                ui.weak("…");
                                continue;
                            };
                            let (bg, fg, text) = color(c);
                            let mut tip = c.product.clone();
                            for f in &c.fixes {
                                tip.push_str(&format!("\n{}: {f}", t!("Ajuste")));
                            }
                            if !c.msg.is_empty() {
                                tip.push('\n');
                                tip.push_str(&c.msg);
                            }
                            if c.ok == Some(true) {
                                tip.push_str(&format!("\n\n{}", t!("Clic: usar esta combinación en la conexión")));
                            }
                            let b = egui::Button::new(RichText::new(text).color(fg).small()).fill(bg).min_size(vec2(78.0, 0.0));
                            let resp = ui.add(b).on_hover_text(tip.trim());
                            if resp.clicked() && c.ok == Some(true) {
                                use_cell = Some((r.javas[ji].clone(), r.jars[ki].clone(), c.changes.clone()));
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some(rep) = &r.report {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.add(IconButton::new(Icon::Detail, Tone::Neutral).label(t!("Abrir informe")).framed()).on_hover_text(rep.display().to_string()).clicked() {
                        crate::estilo::abrir(&rep.display().to_string());
                    }
                    ui.weak(t!("✔* = conecta tras ajustar · clic en una que conecta: usarla"));
                });
            }
        });
        if let Some(z) = pick {
            self.kit_pick(ctx, z);
        }
        if download {
            let dir = self.kit.dir.clone().filter(|d| Some(d) == kit::default_dir().as_ref()).or_else(kit::default_dir);
            let javas: Vec<u32> = kit::JAVAS.iter().zip(self.kit.want).filter(|(_, w)| *w).map(|(v, _)| *v).collect();
            let bases: Vec<&'static str> = self.kit.bases.iter().filter(|b| b.1).map(|b| b.0).collect();
            if let Some(dir) = dir {
                self.kit_job(ctx, move |progress| kit::download(&dir, &javas, &bases, progress));
            }
        }
        if start {
            self.kit_start(ctx);
        }
        if stop {
            self.kit.stop.store(true, Ordering::Relaxed);
        }
        if let Some((java, jar, changes)) = use_cell {
            self.kit_use(&java, &jar, &changes);
        }
        if !open {
            self.close(Win::Kit);
        }
    }
}
