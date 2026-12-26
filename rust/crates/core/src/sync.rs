//! Motor de copia (equivale a sync_engine.py): filtros, renombrado, secuencial,
//! copia atómica, verificación, destinos adicionales, varios orígenes, mover seguro,
//! colisiones sin pisar e idempotentes, checkpoint reanudable.
use crate::config::AppConfig;
use crate::filters::MaskFilter;
use crate::hashing::sha256_fichero;
use crate::naming::{expandir, DatosNombre};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nivel {
    Info,
    Ok,
    Error,
}

pub type LogFn = Box<dyn Fn(&str, Nivel) + Send + Sync>;
pub type ProgresoFn = Box<dyn Fn(u64) + Send + Sync>;
/// Función de copia inyectable (los tests simulan corrupción o fallos con ella).
pub type CopiadorFn = Box<dyn Fn(&Path, &Path) -> io::Result<()> + Send + Sync>;

const FOTOS: [&str; 8] = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".heic", ".tiff", ".webp"];
const VIDEOS: [&str; 8] = [".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v"];
const DOCS: [&str; 9] = [".pdf", ".docx", ".doc", ".xlsx", ".xls", ".pptx", ".txt", ".odt", ".csv"];

/// Como `Path.resolve()` de Python: absoluta, normalizada, sin exigir que exista.
pub fn resolver_ruta(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
    let mut norm = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            o => norm.push(o.as_os_str()),
        }
    }
    let mut existente = norm.clone();
    let mut resto: Vec<std::ffi::OsString> = vec![];
    while !existente.exists() {
        match existente.file_name() {
            Some(n) => resto.push(n.to_os_string()),
            None => break,
        }
        if !existente.pop() {
            break;
        }
    }
    let mut base = std::fs::canonicalize(&existente).unwrap_or(existente);
    for r in resto.into_iter().rev() {
        base.push(r);
    }
    base
}

pub fn copia_estandar(origen: &Path, destino: &Path) -> io::Result<()> {
    crate::progreso::copiar(origen, destino)?;
    if let Ok(m) = std::fs::metadata(origen) {
        let _ = filetime::set_file_mtime(destino, filetime::FileTime::from_last_modification_time(&m));
    }
    Ok(())
}

