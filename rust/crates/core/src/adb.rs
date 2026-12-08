//! Origen Android por ADB (USB o WiFi): listado en una llamada, descarga verificada por tamaño y SHA-256,
//! reanudación con checkpoint atómico por lotes. Nada se borra del móvil salvo `borrar_tras_verificar`
//! (apagado por defecto) y solo tras verificar que la copia local es idéntica.
//! El ejecutor de `adb` es inyectable (`Runner`) para probar sin móvil.
use crate::hashing::sha256_fichero;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const RAIZ_DEFECTO: &str = "/sdcard";
/// (código de salida, stdout, stderr)
pub type Salida = (i32, String, String);
pub type Runner = Arc<dyn Fn(&[String]) -> io::Result<Salida> + Send + Sync>;
pub type LogAdb = Arc<dyn Fn(&str, bool) + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub struct Dispositivo { pub serie: String, pub estado: String, pub modelo: String }
impl Dispositivo { pub fn listo(&self) -> bool { self.estado == "device" } }

#[derive(Debug, Clone, PartialEq)]
pub struct Remoto { pub ruta: String, pub tam: u64, pub mtime: i64 }

pub fn ruta_excluida(r: &str) -> bool {
    if r.starts_with("/sdcard/Android/data") || r.starts_with("/sdcard/Android/obb") { return true; }
    if r.split('/').any(|p| matches!(p, ".thumbnails" | ".trash" | ".Trash")) { return true; }
    let n = r.rsplit('/').next().unwrap_or("");
    n.starts_with(".trashed-") || n.starts_with(".pending-")
}

pub fn parsear_dispositivos(s: &str) -> Vec<Dispositivo> {
    s.lines().skip(1).filter(|l| !l.starts_with('*')).filter_map(|l| {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() < 2 { return None; }
        let modelo = p[2..].iter().find_map(|x| x.strip_prefix("model:")).unwrap_or("").replace('_', " ");
        Some(Dispositivo { serie: p[0].into(), estado: p[1].into(), modelo })
    }).collect()
}

/// Líneas `tamaño|mtime|ruta` (de `stat -c '%s|%Y|%n'`).
pub fn parsear_stat(s: &str) -> Vec<Remoto> {
    s.lines().filter_map(|l| {
        let mut p = l.trim_end_matches('\r').splitn(3, '|');
        let (t, m, r) = (p.next()?, p.next()?, p.next()?);
        Some(Remoto { ruta: r.into(), tam: t.parse().ok()?, mtime: m.parse().ok()? })
    }).collect()
}

