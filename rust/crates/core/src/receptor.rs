//! Receptor de móviles (copia bajo demanda móvil -> PC) como módulo del núcleo: servidor HTTP mínimo
//! con el protocolo del POC (/api/v1/ping, status, manifest, verify, done, file) y autodescubrimiento UDP.
//! Reglas: nunca pisa (si existe distinto guarda con sufijo _N), cada fichero va a .part y solo se coloca si el
//! SHA-256 coincide, rutas saneadas, todo cuelga de destino/<móvil>/. El receptor NUNCA borra nada.
//! SEGURIDAD: sin clave solo se escucha si el llamador lo pide EXPLÍCITAMENTE (`permitir_sin_clave`); nunca por defecto.
//! NOTA: HTTP sin TLS, solo red doméstica de confianza.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = "rs-1";
pub const PUERTO_DEFECTO: u16 = 8765;
pub const PUERTO_DESCUBRIMIENTO: u16 = 8766;
const CONSULTA: &[u8] = b"CPOC1?";
pub const MODO_SIN_CLAVE: &str = "escuchando, sin clave, solo WiFi de casa";
pub const MODO_CON_CLAVE: &str = "escuchando, con clave";

pub type LogRec = Arc<dyn Fn(&str, bool) + Send + Sync>;

pub fn limpiar_dispositivo(n: &str) -> String {
    let s: String = n.trim().chars().map(|c| if c.is_ascii_alphanumeric() || "._ -".contains(c) { c } else { '_' }).take(60).collect();
    let s = s.trim_matches(|c| c == '.' || c == ' ').to_string();
    if s.is_empty() { "movil".into() } else { s }
}

/// Ruta del móvil -> relativa y sin escapes.
pub fn ruta_segura(rel: &str) -> Result<PathBuf, String> {
    let n = rel.replace('\\', "/");
    if n.starts_with('/') || n.contains('\0') { return Err(format!("ruta no válida: {rel:?}")); }
    let partes: Vec<&str> = n.split('/').filter(|p| !p.is_empty()).collect();
    if partes.is_empty() || partes.iter().any(|p| *p == ".." || *p == ".") || partes[0].contains(':') { return Err(format!("ruta no válida: {rel:?}")); }
    Ok(partes.iter().collect())
}

fn sha_fichero(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?; let mut h = Sha256::new(); let mut b = vec![0u8; 1 << 20];
    loop { let n = f.read(&mut b)?; if n == 0 { break } h.update(&b[..n]); }
    Ok(crate::hashing::hex(&h.finalize()))
}

pub struct Almacen { pub destino: PathBuf, pub nombre_fecha: bool, pub plantilla: String, pub patron_sin_fecha: String, indices: Mutex<std::collections::HashMap<String, (BTreeMap<String, Value>, usize)>>, clave: String, estado: Mutex<BTreeMap<String, Value>>, colocar_lock: Mutex<()> }