fn ext_de(p: &Path) -> String {
    p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

fn con_sufijo(p: &Path, sufijo: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(sufijo);
    PathBuf::from(s)
}

fn nombre_con(p: &Path, stem: &str, ext: &str) -> PathBuf {
    p.with_file_name(format!("{stem}{ext}"))
}

#[derive(Serialize, Deserialize, Default)]
struct Checkpoint {
    origen: String,
    destino: String,
    completados: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Resumen {
    pub copiados: usize,
    pub omitidos: usize,
    pub errores: usize,
}

pub struct SyncEngine {
    pub cfg: AppConfig,
    pub origen: PathBuf,
    pub destino: PathBuf,
    pub destinos_extra: Vec<PathBuf>,
    mascara: MaskFilter,
    regex_excluir: Option<fancy_regex::Regex>,
    indice_dest: Option<HashMap<u64, Vec<PathBuf>>>,
    hash_dest: HashMap<PathBuf, String>,
    pub activo: Arc<AtomicBool>,
    completados: HashSet<String>,
    seq_cache: HashMap<(String, String, String), usize>,
    fechas: std::sync::Mutex<HashMap<PathBuf, Option<chrono::NaiveDate>>>,
    checkpoint_path: PathBuf,
    on_log: LogFn,
    on_progress: ProgresoFn,
    copiador: CopiadorFn,
    pub resumen: Resumen,
    pub informe: Vec<crate::informe::EntradaInforme>,
    sin_guardar: usize,
}

impl SyncEngine {
    pub fn new(cfg: AppConfig, checkpoint_path: PathBuf, on_log: LogFn, on_progress: ProgresoFn) -> Self {
        let origen = resolver_ruta(Path::new(&cfg.origen));
        let destino = resolver_ruta(Path::new(&cfg.destino));
        let destinos_extra = cfg
            .destinos_extra
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .map(|l| resolver_ruta(Path::new(l)))
            .collect();
        let mascara = MaskFilter::new(&cfg.mascara_incluir, &cfg.mascara_excluir);
        let regex_excluir = if cfg.regex_excluir.is_empty() { None } else { fancy_regex::Regex::new(&cfg.regex_excluir).ok() };
        let mut e = Self {
            cfg,
            origen,
            destino,
            destinos_extra,
            mascara,
            regex_excluir,
            indice_dest: None,
            hash_dest: HashMap::new(),
            activo: Arc::new(AtomicBool::new(false)),
            completados: HashSet::new(),
            seq_cache: HashMap::new(),
            fechas: std::sync::Mutex::new(HashMap::new()),
            checkpoint_path,
            on_log,
            on_progress,
            copiador: Box::new(copia_estandar),
            resumen: Resumen::default(),
            informe: Vec::new(),
            sin_guardar: 0,
        };
        e.cargar_checkpoint();
        e
    }

    pub fn con_copiador(mut self, c: CopiadorFn) -> Self {
        self.copiador = c;
        self
    }

    fn log(&self, m: &str, n: Nivel) {
        (self.on_log)(m, n);
    }

    fn esta_activo(&self) -> bool {
        self.activo.load(Ordering::Relaxed)
    }

    pub fn detener(&self) {
        self.activo.store(false, Ordering::Relaxed);
    }

    // ---- checkpoint -----------------------------------------------------
    fn cargar_checkpoint(&mut self) {
        let Ok(s) = std::fs::read_to_string(&self.checkpoint_path) else { return };
        let Ok(d) = serde_json::from_str::<Checkpoint>(&s) else { return };
        if d.origen == self.origen.to_string_lossy() && d.destino == self.destino.to_string_lossy() {
            self.completados = d.completados.into_iter().collect();
        }
    }

    fn guardar_checkpoint(&mut self) {
        let d = Checkpoint {
            origen: self.origen.to_string_lossy().to_string(),
            destino: self.destino.to_string_lossy().to_string(),
            completados: self.completados.iter().cloned().collect(),
        };
        if let Ok(s) = serde_json::to_string(&d) {
            let tmp = con_sufijo(&self.checkpoint_path, ".tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &self.checkpoint_path);
            }
        }
        self.sin_guardar = 0;
    }

    fn registrar_checkpoint(&mut self, ruta: String) {
        self.completados.insert(ruta);
        self.sin_guardar += 1;
        if self.sin_guardar >= 50 {
            self.guardar_checkpoint();
        }
    }

    pub fn limpiar_checkpoint(&self) {
        let _ = std::fs::remove_file(&self.checkpoint_path);
    }

    // ---- filtros --------------------------------------------------------
    fn pasa_filtros(&self, archivo: &Path) -> bool {
        let nombre = archivo.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !self.mascara.acepta(&nombre) {
            return false;
        }
        if let Some(re) = &self.regex_excluir {
            if re.is_match(&nombre).unwrap_or(false) {
                return false;
            }
        }
        if let Ok(md) = std::fs::metadata(archivo) {
            let mb = md.len() as f64 / (1024.0 * 1024.0);
            let (min, max) = self.cfg.size_filter_mb();
            if min.map_or(false, |m| mb < m) || max.map_or(false, |m| mb > m) {
                return false;
            }
        }
        let ext = ext_de(archivo);
        if FOTOS.contains(&ext.as_str()) {
            self.cfg.chk_fotos
        } else if VIDEOS.contains(&ext.as_str()) {
            self.cfg.chk_videos
        } else if DOCS.contains(&ext.as_str()) {
            self.cfg.chk_docs
        } else {
            self.cfg.chk_otros
        }
    }

    /// Carpeta del fichero relativa al origen (para `{ruta}`), con `/`.
    fn ruta_rel(&self, archivo: &Path) -> String {
        let base = resolver_ruta(&self.origen);
        archivo
            .parent()
            .and_then(|p| p.strip_prefix(&base).ok())
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default()
    }

    fn mtime_de(archivo: &Path) -> i64 {
        std::fs::metadata(archivo).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or_else(|| chrono::Local::now().timestamp())
    }

    /// Fecha de referencia del fichero según `fecha_origen`: "mtime" (la del original Python) o "mejor" (EXIF > nombre > mtime, sin dudosas).
    fn fecha_ref(&self, archivo: &Path) -> Option<chrono::NaiveDate> {
        if let Some(f) = self.fechas.lock().unwrap().get(archivo) { return *f; }
        let mt = Self::mtime_de(archivo);
        let f = if self.cfg.fecha_origen == "mejor" {
            let nombre = archivo.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            crate::fechas::mejor_fecha(archivo, &nombre, Some(mt))
        } else {
            chrono::TimeZone::timestamp_opt(&chrono::Local, mt, 0).single().map(|d| d.date_naive())
        };
        self.fechas.lock().unwrap().insert(archivo.to_path_buf(), f);
        f
    }

    /// Plantilla que toca para este fichero: la de "sin fecha" si se pidió la mejor fecha, no hay ninguna fiable y la plantilla usa fechas.
    fn plantilla_para(&self, archivo: &Path) -> String {
        let p = &self.cfg.patron_renombrado;
        if self.cfg.fecha_origen == "mejor" && crate::naming::usa_fecha(p) && self.fecha_ref(archivo).is_none() && !self.cfg.patron_sin_fecha.is_empty() {
            return self.cfg.patron_sin_fecha.clone();
        }
        crate::naming::patron_compatible(p).to_string()
    }

    fn nombre_de(&self, patron: &str, archivo: &Path, n: usize) -> String {
        let d = DatosNombre {
            stem: crate::naming::stem(archivo),
            mtime: Self::mtime_de(archivo),
            fecha_ref: self.fecha_ref(archivo),
            dir: archivo.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            ruta_rel: self.ruta_rel(archivo),
        };
        expandir(patron, &d, n, &self.cfg.ren_regex_busca, &self.cfg.ren_regex_reemplaza)
    }

    // ---- secuencial -----------------------------------------------------
    fn prefijo_secuencial(&self, patron_base: &str, origen: &Path) -> String {
        let mut p = patron_base.rsplit('/').next().unwrap_or(patron_base).to_string();
        let marca = "\u{0}SEQ\u{0}";
        for t in ["{sequential}", "{secuencial}"] {
            p = p.replace(t, marca);
        }
        let r = self.nombre_de(&p, origen, 0);
        match r.split_once(marca) {
            Some((pre, _)) => pre.to_string(),
            None => r,
        }
    }

    fn siguiente_secuencial(&mut self, carpeta: &Path, patron_base: &str, ext: &str, origen: &Path) -> usize {
        if !carpeta.exists() {
            return 1;
        }
        let prefix = self.prefijo_secuencial(patron_base, origen);
        let clave = (carpeta.to_string_lossy().to_string(), prefix.clone(), ext.to_string());
        if let Some(n) = self.seq_cache.get(&clave) {
            return n + 1;
        }
        let mut n = 0;
        if let Ok(rd) = std::fs::read_dir(carpeta) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() && ext_de(&p) == ext {
                    let nombre = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    if prefix.is_empty() || nombre.starts_with(&prefix) {
                        n += 1;
                    }
                }
            }
        }
        self.seq_cache.insert(clave, n);
        n + 1
    }

    fn avanzar_secuencial(&mut self, carpeta: &Path, patron_base: &str, ext: &str, origen: &Path) {
        let clave = (carpeta.to_string_lossy().to_string(), self.prefijo_secuencial(patron_base, origen), ext.to_string());
        if let Some(n) = self.seq_cache.get_mut(&clave) {
            *n += 1;
        }
    }

    // ---- copia ----------------------------------------------------------
    fn copiar_con_seguridad(&self, origen: &Path, destino: &Path) -> io::Result<()> {
        if self.cfg.dry_run {
            return Ok(());
        }
        if self.cfg.copia_atomica {
            let tmp = con_sufijo(destino, ".tmp");
            if let Err(e) = (self.copiador)(origen, &tmp) {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
            std::fs::rename(&tmp, destino)
        } else {
            (self.copiador)(origen, destino)
        }
    }

    pub fn identicos(a: &Path, b: &Path, por_hash: bool) -> bool {
        let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
        if ma.len() != mb.len() {
            return false;
        }
        if !por_hash {
            return true;
        }
        match (sha256_fichero(a, None), sha256_fichero(b, None)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        }
    }

    fn verificar_copia(&self, origen: &Path, destino: &Path) -> io::Result<()> {
        let hash = self.cfg.verificar_copia == "hash";
        if !Self::identicos(origen, destino, hash) {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("Verificación fallida ({}) en {}", if hash { "hash" } else { "tamano" }, destino.display()),
            ));
        }
        Ok(())
    }

    fn indexar_destino(&mut self) {
        let mut idx: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        if self.destino.exists() {
            for e in WalkDir::new(&self.destino).into_iter().flatten() {
                if e.file_type().is_file() {
                    if let Ok(m) = e.metadata() {
                        if m.len() > 0 {
                            idx.entry(m.len()).or_default().push(e.path().to_path_buf());
                        }
                    }
                }
            }
        }
        self.indice_dest = Some(idx);
    }

    fn buscar_mismo_contenido(&mut self, archivo: &Path) -> Option<PathBuf> {
        if self.indice_dest.is_none() {
            self.indexar_destino();
        }
        let t = std::fs::metadata(archivo).ok()?.len();
        let cands = if t > 0 { self.indice_dest.as_ref()?.get(&t).cloned().unwrap_or_default() } else { vec![] };
        if cands.is_empty() {
            return None;
        }
        let h = sha256_fichero(archivo, None).ok()??;
        for c in cands {
            if !self.hash_dest.contains_key(&c) {
                match sha256_fichero(&c, None) {
                    Ok(Some(x)) => {
                        self.hash_dest.insert(c.clone(), x);
                    }
                    _ => continue,
                }
            }
            if self.hash_dest[&c] == h {
                return Some(c);
            }
        }
        None
    }

    fn anotar_en_indice(&mut self, ruta: &Path, tamano: u64) {
        if tamano > 0 {
            if let Some(i) = self.indice_dest.as_mut() {
                i.entry(tamano).or_default().push(ruta.to_path_buf());
            }
        }
    }

    pub fn validar_destinos(&self) -> Option<String> {
        let mut todos = vec![self.destino.clone()];
        todos.extend(self.destinos_extra.iter().cloned());
        let unicos: HashSet<_> = todos.iter().collect();
        if unicos.len() != todos.len() {
            return Some("Hay carpetas destino repetidas.".into());
        }
        for d in &todos {
            if *d == self.origen || d.starts_with(&self.origen) || self.origen.starts_with(d) {
                return Some(format!("El destino {} no puede contener ni estar dentro del origen.", d.display()));
            }
        }
        None
    }

    fn copiar_a_extras(&self, archivo: &Path, ruta_destino: &Path) -> io::Result<Vec<PathBuf>> {
        let mut creadas = vec![];
        let rel = ruta_destino.strip_prefix(&self.destino).unwrap_or(ruta_destino).to_path_buf();
        let stem = crate::naming::stem(ruta_destino);
        let ext = ruta_destino.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        for extra in &self.destinos_extra {
            let mut dest_x = extra.join(&rel);
            if let Some(p) = dest_x.parent() {
                std::fs::create_dir_all(p)?;
            }
            if dest_x.exists() {
                if Self::identicos(archivo, &dest_x, true) {
                    creadas.push(dest_x);
                    continue;
                }
                let mut n = 1;
                while dest_x.exists() {
                    dest_x = nombre_con(&dest_x, &format!("{stem}_{n}"), &ext);
                    n += 1;
                }
            }
            let mut ultimo: Option<io::Error> = None;
            for _ in 0..2 {
                let r = self.copiar_con_seguridad(archivo, &dest_x).and_then(|_| self.verificar_copia(archivo, &dest_x));
                match r {
                    Ok(()) => {
                        ultimo = None;
                        break;
                    }
                    Err(e) => ultimo = Some(e),
                }
            }
            if let Some(e) = ultimo {
                let _ = std::fs::remove_file(&dest_x);
                return Err(io::Error::new(io::ErrorKind::Other, format!("Destino adicional {}: {e}", extra.display())));
            }
            creadas.push(dest_x);
        }
        Ok(creadas)
    }

    // ---- ciclo de vida ----------------------------------------------------
    pub fn iniciar(&mut self) -> Resumen {
        self.activo.store(true, Ordering::Relaxed);
        if !self.completados.is_empty() {
            let m = format!("🔄 Reanudando sesión ({} procesados)", self.completados.len());
            self.log(&m, Nivel::Info);
        }
        if let Some(e) = self.validar_destinos() {
            self.log(&format!("❌ {e}"), Nivel::Error);
            self.activo.store(false, Ordering::Relaxed);
            return self.resumen.clone();
        }
        self.escanear_origen();
        if self.esta_activo() {
            self.limpiar_checkpoint();
        } else {
            self.guardar_checkpoint();
        }
        self.activo.store(false, Ordering::Relaxed);
        self.resumen.clone()
    }

    fn escanear_origen(&mut self) {
        if !self.origen.exists() {
            let m = format!("❌ La carpeta origen no existe: {}", self.origen.display());
            self.log(&m, Nivel::Error);
            self.resumen.errores += 1;
            return;
        }
        let ficheros: Vec<PathBuf> = WalkDir::new(&self.origen)
            .into_iter()
            .flatten()
            .filter(|e| !e.file_type().is_dir())
            .map(|e| e.into_path())
            .collect();
        for f in ficheros {
            if !self.esta_activo() {
                return;
            }
            self.procesar_archivo(&f);
        }
    }

    fn procesar_archivo(&mut self, ruta: &Path) {
        let archivo = resolver_ruta(ruta);
        let abs = archivo.to_string_lossy().to_string();
        if self.completados.contains(&abs) {
            return;
        }
        if !archivo.is_file() || archivo.starts_with(&self.destino) {
            return;
        }
        if !self.pasa_filtros(&archivo) {
            return;
        }
        let nombre = archivo.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match self.copiar_uno(&archivo, &abs, &nombre) {
            Ok(()) => {}
            Err(e) => {
                self.resumen.errores += 1;
                self.log(&format!("❌ ERROR: {nombre} -> {e}"), Nivel::Error);
                self.informe.push(crate::informe::EntradaInforme { timestamp: crate::informe::ahora(), accion: "ERROR".into(), origen: abs.clone(), destino: String::new(), bytes: 0, ok: false, detalle: e.to_string() });
            }
        }
    }

    fn copiar_uno(&mut self, archivo: &Path, abs: &str, nombre: &str) -> io::Result<()> {
        let ext = ext_de(archivo);
        let ext_real = archivo.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let patron_global = self.plantilla_para(archivo);
        let evaluado = self.nombre_de(&patron_global, archivo, 1);
        let (mut carpeta, patron_archivo) = if evaluado.contains('/') {
            let partes: Vec<&str> = evaluado.split('/').collect();
            (self.destino.join(partes[..partes.len() - 1].join("/")), patron_global.rsplit('/').next().unwrap().to_string())
        } else {
            (self.destino.clone(), patron_global.clone())
        };
        if !self.cfg.dry_run {
            std::fs::create_dir_all(&carpeta)?;
        }
        let num = self.siguiente_secuencial(&carpeta, &patron_global, &ext, archivo);
        let stem_nuevo = self.nombre_de(&patron_archivo, archivo, num);
        let mut ruta_destino = carpeta.join(format!("{stem_nuevo}{ext_real}"));
        let dry = self.cfg.dry_run;
        let mut ya_copiado = ruta_destino.exists() && !dry && Self::identicos(archivo, &ruta_destino, true);
        if !ya_copiado && self.cfg.saltar_mismo_contenido && !dry {
            if let Some(igual) = self.buscar_mismo_contenido(archivo) {
                carpeta = igual.parent().unwrap().to_path_buf();
                ruta_destino = igual;
                ya_copiado = true;
            }
        }
        if ruta_destino.exists() && !dry && !ya_copiado && self.cfg.colision != "omitir" {
            if let Some(igual) = self.buscar_mismo_contenido(archivo) {
                carpeta = igual.parent().unwrap().to_path_buf();
                ruta_destino = igual;
                ya_copiado = true;
            }
        }
        if ruta_destino.exists() && !dry && !ya_copiado {
            if self.cfg.colision == "omitir" {
                self.log(&format!("⏭️ OMITIDO: {nombre}"), Nivel::Info);
                self.resumen.omitidos += 1;
                self.informe.push(crate::informe::EntradaInforme { timestamp: crate::informe::ahora(), accion: "OMITIDO".into(), origen: abs.to_string(), destino: ruta_destino.to_string_lossy().to_string(), bytes: 0, ok: true, detalle: "ya existe un fichero distinto".into() });
                self.registrar_checkpoint(abs.to_string());
                return Ok(());
            }
            let base_ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            ruta_destino = carpeta.join(format!("{stem_nuevo}_{base_ts}{ext_real}"));
            let mut n = 1;
            while ruta_destino.exists() {
                ruta_destino = carpeta.join(format!("{stem_nuevo}_{base_ts}_{n}{ext_real}"));
                n += 1;
            }
        }
        if !ya_copiado {
            self.copiar_con_seguridad(archivo, &ruta_destino)?;
            if !dry {
                let t = std::fs::metadata(archivo)?.len();
                self.anotar_en_indice(&ruta_destino, t);
            }
        }
        let tamano = std::fs::metadata(archivo)?.len();
        let mut copias_extra = vec![];
        if !dry {
            self.verificar_copia(archivo, &ruta_destino)?;
            if !ya_copiado {
                self.avanzar_secuencial(&carpeta, &patron_global, &ext, archivo);
            }
            if !self.destinos_extra.is_empty() {
                copias_extra = self.copiar_a_extras(archivo, &ruta_destino)?;
            }
        }
        let nombre_destino = ruta_destino.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if self.cfg.modo_mover && !dry {
            // Nunca borrar el origen sin comprobar que TODAS las copias son idénticas.
            let mut destinos = vec![ruta_destino.clone()];
            destinos.extend(copias_extra);
            if !destinos.iter().all(|d| d.exists() && Self::identicos(archivo, d, true)) {
                return Err(io::Error::new(io::ErrorKind::Other, "Verificación fallida: el origen NO se borra"));
            }
            std::fs::remove_file(archivo)?;
        }
        self.registrar_checkpoint(abs.to_string());
        let accion = if self.cfg.idioma == "en" {
            "MOVED"
        } else if self.cfg.modo_mover {
            "MOVIDO"
        } else {
            "COPIADO"
        };
        self.resumen.copiados += 1;
        self.informe.push(crate::informe::EntradaInforme { timestamp: crate::informe::ahora(), accion: if self.cfg.modo_mover { "MOVIDO" } else { "COPIADO" }.into(), origen: abs.to_string(), destino: ruta_destino.to_string_lossy().to_string(), bytes: tamano, ok: true, detalle: if ya_copiado { "ya estaba copiado".into() } else { String::new() } });
        let rel_destino = ruta_destino.strip_prefix(&self.destino).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| nombre_destino.to_string());
        self.log(&format!("✅ {accion}: {nombre} -> {rel_destino}"), Nivel::Ok);
        (self.on_progress)(tamano);
        Ok(())
    }
}