fn q(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

#[derive(Clone)]
pub struct Adb { pub runner: Runner }

pub fn buscar_adb() -> Option<String> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(e) = std::env::var("ADB_PATH") { c.push(PathBuf::from(e)); }
    if let Ok(p) = std::env::current_exe() { if let Some(d) = p.parent() { c.push(d.join("platform-tools").join(exe)); c.push(d.join(exe)); } }
    if let Some(p) = std::env::var_os("PATH") { for d in std::env::split_paths(&p) { c.push(d.join(exe)); } }
    c.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

impl Adb {
    /// Ejecutor real: lanza el binario `adb` indicado.
    pub fn real(adb: String) -> Self {
        Self { runner: Arc::new(move |args| {
            let mut c = std::process::Command::new(&adb);
            c.args(args);
            #[cfg(windows)] { use std::os::windows::process::CommandExt; c.creation_flags(0x08000000); }
            let o = c.output()?;
            Ok((o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into()))
        }) }
    }
    fn run(&self, serie: Option<&str>, args: &[&str], check: bool) -> Result<Salida, String> {
        let mut v: Vec<String> = vec![];
        if let Some(s) = serie { v.push("-s".into()); v.push(s.into()); }
        v.extend(args.iter().map(|x| x.to_string()));
        let r = (self.runner)(&v).map_err(|e| format!("No se pudo ejecutar adb: {e}"))?;
        if check && r.0 != 0 { return Err(if !r.2.trim().is_empty() { r.2.trim().into() } else if !r.1.trim().is_empty() { r.1.trim().into() } else { format!("adb falló (código {})", r.0) }); }
        Ok(r)
    }
    pub fn dispositivos(&self) -> Result<Vec<Dispositivo>, String> { Ok(parsear_dispositivos(&self.run(None, &["devices", "-l"], true)?.1)) }
    pub fn emparejar(&self, hostport: &str, codigo: &str) -> Result<String, String> { let r = self.run(None, &["pair", hostport, codigo], true)?; Ok(if r.1.trim().is_empty() { r.2 } else { r.1 }.trim().into()) }
    pub fn conectar(&self, hostport: &str) -> Result<String, String> {
        let r = self.run(None, &["connect", hostport], true)?;
        let t = if r.1.trim().is_empty() { r.2 } else { r.1 }.trim().to_string();
        let l = t.to_lowercase();
        if !l.contains("connected") || l.contains("cannot") || l.contains("failed") { return Err(if t.is_empty() { "No se pudo conectar por WiFi".into() } else { t }); }
        Ok(t)
    }
    pub fn listar(&self, serie: &str, raices: &[String]) -> Result<Vec<Remoto>, String> {
        let mut v: BTreeMap<String, Remoto> = BTreeMap::new();
        for r in raices {
            let r = r.trim().trim_end_matches('/'); let r = if r.is_empty() { RAIZ_DEFECTO } else { r };
            let cmd = format!("find {} -type f -exec stat -c '%s|%Y|%n' {{}} +", q(r));
            // código != 0 es normal con carpetas sin permiso: se aprovecha lo listado
            let o = self.run(Some(serie), &["shell", &cmd], false)?;
            for f in parsear_stat(&o.1) { if !ruta_excluida(&f.ruta) { v.insert(f.ruta.clone(), f); } }
        }
        Ok(v.into_values().collect())
    }
    pub fn sha256_remoto(&self, serie: &str, ruta: &str) -> Result<String, String> {
        let o = self.run(Some(serie), &["shell", &format!("sha256sum {}", q(ruta))], true)?;
        let h: String = o.1.trim().chars().take(64).collect();
        if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) { Ok(h.to_lowercase()) } else { Err(format!("sha256sum no disponible o falló en el móvil para {ruta}")) }
    }
    pub fn descargar(&self, serie: &str, remoto: &str, local: &Path) -> Result<(), String> { self.run(Some(serie), &["pull", "-a", remoto, &local.to_string_lossy()], true).map(|_| ()) }
    pub fn enviar(&self, serie: &str, local: &Path, remoto: &str) -> Result<(), String> { self.run(Some(serie), &["push", "-a", &local.to_string_lossy(), remoto], true).map(|_| ()) }
    pub fn crear_dir_remoto(&self, serie: &str, d: &str) -> Result<(), String> { self.run(Some(serie), &["shell", &format!("mkdir -p {}", q(d))], true).map(|_| ()) }
    pub fn mover_remoto(&self, serie: &str, a: &str, b: &str) -> Result<(), String> { self.run(Some(serie), &["shell", &format!("mv {} {}", q(a), q(b))], true).map(|_| ()) }
    pub fn borrar_remoto(&self, serie: &str, ruta: &str) -> Result<(), String> { self.run(Some(serie), &["shell", &format!("rm -f {}", q(ruta))], true).map(|_| ()) }
}

/// Carpeta de volcado HERMANA del destino (misma unidad, fuera de él). Error si el destino es una raíz.
pub fn staging_para(destino: &Path) -> Result<PathBuf, String> {
    let d = std::fs::canonicalize(destino).unwrap_or_else(|_| destino.to_path_buf());
    let (Some(padre), Some(n)) = (d.parent(), d.file_name()) else { return Err("El destino es la raíz de una unidad: elige una carpeta".into()) };
    Ok(padre.join(format!("{}_android_staging", n.to_string_lossy())))
}
/// Subcarpeta propia por móvil, para que dos móviles no se pisen.
pub fn carpeta_movil(base: &Path, serie: &str) -> PathBuf {
    let l: String = serie.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    base.join(if l.is_empty() { "movil".into() } else { l })
}

