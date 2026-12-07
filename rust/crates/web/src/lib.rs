//! Interfaz gráfica local. El programa arranca un servidor SOLO en 127.0.0.1 (puerto libre) y
//! abre la página en el navegador. Todo usa el mismo núcleo que la consola.
//! Seguridad: cada arranque genera un token aleatorio; sin él (y con otro `Host`) se rechaza
//! cualquier petición, para que ninguna otra página abierta en el navegador pueda lanzar copias.
use organizador_core::config::AppConfig;
use organizador_core::duplicates::{buscar_duplicados_con_cache, DuplicateOptions, Modo};
use organizador_core::hash_cache::HashCache;
use organizador_core::mirror::{MirrorEngine, ModoBorrado, Opciones};
use organizador_core::sync::{LogFn, SyncEngineMulti};
use serde_json::{json, Value};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const INDEX: &str = include_str!("index.html");

#[derive(Default)]
struct Trabajo {
    log: Vec<String>,
    hecho: bool,
    resumen: String,
    errores: usize,
    grupos: Option<Value>,
    bytes: u64,
    cancelar: Arc<AtomicBool>,
}

struct Estado {
    token: String,
    puerto: u16,
    trabajo: Mutex<Option<Arc<Mutex<Trabajo>>>>,
    bytes: Arc<AtomicU64>,
}

fn aleatorio() -> String {
    let mut s = String::new();
    for _ in 0..4 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s
}

/// Arranca el servidor en segundo plano y devuelve (puerto, token).
pub fn iniciar() -> std::io::Result<(u16, String)> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let puerto = l.local_addr()?.port();
    let st = Arc::new(Estado { token: aleatorio(), puerto, trabajo: Mutex::new(None), bytes: Arc::new(AtomicU64::new(0)) });
    let token = st.token.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let st = st.clone();
            std::thread::spawn(move || { let _ = atender(c, st); });
        }
    });
    Ok((puerto, token))
}

/// Arranca el servidor y bloquea. `abrir`: abre el navegador.
pub fn servir(abrir: bool) -> std::io::Result<()> {
    let (puerto, token) = iniciar()?;
    let url = format!("http://127.0.0.1:{puerto}/?t={token}");
    println!("Organizador Inteligente: interfaz en {url}");
    println!("(Deja esta ventana abierta mientras lo uses. Cierra esta ventana o pulsa Salir para terminar.)");
    if abrir { abrir_navegador(&url); }
    loop { std::thread::park(); }
}

fn abrir_navegador(url: &str) {
    use std::process::Command;
    #[cfg(windows)]
    { let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn(); }
    #[cfg(target_os = "macos")]
    { let _ = Command::new("open").arg(url).spawn(); }
    #[cfg(all(unix, not(target_os = "macos")))]
    { let _ = Command::new("xdg-open").arg(url).spawn(); }
}

struct Peticion { metodo: String, ruta: String, consulta: Vec<(String, String)>, cab: Vec<(String, String)>, cuerpo: Vec<u8> }

fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => { o.push(b' '); i += 1; }
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { o.push(v); i += 3; } else { o.push(b'%'); i += 1; }
            }
            c => { o.push(c); i += 1; }
        }
    }
    String::from_utf8_lossy(&o).to_string()
}

fn leer(c: &mut TcpStream) -> Option<Peticion> {
    c.set_read_timeout(Some(std::time::Duration::from_secs(10))).ok()?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let fin = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break p + 4; }
        if buf.len() > 65536 { return None; }
        let n = c.read(&mut tmp).ok()?;
        if n == 0 { return None; }
        buf.extend_from_slice(&tmp[..n]);
    };
    let cab_txt = String::from_utf8_lossy(&buf[..fin]).to_string();
    let mut lineas = cab_txt.lines();
    let primera = lineas.next()?;
    let mut p = primera.split(' ');
    let metodo = p.next()?.to_string();
    let objetivo = p.next()?.to_string();
    let (ruta, q) = objetivo.split_once('?').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((objetivo.clone(), String::new()));
    let consulta = q.split('&').filter(|x| !x.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (decodificar(k), decodificar(v))
    }).collect();
    let cab: Vec<(String, String)> = lineas.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))).collect();
    let largo: usize = cab.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    if largo > 1_000_000 { return None; }
    let mut cuerpo = buf[fin..].to_vec();
    while cuerpo.len() < largo {
        let n = c.read(&mut tmp).ok()?;
        if n == 0 { return None; }
        cuerpo.extend_from_slice(&tmp[..n]);
    }
    Some(Peticion { metodo, ruta, consulta, cab, cuerpo })
}

