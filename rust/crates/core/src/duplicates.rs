//! Búsqueda de duplicados con criba configurable (equivale a duplicate_engine.py).
//! Orden: filtros -> criba por tamaño -> cabecera/cola 64 KB -> hash completo en
//! paralelo. `Modo::Completo` hashea todo (auditoría).
use crate::filters::MaskFilter;
use crate::hashing::{hash_parcial, sha256_fichero};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use walkdir::WalkDir;

const FOTOS: [&str; 8] = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".heic", ".tiff", ".webp"];
const VIDEOS: [&str; 8] = [".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v"];
const DOCS: [&str; 9] = [".pdf", ".docx", ".doc", ".xlsx", ".xls", ".pptx", ".txt", ".odt", ".csv"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Tamano,
    Completo,
}

#[derive(Debug, Clone)]
pub struct DuplicateOptions {
    pub incluir_fotos: bool,
    pub incluir_videos: bool,
    pub incluir_docs: bool,
    pub incluir_otros: bool,
    pub filtrar_por_nombre: bool,
    pub filtrar_por_tamano: bool,
    pub max_hilos: usize,
    pub exclusiones: Vec<String>,
    pub modo_criba: Modo,
    pub hash_parcial: bool,
    pub mascara_incluir: String,
    pub mascara_excluir: String,
    pub tamano_min_bytes: u64,
    pub incluir_vacios: bool,
}

