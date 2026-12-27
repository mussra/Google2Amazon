//! Interfaz gráfica local. El programa arranca un servidor SOLO en 127.0.0.1 (puerto libre) y
//! abre la página en el navegador. Todo usa el mismo núcleo que la consola.
//! Seguridad: cada arranque genera un token aleatorio; sin él (y con otro `Host`) se rechaza
//! cualquier petición, para que ninguna otra página abierta en el navegador pueda lanzar copias.
use serde_json::{json, Value};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
pub mod comandos;
mod ultimas_opciones;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const INDEX: &str = include_str!("index.html");
/// Versión mostrada en la cabecera: la del workspace (Cargo.toml), "v0.22" si el parche es 0.
pub fn version_corta() -> String { let v = env!("CARGO_PKG_VERSION"); format!("v{}", v.strip_suffix(".0").unwrap_or(v)) }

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

/// Espacio libre de las unidades del trabajo en curso: cómo estaban al empezar y cómo están ahora.
/// Se refresca en un hilo aparte para que una unidad de red lenta no retrase las respuestas.
struct Discos {
    rutas: Vec<(String, String)>,
    antes: Value,
    ahora: Value,
}

impl Default for Discos {
    fn default() -> Self {
        Self { rutas: vec![], antes: Value::Array(vec![]), ahora: Value::Array(vec![]) }
    }
}

struct Estado {
    token: String,
    puerto: u16,
    trabajo: Mutex<Option<Arc<Mutex<Trabajo>>>>,
    bytes: Arc<AtomicU64>,
    discos: Arc<Mutex<Discos>>,
    ruta_opciones: PathBuf,
    opciones: Mutex<std::io::Result<serde_json::Map<String, Value>>>,
}