impl Almacen {
    pub fn nuevo(destino: &Path, clave: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(destino)?;
        Ok(Self { destino: std::fs::canonicalize(destino)?, nombre_fecha: false, plantilla: String::new(), patron_sin_fecha: "sin_fecha/{nombre_origen}".into(), indices: Mutex::new(std::collections::HashMap::new()), clave: clave.into(), estado: Mutex::new(BTreeMap::new()), colocar_lock: Mutex::new(()) })
    }
    pub fn estado(&self) -> Value { json!(*self.estado.lock().unwrap()) }
    fn evento(&self, disp: &str, campos: &[(&str, Value)]) {
        let mut g = self.estado.lock().unwrap();
        let d = g.entry(disp.to_string()).or_insert_with(|| json!({"enviados": 0, "iguales": 0, "errores": 0}));
        for (k, v) in campos {
            if matches!(*k, "enviados" | "iguales" | "errores") { let n = d[*k].as_i64().unwrap_or(0) + v.as_i64().unwrap_or(0); d[*k] = json!(n); } else { d[*k] = v.clone(); }
        }
        d["visto"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    }
    fn destino_de(&self, disp: &str, rel: &str, mtime: Option<i64>) -> Result<PathBuf, String> {
        if !self.plantilla.is_empty() { return self.ruta_con_plantilla(disp, rel, mtime, None); } // solo orientativa; el PUT decide al terminar
        let base = self.destino.join(limpiar_dispositivo(disp));
        std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        let mut f = base.join(ruta_segura(rel)?);
        // Nombre por fecha de la foto (AAAAMMDD_HHMMSS + extensión original) solo si hay mtime; la carpeta no cambia.
        if let (true, Some(m)) = (self.nombre_fecha, mtime) {
            let ext = f.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            f.set_file_name(format!("{}{ext}", crate::naming::nombre_por_fecha(m)));
        }
        if f.components().any(|c| matches!(c, Component::ParentDir)) { return Err("ruta fuera de la carpeta del móvil".into()); }
        Ok(f)
    }
    /// Ruta final con plantilla. `exif_de`: fichero ya recibido (.part) del que leer EXIF; sin él, solo nombre y mtime.
    fn ruta_con_plantilla(&self, disp: &str, rel: &str, mtime: Option<i64>, exif_de: Option<&Path>) -> Result<PathBuf, String> {
        let rel_s = ruta_segura(rel)?;
        let nombre = rel_s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let ext = rel_s.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = rel_s.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let fecha = crate::fechas::mejor_fecha(exif_de.unwrap_or(Path::new("/nonexistent/x")), &nombre, mtime);
        let base = self.base_de(disp);
        let patron = if crate::naming::usa_fecha(&self.plantilla) && fecha.is_none() && !self.patron_sin_fecha.is_empty() { &self.patron_sin_fecha } else { &self.plantilla };
        // {dispositivo}: el nombre del móvil, solo si la plantilla lo pide (por defecto con plantilla NO hay carpeta por móvil).
        let patron = patron.replace("{dispositivo}", &limpiar_dispositivo(disp)).replace("{device}", &limpiar_dispositivo(disp));
        let d = crate::naming::DatosNombre { stem, mtime: mtime.unwrap_or(0), fecha_ref: fecha, dir: rel_s.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), ruta_rel: rel_s.parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default() };
        let nuevo = crate::naming::expandir(&patron, &d, 0, "", "");
        let f = base.join(ruta_segura(&format!("{nuevo}{ext}"))?);
        if f.components().any(|c| matches!(c, Component::ParentDir)) { return Err("ruta fuera de la carpeta del móvil".into()); }
        Ok(f)
    }
    // ---- índice de lo ya recibido (modo plantilla): ruta original -> (tamaño, sha256, ruta final relativa al móvil) ----
    fn base_de(&self, disp: &str) -> PathBuf { if self.plantilla.is_empty() { self.destino.join(limpiar_dispositivo(disp)) } else { self.destino.clone() } }
    fn indice_ruta(&self, disp: &str) -> PathBuf { self.destino.join(".organizador_recibidos").join(format!("{}.json", limpiar_dispositivo(disp))) }
    fn con_indice<R>(&self, disp: &str, f: impl FnOnce(&mut BTreeMap<String, Value>, &mut usize) -> R) -> R {
        let mut g = self.indices.lock().unwrap();
        let ent = g.entry(disp.to_string()).or_insert_with(|| { let m: BTreeMap<String, Value> = std::fs::read(self.indice_ruta(disp)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(); (m, 0) });
        let r = f(&mut ent.0, &mut ent.1);
        r
    }
    pub fn guardar_todos(&self) { let ks: Vec<String> = self.indices.lock().unwrap().keys().cloned().collect(); for k in ks { self.guardar_indice(&k); } }
    fn guardar_indice(&self, disp: &str) {
        let g = self.indices.lock().unwrap();
        if let Some((m, _)) = g.get(disp) {
            let ruta = self.indice_ruta(disp); let tmp = ruta.with_extension("json.tmp");
            if std::fs::create_dir_all(ruta.parent().unwrap_or(&self.destino)).is_ok() && std::fs::write(&tmp, serde_json::to_vec(m).unwrap_or_default()).is_ok() { let _ = std::fs::rename(&tmp, &ruta); }
        }
    }
    /// ¿Esta ruta original ya se recibió igual (tamaño+sha) y el fichero final sigue ahí? -> "ok" | "distinto" | "falta"
    fn estado_indice(&self, disp: &str, rel: &str, size: u64, sha: &str) -> &'static str {
        let ent = self.con_indice(disp, |m, _| m.get(rel).cloned());
        let Some(e) = ent else { return "falta" };
        let dest = self.base_de(disp).join(e["dest"].as_str().unwrap_or(""));
        if !dest.is_file() { return "falta" }
        if e["size"].as_u64() == Some(size) && e["sha256"].as_str() == Some(sha) && std::fs::metadata(&dest).map(|m| m.len()).ok() == Some(size) { "ok" } else { "distinto" }
    }
    /// Modo plantilla: con el fichero ya recibido (.part) se lee el EXIF, se decide carpeta/nombre y se coloca. Si ya hay uno
    /// idéntico en esa ruta (p. ej. índice perdido) no se duplica. Apunta el original en el índice.
    fn colocar_con_plantilla(&self, disp: &str, parte: &Path, rel: &str, mtime: Option<i64>, size: u64, sha: &str) -> std::io::Result<PathBuf> {
        let base = self.base_de(disp);
        let f = self.ruta_con_plantilla(disp, rel, mtime, Some(parte)).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        let ya = Self::candidatos(&f).into_iter().find(|c| c.is_file() && std::fs::metadata(c).map(|m| m.len()).ok() == Some(size) && sha_fichero(c).map(|h| h == sha).unwrap_or(false));
        let dest = match ya { Some(c) => { let _ = std::fs::remove_file(parte); c } None => self.colocar(parte, &f)? };
        let rel_dest = dest.strip_prefix(&base).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let flush = self.con_indice(disp, |m, n| { m.insert(rel.to_string(), json!({"size": size, "sha256": sha, "dest": rel_dest})); *n += 1; if *n >= 25 { *n = 0; true } else { false } });
        if flush { self.guardar_indice(disp); }
        Ok(dest)
    }
    fn candidatos(f: &Path) -> Vec<PathBuf> {
        let mut v = vec![f.to_path_buf()];
        let (stem, ext) = (f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), f.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
        for n in 1.. { let c = f.with_file_name(format!("{stem}_{n}{ext}")); if !c.exists() { break } v.push(c); }
        v
    }
    pub fn decidir(&self, disp: &str, rel: &str, size: u64, sha: &str, mtime: Option<i64>) -> Result<&'static str, String> {
        if !self.plantilla.is_empty() { return Ok(if self.estado_indice(disp, rel, size, sha) == "ok" { "igual" } else { "subir" }); }
        let f = self.destino_de(disp, rel, mtime)?;
        for c in Self::candidatos(&f) { if c.is_file() && std::fs::metadata(&c).map(|m| m.len()).unwrap_or(u64::MAX) == size && sha_fichero(&c).map(|h| h == sha).unwrap_or(false) { return Ok("igual") } }
        Ok("subir")
    }
    pub fn verificar(&self, disp: &str, esperados: &[Value]) -> Result<Value, String> {
        let (mut ok, mut falta, mut dist) = (0, 0, 0); let mut res = vec![];
        for e in esperados {
            let rel = e["path"].as_str().ok_or("falta path")?; let size = e["size"].as_u64().ok_or("falta size")?; let sha = e["sha256"].as_str().ok_or("falta sha256")?.to_lowercase();
            if !self.plantilla.is_empty() {
                let est = self.estado_indice(disp, rel, size, &sha);
                match est { "ok" => ok += 1, "falta" => falta += 1, _ => dist += 1 }
                res.push(json!({"path": rel, "estado": est, "sha256": if est == "ok" { sha.clone() } else { String::new() }}));
                continue;
            }
            let f = self.destino_de(disp, rel, e["mtime"].as_i64())?;
            let (mut estado, mut visto) = ("falta", String::new());
            for c in Self::candidatos(&f) {
                if !c.is_file() { continue }
                let h = sha_fichero(&c).unwrap_or_default();
                if std::fs::metadata(&c).map(|m| m.len()).unwrap_or(0) == size && h == sha { estado = "ok"; visto = h; break }
                estado = "distinto"; visto = h;
            }
            match estado { "ok" => ok += 1, "falta" => falta += 1, _ => dist += 1 }
            res.push(json!({"path": rel, "estado": estado, "sha256": visto}));
        }
        Ok(json!({"resultado": res, "resumen": {"total": esperados.len(), "ok": ok, "falta": falta, "distinto": dist}}))
    }
    fn colocar(&self, parte: &Path, f: &Path) -> std::io::Result<PathBuf> {
        if let Some(p) = f.parent() { std::fs::create_dir_all(p)?; }
        let _g = self.colocar_lock.lock().unwrap();
        let c = Self::candidatos(f); // el primero que NO exista
        let dest = if !f.exists() { f.to_path_buf() } else {
            let (stem, ext) = (f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), f.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default());
            f.with_file_name(format!("{stem}_{}{ext}", c.len()))
        };
        std::fs::rename(parte, &dest)?; Ok(dest)
    }
}