impl Default for DuplicateOptions {
    fn default() -> Self {
        Self {
            incluir_fotos: true,
            incluir_videos: false,
            incluir_docs: false,
            incluir_otros: false,
            filtrar_por_nombre: false,
            filtrar_por_tamano: true,
            max_hilos: 4,
            exclusiones: vec![],
            modo_criba: Modo::Tamano,
            hash_parcial: true,
            mascara_incluir: String::new(),
            mascara_excluir: String::new(),
            tamano_min_bytes: 1,
            incluir_vacios: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileNode {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Default, Clone)]
pub struct Metricas {
    pub ficheros: usize,
    pub hasheados: usize,
    pub tiempo_ms: f64,
    /// Hashes completos que salieron de la caché sin leer el fichero.
    pub desde_cache: usize,
}

pub type Progreso<'a> = &'a (dyn Fn(&str) + Sync);

fn clasificar(ext: &str, o: &DuplicateOptions) -> bool {
    if FOTOS.contains(&ext) {
        o.incluir_fotos
    } else if VIDEOS.contains(&ext) {
        o.incluir_videos
    } else if DOCS.contains(&ext) {
        o.incluir_docs
    } else {
        o.incluir_otros
    }
}

fn extension(p: &Path) -> String {
    p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

/// Lista (ruta, tamaño) de lo que pasa los filtros.
pub fn indexar(rutas: &[String], o: &DuplicateOptions, cancel: &AtomicBool) -> Vec<FileNode> {
    let mask = MaskFilter::new(&o.mascara_incluir, &o.mascara_excluir);
    let excl: Vec<String> = o.exclusiones.iter().filter(|e| !e.is_empty()).map(|e| e.to_lowercase()).collect();
    let mut out = vec![];
    for base in rutas {
        if !Path::new(base).exists() {
            continue;
        }
        for entry in WalkDir::new(base).follow_links(false).into_iter().filter_map(|e| e.ok()) {
            if cancel.load(Ordering::Relaxed) {
                return vec![];
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let dir = p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default();
            if excl.iter().any(|e| dir.contains(e.as_str())) {
                continue;
            }
            if !clasificar(&extension(p), o) {
                continue;
            }
            let nombre = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !mask.acepta(&nombre) {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            let size = md.len();
            if size == 0 {
                if !o.incluir_vacios {
                    continue;
                }
            } else if size < o.tamano_min_bytes {
                continue;
            }
            out.push(FileNode { path: p.to_string_lossy().to_string(), size });
        }
    }
    out
}

/// Devuelve (grupos de duplicados, métricas). Cada grupo ordenado por ruta, y los
/// grupos ordenados por su primera ruta, para que el resultado sea determinista.
pub fn buscar_duplicados(
    rutas: &[String],
    o: &DuplicateOptions,
    cancel: &AtomicBool,
    log: Progreso,
) -> (Vec<Vec<FileNode>>, Metricas) {
    buscar_duplicados_con_cache(rutas, o, cancel, log, None)
}

/// Igual que `buscar_duplicados`, pero reutiliza (y rellena) una caché persistente de hashes.
/// Si se cancela, lo ya calculado se guarda para reanudar sin repetir trabajo.
pub fn buscar_duplicados_con_cache(
    rutas: &[String],
    o: &DuplicateOptions,
    cancel: &AtomicBool,
    log: Progreso,
    cache: Option<&crate::hash_cache::HashCache>,
) -> (Vec<Vec<FileNode>>, Metricas) {
    let t0 = Instant::now();
    let todos = indexar(rutas, o, cancel);
    let total_inicial = todos.len();
    if todos.is_empty() {
        log("No se detectaron archivos legibles respetando los filtros.");
        return (vec![], Metricas::default());
    }
    let mut candidatos = todos;
    if o.modo_criba == Modo::Tamano {
        let mut por_tam: HashMap<u64, Vec<FileNode>> = HashMap::new();
        for n in candidatos {
            por_tam.entry(n.size).or_default().push(n);
        }
        candidatos = por_tam.into_values().filter(|v| v.len() > 1).flatten().collect();
        log(&format!("Criba por tamaño: {} de {} ficheros comparten tamaño.", candidatos.len(), total_inicial));
        if o.hash_parcial && !candidatos.is_empty() {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
            let pares: Vec<(FileNode, Option<String>)> = pool.install(|| {
                candidatos
                    .into_par_iter()
                    .map(|n| {
                        let h = hash_parcial(Path::new(&n.path), n.size).ok();
                        (n, h)
                    })
                    .collect()
            });
            let mut g: HashMap<(u64, String), Vec<FileNode>> = HashMap::new();
            for (n, h) in pares {
                if let Some(h) = h {
                    g.entry((n.size, h)).or_default().push(n);
                }
            }
            candidatos = g.into_values().filter(|v| v.len() > 1).flatten().collect();
            log(&format!("Tras cabecera y cola: {} candidatos.", candidatos.len()));
        }
    } else {
        log(&format!("Modo completo: se calcula el hash de los {total_inicial} ficheros."));
    }

    let total = candidatos.len();
    let hechos = AtomicUsize::new(0);
    let de_cache = AtomicUsize::new(0);
    let mapa: Mutex<HashMap<String, Vec<FileNode>>> = Mutex::new(HashMap::new());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(o.max_hilos.max(1)).build().unwrap();
    pool.install(|| {
        candidatos.par_iter().for_each(|n| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let ruta = Path::new(&n.path);
            let previo = cache.and_then(|c| c.obtener(ruta));
            let calculado = match previo {
                Some(h) => {
                    de_cache.fetch_add(1, Ordering::Relaxed);
                    Some(h)
                }
                None => match sha256_fichero(ruta, Some(cancel)) {
                    Ok(Some(h)) => {
                        if let Some(c) = cache {
                            c.poner(ruta, &h);
                        }
                        Some(h)
                    }
                    _ => None,
                },
            };
            if let Some(d) = calculado {
                let mut llave = d;
                if o.filtrar_por_nombre {
                    let b = n.path.rsplit(|c| c == '/' || c == '\\').next().unwrap_or("");
                    llave.push_str(&format!("_N_{b}"));
                }
                if o.filtrar_por_tamano {
                    llave.push_str(&format!("_T_{}", n.size));
                }
                mapa.lock().unwrap().entry(llave).or_default().push(n.clone());
            }
            let h = hechos.fetch_add(1, Ordering::Relaxed) + 1;
            if h % 25 == 0 || h == total {
                log(&format!("Hash {h}/{total}"));
            }
        });
    });
    if let Some(c) = cache {
        let _ = c.guardar();
    }
    let mut grupos: Vec<Vec<FileNode>> = mapa
        .into_inner()
        .unwrap()
        .into_values()
        .filter(|v| v.len() > 1)
        .map(|mut v| {
            v.sort();
            v
        })
        .collect();
    grupos.sort_by(|a, b| a[0].cmp(&b[0]));
    (grupos, Metricas { ficheros: total_inicial, hasheados: total, tiempo_ms: t0.elapsed().as_secs_f64() * 1000.0, desde_cache: de_cache.load(Ordering::Relaxed) })
}
