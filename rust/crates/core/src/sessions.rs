//! Sesiones de copia: guardan carpetas de origen y destino y las opciones, e identifican el disco por su
//! ID de volumen para reencontrarlo si cambia la letra de unidad (Windows) o el punto de montaje.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskRef {
    pub path: String,
    #[serde(default)]
    pub volume_id: String,
    /// Nombre del disco cuando se guardó (para mostrarlo si luego no está conectado).
    #[serde(default)]
    pub label: String,
    /// GUID del volumen (Windows); desempata discos con la misma serie.
    #[serde(default)]
    pub volume_guid: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub last_used: String,
    #[serde(default)]
    pub origenes: Vec<DiskRef>,
    #[serde(default)]
    pub destinos: Vec<DiskRef>,
    /// Resto de argumentos del comando copiar (opciones, patrón...), tal cual.
    #[serde(default)]
    pub opciones: Vec<String>,
}

/// Carpeta de datos del programa: ORGANIZADOR_HOME, o ~/.organizador
pub fn carpeta_app() -> PathBuf {
    if let Ok(p) = std::env::var("ORGANIZADOR_HOME") { if !p.is_empty() { return PathBuf::from(p); } }
    let h = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into());
    PathBuf::from(h).join(".organizador")
}
pub fn fichero_por_defecto() -> PathBuf { carpeta_app().join("sesiones.json") }

#[cfg(windows)]
fn volumen_windows(path: &str) -> Option<String> {
    let raiz = Path::new(path).components().next()?.as_os_str().to_string_lossy().to_string();
    let out = std::process::Command::new("cmd").args(["/c", &format!("vol {raiz}")]).output().ok()?;
    let t = String::from_utf8_lossy(&out.stdout).to_string();
    for l in t.lines() {
        let m = l.to_lowercase();
        if m.contains("serie") || m.contains("serial") {
            return l.split_whitespace().last().map(|x| x.replace('-', "").to_uppercase());
        }
    }
    None
}

/// ID estable del volumen que contiene `path`. En Linux/macOS usa el UUID de /dev/disk/by-uuid si se encuentra;
/// si no, el identificador de dispositivo del sistema de ficheros.
pub fn id_volumen(path: &str) -> String {
    #[cfg(windows)]
    {
        if let Some((l, _)) = crate::volumenes::partir_ruta_windows(path) {
            let raiz = format!("{l}:\\");
            if let Some(v) = crate::volumenes::volumenes_conectados().into_iter().find(|v| v.raiz.eq_ignore_ascii_case(&raiz) && !v.serie.is_empty()) { return v.serie; }
        }
        if let Some(v) = volumen_windows(path) { return v; }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = std::fs::metadata(path) {
            let dev = m.dev();
            if let Ok(rd) = std::fs::read_dir("/dev/disk/by-uuid") {
                for e in rd.flatten() {
                    if let Ok(t) = std::fs::canonicalize(e.path()) {
                        if let Ok(mm) = std::fs::metadata(&t) { if mm.rdev() == dev { return e.file_name().to_string_lossy().to_string(); } }
                    }
                }
            }
            return format!("DEV_{dev:X}");
        }
    }
    "UNKNOWN".into()
}

impl DiskRef {
    pub fn desde_ruta(path: &str) -> Self {
        if !Path::new(path).exists() {
            return DiskRef { path: path.to_string(), ..Default::default() };
        }
        let mut r = DiskRef { path: path.to_string(), volume_id: id_volumen(path), ..Default::default() };
        if let Some((l, _)) = crate::volumenes::partir_ruta_windows(path) {
            let raiz = format!("{l}:\\");
            if let Some(v) = crate::volumenes::volumenes_conectados().into_iter().find(|v| v.raiz.eq_ignore_ascii_case(&raiz)) {
                r.volume_guid = v.guid;
                r.label = v.etiqueta;
            }
        }
        r
    }

    /// Estado del disco frente a los volúmenes conectados ahora (ver `volumenes::Resolucion`).
    pub fn estado(&self) -> crate::volumenes::Resolucion {
        self.estado_con(&crate::volumenes::volumenes_conectados())
    }
    pub fn estado_con(&self, vols: &[crate::volumenes::Volumen]) -> crate::volumenes::Resolucion {
        crate::volumenes::resolver(&self.path, &self.volume_id, &self.volume_guid, &self.label, vols)
    }