#[derive(Clone)]
pub struct OpcionesAdb {
    pub raices: Vec<String>,
    pub hilos: usize,
    pub verificar_hash: bool,
    /// OFF por defecto. Si se activa, fuerza también la verificación SHA-256.
    pub borrar_tras_verificar: bool,
    pub reintentos: u32,
    pub espera_ms: u64,
    pub checkpoint: Option<PathBuf>,
    pub lote_checkpoint: usize,
}
impl Default for OpcionesAdb {
    fn default() -> Self { Self { raices: vec![RAIZ_DEFECTO.into()], hilos: 3, verificar_hash: true, borrar_tras_verificar: false, reintentos: 3, espera_ms: 2000, checkpoint: None, lote_checkpoint: 25 } }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ResumenAdb { pub copiados: usize, pub saltados: usize, pub errores: usize, pub borrados: usize, pub bytes: u64, pub parado_por_fallos: bool, pub cancelado: bool }

#[derive(Serialize, Deserialize, Default)]
struct Checkpoint { serie: String, staging: String, hechos: Vec<String> }

fn clave(r: &Remoto) -> String { format!("{}|{}|{}", r.ruta, r.tam, r.mtime) }

/// Destino local conservando la estructura (sin `/sdcard` ni `..`).
pub fn destino_local(staging: &Path, ruta: &str) -> PathBuf {
    let mut p: Vec<&str> = ruta.split('/').filter(|x| !x.is_empty() && *x != "." && *x != "..").collect();
    if p.first() == Some(&"sdcard") { p.remove(0); }
    p.iter().fold(staging.to_path_buf(), |a, x| a.join(x))
}

fn guardar_checkpoint(path: &Path, c: &Checkpoint) {
    let tmp = path.with_extension("tmp");
    if let Ok(s) = serde_json::to_string(c) { if std::fs::write(&tmp, s).is_ok() { let _ = std::fs::rename(&tmp, path); } }
}

fn copiar_uno(adb: &Adb, serie: &str, r: &Remoto, staging: &Path, o: &OpcionesAdb, cancel: &AtomicBool) -> Result<(), String> {
    let local = destino_local(staging, &r.ruta);
    if let Some(d) = local.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    let mut tmp = local.clone().into_os_string(); tmp.push(".part"); let tmp = PathBuf::from(tmp);
    let mut ultimo = String::new();
    for intento in 1..=o.reintentos.max(1) {
        if cancel.load(Ordering::Relaxed) { return Err("Cancelado".into()); }
        let _ = std::fs::remove_file(&tmp);
        let res = (|| -> Result<(), String> {
            adb.descargar(serie, &r.ruta, &tmp)?;
            let t = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len();
            if t != r.tam { return Err(format!("Tamaño distinto tras copiar ({t} != {})", r.tam)); }
            if o.verificar_hash || o.borrar_tras_verificar {
                let l = sha256_fichero(&tmp, None).map_err(|e| e.to_string())?.unwrap_or_default();
                if adb.sha256_remoto(serie, &r.ruta)? != l { return Err("El SHA-256 no coincide".into()); }
            }
            std::fs::rename(&tmp, &local).map_err(|e| e.to_string())?;
            let _ = filetime::set_file_mtime(&local, filetime::FileTime::from_unix_time(r.mtime, 0));
            Ok(())
        })();
        match res {
            Ok(()) => return Ok(()),
            Err(e) => { ultimo = e; let _ = std::fs::remove_file(&tmp); if intento < o.reintentos { std::thread::sleep(std::time::Duration::from_millis(o.espera_ms * intento as u64)); } }
        }
    }
    Err(ultimo)
}

/// Vuelca los ficheros del móvil a `staging` (carpeta propia del móvil). Reanuda con el checkpoint.
pub fn importar(adb: &Adb, serie: &str, staging: &Path, o: &OpcionesAdb, cancel: &AtomicBool, log: &LogAdb) -> Result<ResumenAdb, String> {
    let mut hechos: HashSet<String> = HashSet::new();
    let sstr = staging.to_string_lossy().to_string();
    if let Some(p) = &o.checkpoint {
        if let Ok(t) = std::fs::read_to_string(p) {
            if let Ok(c) = serde_json::from_str::<Checkpoint>(&t) { if c.serie == serie && c.staging == sstr { hechos = c.hechos.into_iter().collect(); } }
        }
    }
    log("📱 Listando ficheros del móvil...", false);
    let todos = adb.listar(serie, &o.raices)?;
    let pend: Vec<Remoto> = todos.iter().filter(|f| !hechos.contains(&clave(f))).cloned().collect();
    let mut res = ResumenAdb { saltados: todos.len() - pend.len(), ..Default::default() };
    log(&format!("📱 {} ficheros en el móvil; {} por copiar ({} ya copiados antes).", todos.len(), pend.len(), res.saltados), false);
    std::fs::create_dir_all(staging).map_err(|e| e.to_string())?;
    let estado = Mutex::new((hechos, 0usize, res.clone()));
    let seguidos = AtomicUsize::new(0);
    let parar = AtomicBool::new(false);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(o.hilos.clamp(1, 8)).build().map_err(|e| e.to_string())?;
    pool.install(|| pend.par_iter().for_each(|r| {
        if cancel.load(Ordering::Relaxed) || parar.load(Ordering::Relaxed) { return; }
        match copiar_uno(adb, serie, r, staging, o, cancel) {
            Ok(()) => {
                seguidos.store(0, Ordering::Relaxed);
                let mut borrado = false;
                if o.borrar_tras_verificar {
                    match adb.borrar_remoto(serie, &r.ruta) { Ok(()) => borrado = true, Err(e) => log(&format!("⚠️ copiado pero no se pudo borrar del móvil {}: {e}", r.ruta), true) }
                }
                let mut g = estado.lock().unwrap();
                g.0.insert(clave(r)); g.1 += 1; g.2.copiados += 1; g.2.bytes += r.tam; if borrado { g.2.borrados += 1; }
                if let Some(p) = &o.checkpoint { if g.1 >= o.lote_checkpoint.max(1) { g.1 = 0; guardar_checkpoint(p, &Checkpoint { serie: serie.into(), staging: sstr.clone(), hechos: g.0.iter().cloned().collect() }); } }
                drop(g);
                log(&format!("✅ {}", r.ruta.rsplit('/').next().unwrap_or("")), false);
            }
            Err(e) if e == "Cancelado" => {}
            Err(e) => {
                estado.lock().unwrap().2.errores += 1;
                log(&format!("❌ {}: {e}", r.ruta), true);
                if seguidos.fetch_add(1, Ordering::Relaxed) + 1 >= 10 { parar.store(true, Ordering::Relaxed); log("⛔ 10 fallos seguidos: ¿móvil desconectado? Se para. Vuelve a lanzar para reanudar.", true); }
            }
        }
    }));
    let (hechos, _, mut r2) = estado.into_inner().unwrap();
    if let Some(p) = &o.checkpoint { guardar_checkpoint(p, &Checkpoint { serie: serie.into(), staging: sstr, hechos: hechos.into_iter().collect() }); }
    r2.saltados = res.saltados; r2.parado_por_fallos = parar.load(Ordering::Relaxed); r2.cancelado = cancel.load(Ordering::Relaxed);
    res = r2;
    Ok(res)
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ResumenEnvio { pub enviados: usize, pub iguales: usize, pub conflictos: usize, pub errores: usize, pub bytes: u64 }

/// Envía una carpeta del PC al móvil (`remoto` = carpeta del móvil). NUNCA pisa ni borra nada del móvil:
/// ausente se envía; idéntico (tamaño y SHA-256) se salta; distinto se envía como `nombre_CONFLICTO_<hash8>.ext`
/// (repetir no vuelve a enviarlo). Cada envío va a `.part`, se verifica por tamaño y SHA-256 y se renombra.
pub fn exportar(adb: &Adb, serie: &str, local: &Path, remoto: &str, o: &OpcionesAdb, cancel: &AtomicBool, log: &LogAdb) -> Result<ResumenEnvio, String> {
    let remoto = remoto.trim_end_matches('/');
    if remoto.is_empty() { return Err("Indica una carpeta del móvil (p. ej. /sdcard/Backup)".into()); }
    let existentes: BTreeMap<String, Remoto> = adb.listar(serie, &[remoto.to_string()])?.into_iter().map(|r| (r.ruta.clone(), r)).collect();
    let mut res = ResumenEnvio::default();
    let mut ficheros: Vec<(PathBuf, String)> = walkdir::WalkDir::new(local).into_iter().flatten().filter(|e| e.file_type().is_file())
        .filter_map(|e| { let rel = e.path().strip_prefix(local).ok()?.to_string_lossy().replace('\\', "/"); Some((e.path().to_path_buf(), rel)) }).collect();
    ficheros.sort_by(|a, b| a.1.cmp(&b.1));
    for (abs, rel) in ficheros {
        if cancel.load(Ordering::Relaxed) { break; }
        let tam = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);
        let h = match sha256_fichero(&abs, None) { Ok(Some(h)) => h, _ => { res.errores += 1; log(&format!("❌ no se pudo leer {rel}"), true); continue } };
        let mut destino = format!("{remoto}/{rel}");
        let mut conflicto = false;
        if let Some(ex) = existentes.get(&destino) {
            let igual = ex.tam == tam && adb.sha256_remoto(serie, &destino).map(|x| x == h).unwrap_or(false);
            if igual { res.iguales += 1; continue; }
            let (stem, ext) = match rel.rfind('.') { Some(i) if i > rel.rfind('/').map_or(0, |x| x + 1) => (&rel[..i], &rel[i..]), _ => (rel.as_str(), "") };
            destino = format!("{remoto}/{stem}_CONFLICTO_{}{ext}", &h[..8]);
            conflicto = true;
            if let Some(ex2) = existentes.get(&destino) { if ex2.tam == tam { res.iguales += 1; continue; } }
        }
        let parcial = format!("{destino}.part");
        let dir = destino.rsplit_once('/').map(|x| x.0).unwrap_or(remoto).to_string();
        let mut ok = false; let mut ultimo = String::new();
        for intento in 1..=o.reintentos.max(1) {
            let r = (|| -> Result<(), String> {
                adb.crear_dir_remoto(serie, &dir)?;
                adb.enviar(serie, &abs, &parcial)?;
                if adb.sha256_remoto(serie, &parcial)? != h { let _ = adb.borrar_remoto(serie, &parcial); return Err("El SHA-256 no coincide tras enviar".into()); }
                adb.mover_remoto(serie, &parcial, &destino)
            })();
            match r { Ok(()) => { ok = true; break } Err(e) => { ultimo = e; let _ = adb.borrar_remoto(serie, &parcial); if intento < o.reintentos { std::thread::sleep(std::time::Duration::from_millis(o.espera_ms * intento as u64)); } } }
        }
        if ok { res.enviados += 1; res.bytes += tam; if conflicto { res.conflictos += 1; } log(&format!("✅ {rel}{}", if conflicto { " (conflicto: versión nueva conservada aparte)" } else { "" }), false); }
        else { res.errores += 1; log(&format!("❌ {rel}: {ultimo}"), true); }
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Móvil simulado: las rutas /sdcard/... viven en `raiz`.
    fn movil(raiz: PathBuf, fallos_pull: Arc<AtomicUsize>, corromper: bool) -> Adb {
        let rd = move |r: &str| raiz.join(r.trim_start_matches('/'));
        Adb { runner: Arc::new(move |a: &[String]| {
            let a: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
            let a: Vec<&str> = if a.first() == Some(&"-s") { a[2..].to_vec() } else { a };
            match a[0] {
                "devices" => Ok((0, "List of devices attached\nABC123\tdevice usb:1 product:x model:Pixel_7 device:y\nXYZ\tunauthorized\n".into(), "".into())),
                "pull" => {
                    if fallos_pull.load(Ordering::SeqCst) > 0 { fallos_pull.fetch_sub(1, Ordering::SeqCst); return Ok((1, "".into(), "device offline".into())); }
                    let mut d = fs::read(rd(a[2]))?; if corromper { d.push(0); }
                    fs::write(a[3], d)?; Ok((0, "".into(), "".into()))
                }
                "push" => { let dst = rd(a[3]); if let Some(p) = dst.parent() { if !p.exists() { return Ok((1, "".into(), "no dir".into())); } } let mut d = fs::read(a[2])?; if corromper { d.push(1); } fs::write(dst, d)?; Ok((0, "".into(), "".into())) }
                "shell" => {
                    let c = a[1];
                    if let Some(r) = c.strip_prefix("mkdir -p '") { fs::create_dir_all(rd(r.trim_end_matches('\''))).unwrap(); return Ok((0, "".into(), "".into())); }
                    if let Some(r) = c.strip_prefix("mv '") { let p: Vec<&str> = r.trim_end_matches('\'').split("' '").collect(); fs::rename(rd(p[0]), rd(p[1])).unwrap(); return Ok((0, "".into(), "".into())); }
                    if let Some(r) = c.strip_prefix("find '") {
                        let root = r.split('\'').next().unwrap();
                        let mut s = String::new();
                        for e in walkdir::WalkDir::new(rd(root)).into_iter().flatten().filter(|e| e.file_type().is_file()) {
                            let rel = e.path().strip_prefix(rd("/")).unwrap().to_string_lossy().replace('\\', "/");
                            let m = filetime::FileTime::from_last_modification_time(&e.metadata().unwrap()).unix_seconds();
                            s.push_str(&format!("{}|{}|/{}\n", e.metadata().unwrap().len(), m, rel));
                        }
                        Ok((1, s, "find: permiso denegado".into()))
                    } else if let Some(r) = c.strip_prefix("sha256sum '") {
                        let p = r.trim_end_matches('\''); let h = sha256_fichero(&rd(p), None)?.unwrap();
                        Ok((0, format!("{h}  {p}\n"), "".into()))
                    } else if let Some(r) = c.strip_prefix("rm -f '") { let _ = fs::remove_file(rd(r.trim_end_matches('\''))); Ok((0, "".into(), "".into())) }
                    else { Ok((127, "".into(), "no".into())) }
                }
                _ => Ok((1, "".into(), "?".into())),
            }
        }) }
    }
    fn log() -> LogAdb { Arc::new(|_, _| {}) }
    fn preparar() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap(); let r = d.path().join("phone");
        for (p, c) in [("sdcard/DCIM/a.jpg", "AAA"), ("sdcard/DCIM/b.jpg", "BBBB"), ("sdcard/Android/data/x/y.bin", "no"), ("sdcard/.trashed-1-z.jpg", "t"), ("sdcard/Music/c.mp3", "CC")] {
            let f = r.join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, c).unwrap();
        }
        (d, r)
    }
    fn op() -> OpcionesAdb { OpcionesAdb { espera_ms: 1, hilos: 2, ..Default::default() } }

