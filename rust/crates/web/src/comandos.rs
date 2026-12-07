//! Intérprete de comandos del Organizador. Lo usan la consola (`organizador.exe copiar ...`) y la
//! pestaña Consola de la interfaz, para que ambas hagan exactamente lo mismo con el mismo código.
use organizador_core::config::AppConfig;
use organizador_core::duplicates::{buscar_duplicados_con_cache, DuplicateOptions, Modo};
use organizador_core::hash_cache::HashCache;
use organizador_core::mirror::{MirrorEngine, ModoBorrado, Opciones};
use organizador_core::sync::{LogFn, Nivel, SyncEngineMulti};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Salida: (texto, es_error).
pub type Salida = Arc<dyn Fn(&str, bool) + Send + Sync>;

pub const AYUDA: &str = "\
Organizador Inteligente (versión Rust de consola)

USO
  organizador copiar     --origen DIR [--origen DIR2 ...] --destino DIR [--destino DIR2 ...] [opciones]
  organizador duplicados DIR [DIR2 ...] [opciones]
  organizador espejo     --origen DIR --destino DIR [--destino DIR2 ...] [opciones]
  organizador borrar-duplicados --plan FICHERO.json [--definitivo] [--simular]
  organizador gui        abre la interfaz gráfica (también al hacer doble clic sin argumentos)
  organizador version

BORRAR-DUPLICADOS (elimina lo que marcaste; plan = lista de {conservar: [rutas], eliminar: [rutas]} en JSON)
  Antes de borrar cada fichero comprueba (SHA-256) que sigue habiendo una copia conservada idéntica.
  Va a la papelera del sistema. --definitivo borra sin papelera. --simular no toca nada.
  `duplicados ... --json` imprime los grupos en una línea JSON (para interfaces).

COPIAR (copia con verificación; por defecto solo fotos y NO borra nada del origen)
  --todo                 incluir también vídeos, documentos y otros tipos
  --mover                borrar del origen SOLO tras verificar la copia en TODOS los destinos
  --hash                 verificar por contenido (SHA-256) en vez de por tamaño
  --colision omitir      si el nombre existe y el contenido es distinto, no copiar (por defecto: renombrar)
  --saltar-iguales       no copiar si el mismo contenido ya está en el destino con otro nombre
  --patron TEXTO         plantilla de nombre, p. ej. \"{nombre_origen}\" o \"{año}/{mes}/{dia}/ARCHIVO_{secuencial}\"
                         (por defecto conserva el nombre original)
  --simular              no toca nada, solo cuenta lo que haría
  --config FICHERO       cargar una config JSON del Organizador (los argumentos mandan sobre ella)

DUPLICADOS (solo informa; no borra nada)
  --completo             hashear todo (por defecto criba por tamaño)
  --vacios               incluir ficheros vacíos (por defecto se ignoran)
  --todo                 incluir también vídeos, documentos y otros tipos
  --cache FICHERO        caché de hashes (acelera ejecuciones repetidas)

ESPEJO (deja el destino igual que el origen; NO borra sobrantes salvo que lo pidas)
  --borrar-sobrantes     lo que sobra en el destino va a una cuarentena reversible (_espejo_borrados)
  --papelera             con --borrar-sobrantes: a la papelera del sistema
  --contenido            comparar por contenido en vez de tamaño y fecha
  --simular              no toca nada

Código de salida: 0 todo bien, 1 hubo errores, 2 uso incorrecto.
";


/// Divide una línea como lo haría una consola: espacios separan, las comillas dobles agrupan.
/// No hay escapes con barra invertida, para que las rutas de Windows funcionen tal cual.
pub fn dividir(linea: &str) -> Result<Vec<String>, String> {
    let (mut v, mut cur, mut en, mut hay) = (Vec::new(), String::new(), false, false);
    for ch in linea.chars() {
        match ch {
            '"' => { en = !en; hay = true; }
            c if c.is_whitespace() && !en => { if hay || !cur.is_empty() { v.push(std::mem::take(&mut cur)); hay = false; } }
            c => cur.push(c),
        }
    }
    if en { return Err("Falta cerrar unas comillas".into()); }
    if hay || !cur.is_empty() { v.push(cur); }
    Ok(v)
}

/// ¿El comando borra algo (mover o borrar sobrantes) sin simular? Para pedir confirmación.
pub fn es_destructivo(args: &[String]) -> bool {
    let t = |n: &str| args.iter().any(|a| a == n);
    !t("--simular") && (t("--mover") || t("--borrar-sobrantes") || args.first().map(|a| a == "borrar-duplicados").unwrap_or(false))
}