    /// Ruta a usar ahora. Solo para compatibilidad: si el disco falta o es ambiguo devuelve la guardada;
    /// quien vaya a escribir debe mirar `estado()` y pedir confirmación si la letra cambió.
    pub fn resolver(&self) -> String {
        match self.estado() {
            crate::volumenes::Resolucion::Misma(p) => p,
            crate::volumenes::Resolucion::Reasignada { ruta, .. } => ruta,
            _ => self.path.clone(),
        }
    }
}

pub struct GestorSesiones {
    pub ruta: PathBuf,
    sesiones: Vec<Session>,
}

impl GestorSesiones {
    /// Carga el fichero. Si no existe, vacío. Si está corrupto, vacío y el original se conserva como .corrupto.
    pub fn abrir(ruta: &Path) -> Self {
        let mut s = Vec::new();
        if let Ok(t) = std::fs::read_to_string(ruta) {
            match serde_json::from_str::<Vec<Session>>(&t) {
                Ok(v) => s = v,
                Err(_) => { let _ = std::fs::copy(ruta, ruta.with_extension("corrupto")); }
            }
        }
        Self { ruta: ruta.to_path_buf(), sesiones: s }
    }
    pub fn sesiones(&self) -> &[Session] { &self.sesiones }
    pub fn obtener(&self, nombre: &str) -> Option<&Session> { self.sesiones.iter().find(|s| s.name == nombre) }
    fn guardar(&self) -> std::io::Result<()> {
        if let Some(p) = self.ruta.parent() { std::fs::create_dir_all(p)?; }
        let tmp = self.ruta.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.sesiones).unwrap())?;
        std::fs::rename(&tmp, &self.ruta)
    }
    pub fn guardar_sesion(&mut self, mut s: Session) -> std::io::Result<()> {
        if s.created_at.is_empty() { s.created_at = crate::informe::ahora(); }
        self.sesiones.retain(|x| x.name != s.name);
        self.sesiones.insert(0, s);
        self.guardar()
    }
    pub fn marcar_usada(&mut self, nombre: &str) -> std::io::Result<()> {
        if let Some(s) = self.sesiones.iter_mut().find(|s| s.name == nombre) { s.last_used = crate::informe::ahora(); }
        self.guardar()
    }
    pub fn borrar(&mut self, nombre: &str) -> std::io::Result<bool> {
        let n = self.sesiones.len();
        self.sesiones.retain(|s| s.name != nombre);
        if self.sesiones.len() < n { self.guardar()?; Ok(true) } else { Ok(false) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ses(n: &str) -> Session { Session { name: n.into(), origenes: vec![DiskRef::desde_ruta("/tmp")], destinos: vec![DiskRef { path: "/x".into(), ..Default::default() }], opciones: vec!["--hash".into()], ..Default::default() } }
    #[test]
    fn guardar_cargar_borrar() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s/sesiones.json");
        let mut g = GestorSesiones::abrir(&f);
        g.guardar_sesion(ses("a")).unwrap(); g.guardar_sesion(ses("b")).unwrap(); g.guardar_sesion(ses("a")).unwrap();
        let g2 = GestorSesiones::abrir(&f);
        assert_eq!(g2.sesiones().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
        assert_eq!(g2.obtener("a").unwrap().opciones, vec!["--hash"]);
        let mut g3 = g2; assert!(g3.borrar("a").unwrap()); assert!(!g3.borrar("zz").unwrap());
        assert_eq!(GestorSesiones::abrir(&f).sesiones().len(), 1);
    }
    #[test]
    fn sesion_corrupta_no_rompe_y_se_conserva() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        std::fs::write(&f, "{no es json").unwrap();
        let g = GestorSesiones::abrir(&f);
        assert!(g.sesiones().is_empty());
        assert_eq!(std::fs::read_to_string(f.with_extension("corrupto")).unwrap(), "{no es json");
    }
    #[test]
    fn mismo_volumen_resuelve_la_ruta_guardada() {
        let d = tempfile::tempdir().unwrap();
        let r = DiskRef::desde_ruta(d.path().to_str().unwrap());
        assert!(!r.volume_id.is_empty());
        assert_eq!(r.resolver(), r.path);
        // ruta que ya no existe: se devuelve la guardada (el motor dará su error claro)
        assert_eq!(DiskRef { path: "/no/existe".into(), volume_id: "ZZZ".into(), ..Default::default() }.resolver(), "/no/existe");
    }
    #[test]
    fn campos_antiguos_sin_opciones_se_cargan() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        std::fs::write(&f, r#"[{"name":"v","origenes":[{"path":"/o"}]}]"#).unwrap();
        let g = GestorSesiones::abrir(&f);
        assert_eq!(g.sesiones().len(), 1);
        assert!(g.sesiones()[0].destinos.is_empty());
    }
}