    #[test]
    fn parseos_y_exclusiones() {
        let d = parsear_dispositivos("List of devices attached\nABC\tdevice usb:1 model:Pixel_7 x:y\n* daemon\nZ\toffline\n");
        assert_eq!(d.len(), 2); assert!(d[0].listo()); assert_eq!(d[0].modelo, "Pixel 7"); assert!(!d[1].listo());
        let s = parsear_stat("10|100|/sdcard/a b|c.jpg\nbasura\nx|1|/n\n");
        assert_eq!(s, vec![Remoto { ruta: "/sdcard/a b|c.jpg".into(), tam: 10, mtime: 100 }]);
        assert!(ruta_excluida("/sdcard/Android/data/x") && ruta_excluida("/sdcard/DCIM/.thumbnails/1") && ruta_excluida("/sdcard/.pending-1-a.jpg") && !ruta_excluida("/sdcard/DCIM/a.jpg"));
        assert_eq!(destino_local(Path::new("/s"), "/sdcard/../DCIM/a.jpg"), Path::new("/s/DCIM/a.jpg"));
        assert_eq!(carpeta_movil(Path::new("/s"), "192.168.1.5:5555"), Path::new("/s/192.168.1.5_5555"));
    }
    #[test]
    fn importa_verifica_conserva_fecha_y_no_borra() {
        let (d, r) = preparar(); let st = d.path().join("st");
        let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), false);
        assert_eq!(adb.dispositivos().unwrap().len(), 2);
        let res = importar(&adb, "ABC123", &st, &op(), &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((res.copiados, res.errores, res.borrados), (3, 0, 0));
        assert_eq!(fs::read_to_string(st.join("DCIM/b.jpg")).unwrap(), "BBBB");
        assert!(!st.join("Android").exists() && r.join("sdcard/DCIM/a.jpg").exists());
        assert!(!fs::read_dir(st.join("DCIM")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".part")));
    }
    #[test]
    fn reanuda_con_checkpoint_y_no_recopia() {
        let (d, r) = preparar(); let st = d.path().join("st"); let ck = d.path().join("ck.json");
        let adb = movil(r, Arc::new(AtomicUsize::new(0)), false);
        let o = OpcionesAdb { checkpoint: Some(ck.clone()), lote_checkpoint: 1, ..op() };
        assert_eq!(importar(&adb, "S", &st, &o, &AtomicBool::new(false), &log()).unwrap().copiados, 3);
        let r2 = importar(&adb, "S", &st, &o, &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((r2.copiados, r2.saltados), (0, 3));
        assert!(!ck.with_extension("tmp").exists());
        // otro móvil: no reutiliza el checkpoint
        assert_eq!(importar(&adb, "OTRO", &st, &o, &AtomicBool::new(false), &log()).unwrap().saltados, 0);
    }
    #[test]
    fn reintenta_fallos_transitorios() {
        let (d, r) = preparar(); let st = d.path().join("st");
        let adb = movil(r, Arc::new(AtomicUsize::new(2)), false);
        let res = importar(&adb, "S", &st, &OpcionesAdb { hilos: 1, ..op() }, &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((res.copiados, res.errores), (3, 0));
    }
    #[test]
    fn copia_corrupta_se_detecta_no_se_deja_y_no_se_borra() {
        let (d, r) = preparar(); let st = d.path().join("st");
        let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), true);
        let o = OpcionesAdb { borrar_tras_verificar: true, reintentos: 2, ..op() };
        let res = importar(&adb, "S", &st, &o, &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((res.copiados, res.errores, res.borrados), (0, 3, 0));
        assert!(r.join("sdcard/DCIM/a.jpg").exists(), "no se borra nada del móvil sin copia verificada");
        assert!(!st.join("DCIM/a.jpg").exists());
    }
    #[test]
    fn borrar_tras_verificar_solo_si_se_pide_y_tras_verificar() {
        let (d, r) = preparar(); let st = d.path().join("st");
        let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), false);
        let res = importar(&adb, "S", &st, &OpcionesAdb { borrar_tras_verificar: true, ..op() }, &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((res.copiados, res.borrados), (3, 3));
        assert!(!r.join("sdcard/DCIM/a.jpg").exists() && st.join("DCIM/a.jpg").exists());
        assert!(r.join("sdcard/Android/data/x/y.bin").exists(), "lo excluido no se toca");
    }
    #[test]
    fn cancelar_y_staging_hermano() {
        let (d, r) = preparar(); let st = d.path().join("st");
        let adb = movil(r, Arc::new(AtomicUsize::new(0)), false);
        let res = importar(&adb, "S", &st, &op(), &AtomicBool::new(true), &log()).unwrap();
        assert!(res.cancelado && res.copiados == 0);
        let dest = d.path().join("Fotos"); fs::create_dir_all(&dest).unwrap();
        assert!(staging_para(&dest).unwrap().ends_with("Fotos_android_staging"));
        assert!(staging_para(Path::new("/")).is_err());
    }
    #[test]
    fn diez_fallos_seguidos_paran() {
        let d = tempfile::tempdir().unwrap(); let r = d.path().join("phone");
        for i in 0..30 { let f = r.join(format!("sdcard/f{i}.bin")); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, "x").unwrap(); }
        let adb = movil(r, Arc::new(AtomicUsize::new(10_000)), false);
        let res = importar(&adb, "S", &d.path().join("st"), &OpcionesAdb { hilos: 1, reintentos: 1, ..op() }, &AtomicBool::new(false), &log()).unwrap();
        assert!(res.parado_por_fallos && res.errores == 10, "{res:?}");
    }

    fn local_con(d: &Path, fs_: &[(&str, &str)]) -> PathBuf {
        let l = d.join("L"); for (p, c) in fs_ { let f = l.join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, c).unwrap(); } l
    }
    #[test]
    fn exportar_nuevo_igual_conflicto_e_idempotente() {
        let d = tempfile::tempdir().unwrap(); let r = d.path().join("phone");
        fs::create_dir_all(r.join("sdcard/Backup")).unwrap();
        fs::write(r.join("sdcard/Backup/a.jpg"), "VIEJO").unwrap();
        fs::write(r.join("sdcard/Backup/igual.txt"), "I").unwrap();
        fs::write(r.join("sdcard/Backup/solo_movil.jpg"), "S").unwrap();
        let l = local_con(d.path(), &[("a.jpg", "NUEVO"), ("igual.txt", "I"), ("sub/n.txt", "N")]);
        let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), false);
        let x = exportar(&adb, "M", &l, "/sdcard/Backup", &op(), &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((x.enviados, x.iguales, x.conflictos, x.errores), (2, 1, 1, 0));
        assert_eq!(fs::read_to_string(r.join("sdcard/Backup/a.jpg")).unwrap(), "VIEJO", "no se pisa");
        assert_eq!(fs::read_to_string(r.join("sdcard/Backup/sub/n.txt")).unwrap(), "N");
        assert!(r.join("sdcard/Backup/solo_movil.jpg").exists());
        let n = fs::read_dir(r.join("sdcard/Backup")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("a_CONFLICTO_")).count();
        assert_eq!(n, 1);
        let y = exportar(&adb, "M", &l, "/sdcard/Backup", &op(), &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((y.enviados, y.iguales), (0, 3), "segunda ejecución idempotente");
    }
    #[test]
    fn exportar_corrupto_se_detecta_sin_dejar_restos() {
        let d = tempfile::tempdir().unwrap(); let r = d.path().join("phone"); fs::create_dir_all(r.join("sdcard/Backup")).unwrap();
        let l = local_con(d.path(), &[("a.jpg", "A")]);
        let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), true);
        let x = exportar(&adb, "M", &l, "/sdcard/Backup", &OpcionesAdb { reintentos: 2, ..op() }, &AtomicBool::new(false), &log()).unwrap();
        assert_eq!((x.enviados, x.errores), (0, 1));
        assert_eq!(fs::read_dir(r.join("sdcard/Backup")).unwrap().count(), 0, "sin a.jpg ni .part");
    }
    #[test]
    fn exportar_a_dos_moviles_independientes() {
        let d = tempfile::tempdir().unwrap();
        let l = local_con(d.path(), &[("a.jpg", "A")]);
        for m in ["m1", "m2"] {
            let r = d.path().join(m); fs::create_dir_all(r.join("sdcard")).unwrap();
            let adb = movil(r.clone(), Arc::new(AtomicUsize::new(0)), false);
            assert_eq!(exportar(&adb, m, &l, "/sdcard/Backup", &op(), &AtomicBool::new(false), &log()).unwrap().enviados, 1);
            assert_eq!(fs::read_to_string(r.join("sdcard/Backup/a.jpg")).unwrap(), "A");
        }
        assert!(exportar(&movil(d.path().join("m1"), Arc::new(AtomicUsize::new(0)), false), "m", &l, "", &op(), &AtomicBool::new(false), &log()).is_err());
    }
    #[test]
    fn dos_moviles_a_un_disco_misma_ruta_no_se_pisa_y_uno_falla_el_otro_sigue() {
        let d = tempfile::tempdir().unwrap(); let st = d.path().join("D_android_staging");
        for (m, c) in [("m1", "UNO"), ("m2", "DOS")] { let f = d.path().join(m).join("sdcard/DCIM/a.jpg"); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, c).unwrap(); }
        let a1 = movil(d.path().join("m1"), Arc::new(AtomicUsize::new(0)), false);
        let a2 = movil(d.path().join("m2"), Arc::new(AtomicUsize::new(0)), false);
        let a3 = movil(d.path().join("m3"), Arc::new(AtomicUsize::new(10_000)), false);
        fs::create_dir_all(d.path().join("m3/sdcard")).unwrap(); fs::write(d.path().join("m3/sdcard/x.bin"), "x").unwrap();
        let o = OpcionesAdb { reintentos: 1, ..op() };
        let c = AtomicBool::new(false);
        assert_eq!(importar(&a3, "M3", &carpeta_movil(&st, "M3"), &o, &c, &log()).unwrap().errores, 1);
        importar(&a1, "M1", &carpeta_movil(&st, "M1"), &o, &c, &log()).unwrap();
        importar(&a2, "M2", &carpeta_movil(&st, "M2"), &o, &c, &log()).unwrap();
        assert_eq!(fs::read_to_string(st.join("M1/DCIM/a.jpg")).unwrap(), "UNO");
        assert_eq!(fs::read_to_string(st.join("M2/DCIM/a.jpg")).unwrap(), "DOS");
    }
    #[test]
    fn movil_a_dos_discos_con_omnidireccional_conserva_versiones() {
        use crate::omni::{analizar, sincronizar, OmniOpciones};
        let d = tempfile::tempdir().unwrap(); let (d1, d2) = (d.path().join("D1"), d.path().join("D2"));
        let f = d.path().join("m/sdcard/DCIM/a.jpg"); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, "MOVIL").unwrap();
        fs::create_dir_all(d2.join("DCIM")).unwrap(); fs::write(d2.join("DCIM/a.jpg"), "OTRO").unwrap(); fs::create_dir_all(&d1).unwrap();
        let adb = movil(d.path().join("m"), Arc::new(AtomicUsize::new(0)), false);
        importar(&adb, "M", &d1, &op(), &AtomicBool::new(false), &log()).unwrap();
        let lg: crate::omni::LogOmni = Arc::new(|_, _| {});
        let c = AtomicBool::new(false);
        let dirs = vec![d1.to_string_lossy().to_string(), d2.to_string_lossy().to_string()];
        let df = analizar(&dirs, &OmniOpciones::default(), &c, &lg);
        sincronizar(&df, &OmniOpciones { espera_ms: 1, ..Default::default() }, None, &c, &lg);
        assert_eq!(fs::read_to_string(d1.join("DCIM/a.jpg")).unwrap(), "MOVIL");
        assert_eq!(fs::read_to_string(d2.join("DCIM/a.jpg")).unwrap(), "OTRO");
        for dd in [&d1, &d2] { assert_eq!(fs::read_dir(dd.join("DCIM")).unwrap().count(), 2, "las dos versiones en cada disco"); }
        assert!(d.path().join("m/sdcard/DCIM/a.jpg").exists(), "el móvil no se toca");
    }
}