fn responder(c: &mut TcpStream, codigo: u16, tipo: &str, cuerpo: &[u8]) {
    let txt = match codigo { 200 => "OK", 400 => "Bad Request", 403 => "Forbidden", 404 => "Not Found", _ => "Error" };
    let cab = format!("HTTP/1.1 {codigo} {txt}\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n", cuerpo.len());
    let _ = c.write_all(cab.as_bytes());
    let _ = c.write_all(cuerpo);
}

fn json_resp(c: &mut TcpStream, v: Value) { responder(c, 200, "application/json; charset=utf-8", v.to_string().as_bytes()); }

fn atender(mut c: TcpStream, st: Arc<Estado>) -> Option<()> {
    let req = leer(&mut c)?;
    let host_ok = req.cab.iter().any(|(k, v)| k == "host" && (v == &format!("127.0.0.1:{}", st.puerto) || v == &format!("localhost:{}", st.puerto)));
    let q = |n: &str| req.consulta.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let tok_ok = q("t").as_deref() == Some(&st.token) || req.cab.iter().any(|(k, v)| k == "x-token" && v == &st.token);
    if !host_ok || !tok_ok { responder(&mut c, 403, "text/plain", b"prohibido"); return Some(()); }
    match (req.metodo.as_str(), req.ruta.as_str()) {
        ("GET", "/") => responder(&mut c, 200, "text/html; charset=utf-8", INDEX.as_bytes()),
        ("GET", "/api/dir") => json_resp(&mut c, listar(q("path").unwrap_or_default())),
        ("POST", "/api/run") => {
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            json_resp(&mut c, lanzar(&st, v));
        }
        ("GET", "/api/job") => {
            let desde: usize = q("desde").and_then(|x| x.parse().ok()).unwrap_or(0);
            let t = st.trabajo.lock().unwrap().clone();
            match t {
                None => json_resp(&mut c, json!({"activo": false})),
                Some(t) => {
                    let t = t.lock().unwrap();
                    let nuevas: Vec<&String> = t.log.iter().skip(desde).collect();
                    json_resp(&mut c, json!({"activo": !t.hecho, "hecho": t.hecho, "log": nuevas, "total": t.log.len(),
                        "resumen": t.resumen, "errores": t.errores, "grupos": t.grupos, "bytes": st.bytes.load(Ordering::Relaxed)}));
                }
            }
        }
        ("POST", "/api/cancel") => {
            if let Some(t) = st.trabajo.lock().unwrap().clone() { t.lock().unwrap().cancelar.store(true, Ordering::Relaxed); }
            json_resp(&mut c, json!({"ok": true}));
        }
        ("POST", "/api/salir") => { json_resp(&mut c, json!({"ok": true})); std::process::exit(0); }
        _ => responder(&mut c, 404, "text/plain", b"no existe"),
    }
    Some(())
}