/// Varios orígenes hacia el mismo destino: un SyncEngine por origen, en orden, con
/// checkpoint propio (`ck`, `ck_1`, ...). Los fallos de un origen no detienen a los demás.
pub struct SyncEngineMulti {
    motores: Vec<SyncEngine>,
    pub activo: Arc<AtomicBool>,
}

impl SyncEngineMulti {
    pub fn new(cfg: AppConfig, checkpoint: PathBuf, mk_log: impl Fn() -> LogFn, mk_prog: impl Fn() -> ProgresoFn) -> Self {
        let mut origenes = vec![cfg.origen.clone()];
        origenes.extend(cfg.origenes_extra.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()));
        let activo = Arc::new(AtomicBool::new(false));
        let mut motores = vec![];
        for (i, o) in origenes.into_iter().enumerate() {
            let mut c = cfg.clone();
            c.origen = o;
            let ck = if i == 0 {
                checkpoint.clone()
            } else {
                let stem = checkpoint.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let ext = checkpoint.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                checkpoint.with_file_name(format!("{stem}_{i}{ext}"))
            };
            motores.push(SyncEngine::new(c, ck, mk_log(), mk_prog()));
        }
        Self { motores, activo }
    }

    pub fn iniciar(&mut self) -> Resumen {
        self.activo.store(true, Ordering::Relaxed);
        let mut total = Resumen::default();
        for m in self.motores.iter_mut() {
            if !self.activo.load(Ordering::Relaxed) {
                break;
            }
            if let Some(e) = m.validar_destinos() {
                m.log(&format!("❌ {e}"), Nivel::Error);
                total.errores += 1;
                continue;
            }
            let r = m.iniciar();
            total.copiados += r.copiados;
            total.omitidos += r.omitidos;
            total.errores += r.errores;
        }
        self.activo.store(false, Ordering::Relaxed);
        total
    }

    /// Entradas del informe de todos los orígenes, en orden.
    pub fn informe(&self) -> Vec<crate::informe::EntradaInforme> {
        self.motores.iter().flat_map(|m| m.informe.iter().cloned()).collect()
    }

    pub fn detener(&self) {
        self.activo.store(false, Ordering::Relaxed);
        for m in &self.motores {
            m.detener();
        }
    }
}