#[derive(Clone)]
pub struct ConfigRecibir {
    pub destino: PathBuf,
    pub clave: String,
    /// Debe ser una decisión explícita y visible del usuario. Con clave vacía y `false`, NO se escucha.
    pub permitir_sin_clave: bool,
    pub puerto: u16,
    pub puerto_udp: u16,
    pub host: String,
    /// Guardar cada fichero como AAAAMMDD_HHMMSS.ext (fecha de modificación original que manda el móvil). Sin fecha, nombre original.
    pub nombre_fecha: bool,
    /// Plantilla de carpeta y nombre (vacía = como llega). No admite {secuencial}.
    pub plantilla: String,
    pub patron_sin_fecha: String,
}
impl ConfigRecibir {
    pub fn nueva(destino: &Path) -> Self { Self { destino: destino.into(), clave: String::new(), permitir_sin_clave: false, puerto: PUERTO_DEFECTO, puerto_udp: PUERTO_DESCUBRIMIENTO, host: "0.0.0.0".into(), nombre_fecha: false, plantilla: String::new(), patron_sin_fecha: "sin_fecha/{nombre_origen}".into() } }
}

pub struct Receptor { pub puerto: u16, pub puerto_udp: Option<u16>, pub modo: &'static str, pub almacen: Arc<Almacen>, parar: Arc<AtomicBool>, hilos: Vec<std::thread::JoinHandle<()>> }
impl Receptor {
    pub fn sin_clave(&self) -> bool { self.modo == MODO_SIN_CLAVE }
    pub fn detener(mut self) { self.parar.store(true, Ordering::SeqCst); self.almacen.guardar_todos(); let _ = TcpStream::connect(("127.0.0.1", self.puerto)); for h in self.hilos.drain(..) { let _ = h.join(); } }
}

pub fn iniciar(c: &ConfigRecibir, log: LogRec) -> Result<Receptor, String> {
    if c.clave.is_empty() && !c.permitir_sin_clave { return Err("Sin clave no se escucha por defecto: indica una clave, o elige de forma explícita escuchar SIN clave (solo WiFi de casa).".into()); }
    if !c.clave.is_empty() && c.clave.chars().count() < 8 { return Err("La clave debe tener al menos 8 caracteres.".into()); }
    let mut alm = Almacen::nuevo(&c.destino, &c.clave).map_err(|e| format!("destino: {e}"))?;
    alm.nombre_fecha = c.nombre_fecha;
    if c.plantilla.contains("{secuencial}") || c.plantilla.contains("{sequential}") { return Err("la plantilla de recibir no admite {secuencial} (no se puede garantizar al reanudar)".into()); }
    alm.plantilla = c.plantilla.clone();
    alm.patron_sin_fecha = c.patron_sin_fecha.clone();
    let alm = Arc::new(alm);
    let l = TcpListener::bind((c.host.as_str(), c.puerto)).map_err(|e| format!("no se pudo abrir el puerto {}: {e}", c.puerto))?;
    let puerto = l.local_addr().map_err(|e| e.to_string())?.port();
    let parar = Arc::new(AtomicBool::new(false));
    let modo = if c.clave.is_empty() { MODO_SIN_CLAVE } else { MODO_CON_CLAVE };
    let mut hilos = vec![];
    let mut puerto_udp = None;
    match UdpSocket::bind((c.host.as_str(), c.puerto_udp)) {
        Ok(u) => {
            puerto_udp = u.local_addr().ok().map(|a| a.port());
            let _ = u.set_read_timeout(Some(Duration::from_millis(300)));
            let nombre = limpiar_dispositivo(&std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".into()));
            let resp = json!({"app": "copia-poc", "v": 1, "n": nombre, "p": puerto}).to_string();
            let p2 = parar.clone();
            hilos.push(std::thread::spawn(move || { let mut b = [0u8; 256]; while !p2.load(Ordering::SeqCst) { if let Ok((n, a)) = u.recv_from(&mut b) { if b[..n].trim_ascii() == CONSULTA { let _ = u.send_to(resp.as_bytes(), a); } } } }));
        }
        Err(e) => log(&format!("Aviso: sin autodescubrimiento ({e}). La app tendrá que usar IP:puerto a mano."), true),
    }
    log(&format!("Receptor {modo}: puerto {puerto}, destino {}", alm.destino.display()), c.clave.is_empty());
    if c.clave.is_empty() { log("Aviso: cualquier dispositivo de la red local puede enviar ficheros a este PC.", true); }
    let (a2, p2, lg) = (alm.clone(), parar.clone(), log.clone());
    hilos.push(std::thread::spawn(move || {
        for s in l.incoming() {
            if p2.load(Ordering::SeqCst) { break }
            if let Ok(s) = s { let (a3, lg3, p3) = (a2.clone(), lg.clone(), p2.clone()); std::thread::spawn(move || { let _ = conexion(s, &a3, &lg3, &p3); }); }
        }
    }));
    Ok(Receptor { puerto, puerto_udp, modo, almacen: alm, parar, hilos })
}

fn resp(s: &mut TcpStream, code: u16, v: Value, cerrar: bool) -> std::io::Result<()> {
    let b = v.to_string();
    let txt = match code { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 404 => "Not Found", 422 => "Unprocessable Entity", _ => "Error" };
    write!(s, "HTTP/1.1 {code} {txt}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n{b}", b.len(), if cerrar { "Connection: close\r\n" } else { "" })?;
    s.flush()
}

fn decodificar(s: &str) -> String {
    let b = s.as_bytes(); let mut o = vec![]; let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 + 1 && i + 2 <= b.len() - 1 + 0 {
            if let Some(x) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) { o.push(x); i += 3; continue }
        }
        o.push(if b[i] == b'+' { b' ' } else { b[i] }); i += 1;
    }
    String::from_utf8_lossy(&o).into()
}
fn consulta(q: &str) -> BTreeMap<String, String> { q.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), decodificar(v))).collect() }