/// Unidades en JSON para la interfaz.
fn unidades_json(u: &[organizador_core::espacio::Unidad]) -> Value {
    Value::Array(u.iter().map(|x| json!({"raiz": x.raiz, "roles": x.roles, "libre": x.libre, "total": x.total, "ejemplo": x.ejemplo})).collect())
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
    let ruta_opciones = organizador_core::sessions::carpeta_app().join("ultimas-opciones-gui.json");
    let opciones = Mutex::new(ultimas_opciones::cargar(&ruta_opciones));
    let st = Arc::new(Estado { token: aleatorio(), puerto, trabajo: Mutex::new(None), bytes: Arc::new(AtomicU64::new(0)), discos: Arc::new(Mutex::new(Discos::default())), ruta_opciones, opciones });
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
    use std::process::{Command, Stdio};
    // Ventana propia (modo aplicación de Edge/Chrome, sin barra de direcciones); si no hay, el navegador por defecto.
    let app = format!("--app={url}");
    #[cfg(windows)]
    {
        for nav in ["msedge", "chrome"] {
            let ok = Command::new("cmd").args(["/C", "start", "", nav, &app, "--window-size=1100,860"]).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
            if ok { return; }
        }
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    { if Command::new("open").args(["-na", "Google Chrome", "--args", &app]).status().map(|s| s.success()).unwrap_or(false) { return; } let _ = Command::new("open").arg(url).spawn(); }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for nav in ["google-chrome", "chromium", "chromium-browser", "microsoft-edge"] {
            if Command::new(nav).args([&app, "--window-size=1100,860"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok() { return; }
        }
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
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
        ("GET", "/") => responder(&mut c, 200, "text/html; charset=utf-8", INDEX.replace("__VERSION__", &version_corta()).replace("__PATRON_DIRECTORIO__", organizador_core::naming::PATRON_DIRECTORIO_CORRECTO).as_bytes()),
        ("GET", "/api/dir") => json_resp(&mut c, listar(q("path").unwrap_or_default())),
        ("POST", "/api/run") => {
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            json_resp(&mut c, lanzar(&st, v));
        }
        ("POST", "/api/espacio") => {
            // {"rutas": [{"rol": "origen", "ruta": "C:\\fotos"}, ...]}: espacio de las carpetas elegidas.
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            let rutas: Vec<(String, String)> = v["rutas"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .take(24)
                        .filter_map(|x| Some((x["rol"].as_str().unwrap_or("carpeta").to_string(), x["ruta"].as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            json_resp(&mut c, json!({"unidades": unidades_json(&organizador_core::espacio::instantanea(&rutas))}));
        }
        ("GET", "/api/job") => {
            let desde: usize = q("desde").and_then(|x| x.parse().ok()).unwrap_or(0);
            let t = st.trabajo.lock().unwrap().clone();
            match t {
                None => json_resp(&mut c, json!({"activo": false})),
                Some(t) => {
                    let t = t.lock().unwrap();
                    let nuevas: Vec<&String> = t.log.iter().skip(desde).collect();
                    let discos = { let d = st.discos.lock().unwrap(); json!({"antes": d.antes.clone(), "ahora": d.ahora.clone()}) };
                    json_resp(&mut c, json!({"activo": !t.hecho, "hecho": t.hecho, "log": nuevas, "total": t.log.len(),
                        "resumen": t.resumen, "errores": t.errores, "grupos": t.grupos, "bytes": organizador_core::progreso::leer(), "discos": discos}));
                }
            }
        }
        ("GET", "/api/miniatura") => {
            let p = q("path").unwrap_or_default();
            let r = (|| -> Option<Vec<u8>> {
                let img = image::open(&p).ok()?.thumbnail(220, 220);
                let mut b = std::io::Cursor::new(Vec::new());
                img.to_rgb8().write_to(&mut b, image::ImageFormat::Jpeg).ok()?;
                Some(b.into_inner())
            })();
            match r { Some(b) => responder(&mut c, 200, "image/jpeg", &b), None => responder(&mut c, 404, "text/plain", b"sin miniatura") }
        }
        ("GET", "/api/ultimas-opciones") => {
            let datos = st.opciones.lock().unwrap();
            match &*datos {
                Ok(pestanas) => json_resp(&mut c, json!({"ok":true,"pestanas":pestanas})),
                Err(e) => json_resp(&mut c, json!({"ok":false,"error":e.to_string()})),
            }
        }
        ("POST", "/api/ultimas-opciones") => {
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            let mut datos = st.opciones.lock().unwrap();
            let r = match &mut *datos {
                Ok(datos) => ultimas_opciones::guardar(&st.ruta_opciones, datos, v["tab"].as_str().unwrap_or_default(), &v["estado"])
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            json_resp(&mut c, match r { Ok(()) => json!({"ok":true}), Err(e) => json!({"ok":false,"error":e}) });
        }
        ("GET", "/api/sesiones") => {
            let g = organizador_core::sessions::GestorSesiones::abrir(&organizador_core::sessions::fichero_por_defecto());
            let v: Vec<Value> = g.sesiones().iter().map(|s| json!({"name": s.name, "origenes": s.origenes.len(), "destinos": s.destinos.len()})).collect();
            json_resp(&mut c, json!({"sesiones": v}));
        }
        ("POST", "/api/nombre") => {
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            let get = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
            let (p, b, r) = (get("patron"), get("busca"), get("reemplaza"));
            if [p, b, r].iter().any(|s| s.len() > 4000) {
                json_resp(&mut c, json!({"error": "Fórmula o regex demasiado largos para la vista previa."}));
            } else {
                match organizador_core::naming::ejemplo_plantilla(p, b, r) {
                    Ok((entrada, salida)) => json_resp(&mut c, json!({"entrada": entrada, "salida": salida})),
                    Err(e) => json_resp(&mut c, json!({"error": e})),
                }
            }
        }
        ("POST", "/api/regex") => {
            use organizador_core::regex_wizard as rw;
            let v: Value = serde_json::from_slice(&req.cuerpo).unwrap_or(Value::Null);
            let expr = v.get("expr").and_then(|x| x.as_str()).unwrap_or("");
            let campo = v.get("campo").and_then(|x| x.as_str()).unwrap_or("nombre_archivo");
            let ig = v.get("ignorar").and_then(|x| x.as_bool()).unwrap_or(true);
            let dirs: Vec<String> = v.get("dirs").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
            let m = rw::muestra(&dirs, 5000);
            let r = rw::vista_previa(expr, campo, ig, &m, 300);
            let filas: Vec<Value> = r.filas.iter().map(|f| json!({"nombre": f.nombre, "valor": f.valor, "coincide": f.coincide})).collect();
            json_resp(&mut c, json!({"error": r.error, "filas": filas, "coinciden": r.coinciden, "total": r.total}));
        }
        ("POST", "/api/plan") => {
            let ruta = std::env::temp_dir().join(format!("organizador_plan_{}.json", aleatorio()));
            let ok = serde_json::from_slice::<Value>(&req.cuerpo).map(|v| v.is_array()).unwrap_or(false) && std::fs::write(&ruta, &req.cuerpo).is_ok();
            json_resp(&mut c, if ok { json!({"ok": true, "ruta": ruta.to_string_lossy()}) } else { json!({"ok": false, "error": "Plan no válido"}) });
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

/// Lanza una tarea. Toda la interfaz (pestañas y consola) pasa por aquí con una lista de argumentos
/// idéntica a la de la consola, así que hace exactamente lo mismo que el exe por comando.
fn lanzar(st: &Arc<Estado>, v: Value) -> Value {
    {
        let g = st.trabajo.lock().unwrap();
        if let Some(t) = g.as_ref() { if !t.lock().unwrap().hecho { return json!({"ok": false, "error": "Ya hay una tarea en marcha."}); } }
    }
    let args: Vec<String> = if let Some(l) = v.get("linea").and_then(|x| x.as_str()) {
        match comandos::dividir(l) { Ok(a) => a, Err(e) => return json!({"ok": false, "error": e}) }
    } else {
        v.get("args").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    match args.first().map(|s| s.as_str()) {
        Some("copiar" | "discos" | "recibir" | "android" | "sincronizar" | "regex" | "sesion" | "cancelar-apagado" | "duplicados" | "borrar-duplicados" | "espejo" | "version" | "ayuda" | "help") => {}
        _ => return json!({"ok": false, "error": "Comando no disponible aquí. Escribe «ayuda» para ver los comandos."}),
    }
    let mut args = args;
    if args.first().map(|s| s == "duplicados").unwrap_or(false) && !args.iter().any(|a| a == "--json") { args.push("--json".into()); }
    let t = Arc::new(Mutex::new(Trabajo::default()));
    organizador_core::progreso::reiniciar();
    // Espacio libre de las unidades implicadas: se mide antes de empezar y se refresca mientras dura.
    let rutas = comandos::rutas_para_espacio(&args);
    let antes = organizador_core::espacio::instantanea(&rutas);
    {
        let mut d = st.discos.lock().unwrap();
        d.rutas = rutas.clone();
        d.antes = unidades_json(&antes);
        d.ahora = unidades_json(&antes);
    }
    *st.trabajo.lock().unwrap() = Some(t.clone());
    let cancelar = t.lock().unwrap().cancelar.clone();
    {
        let discos = st.discos.clone();
        let trabajo = t.clone();
        let vivas = rutas.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let ahora = organizador_core::espacio::instantanea(&vivas);
            if let Ok(mut d) = discos.lock() {
                // Si ya hay otro trabajo con otras carpetas, este refresco es viejo: no se escribe.
                if d.rutas == vivas {
                    d.ahora = unidades_json(&ahora);
                }
            }
            if trabajo.lock().map(|g| g.hecho).unwrap_or(true) {
                break;
            }
        });
    }
    std::thread::spawn(move || {
        let t2 = t.clone();
        let sal: comandos::Salida = Arc::new(move |m, _| {
            let mut g = t2.lock().unwrap();
            if let Some(j) = m.strip_prefix("JSON:") { g.grupos = serde_json::from_str(j).ok(); } else { g.log.push(m.to_string()); }
        });
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| comandos::ejecutar(&args, sal, cancelar)));
        let mut g = t.lock().unwrap();
        match res {
            Ok(c) => { g.errores = if c == 0 { 0 } else { 1 }; g.resumen = if c == 0 { "Terminado.".into() } else { format!("Terminado con código de salida {c} (hubo errores o uso incorrecto).") }; }
            Err(_) => { g.resumen = "❌ La tarea terminó con un error interno.".into(); g.errores = 1; }
        }
        g.hecho = true;
    });
    json!({"ok": true})
}

#[cfg(test)]
mod prueba_version {
    #[test]
    fn la_cabecera_usa_la_version_del_workspace() {
        assert!(super::INDEX.contains("__VERSION__") && !super::INDEX.contains("v19"), "la página no lleva versión fija");
        let v = super::version_corta();
        let cargo = env!("CARGO_PKG_VERSION");
        assert!(v.starts_with('v') && cargo.starts_with(&v[1..]), "{v} vs {cargo}");
    }
}