fn listar(path: String) -> Value {
    if path.is_empty() {
        let mut raices: Vec<String> = Vec::new();
        #[cfg(windows)]
        for l in b'A'..=b'Z' { let d = format!("{}:\\", l as char); if Path::new(&d).exists() { raices.push(d); } }
        #[cfg(not(windows))]
        raices.push("/".into());
        let casa = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
        return json!({"path": "", "padre": null, "dirs": raices, "casa": casa, "absolutos": true});
    }
    let p = PathBuf::from(&path);
    let mut dirs: Vec<String> = match std::fs::read_dir(&p) {
        Ok(r) => r.flatten().filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false)).map(|e| e.file_name().to_string_lossy().to_string()).collect(),
        Err(e) => return json!({"path": path, "error": e.to_string(), "dirs": [], "padre": p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()}),
    };
    dirs.sort_by_key(|d| d.to_lowercase());
    let nficheros = std::fs::read_dir(&p).map(|r| r.flatten().filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false)).count()).unwrap_or(0);
    let padre = match p.parent() { Some(x) if !x.as_os_str().is_empty() => x.to_string_lossy().to_string(), _ => String::new() };
    json!({"path": path, "padre": padre, "dirs": dirs, "ficheros": nficheros})
}

fn lista(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}
fn flag(v: &Value, k: &str) -> bool { v.get(k).and_then(|x| x.as_bool()).unwrap_or(false) }
fn texto(v: &Value, k: &str) -> Option<String> { v.get(k).and_then(|x| x.as_str()).map(|s| s.to_string()).filter(|s| !s.is_empty()) }

fn lanzar(st: &Arc<Estado>, v: Value) -> Value {
    {
        let g = st.trabajo.lock().unwrap();
        if let Some(t) = g.as_ref() { if !t.lock().unwrap().hecho { return json!({"ok": false, "error": "Ya hay una tarea en marcha."}); } }
    }
    let cmd = texto(&v, "cmd").unwrap_or_default();
    let origenes = lista(&v, "origenes");
    let destinos = lista(&v, "destinos");
    match cmd.as_str() {
        "copiar" if origenes.is_empty() || destinos.is_empty() => return json!({"ok": false, "error": "Elige al menos una carpeta de origen y una de destino."}),
        "duplicados" if origenes.is_empty() => return json!({"ok": false, "error": "Elige al menos una carpeta."}),
        "espejo" if origenes.len() != 1 || destinos.is_empty() => return json!({"ok": false, "error": "El espejo necesita un origen y al menos un destino."}),
        "copiar" | "duplicados" | "espejo" => {}
        _ => return json!({"ok": false, "error": "Tarea desconocida."}),
    }
    let t = Arc::new(Mutex::new(Trabajo::default()));
    st.bytes.store(0, Ordering::Relaxed);
    *st.trabajo.lock().unwrap() = Some(t.clone());
    let cancelar = t.lock().unwrap().cancelar.clone();
    let bytes = st.bytes.clone();
    std::thread::spawn(move || {
        let t2 = t.clone();
        let mk_log = move || -> LogFn {
            let t3 = t2.clone();
            Box::new(move |m, _n| {
                let mut g = t3.lock().unwrap();
                g.log.push(m.to_string());
            })
        };
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ejecutar(&cmd, &v, origenes, destinos, &mk_log, &cancelar, &bytes, &t)));
        let mut g = t.lock().unwrap();
        if res.is_err() { g.resumen = "❌ La tarea terminó con un error interno.".into(); g.errores += 1; }
        g.hecho = true;
    });
    json!({"ok": true})
}