fn conexion(s: TcpStream, a: &Almacen, log: &LogRec, parar: &AtomicBool) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    let mut w = s.try_clone()?;
    let mut r = BufReader::new(s);
    loop {
        if parar.load(Ordering::SeqCst) { return Ok(()) }
        let mut l = String::new();
        if r.read_line(&mut l)? == 0 { return Ok(()) }
        let mut it = l.split_whitespace(); let (m, tgt) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string());
        let mut h: BTreeMap<String, String> = BTreeMap::new();
        loop { let mut x = String::new(); if r.read_line(&mut x)? == 0 { return Ok(()) } let x = x.trim_end(); if x.is_empty() { break } if let Some((k, v)) = x.split_once(':') { h.insert(k.trim().to_lowercase(), v.trim().to_string()); } }
        let len: usize = h.get("content-length").and_then(|x| x.parse().ok()).unwrap_or(0);
        let (path, q) = tgt.split_once('?').unwrap_or((tgt.as_str(), ""));
        let disp = limpiar_dispositivo(h.get("x-device").map(|x| x.as_str()).unwrap_or("movil"));
        // autenticación: con clave se exige siempre; comparación en tiempo constante
        if !a.clave.is_empty() {
            let t = h.get("x-token").map(|x| x.as_bytes()).unwrap_or(b"");
            let ok = t.len() == a.clave.len() && t.iter().zip(a.clave.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0;
            if !ok { std::io::copy(&mut (&mut r).take(len as u64), &mut std::io::sink())?; resp(&mut w, 401, json!({"ok": false, "error": "token"}), false)?; if h.get("connection").map(|c| c.eq_ignore_ascii_case("close")).unwrap_or(false) { return Ok(()) } continue }
        }
        match (m.as_str(), path) {
            ("GET", "/api/v1/ping") => resp(&mut w, 200, json!({"ok": true, "version": VERSION}), false)?,
            ("GET", "/api/v1/status") => resp(&mut w, 200, json!({"ok": true, "dispositivos": a.estado()}), false)?,
            ("POST", "/api/v1/manifest" | "/api/v1/verify" | "/api/v1/done") => {
                let mut body = vec![0u8; len]; r.read_exact(&mut body)?;
                let j: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let res: Result<Value, String> = (|| match path {
                    "/api/v1/manifest" => {
                        let fs = j["files"].as_array().ok_or("falta files")?; let mut v = vec![];
                        for f in fs { let rel = f["path"].as_str().ok_or("falta path")?; let ac = a.decidir(&disp, rel, f["size"].as_u64().ok_or("falta size")?, f["sha256"].as_str().ok_or("falta sha256")?, f["mtime"].as_i64())?; if ac == "igual" { a.evento(&disp, &[("iguales", json!(1))]); } v.push(json!({"path": rel, "accion": ac})); }
                        a.evento(&disp, &[("estado", json!("comparando")), ("ultimo_manifest", json!(fs.len()))]);
                        if !a.plantilla.is_empty() { a.guardar_indice(&disp); }
                        Ok(json!({"ok": true, "resultado": v}))
                    }
                    "/api/v1/verify" => {
                        if !a.plantilla.is_empty() { a.guardar_indice(&disp); }
                        let r = a.verificar(&disp, j["files"].as_array().ok_or("falta files")?)?;
                        if j["prueba"].as_bool().unwrap_or(false) { let rs = &r["resumen"]; log(&format!("[PRUEBA {disp}] {}/{} ficheros validados en el PC", rs["ok"], rs["total"]), false); }
                        let mut o = r; o["ok"] = json!(true); Ok(o)
                    }
                    _ => { a.evento(&disp, &[("estado", json!("terminado")), ("ultima_sync", json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string())), ("ultimo_resumen", j.clone())]); log(&format!("[{disp}] sincronización terminada"), false); Ok(json!({"ok": true})) }
                })();
                match res { Ok(v) => resp(&mut w, 200, v, false)?, Err(e) => { a.evento(&disp, &[("errores", json!(1))]); resp(&mut w, 400, json!({"ok": false, "error": e}), false)? } }
            }
            ("PUT", "/api/v1/file") => {
                let qs = consulta(q);
                let prep = (|| -> Result<(PathBuf, u64, String, String, Option<i64>), String> {
                    let rel = qs.get("path").ok_or("falta path")?; let size: u64 = qs.get("size").and_then(|x| x.parse().ok()).ok_or("falta size")?;
                    let sha = qs.get("sha256").ok_or("falta sha256")?.to_lowercase();
                    let mtime: Option<i64> = qs.get("mtime").and_then(|x| x.parse().ok()).filter(|m: &i64| *m > 0);
                    Ok((a.destino_de(&disp, rel, mtime)?, size, sha, rel.clone(), mtime))
                })();
                let (f, size, sha, rel, mtime) = match prep { Ok(x) => x, Err(e) => { a.evento(&disp, &[("errores", json!(1))]); resp(&mut w, 400, json!({"ok": false, "error": e}), true)?; return Ok(()) } };
                if len as u64 != size { a.evento(&disp, &[("errores", json!(1))]); resp(&mut w, 400, json!({"ok": false, "error": "content-length distinto de size"}), true)?; return Ok(()) }
                let plantilla = !a.plantilla.is_empty();
                let parte = if plantilla {
                    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                    let dir = a.base_de(&disp).join(".recibiendo"); std::fs::create_dir_all(&dir)?;
                    dir.join(format!("{}_{}.part", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
                } else {
                    if let Some(p) = f.parent() { std::fs::create_dir_all(p)?; }
                    let mut pn = f.clone().into_os_string(); pn.push(format!(".{}.part", std::process::id())); PathBuf::from(pn)
                };
                let r2: std::io::Result<(u64, String)> = (|| { let mut fo = std::fs::File::create(&parte)?; let mut h = Sha256::new(); let mut rest = size; let mut b = vec![0u8; 1 << 20];
                    while rest > 0 { let n = r.read(&mut b[..(rest.min(1 << 20)) as usize])?; if n == 0 { break } fo.write_all(&b[..n])?; h.update(&b[..n]); rest -= n as u64; }
                    fo.sync_all()?; Ok((rest, crate::hashing::hex(&h.finalize()))) })();
                match r2 {
                    Ok((0, hx)) if hx == sha => match (if plantilla { a.colocar_con_plantilla(&disp, &parte, &rel, mtime, size, &sha) } else { a.colocar(&parte, &f) }) {
                        Ok(d) => { if let Some(m) = mtime { let _ = filetime::set_file_mtime(&d, filetime::FileTime::from_unix_time(m, 0)); } a.evento(&disp, &[("enviados", json!(1)), ("estado", json!("recibiendo")), ("ultimo_fichero", json!(rel))]); resp(&mut w, 200, json!({"ok": true, "sha256": sha, "guardado": d.file_name().map(|n| n.to_string_lossy().to_string())}), false)? }
                        Err(e) => { let _ = std::fs::remove_file(&parte); a.evento(&disp, &[("errores", json!(1))]); resp(&mut w, 500, json!({"ok": false, "error": e.to_string()}), true)?; return Ok(()) }
                    },
                    Ok(_) => { let _ = std::fs::remove_file(&parte); a.evento(&disp, &[("errores", json!(1))]); resp(&mut w, 422, json!({"ok": false, "error": "hash o tamaño no coinciden"}), true)?; return Ok(()) }
                    Err(e) => { let _ = std::fs::remove_file(&parte); a.evento(&disp, &[("errores", json!(1))]); let _ = resp(&mut w, 500, json!({"ok": false, "error": e.to_string()}), true); return Ok(()) }
                }
            }
            _ => { std::io::copy(&mut (&mut r).take(len as u64), &mut std::io::sink())?; resp(&mut w, 404, json!({"ok": false}), false)? }
        }
        if h.get("connection").map(|c| c.eq_ignore_ascii_case("close")).unwrap_or(false) { return Ok(()) }
    }
}

