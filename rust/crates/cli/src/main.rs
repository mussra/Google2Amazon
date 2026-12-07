//! Organizador Inteligente (Rust), versión de consola. Usa el mismo núcleo que usará la interfaz.
use organizador_core::config::AppConfig;
use organizador_core::duplicates::{buscar_duplicados_con_cache, DuplicateOptions, Modo};
use organizador_core::hash_cache::HashCache;
use organizador_core::mirror::{MirrorEngine, ModoBorrado, Opciones};
use organizador_core::sync::{LogFn, Nivel, SyncEngineMulti};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const AYUDA: &str = "\
Organizador Inteligente (versión Rust de consola)

USO
  organizador copiar     --origen DIR [--origen DIR2 ...] --destino DIR [--destino DIR2 ...] [opciones]
  organizador duplicados DIR [DIR2 ...] [opciones]
  organizador espejo     --origen DIR --destino DIR [--destino DIR2 ...] [opciones]
  organizador gui        abre la interfaz gráfica (también al hacer doble clic sin argumentos)
  organizador version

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
}

fn parse() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut a = Args { cmd, pos: vec![], origen: vec![], destino: vec![], flags: vec![], patron: None, colision: None, config: None, cache: None };
    while let Some(x) = it.next() {
        let mut val = |n: &str| it.next().ok_or_else(|| format!("{n} necesita un valor"));
        match x.as_str() {
            "--origen" => a.origen.push(val("--origen")?),
            "--destino" => a.destino.push(val("--destino")?),
            "--patron" => a.patron = Some(val("--patron")?),
            "--colision" => a.colision = Some(val("--colision")?),
            "--config" => a.config = Some(val("--config")?),
            "--cache" => a.cache = Some(val("--cache")?),
            s if s.starts_with("--") => a.flags.push(s.trim_start_matches("--").to_string()),
            _ => a.pos.push(x),
        }
    }
    Ok(a)
}

fn logger() -> impl Fn() -> LogFn {
    || Box::new(|m, n| match n {
        Nivel::Error => eprintln!("{m}"),
        _ => println!("{m}"),
    })
}

fn main() -> ExitCode {
    let a = match parse() {
        Ok(a) => a,
        Err(e) => { eprintln!("{e}\n\n{AYUDA}"); return ExitCode::from(2); }
    };
    let f = |n: &str| a.flags.iter().any(|x| x == n);
    for x in &a.flags {
        let ok = ["todo", "mover", "hash", "saltar-iguales", "simular", "completo", "vacios", "borrar-sobrantes", "papelera", "contenido", "help", "sin-navegador"];
        if !ok.contains(&x.as_str()) { eprintln!("Opción desconocida: --{x}\n\n{AYUDA}"); return ExitCode::from(2); }
    }
    match a.cmd.as_str() {
        "version" | "--version" => { println!("organizador {} (núcleo Rust)", env!("CARGO_PKG_VERSION")); ExitCode::SUCCESS }
        "copiar" => {
            if a.origen.is_empty() || a.destino.is_empty() { eprintln!("copiar necesita --origen y --destino\n\n{AYUDA}"); return ExitCode::from(2); }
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
                if c != "omitir" && c != "renombrar" { eprintln!("--colision: omitir o renombrar"); return ExitCode::from(2); }
                cfg.colision = c.clone();
            }
            let ck = std::env::temp_dir().join("organizador_cli_checkpoint.json");
            let mut eng = SyncEngineMulti::new(cfg, ck, logger(), || Box::new(|_| {}));
            let r = eng.iniciar();
            println!("Resumen: {} copiados, {} omitidos, {} errores.", r.copiados, r.omitidos, r.errores);
            if r.errores > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
        }
        "duplicados" => {
            if a.pos.is_empty() { eprintln!("duplicados necesita al menos una carpeta\n\n{AYUDA}"); return ExitCode::from(2); }
            let mut o = DuplicateOptions { incluir_otros: f("todo"), incluir_videos: f("todo"), incluir_docs: f("todo"), ..Default::default() };
            if f("completo") { o.modo_criba = Modo::Completo; }
            if f("vacios") { o.incluir_vacios = true; }
            let cache = a.cache.as_ref().map(|p| HashCache::abrir(&PathBuf::from(p)));
            let (grupos, m) = buscar_duplicados_con_cache(&a.pos, &o, &AtomicBool::new(false), &|s| eprintln!("{s}"), cache.as_ref());
            let mut liberable = 0u64;
            for (i, g) in grupos.iter().enumerate() {
                println!("Grupo {} ({} ficheros, {} bytes cada uno):", i + 1, g.len(), g[0].size);
                for n in g { println!("  {}", n.path); }
                liberable += g[0].size * (g.len() as u64 - 1);
            }
            println!("Resumen: {} grupos, {:.2} MB liberables, {} ficheros analizados, {} hasheados ({} desde caché), {:.0} ms. No se ha borrado nada.",
                grupos.len(), liberable as f64 / 1_048_576.0, m.ficheros, m.hasheados, m.desde_cache, m.tiempo_ms);
            ExitCode::SUCCESS
        }
        "espejo" => {
            if a.origen.len() != 1 || a.destino.is_empty() { eprintln!("espejo necesita un --origen y al menos un --destino\n\n{AYUDA}"); return ExitCode::from(2); }
            let mut o = Opciones::default();
            o.borrar_sobrantes = f("borrar-sobrantes");
            if f("papelera") { o.modo_borrado = ModoBorrado::Papelera; }
            if f("contenido") { o.comparar_contenido = true; }
            let log: LogFn = Box::new(|m, n| if n == Nivel::Error { eprintln!("{m}") } else { println!("{m}") });
            let eng = MirrorEngine::new(&a.origen[0], &a.destino, log, o);
            if let Some(e) = eng.validar() { eprintln!("❌ {e}"); return ExitCode::from(1); }
            let r = eng.ejecutar(None, f("simular"));
            println!("Resumen: {} copiados, {} actualizados, {} borrados, {} iguales, {} errores.", r.copiados, r.actualizados, r.borrados, r.iguales, r.errores);
            if r.errores > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
        }
        "" | "gui" | "interfaz" => {
            if let Err(e) = organizador_web::servir(!f("sin-navegador")) { eprintln!("No se pudo arrancar la interfaz: {e}"); return ExitCode::from(1); }
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => { print!("{AYUDA}"); ExitCode::SUCCESS }
        otro => { eprintln!("Comando desconocido: {otro}\n\n{AYUDA}"); ExitCode::from(2) }
    }
}