struct Args {
    cmd: String,
    pos: Vec<String>,
    origen: Vec<String>,
    destino: Vec<String>,
    flags: Vec<String>,
    patron: Option<String>,
    colision: Option<String>,
    config: Option<String>,
    cache: Option<String>,
    plan: Option<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut it = args.iter().cloned();
    let cmd = it.next().unwrap_or_default();
    let mut a = Args { cmd, pos: vec![], origen: vec![], destino: vec![], flags: vec![], patron: None, colision: None, config: None, cache: None, plan: None };
    while let Some(x) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| format!("{n} necesita un valor"));
        match x.as_str() {
            "--origen" => a.origen.push(val("--origen")?),
            "--destino" => a.destino.push(val("--destino")?),
            "--patron" => a.patron = Some(val("--patron")?),
            "--colision" => a.colision = Some(val("--colision")?),
            "--config" => a.config = Some(val("--config")?),
            "--cache" => a.cache = Some(val("--cache")?),
            "--plan" => a.plan = Some(val("--plan")?),
            s if s.starts_with("--") => a.flags.push(s.trim_start_matches("--").to_string()),
            _ => a.pos.push(x),
        }
    }
    Ok(a)
}


fn logger(sal: &Salida) -> impl Fn() -> LogFn {
    let sal = sal.clone();
    move || { let s = sal.clone(); Box::new(move |m, n| s(m, n == Nivel::Error)) }
}