/// Dirección local útil para mostrar (IPs del equipo no se pueden listar con std; se devuelve la de salida).
pub fn ip_local() -> Option<String> { let s = UdpSocket::bind("0.0.0.0:0").ok()?; s.connect("8.8.8.8:80").ok()?; Some(s.local_addr().ok()?.ip().to_string()) }
pub fn _tipo(_: SocketAddr) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn lg() -> LogRec { Arc::new(|_, _| {}) }
    fn cfg(d: &Path, clave: &str, sin: bool) -> ConfigRecibir { ConfigRecibir { destino: d.into(), clave: clave.into(), permitir_sin_clave: sin, puerto: 0, puerto_udp: 0, host: "127.0.0.1".into(), nombre_fecha: false, plantilla: String::new(), patron_sin_fecha: "sin_fecha/{nombre_origen}".into() } }
    fn http(p: u16, m: &str, path: &str, hdr: &[(&str, &str)], body: &[u8]) -> (u16, Value) {
        let mut s = TcpStream::connect(("127.0.0.1", p)).unwrap();
        let mut req = format!("{m} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n", body.len());
        for (k, v) in hdr { req.push_str(&format!("{k}: {v}\r\n")); }
        req.push_str("Connection: close\r\n\r\n"); s.write_all(req.as_bytes()).unwrap(); s.write_all(body).unwrap();
        let mut r = String::new(); let _ = s.read_to_string(&mut r);
        let code: u16 = r.split_whitespace().nth(1).unwrap().parse().unwrap();
        (code, serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap_or("null")).unwrap_or(Value::Null))
    }
    fn sha(b: &[u8]) -> String { crate::hashing::hex(&Sha256::digest(b)) }
    const K: &str = "clave-larga-1";

    #[test]
    fn sin_clave_no_se_escucha_por_defecto_ni_con_clave_corta() {
        let d = tempfile::tempdir().unwrap();
        assert!(iniciar(&cfg(d.path(), "", false), lg()).is_err());
        assert!(iniciar(&cfg(d.path(), "corta", false), lg()).is_err());
    }
    #[test]
    fn con_clave_exige_token_y_recibe_verificado_sin_pisar() {
        let d = tempfile::tempdir().unwrap();
        let r = iniciar(&cfg(d.path(), K, false), lg()).unwrap();
        assert_eq!(r.modo, MODO_CON_CLAVE);
        let h = [("X-Token", K), ("X-Device", "Pixel 7")];
        assert_eq!(http(r.puerto, "GET", "/api/v1/ping", &[], b"").0, 401);
        assert_eq!(http(r.puerto, "GET", "/api/v1/ping", &[("X-Token", "otra-clave-xx")], b"").0, 401);
        assert_eq!(http(r.puerto, "GET", "/api/v1/ping", &h, b"").0, 200);
        let dat = b"HOLA FOTO"; let q = format!("/api/v1/file?path=DCIM/a%20b.jpg&size={}&sha256={}", dat.len(), sha(dat));
        let (c, j) = http(r.puerto, "PUT", &q, &h, dat); assert_eq!(c, 200, "{j}");
        assert_eq!(fs::read(d.path().join("Pixel 7/DCIM/a b.jpg")).unwrap(), dat);
        // manifest: igual
        let m = json!({"files": [{"path": "DCIM/a b.jpg", "size": 9, "sha256": sha(dat)}, {"path": "x.jpg", "size": 1, "sha256": sha(b"x")}]}).to_string();
        let (_, j) = http(r.puerto, "POST", "/api/v1/manifest", &h, m.as_bytes());
        assert_eq!(j["resultado"][0]["accion"], "igual"); assert_eq!(j["resultado"][1]["accion"], "subir");
        // mismo nombre, contenido distinto: no pisa, guarda _1
        let d2 = b"OTRA COSA"; let q2 = format!("/api/v1/file?path=DCIM/a%20b.jpg&size={}&sha256={}", d2.len(), sha(d2));
        assert_eq!(http(r.puerto, "PUT", &q2, &h, d2).0, 200);
        assert_eq!(fs::read(d.path().join("Pixel 7/DCIM/a b.jpg")).unwrap(), dat);
        assert_eq!(fs::read(d.path().join("Pixel 7/DCIM/a b_1.jpg")).unwrap(), d2);
        // verify
        let v = json!({"files": [{"path": "DCIM/a b.jpg", "size": 9, "sha256": sha(dat)}, {"path": "no.jpg", "size": 1, "sha256": sha(b"n")}], "prueba": true}).to_string();
        let (_, j) = http(r.puerto, "POST", "/api/v1/verify", &h, v.as_bytes());
        assert_eq!((j["resumen"]["ok"].as_i64(), j["resumen"]["falta"].as_i64()), (Some(1), Some(1)));
        assert_eq!(http(r.puerto, "POST", "/api/v1/done", &h, b"{}").0, 200);
        let (_, st) = http(r.puerto, "GET", "/api/v1/status", &h, b"");
        assert_eq!(st["dispositivos"]["Pixel 7"]["enviados"], 2);
        r.detener();
    }
    #[test]
    fn nombre_por_fecha_conserva_mtime_y_sufija_colisiones() {
        let d = tempfile::tempdir().unwrap();
        let mut c = cfg(d.path(), "clavelarga1", false); c.nombre_fecha = true;
        let r = iniciar(&c, lg()).unwrap();
        let h = [("X-Token", "clavelarga1"), ("X-Device", "Pixel")];
        let mt = 1_662_706_288i64; let esp = crate::naming::nombre_por_fecha(mt);
        let a = b"FOTO A"; let b = b"FOTO B (distinta, mismo segundo)";
        let put = |dat: &[u8], rel: &str, m: Option<i64>| { let mut q = format!("/api/v1/file?path={rel}&size={}&sha256={}", dat.len(), sha(dat)); if let Some(m) = m { q += &format!("&mtime={m}"); } http(r.puerto, "PUT", &q, &h, dat) };
        assert_eq!(put(a, "DCIM/Camera/IMG_1.jpg", Some(mt)).0, 200);
        assert_eq!(put(b, "DCIM/Camera/IMG_2.jpg", Some(mt)).0, 200);
        let dir = d.path().join("Pixel/DCIM/Camera");
        assert_eq!(std::fs::read(dir.join(format!("{esp}.jpg"))).unwrap(), a);
        assert_eq!(std::fs::read(dir.join(format!("{esp}_1.jpg"))).unwrap(), b, "colisión: sufijo, nunca pisa");
        let m = std::fs::metadata(dir.join(format!("{esp}.jpg"))).unwrap().modified().unwrap();
        assert_eq!(filetime::FileTime::from_system_time(m).unix_seconds(), mt, "mtime original conservado");
        // el manifest reconoce lo ya enviado por su nombre nuevo (idempotente) y lo distinto se sube
        let man = |dat: &[u8], rel: &str| { let body = serde_json::json!({"files": [{"path": rel, "size": dat.len(), "sha256": sha(dat), "mtime": mt}]}).to_string(); http(r.puerto, "POST", "/api/v1/manifest", &h, body.as_bytes()).1["resultado"][0]["accion"].as_str().unwrap().to_string() };
        assert_eq!(man(a, "DCIM/Camera/IMG_1.jpg"), "igual");
        assert_eq!(man(b, "DCIM/Camera/IMG_2.jpg"), "igual");
        assert_eq!(man(b"nueva", "DCIM/Camera/IMG_3.jpg"), "subir");
        // sin mtime (APK antigua): nombre original
        assert_eq!(put(b"vieja", "DCIM/Camera/IMG_9.jpg", None).0, 200);
        assert!(dir.join("IMG_9.jpg").is_file());
        r.detener();
    }

    #[test]
    fn hash_malo_422_sin_restos_y_rutas_peligrosas_400() {
        let d = tempfile::tempdir().unwrap();
        let r = iniciar(&cfg(d.path(), K, false), lg()).unwrap();
        let h = [("X-Token", K), ("X-Device", "M")];
        let q = format!("/api/v1/file?path=a.jpg&size=3&sha256={}", sha(b"otro"));
        assert_eq!(http(r.puerto, "PUT", &q, &h, b"abc").0, 422);
        assert!(fs::read_dir(d.path().join("M")).unwrap().next().is_none(), "sin .part ni fichero");
        for mala in ["../fuera.txt", "/abs.txt", "a/../../b.txt", "C:/x.txt"] {
            let q = format!("/api/v1/file?path={}&size=1&sha256={}", mala.replace('/', "%2F"), sha(b"a"));
            assert_eq!(http(r.puerto, "PUT", &q, &h, b"a").0, 400, "{mala}");
        }
        assert!(!d.path().parent().unwrap().join("fuera.txt").exists());
        // size mintiendo
        let q = format!("/api/v1/file?path=b.jpg&size=99&sha256={}", sha(b"abc"));
        assert_eq!(http(r.puerto, "PUT", &q, &h, b"abc").0, 400);
        r.detener();
    }
    #[test]
    fn sin_clave_solo_con_permiso_explicito_y_lo_indica() {
        let d = tempfile::tempdir().unwrap();
        let r = iniciar(&cfg(d.path(), "", true), lg()).unwrap();
        assert!(r.sin_clave()); assert_eq!(r.modo, "escuchando, sin clave, solo WiFi de casa");
        assert_eq!(http(r.puerto, "GET", "/api/v1/ping", &[], b"").0, 200);
        let q = format!("/api/v1/file?path=a.txt&size=1&sha256={}", sha(b"a"));
        assert_eq!(http(r.puerto, "PUT", &q, &[("X-Device", "M")], b"a").0, 200);
        r.detener();
    }
    #[test]
    fn descubrimiento_udp_no_envia_la_clave() {
        let d = tempfile::tempdir().unwrap();
        let r = iniciar(&cfg(d.path(), K, false), lg()).unwrap();
        let u = UdpSocket::bind("127.0.0.1:0").unwrap(); u.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        u.send_to(CONSULTA, ("127.0.0.1", r.puerto_udp.unwrap())).unwrap();
        let mut b = [0u8; 256]; let n = u.recv(&mut b).unwrap(); let t = String::from_utf8_lossy(&b[..n]).to_string();
        assert!(t.contains("copia-poc") && t.contains(&r.puerto.to_string()) && !t.contains(K));
        r.detener();
    }
    #[test]
    fn utilidades() {
        assert_eq!(limpiar_dispositivo("  Pixel/7 ñ.. "), "Pixel_7 _"); assert_eq!(limpiar_dispositivo("..."), "movil");
        assert!(ruta_segura("a\\b/c.jpg").is_ok() && ruta_segura("").is_err());
        assert_eq!(decodificar("a%20b%2Fc+d"), "a b/c d");
    }

    #[test]
    fn plantilla_sin_carpeta_de_movil_salvo_token_dispositivo() {
        let d = tempfile::tempdir().unwrap();
        let mt = 1_662_706_288i64;
        let h = [("X-Token", "clavelarga1"), ("X-Device", "Pixel 8")];
        for (plantilla, esperado) in [("{año}_{mes}_{dia}/{fecha}_{nombre_limpio}", "2022_09_09/2022-09-09_a.jpg"), ("{dispositivo}/{año}_{mes}_{dia}/{nombre_limpio}", "Pixel 8/2022_09_09/a.jpg")] {
            let dd = d.path().join(plantilla.len().to_string()); std::fs::create_dir_all(&dd).unwrap();
            let mut c = cfg(&dd, "clavelarga1", false); c.plantilla = plantilla.into();
            let r = iniciar(&c, lg()).unwrap();
        let put = |dat: &[u8], rel: &str, m: Option<i64>| { let mut q = format!("/api/v1/file?path={rel}&size={}&sha256={}", dat.len(), sha(dat)); if let Some(m) = m { q += &format!("&mtime={m}"); } http(r.puerto, "PUT", &q, &h, dat) };
            assert_eq!(put(b"x", "DCIM/a.jpg", Some(mt)).0, 200);
            assert!(dd.join(esperado).is_file(), "{plantilla}: {:?}", std::fs::read_dir(&dd).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>());
            if !plantilla.contains("{dispositivo}") { assert!(!dd.join("Pixel 8").exists(), "sin carpeta de móvil por defecto"); }
            r.detener();
        }
    }

    #[test]
    fn directorio_correcto_usa_exif_y_conserva_nombre_normal_y_motion() {
        let d = tempfile::tempdir().unwrap();
        let destino = d.path().join("Fotos Camara");
        let mut c = cfg(&destino, K, false);
        c.plantilla = crate::naming::PATRON_DIRECTORIO_CORRECTO.into();
        let r = iniciar(&c, lg()).unwrap();
        let h = [("X-Token", K), ("X-Device", "Pixel")];
        let mt = 1_662_706_288i64; // distinto de la fecha del nombre y del EXIF
        let base = crate::fechas::pruebas::jpeg_con_exif("2024:08:29 14:58:00");
        for nombre in ["PXL_20230101_145800712.jpg", "PXL_20230101_145800712_MP.jpg", "PXL_20230101_145800712.MP.jpg", "2026-09-13-PXL_20230101_145800713.jpg"] {
            let mut jpg = base.clone();
            // Simula el JPEG con datos de vídeo tras el marcador de fin de imagen.
            if nombre.ends_with("MP.jpg") { jpg.extend_from_slice(b"\0\0\0\x14ftypisom\0\0\0\0isom"); }
            let rel = format!("DCIM/Camera/{nombre}");
            let url = format!("/api/v1/file?path={rel}&size={}&sha256={}&mtime={mt}", jpg.len(), sha(&jpg));
            assert_eq!(http(r.puerto, "PUT", &url, &h, &jpg).0, 200);
            let final_path = destino.join("2024_08_29").join(format!("2024-08-29-{}", nombre.strip_prefix("2026-09-13-").unwrap_or(nombre)));
            assert_eq!(std::fs::read(&final_path).unwrap(), jpg, "EXIF de captura y bytes íntegros: {nombre}");
            assert_eq!(filetime::FileTime::from_last_modification_time(&std::fs::metadata(final_path).unwrap()).unix_seconds(), mt);
        }
        r.detener();
    }

    #[test]
    fn plantilla_carpeta_y_nombre_por_fecha() {
        let d = tempfile::tempdir().unwrap();
        let mut c = cfg(d.path(), "clavelarga1", false); c.plantilla = "{año}_{mes}_{dia}/{fecha}_{nombre_limpio}".into();
        let r = iniciar(&c, lg()).unwrap();
        let h = [("X-Token", "clavelarga1"), ("X-Device", "Pixel")];
        let mt = 1_662_706_288i64; // 2022-09-09
        let a = b"FOTO A";
        let put = |dat: &[u8], rel: &str, m: Option<i64>| { let mut q = format!("/api/v1/file?path={rel}&size={}&sha256={}", dat.len(), sha(dat)); if let Some(m) = m { q += &format!("&mtime={m}"); } http(r.puerto, "PUT", &q, &h, dat) };
        let man = |dat: &[u8], rel: &str| { let body = serde_json::json!({"files": [{"path": rel, "size": dat.len(), "sha256": sha(dat), "mtime": mt}]}).to_string(); http(r.puerto, "POST", "/api/v1/manifest", &h, body.as_bytes()).1["resultado"][0]["accion"].as_str().unwrap().to_string() };
        assert_eq!(put(a, "DCIM/IMG_1.jpg", Some(mt)).0, 200);
        assert_eq!(put(b"dos", "DCIM/2004-01-06_DSC9.jpg", Some(mt)).0, 200);
        assert_eq!(put(b"vieja", "DCIM/1980-01-02_old.jpg", Some(mt)).0, 200);
        assert_eq!(put(b"nomtime", "DCIM/IMG_5.jpg", None).0, 200);
        let p = d.path().to_path_buf(); // con plantilla NO hay carpeta por móvil
        assert_eq!(std::fs::read(p.join("2022_09_09/2022-09-09_IMG_1.jpg")).unwrap(), a);
        assert!(p.join("2004_01_06/2004-01-06_DSC9.jpg").is_file(), "un solo prefijo de fecha");
        assert!(p.join("sin_fecha/1980-01-02_old.jpg").is_file(), "fecha dudosa -> sin_fecha");
        assert!(p.join("sin_fecha/IMG_5.jpg").is_file(), "sin mtime ni fecha en el nombre -> sin_fecha");
        assert_eq!(man(a, "DCIM/IMG_1.jpg"), "igual", "idempotente");
        // EXIF (solo se lee con la foto ya recibida): manda sobre el mtime; "ya está" por el índice, no por la ruta final
        let jpg = crate::fechas::pruebas::jpeg_con_exif("2015:06:07 10:00:00");
        assert_eq!(put(&jpg, "DCIM/IMG_77.jpg", Some(mt)).0, 200);
        assert_eq!(std::fs::read(p.join("2015_06_07/2015-06-07_IMG_77.jpg")).unwrap(), jpg, "carpeta y nombre por EXIF");
        assert!(!p.join("2022_09_09/2022-09-09_IMG_77.jpg").exists());
        assert_eq!(man(&jpg, "DCIM/IMG_77.jpg"), "igual", "idempotente con EXIF");
        assert_eq!(put(&jpg, "DCIM/IMG_77.jpg", Some(mt)).0, 200);
        assert_eq!(std::fs::read_dir(p.join("2015_06_07")).unwrap().count(), 1, "no duplica");
        assert_eq!(man(b"cambiada", "DCIM/IMG_77.jpg"), "subir");
        assert!(!p.join(".recibiendo").read_dir().map(|mut r| r.next().is_some()).unwrap_or(false), "sin .part sueltos");
        r.detener();
        let mut c2 = cfg(d.path(), "clavelarga1", false); c2.plantilla = "{secuencial}".into();
        assert!(iniciar(&c2, lg()).is_err());
    }
}
