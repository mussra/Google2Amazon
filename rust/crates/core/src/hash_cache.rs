//! Caché persistente de hashes completos (equivale a HashCache + checkpoint de duplicados de Python).
//! Clave: ruta absoluta. Una entrada solo vale si coinciden tamaño y mtime; si el fichero cambia,
//! se recalcula. Fichero JSON escrito de forma atómica (tmp + rename), así que un corte no lo corrompe.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Entrada {
    size: u64,
    mtime_ns: i128,
    hash: String,
}

pub struct HashCache {
    ruta: PathBuf,
    datos: Mutex<HashMap<String, Entrada>>,
    sucio: Mutex<usize>,
}

fn mtime_ns(p: &Path) -> Option<(u64, i128)> {
    let md = std::fs::metadata(p).ok()?;
    let t = md.modified().ok()?;
    let ns = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    Some((md.len(), ns))
}

impl HashCache {
    /// Carga la caché; si el fichero no existe o está corrupto, empieza vacía (nunca falla).
    pub fn abrir(ruta: &Path) -> Self {
        let datos = std::fs::read_to_string(ruta)
            .ok()
            .and_then(|s| serde_json::from_str::<HashMap<String, Entrada>>(&s).ok())
            .unwrap_or_default();
        Self { ruta: ruta.to_path_buf(), datos: Mutex::new(datos), sucio: Mutex::new(0) }
    }

    pub fn len(&self) -> usize { self.datos.lock().unwrap().len() }
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// Hash guardado si sigue siendo válido para el fichero actual.
    pub fn obtener(&self, p: &Path) -> Option<String> {
        let (size, m) = mtime_ns(p)?;
        let d = self.datos.lock().unwrap();
        d.get(&p.to_string_lossy().to_string()).filter(|e| e.size == size && e.mtime_ns == m).map(|e| e.hash.clone())
    }

    /// Guarda un hash calculado (con el tamaño y mtime actuales). Cada 50 nuevos escribe en disco.
    pub fn poner(&self, p: &Path, hash: &str) {
        let Some((size, m)) = mtime_ns(p) else { return };
        self.datos.lock().unwrap().insert(p.to_string_lossy().to_string(), Entrada { size, mtime_ns: m, hash: hash.to_string() });
        let mut s = self.sucio.lock().unwrap();
        *s += 1;
        if *s >= 50 {
            *s = 0;
            drop(s);
            let _ = self.guardar();
        }
    }

    pub fn guardar(&self) -> io::Result<()> {
        if let Some(dir) = self.ruta.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.ruta.with_extension("tmp");
        let json = serde_json::to_string(&*self.datos.lock().unwrap()).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &self.ruta)
    }
}