/// Ejecuta un comando (sin el nombre del programa). Devuelve el código de salida: 0 bien, 1 errores, 2 uso incorrecto.
pub fn ejecutar(args: &[String], sal: Salida, cancelar: Arc<AtomicBool>) -> i32 {
    let out = |m: &str| sal(m, false);
    let err = |m: &str| sal(m, true);
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => { err(&format!("{e}\n\n{AYUDA}")); return 2; }
    };
    let f = |n: &str| a.flags.iter().any(|x| x == n);
    for x in &a.flags {
        let ok = ["todo", "mover", "hash", "saltar-iguales", "simular", "completo", "vacios", "borrar-sobrantes", "papelera", "contenido", "help", "sin-navegador", "json", "definitivo"];
        if !ok.contains(&x.as_str()) { err(&format!("Opción desconocida: --{x}\n\n{AYUDA}")); return 2; }
    }
    match a.cmd.as_str() {
        "version" | "--version" => { out(&format!("organizador {} (núcleo Rust)", env!("CARGO_PKG_VERSION"))); 0 }
        "copiar" => {
            if a.origen.is_empty() || a.destino.is_empty() { err(&format!("copiar necesita --origen y --destino\n\n{AYUDA}")); return 2; }
            let mut cfg = a.config.as_deref().map(|p| AppConfig::cargar(&PathBuf::from(p))).unwrap_or_default();
            cfg.origen = a.origen[0].clone();
            cfg.origenes_extra = a.origen[1..].join("\n");
            cfg.destino = a.destino[0].clone();
            cfg.destinos_extra = a.destino[1..].join("\n");
            cfg.patron_renombrado = a.patron.clone().unwrap_or_else(|| "{nombre_origen}".into());
            if f("todo") { cfg.chk_fotos = true; cfg.chk_videos = true; cfg.chk_docs = true; cfg.chk_otros = true; }
            if f("mover") { cfg.modo_mover = true; }
            if f("hash") { cfg.verificar_copia = "hash".into(); }
            if f("saltar-iguales") { cfg.saltar_mismo_contenido = true; }
            if f("simular") { cfg.dry_run = true; }
            if let Some(c) = &a.colision {
                if c != "omitir" && c != "renombrar" { err("--colision: omitir o renombrar"); return 2; }
                cfg.colision = c.clone();
            }
            let ck = std::env::temp_dir().join("organizador_cli_checkpoint.json");
            let mut eng = SyncEngineMulti::new(cfg, ck, logger(&sal), || Box::new(|_| {}));
            let parar = vigilar(&cancelar, eng.activo.clone());
            let r = eng.iniciar();
            parar.store(true, Ordering::Relaxed);
            out(&format!("Resumen: {} copiados, {} omitidos, {} errores.", r.copiados, r.omitidos, r.errores));
            if r.errores > 0 { 1 } else { 0 }
        }
        "duplicados" => {
            if a.pos.is_empty() { err(&format!("duplicados necesita al menos una carpeta\n\n{AYUDA}")); return 2; }
            let mut o = DuplicateOptions { incluir_otros: f("todo"), incluir_videos: f("todo"), incluir_docs: f("todo"), ..Default::default() };
            if f("completo") { o.modo_criba = Modo::Completo; }
            if f("vacios") { o.incluir_vacios = true; }
            let cache = a.cache.as_ref().map(|p| HashCache::abrir(&PathBuf::from(p)));
            let s2 = sal.clone();
            let (grupos, m) = buscar_duplicados_con_cache(&a.pos, &o, &cancelar, &move |s| s2(s, true), cache.as_ref());
            if f("json") {
                let v: Vec<serde_json::Value> = grupos.iter().map(|g| serde_json::json!({"size": g[0].size, "files": g.iter().map(|n| serde_json::json!({
                    "path": n.path,
                    "mtime": std::fs::metadata(&n.path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)})).collect::<Vec<_>>()})).collect();
                out(&format!("JSON:{}", serde_json::Value::Array(v)));
            }
            let mut liberable = 0u64;
            for (i, g) in grupos.iter().enumerate() {
                if f("json") { break; }
                out(&format!("Grupo {} ({} ficheros, {} bytes cada uno):", i + 1, g.len(), g[0].size));
                for n in g { out(&format!("  {}", n.path)); }
                liberable += g[0].size * (g.len() as u64 - 1);
            }
            out(&format!("Resumen: {} grupos, {:.2} MB liberables, {} ficheros analizados, {} hasheados ({} desde caché), {:.0} ms. No se ha borrado nada.",
                grupos.len(), liberable as f64 / 1_048_576.0, m.ficheros, m.hasheados, m.desde_cache, m.tiempo_ms));
            0
        }
        "borrar-duplicados" => {
            let Some(pf) = a.plan.as_ref() else { err(&format!("borrar-duplicados necesita --plan FICHERO.json\n\n{AYUDA}")); return 2; };
            let txt = match std::fs::read_to_string(pf) { Ok(t) => t, Err(e) => { err(&format!("No se puede leer el plan: {e}")); return 1; } };
            let plan = match organizador_core::borrado_dup::leer_plan(&txt) { Ok(p) => p, Err(e) => { err(&e); return 2; } };
            let (sal2, simular, def) = (sal.clone(), f("simular"), f("definitivo"));
            let r = organizador_core::borrado_dup::aplicar(&plan, def, simular, &cancelar, &move |m, e| sal2(m, e));
            out(&format!("Resumen: {} {} ({:.2} MB), {} errores.{}", r.eliminados, if simular { "ficheros se eliminarían" } else if def { "ficheros eliminados definitivamente" } else { "ficheros enviados a la papelera" },
                r.bytes as f64 / 1_048_576.0, r.errores, if simular { " Simulación: no se ha borrado nada." } else { "" }));
            if r.errores > 0 { 1 } else { 0 }
        }
        "espejo" => {
            if a.origen.len() != 1 || a.destino.is_empty() { err(&format!("espejo necesita un --origen y al menos un --destino\n\n{AYUDA}")); return 2; }
            let mut o = Opciones::default();
            o.borrar_sobrantes = f("borrar-sobrantes");
            if f("papelera") { o.modo_borrado = ModoBorrado::Papelera; }
            if f("contenido") { o.comparar_contenido = true; }
            let eng = MirrorEngine::new(&a.origen[0], &a.destino, logger(&sal)(), o);
            if let Some(e) = eng.validar() { err(&format!("❌ {e}")); return 1; }
            let parar = vigilar(&cancelar, eng.activo.clone());
            if f("simular") {
                let plan = eng.planificar();
                for e in &plan.errores { err(&format!("❌ {e}")); }
                for a in &plan.acciones { out(&format!("[simulación] {}: {} -> {}", a.tipo, a.rel, a.destino_raiz.display())); }
                parar.store(true, Ordering::Relaxed);
                let mb = plan.acciones.iter().filter(|a| a.tipo != "borrar").map(|a| a.tamano).sum::<u64>() as f64 / 1_048_576.0;
                out(&format!("Simulación: se copiarían {}, se actualizarían {}, se quitarían {}, {} iguales ({:.2} MB a escribir). No se ha tocado nada.",
                    plan.cuenta("copiar"), plan.cuenta("actualizar"), plan.cuenta("borrar"), plan.iguales, mb));
                return if plan.errores.is_empty() { 0 } else { 1 };
            }
            let r = eng.ejecutar(None, false);
            parar.store(true, Ordering::Relaxed);
            out(&format!("Resumen: {} copiados, {} actualizados, {} borrados, {} iguales, {} errores.", r.copiados, r.actualizados, r.borrados, r.iguales, r.errores));
            if r.errores > 0 { 1 } else { 0 }
        }
        "" | "help" | "--help" | "-h" | "ayuda" => { out(AYUDA.trim_end()); 0 }
        otro => { err(&format!("Comando desconocido: {otro}\n\n{AYUDA}")); 2 }
    }
}

/// Pasa la orden de cancelar al motor (que usa su propio indicador `activo`).
pub fn vigilar(cancelar: &Arc<AtomicBool>, activo: Arc<AtomicBool>) -> Arc<AtomicBool> {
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
