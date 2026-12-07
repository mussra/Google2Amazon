//! Copia en espejo (equivale a mirror_engine.py). Deja cada destino igual que el origen.
//! Lo que sobra solo se elimina si `borrar_sobrantes` está activo (apagado por defecto) y,
//! por defecto, va a una cuarentena reversible dentro del destino. Se niega a borrar si el
//! origen está vacío o si hubo errores al copiar. Los ficheros excluidos por máscara ni se
//! copian ni se borran.
//! Papelera del sistema: pendiente de la fase 2 (hoy devuelve error, nunca borra).
use crate::filters::MaskFilter;
use crate::hashing::sha256_fichero;
use crate::sync::{copia_estandar, resolver_ruta, CopiadorFn, LogFn, Nivel};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

pub const CUARENTENA: &str = "_espejo_borrados";

#[derive(Debug, Clone, PartialEq)]
pub struct Accion {
    pub tipo: String, // copiar | actualizar | borrar
    pub destino_raiz: PathBuf,
    pub rel: String,
    pub tamano: u64,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub acciones: Vec<Accion>,
    pub iguales: usize,
    pub errores: Vec<String>,
}

impl Plan {
    pub fn cuenta(&self, tipo: &str) -> usize {
        self.acciones.iter().filter(|a| a.tipo == tipo).count()
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ResultadoEspejo {
    pub copiados: usize,
    pub actualizados: usize,
    pub borrados: usize,
    pub errores: usize,
    pub iguales: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModoBorrado {
    Cuarentena,
    Permanente,
    Papelera,
}

pub struct Opciones {
    pub comparar_contenido: bool, // false = tamaño+fecha
    pub borrar_sobrantes: bool,
    pub modo_borrado: ModoBorrado,
    pub verificar_hash: bool,
    pub mascara_incluir: String,
    pub mascara_excluir: String,
    pub permitir_origen_vacio: bool,
    pub tolerancia_mtime: f64,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            comparar_contenido: false,
            borrar_sobrantes: false,
            modo_borrado: ModoBorrado::Cuarentena,
            verificar_hash: true,
            mascara_incluir: String::new(),
            mascara_excluir: String::new(),
            permitir_origen_vacio: false,
            tolerancia_mtime: 2.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Meta {
    size: u64,
    mtime: f64,
}

pub struct MirrorEngine {
    pub origen: PathBuf,
    pub destinos: Vec<PathBuf>,
    on_log: LogFn,
    o: Opciones,
    mascara: MaskFilter,
    copiador: CopiadorFn,
    pub activo: Arc<AtomicBool>,
}

fn meta(p: &Path) -> io::Result<Meta> {
    let m = std::fs::metadata(p)?;
    let mt = m.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    Ok(Meta { size: m.len(), mtime: mt })
}

impl MirrorEngine {
    pub fn new(origen: &str, destinos: &[String], on_log: LogFn, o: Opciones) -> Self {
        let mascara = MaskFilter::new(&o.mascara_incluir, &o.mascara_excluir);
        Self {
            origen: resolver_ruta(Path::new(origen)),
            destinos: destinos.iter().filter(|d| !d.trim().is_empty()).map(|d| resolver_ruta(Path::new(d))).collect(),
            on_log,
            o,
            mascara,
            copiador: Box::new(copia_estandar),
            activo: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn con_copiador(mut self, c: CopiadorFn) -> Self {
        self.copiador = c;
        self
    }

    pub fn validar(&self) -> Option<String> {
        if !self.origen.is_dir() {
            return Some(format!("El origen no existe o no es una carpeta: {}", self.origen.display()));
        }
        if self.destinos.is_empty() {
            return Some("No hay carpeta destino.".into());
        }
        let mut vistos = std::collections::HashSet::new();
        if !self.destinos.iter().all(|d| vistos.insert(d.clone())) {
            return Some("Hay destinos repetidos.".into());
        }
        for d in &self.destinos {
            if *d == self.origen || d.starts_with(&self.origen) || self.origen.starts_with(d) {
                return Some(format!("El destino {} y el origen no pueden contenerse entre sí.", d.display()));
            }
            if d.parent().is_none() {
                return Some(format!("El destino {} es la raíz de una unidad: elige una carpeta.", d.display()));
            }
        }
        None
    }

    fn listar(&self, raiz: &Path, ignorar_cuarentena: bool) -> BTreeMap<String, Meta> {
        let mut out = BTreeMap::new();
        let it = WalkDir::new(raiz).into_iter().filter_entry(|e| {
            !(ignorar_cuarentena && e.file_type().is_dir() && e.depth() > 0 && e.file_name() == CUARENTENA)
        });
        for e in it.flatten() {
            if !e.file_type().is_file() {
                continue;
            }
            if !self.mascara.acepta(&e.file_name().to_string_lossy()) {
                continue;
            }
            if let (Ok(rel), Ok(m)) = (e.path().strip_prefix(raiz), meta(e.path())) {
                out.insert(rel.to_string_lossy().replace('\\', "/"), m);
            }
        }
        out
    }

    fn distinto(&self, rel: &str, so: Meta, sd: Meta, d: &Path) -> bool {
        if so.size != sd.size {
            return true;
        }
        if self.o.comparar_contenido {
            let a = sha256_fichero(&self.origen.join(rel), None).ok().flatten();
            let b = sha256_fichero(&d.join(rel), None).ok().flatten();
            return a != b || a.is_none();
        }
        (so.mtime - sd.mtime).abs() > self.o.tolerancia_mtime
    }

    pub fn planificar(&self) -> Plan {
        let mut plan = Plan::default();
        if let Some(e) = self.validar() {
            plan.errores.push(e);
            return plan;
        }
        let src = self.listar(&self.origen, false);
        if src.is_empty() && self.o.borrar_sobrantes && !self.o.permitir_origen_vacio {
            plan.errores.push(
                "El origen no tiene ficheros: no se planifica borrar nada del destino (protección contra vaciar el destino por error)."
                    .into(),
            );
            return plan;
        }
        for d in &self.destinos {
            let dst = if d.exists() { self.listar(d, true) } else { BTreeMap::new() };
            for (rel, so) in &src {
                match dst.get(rel) {
                    None => plan.acciones.push(Accion { tipo: "copiar".into(), destino_raiz: d.clone(), rel: rel.clone(), tamano: so.size }),
                    Some(sd) if self.distinto(rel, *so, *sd, d) => {
                        plan.acciones.push(Accion { tipo: "actualizar".into(), destino_raiz: d.clone(), rel: rel.clone(), tamano: so.size })
                    }
                    Some(_) => plan.iguales += 1,
                }
            }
            if self.o.borrar_sobrantes {
                for (rel, sd) in &dst {
                    if !src.contains_key(rel) {
                        plan.acciones.push(Accion { tipo: "borrar".into(), destino_raiz: d.clone(), rel: rel.clone(), tamano: sd.size });
                    }
                }
            }
        }
        plan
    }

    fn copiar(&self, rel: &str, raiz: &Path) -> io::Result<()> {
        let o = self.origen.join(rel);
        let d = raiz.join(rel);
        if let Some(p) = d.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut s = d.as_os_str().to_os_string();
        s.push(".part");
        let tmp = PathBuf::from(s);
        let r = (|| -> io::Result<()> {
            (self.copiador)(&o, &tmp)?;
            if std::fs::metadata(&o)?.len() != std::fs::metadata(&tmp)?.len() {
                return Err(io::Error::new(io::ErrorKind::Other, "tamaño distinto tras copiar"));
            }
            if self.o.verificar_hash && sha256_fichero(&o, None)? != sha256_fichero(&tmp, None)? {
                return Err(io::Error::new(io::ErrorKind::Other, "SHA-256 distinto tras copiar"));
            }
            std::fs::rename(&tmp, &d)
        })();
        if tmp.exists() {
            let _ = std::fs::remove_file(&tmp);
        }
        r
    }

    fn quitar(&self, rel: &str, raiz: &Path, sello: &str) -> io::Result<()> {
        let d = raiz.join(rel);
        match self.o.modo_borrado {
            ModoBorrado::Permanente => std::fs::remove_file(&d)?,
            ModoBorrado::Papelera => {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "papelera del sistema: pendiente de la fase 2"))
            }
            ModoBorrado::Cuarentena => {
                let q = raiz.join(CUARENTENA).join(sello).join(rel);
                if let Some(p) = q.parent() {
                    std::fs::create_dir_all(p)?;
                }
                if std::fs::rename(&d, &q).is_err() {
                    std::fs::copy(&d, &q)?;
                    std::fs::remove_file(&d)?;
                }
            }
        }
        // limpiar carpetas vacías (sin tocar la raíz)
        let mut p = d.parent().map(|x| x.to_path_buf());
        while let Some(dir) = p {
            if dir == raiz || !dir.exists() || std::fs::read_dir(&dir)?.next().is_some() {
                break;
            }
            std::fs::remove_dir(&dir)?;
            p = dir.parent().map(|x| x.to_path_buf());
        }
        Ok(())
    }

    pub fn ejecutar(&self, plan: Option<Plan>, dry_run: bool) -> ResultadoEspejo {
        let plan = plan.unwrap_or_else(|| self.planificar());
        let mut res = ResultadoEspejo { errores: plan.errores.len(), iguales: plan.iguales, ..Default::default() };
        for e in &plan.errores {
            (self.on_log)(&format!("❌ {e}"), Nivel::Error);
        }
        if !plan.errores.is_empty() {
            return res;
        }
        let sello = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
        self.activo.store(true, Ordering::Relaxed);
        let mut orden: Vec<&Accion> = plan.acciones.iter().collect();
        orden.sort_by_key(|a| a.tipo == "borrar"); // estable: primero copiar/actualizar
        for a in orden {
            if !self.activo.load(Ordering::Relaxed) {
                break;
            }
            if a.tipo == "borrar" && res.errores > 0 && !dry_run {
                (self.on_log)("⏭️ Se omiten los borrados: hubo errores al copiar (no se elimina nada del destino hasta que el espejo se complete sin fallos).", Nivel::Error);
                break;
            }
            if dry_run {
                (self.on_log)(&format!("[simulación] {}: {} -> {}", a.tipo, a.rel, a.destino_raiz.display()), Nivel::Info);
                continue;
            }
            let r = if a.tipo == "borrar" { self.quitar(&a.rel, &a.destino_raiz, &sello) } else { self.copiar(&a.rel, &a.destino_raiz) };
            match r {
                Ok(()) => {
                    match a.tipo.as_str() {
                        "borrar" => res.borrados += 1,
                        "copiar" => res.copiados += 1,
                        _ => res.actualizados += 1,
                    }
                    (self.on_log)(&format!("✅ {}: {} -> {}", a.tipo, a.rel, a.destino_raiz.display()), Nivel::Ok);
                }
                Err(e) => {
                    res.errores += 1;
                    (self.on_log)(&format!("❌ {} {}: {e}", a.tipo, a.rel), Nivel::Error);
                }
            }
        }
        self.activo.store(false, Ordering::Relaxed);
        res
    }

    pub fn detener(&self) {
        self.activo.store(false, Ordering::Relaxed);
    }
}