fn ejecutar(cmd: &str, v: &Value, origenes: Vec<String>, destinos: Vec<String>, mk_log: &(dyn Fn() -> LogFn + Send + Sync),
            cancelar: &Arc<AtomicBool>, bytes: &Arc<AtomicU64>, t: &Arc<Mutex<Trabajo>>) {
    let fin = |resumen: String, errores: usize, grupos: Option<Value>| {
        let mut g = t.lock().unwrap();
        g.resumen = resumen; g.errores = errores; g.grupos = grupos;
    };
    match cmd {
        "copiar" => {
            let mut cfg = AppConfig::default();
            cfg.origen = origenes[0].clone();
            cfg.origenes_extra = origenes[1..].join("\n");
            cfg.destino = destinos[0].clone();
            cfg.destinos_extra = destinos[1..].join("\n");
            cfg.patron_renombrado = texto(v, "patron").unwrap_or_else(|| "{nombre_origen}".into());
            if flag(v, "todo") { cfg.chk_fotos = true; cfg.chk_videos = true; cfg.chk_docs = true; cfg.chk_otros = true; }
            if flag(v, "mover") { cfg.modo_mover = true; }
            if flag(v, "hash") { cfg.verificar_copia = "hash".into(); }
            if flag(v, "saltar_iguales") { cfg.saltar_mismo_contenido = true; }
            if flag(v, "simular") { cfg.dry_run = true; }
            if texto(v, "colision").as_deref() == Some("omitir") { cfg.colision = "omitir".into(); }
            let ck = std::env::temp_dir().join("organizador_gui_checkpoint.json");
            let b = bytes.clone();
            let mut eng = SyncEngineMulti::new(cfg, ck, mk_log, move || { let b = b.clone(); Box::new(move |n| { b.fetch_add(n, Ordering::Relaxed); }) });
            let parar = vigilar(cancelar, eng.activo.clone());
            let r = eng.iniciar();
            parar.store(true, Ordering::Relaxed);
            let aviso = if cancelar.load(Ordering::Relaxed) { " (cancelado)" } else { "" };
            fin(format!("{} copiados, {} omitidos, {} errores{aviso}.", r.copiados, r.omitidos, r.errores), r.errores, None);
        }
        "duplicados" => {
            let todo = flag(v, "todo");
            let mut o = DuplicateOptions { incluir_otros: todo, incluir_videos: todo, incluir_docs: todo, ..Default::default() };
            if flag(v, "completo") { o.modo_criba = Modo::Completo; }
            if flag(v, "vacios") { o.incluir_vacios = true; }
            let cache = HashCache::abrir(&std::env::temp_dir().join("organizador_gui_hashes.db"));
            let t2 = t.clone();
            let (grupos, m) = buscar_duplicados_con_cache(&origenes, &o, cancelar, &move |s| t2.lock().unwrap().log.push(s.to_string()), Some(&cache));
            let mut liberable = 0u64;
            let gj: Vec<Value> = grupos.iter().map(|g| { liberable += g[0].size * (g.len() as u64 - 1); json!({"size": g[0].size, "files": g.iter().map(|n| n.path.clone()).collect::<Vec<_>>()}) }).collect();
            fin(format!("{} grupos de duplicados, {:.2} MB liberables, {} ficheros analizados. No se ha borrado nada.", grupos.len(), liberable as f64 / 1_048_576.0, m.ficheros), 0, Some(Value::Array(gj)));
        }
        "espejo" => {
            let mut o = Opciones::default();
            o.borrar_sobrantes = flag(v, "borrar_sobrantes");
            if flag(v, "papelera") { o.modo_borrado = ModoBorrado::Papelera; }
            if flag(v, "contenido") { o.comparar_contenido = true; }
            let eng = MirrorEngine::new(&origenes[0], &destinos, mk_log(), o);
            if let Some(e) = eng.validar() { fin(format!("❌ {e}"), 1, None); return; }
            let parar = vigilar(cancelar, eng.activo.clone());
            let r = eng.ejecutar(None, flag(v, "simular"));
            parar.store(true, Ordering::Relaxed);
            fin(format!("{} copiados, {} actualizados, {} borrados, {} iguales, {} errores.", r.copiados, r.actualizados, r.borrados, r.iguales, r.errores), r.errores, None);
        }
        _ => {}
    }
}

/// Hilo que pasa la orden de cancelar al motor (que usa su propio indicador `activo`).
/// Devuelve el indicador con el que se le avisa de que ya terminó.
fn vigilar(cancelar: &Arc<AtomicBool>, activo: Arc<AtomicBool>) -> Arc<AtomicBool> {
    let parar = Arc::new(AtomicBool::new(false));
    let (p2, c2) = (parar.clone(), cancelar.clone());
    std::thread::spawn(move || {
        while !p2.load(Ordering::Relaxed) {
            if c2.load(Ordering::Relaxed) { activo.store(false, Ordering::Relaxed); break; }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });
    parar
}
