//! Intérprete de comandos del Organizador. Lo usan la consola (`organizador.exe copiar ...`) y la
//! pestaña Consola de la interfaz, para que ambas hagan exactamente lo mismo con el mismo código.
use organizador_core::config::AppConfig;
use organizador_core::duplicates::{buscar_duplicados_con_cache, DuplicateOptions, Modo};
use organizador_core::hash_cache::HashCache;
use organizador_core::mirror::{MirrorEngine, ModoBorrado, Opciones};
use organizador_core::sync::{LogFn, Nivel, SyncEngineMulti};
use std::path::{Path, PathBuf};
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
  organizador discos   (lista los discos conectados: letra, nombre, serie)
  organizador sesion guardar|listar|usar|borrar NOMBRE [--origen DIR ... --destino DIR ...] [--sesiones FICHERO]
  organizador cancelar-apagado
  organizador regex bloques | bloque NOMBRE [VALOR] | combinar y|o|no A [B] | probar PATRON [--campo C] [--sensible] DIR...
  organizador sincronizar DIR DIR [DIR3 ...] [--contenido] [--hash] [--simular]
  organizador gui        abre la interfaz gráfica (también al hacer doble clic sin argumentos)
  organizador version

BORRAR-DUPLICADOS (elimina lo que marcaste; plan = lista de {conservar: [rutas], eliminar: [rutas]} en JSON)
  Antes de borrar cada fichero comprueba (SHA-256) que sigue habiendo una copia conservada idéntica.
  Va a la papelera del sistema. --definitivo borra sin papelera. --simular no toca nada.
  duplicados ... --similares [--umbral N]   busca imágenes PARECIDAS (pHash, distancia 0-64, por defecto 10), no solo idénticas.
                         Borrar parecidas comprueba el pHash en vez del SHA-256; nunca borra una imagen que ya no se parezca.
  `duplicados ... --json` imprime los grupos en una línea JSON (para interfaces).

RECIBIR (receptor de móviles: el móvil envía bajo demanda; nunca borra; verifica SHA-256)
  organizador recibir --destino DIR (--clave CLAVE | --sin-clave) [--puerto 8765] [--nombre-fecha]
  --plantilla P usa una plantilla de carpeta y nombre como en copiar (ej. {año}_{mes}_{dia}/{fecha}_{nombre_limpio}); fecha = EXIF de la foto ya recibida, luego la del nombre, luego la modificación que manda el móvil; dudosa -> --patron-sin-fecha. Sin {secuencial}. Con plantilla NO se crea carpeta por móvil; para ponerla usa {dispositivo} (ej. {dispositivo}/{año}_{mes}_{dia}/...).
  --nombre-fecha guarda cada foto como AAAAMMDD_HHMMSS.ext con su fecha de modificación original (si el móvil la envía; en colisión añade _1, _2). En copiar: --patron {fecha_hora}.
  La clave (mín. 8 caracteres) es lo normal. --sin-clave es una decisión consciente: se muestra 'escuchando, sin clave, solo WiFi de casa'. Nunca se escucha sin clave por defecto.

ANDROID (ADB por USB o WiFi; copia SIEMPRE y verifica tamaño y SHA-256; borrar del móvil está APAGADO por defecto)
  organizador android dispositivos | conectar HOST:PUERTO | emparejar HOST:PUERTO CÓDIGO
  organizador android importar --destino DIR [--serie S] [--raiz /sdcard]... [--hilos 1-8] [--sin-verificar-hash] [--borrar-tras-verificar] [--simular] [--adb RUTA]
  organizador android exportar --origen CARPETA_PC --remoto /sdcard/Backup [--serie S]   (PC al móvil: nunca pisa ni borra; conflicto = las dos versiones)\n  Vuelca a DIR_android_staging/<serie>; después usa `copiar` desde esa carpeta. Reanuda si se corta.

SINCRONIZAR (omnidireccional: cada carpeta acaba con TODOS los ficheros de todas; NUNCA borra)
  --contenido   no recopia lo que ya existe con otro nombre (mismo contenido)
  --hash        compara por contenido todos los ficheros con la misma ruta
  Si un fichero con la misma ruta tiene contenido distinto en dos carpetas, se conservan LAS DOS versiones
  (la ajena como nombre_CONFLICTO_xxxxxxxx.ext). Cada copia se verifica (tamaño y SHA-256).

SESIONES (guardan carpetas y opciones; el disco se reconoce por su ID de volumen aunque cambie de letra)
  sesion guardar NOMBRE --origen A --destino B [opciones de copiar]   guarda
  sesion usar NOMBRE [--simular]                                       copia con lo guardado
  sesion usar NOMBRE --confirmar-disco                                 confirma que un disco que cambió de letra es el esperado
  sesion listar | sesion borrar NOMBRE

FILTROS Y RENOMBRADO (en copiar)
  --excluir REGEX            no copia los ficheros cuyo NOMBRE coincide (admite lookahead como Python)
  --mascara-incluir MASCARAS   solo estos nombres (ej. *.jpg;*.png)    --mascara-excluir MASCARAS   nunca estos
  --tam-min MB   --tam-max MB        filtra por tamaño
  --fecha-origen mtime|mejor   fecha que usan {año},{mes},{dia},{fecha},{fecha_fichero}: modificación (Python) o la mejor (EXIF > nombre > modificación; <1990 o futura = dudosa)
  --patron-sin-fecha PLANTILLA para ficheros sin fecha fiable con --fecha-origen mejor (por defecto sin_fecha/{nombre_origen})
  Plantilla DirectorioCorrecto:  --patron {año}_{mes}_{dia}/{fecha}_{nombre_limpio} --fecha-origen mejor   ({nombre_limpio} = nombre sin prefijo de fecha previo)
  --renombrar-busca REGEX --renombrar-reemplaza TEXTO   regex sobre el nombre nuevo (grupos \\1 como en Python)
  regex probar ayuda a construir el patrón con vista previa sobre una carpeta.

INFORME Y APAGADO (en copiar)
  --informe RUTA         escribe un informe: RUTA.html acaba en HTML, .csv en CSV, otra cosa ambos
  --apagar-al-terminar   apaga el equipo en 60 s al acabar SIN errores (--apagar-en SEG para otro plazo)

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
    informe: Option<String>,
    apagar_en: Option<String>,
    sesiones: Option<String>,
    extra: Vec<(String, String)>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut it = args.iter().cloned();
    let cmd = it.next().unwrap_or_default();
    let mut a = Args { cmd, pos: vec![], origen: vec![], destino: vec![], flags: vec![], patron: None, colision: None, config: None, cache: None, plan: None, informe: None, apagar_en: None, sesiones: None, extra: vec![] };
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
            "--informe" => a.informe = Some(val("--informe")?),
            "--apagar-en" => a.apagar_en = Some(val("--apagar-en")?),
            "--sesiones" => a.sesiones = Some(val("--sesiones")?),
            k @ ("--excluir" | "--mascara-incluir" | "--mascara-excluir" | "--tam-min" | "--tam-max" | "--renombrar-busca" | "--renombrar-reemplaza" | "--fecha-origen" | "--patron-sin-fecha" | "--plantilla" | "--campo" | "--umbral" | "--serie" | "--raiz" | "--hilos" | "--adb" | "--staging" | "--remoto" | "--clave" | "--puerto") => {
                let v = val(k)?; a.extra.push((k.trim_start_matches("--").to_string(), v))
            }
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

/// Unidades que toca un comando, con el papel de cada ruta. La usa también la interfaz para enseñar
/// el espacio libre antes de empezar y mientras avanza.
pub fn rutas_para_espacio(args: &[String]) -> Vec<(String, String)> {
    let Ok(a) = parse(args) else { return vec![] };
    let mut v: Vec<(String, String)> = vec![];
    {
        let mut meter = |rol: &str, rutas: &[String]| {
            for p in rutas {
                let p = p.trim();
                if !p.is_empty() {
                    v.push((rol.to_string(), p.to_string()));
                }
            }
        };
        match a.cmd.as_str() {
            "copiar" | "espejo" => {
                meter("origen", &a.origen);
                meter("destino", &a.destino);
            }
            "sincronizar" => meter("carpeta", &a.pos),
            "recibir" => meter("destino", &a.destino),
            "android" => match a.pos.first().map(|s| s.as_str()) {
                Some("importar") => meter("destino", &a.destino),
                Some("exportar") => meter("origen", &a.origen),
                _ => {}
            },
            _ => {}
        }
    }
    v
}

/// Espacio de las unidades de un comando, medido antes de empezar (y guardado para el informe).
pub struct ContextoEspacio {
    pub rutas: Vec<(String, String)>,
    pub antes: Vec<organizador_core::espacio::Unidad>,
}

/// Ejecuta un comando (sin el nombre del programa). Devuelve el código de salida: 0 bien, 1 errores, 2 uso incorrecto.
/// Al empezar y al terminar se indica el espacio libre de todas las unidades usadas.
pub fn ejecutar(args: &[String], sal: Salida, cancelar: Arc<AtomicBool>) -> i32 {
    let rutas = rutas_para_espacio(args);
    let ctx = ContextoEspacio { antes: organizador_core::espacio::instantanea(&rutas), rutas };
    if !ctx.antes.is_empty() {
        sal(&organizador_core::espacio::linea_antes(&ctx.antes), false);
    }
    let c = ejecutar_comando(args, sal.clone(), cancelar, &ctx);
    if !ctx.antes.is_empty() {
        let ahora = organizador_core::espacio::instantanea(&ctx.rutas);
        sal(&organizador_core::espacio::linea_despues(&ctx.antes, &ahora), false);
    }
    c
}

fn ejecutar_comando(args: &[String], sal: Salida, cancelar: Arc<AtomicBool>, espacio: &ContextoEspacio) -> i32 {
    let out = |m: &str| sal(m, false);
    let err = |m: &str| sal(m, true);
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => { err(&format!("{e}\n\n{AYUDA}")); return 2; }
    };
    let f = |n: &str| a.flags.iter().any(|x| x == n);
    for x in &a.flags {
        let ok = ["todo", "mover", "hash", "saltar-iguales", "simular", "completo", "vacios", "borrar-sobrantes", "papelera", "contenido", "help", "sin-navegador", "json", "definitivo", "apagar-al-terminar", "sensible", "similares", "sin-verificar-hash", "borrar-tras-verificar", "sin-clave", "confirmar-disco", "nombre-fecha"];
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
            let ex = |k: &str| a.extra.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            if let Some(r) = ex("excluir") {
                if let Err(e) = organizador_core::regex_wizard::compilar(&r, false) { err(&format!("--excluir: expresión no válida: {e}")); return 2; }
                cfg.regex_excluir = r;
            }
            if let Some(r) = ex("renombrar-busca") {
                if let Err(e) = organizador_core::regex_wizard::compilar(&r, false) { err(&format!("--renombrar-busca: expresión no válida: {e}")); return 2; }
                cfg.ren_regex_busca = r;
            }
            if let Some(r) = ex("renombrar-reemplaza") { cfg.ren_regex_reemplaza = r; }
            if let Some(m) = ex("fecha-origen") {
                if m != "mtime" && m != "mejor" { err("--fecha-origen: mtime (fecha de modificación) o mejor (EXIF > nombre > modificación)"); return 2; }
                cfg.fecha_origen = m;
            }
            if let Some(m) = ex("patron-sin-fecha") { cfg.patron_sin_fecha = m; }
            if let Some(m) = ex("mascara-incluir") { cfg.mascara_incluir = m; }
            if let Some(m) = ex("mascara-excluir") { cfg.mascara_excluir = m; }
            for (k, dst) in [("tam-min", 0), ("tam-max", 1)] {
                if let Some(v) = ex(k) {
                    if v.replace(',', ".").parse::<f64>().is_err() { err(&format!("--{k}: debe ser un número de MB")); return 2; }
                    if dst == 0 { cfg.filtro_tamano_min = v } else { cfg.filtro_tamano_max = v }
                }
            }
            if let Some(c) = &a.colision {
                if c != "omitir" && c != "renombrar" { err("--colision: omitir o renombrar"); return 2; }
                cfg.colision = c.clone();
            }
            let ck = std::env::temp_dir().join("organizador_cli_checkpoint.json");
            let cfg_dry = cfg.dry_run;
            let mut eng = SyncEngineMulti::new(cfg, ck, logger(&sal), || Box::new(|_| {}));
            let parar = vigilar(&cancelar, eng.activo.clone());
            let r = eng.iniciar();
            parar.store(true, Ordering::Relaxed);
            out(&format!("Resumen: {} copiados, {} omitidos, {} errores.", r.copiados, r.omitidos, r.errores));
            if let Some(ri) = &a.informe {
                let ent = eng.informe();
                let ahora = organizador_core::espacio::instantanea(&espacio.rutas);
                match organizador_core::informe::escribir_con_espacio(&PathBuf::from(ri), &ent, &a.origen, &a.destino, &espacio.antes, &ahora) {
                    Ok(v) => out(&format!("📋 Informe: {}", v.join(", "))),
                    Err(e) => { err(&format!("❌ No se pudo escribir el informe: {e}")); }
                }
            }
            let pedido = f("apagar-al-terminar") || a.apagar_en.is_some();
            let cancelado = cancelar.load(Ordering::Relaxed);
            if pedido {
                if organizador_core::apagado::debe_apagar(true, r.errores, cancelado) && !cfg_dry {
                    let seg: u32 = a.apagar_en.as_deref().and_then(|x| x.parse().ok()).unwrap_or(60);
                    match organizador_core::apagado::programar(seg) {
                        Ok(()) => out(&format!("⏻ El equipo se apagará en {seg} s. Para cancelar: organizador cancelar-apagado")),
                        Err(e) => err(&format!("❌ No se pudo programar el apagado: {e}")),
                    }
                } else {
                    out("⏻ No se apaga el equipo: hubo errores, se canceló o era una simulación.");
                }
            }
            if r.errores > 0 { 1 } else { 0 }
        }
        "duplicados" => {
            if a.pos.is_empty() { err(&format!("duplicados necesita al menos una carpeta\n\n{AYUDA}")); return 2; }
            let mut o = DuplicateOptions { incluir_otros: f("todo"), incluir_videos: f("todo"), incluir_docs: f("todo"), ..Default::default() };
            if f("completo") { o.modo_criba = Modo::Completo; }
            if f("vacios") { o.incluir_vacios = true; }
            if f("similares") {
                let umbral: u32 = match a.extra.iter().rev().find(|(n, _)| n == "umbral") { Some((_, v)) => match v.parse::<u32>() { Ok(x) if x <= 64 => x, _ => { err("--umbral: número entero de 0 a 64 (distancia de Hamming; por defecto 10)"); return 2; } }, None => organizador_core::similares::UMBRAL_DEFECTO };
                let idx = organizador_core::duplicates::indexar(&a.pos, &o, &cancelar);
                let ficheros: Vec<(String, u64)> = idx.into_iter().map(|n| (n.path, n.size)).collect();
                out(&format!("Analizando imágenes parecidas (umbral {umbral} de 64)..."));
                let r = organizador_core::similares::buscar(&ficheros, umbral, &cancelar);
                if f("json") {
                    let v: Vec<serde_json::Value> = r.grupos.iter().map(|g| serde_json::json!({"size": g.iter().map(|x| x.1).min().unwrap_or(0), "similar": true, "umbral": umbral, "files": g.iter().map(|(p, sz)| serde_json::json!({"path": p, "size": sz,
                        "mtime": std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)})).collect::<Vec<_>>()})).collect();
                    out(&format!("JSON:{}", serde_json::Value::Array(v)));
                } else {
                    for (i, g) in r.grupos.iter().enumerate() {
                        out(&format!("Grupo {} ({} imágenes parecidas):", i + 1, g.len()));
                        for (p, sz) in g { out(&format!("  {p}  ({} bytes)", sz)); }
                    }
                }
                if r.sin_leer > 0 { out(&format!("{} imágenes no se pudieron leer (se omiten; HEIC no se admite todavía).", r.sin_leer)); }
                out(&format!("Resumen: {} grupos de imágenes parecidas, {} imágenes analizadas. No se ha borrado nada.", r.grupos.len(), r.analizadas));
                return 0;
            }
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
        "sincronizar" => {
            use organizador_core::omni::{analizar, sincronizar, LogOmni, OmniOpciones};
            if a.pos.len() < 2 { err(&format!("sincronizar necesita al menos dos carpetas\n\n{AYUDA}")); return 2; }
            let mut o = OmniOpciones::default();
            o.contenido = f("contenido");
            o.hash = f("hash");
            let (s1, s2) = (sal.clone(), sal.clone());
            let lg: LogOmni = Arc::new(move |m, e| s1(m, e));
            let diffs = analizar(&a.pos, &o, &cancelar, &lg);
            if diffs.is_empty() && a.pos.iter().filter(|p| PathBuf::from(p).is_dir()).count() < 2 { return 2; }
            if f("simular") {
                for d in &diffs { s2(&format!("[simulación] {}{} -> {}", if d.conflicto { "conflicto: " } else { "copiar: " }, d.origen.display(), d.destino.display()), false); }
                let mb = diffs.iter().map(|d| d.tamano).sum::<u64>() as f64 / 1_048_576.0;
                out(&format!("Simulación: {} copias ({:.2} MB), {} conflictos. No se ha tocado nada.", diffs.len(), mb, diffs.iter().filter(|d| d.conflicto).count()));
                return 0;
            }
            let r = sincronizar(&diffs, &o, None, &cancelar, &lg);
            out(&format!("Resumen: {} copiados ({} conflictos con las dos versiones conservadas), {} errores, {} pendientes por cancelación. Nada se ha borrado.", r.copiados, r.conflictos, r.errores, r.pendientes));
            if r.errores > 0 { 1 } else { 0 }
        }
        "recibir" => {
            use organizador_core::receptor::*;
            let ex = |k: &str| a.extra.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            let Some(d) = a.destino.first() else { err("recibir necesita --destino CARPETA y una clave (--clave K) o, a propósito, --sin-clave"); return 2 };
            let mut c = ConfigRecibir::nueva(Path::new(d));
            c.clave = ex("clave").unwrap_or_default();
            c.permitir_sin_clave = f("sin-clave");
            c.nombre_fecha = f("nombre-fecha");
            if let Some(p) = ex("plantilla") { c.plantilla = p; }
            if let Some(p) = ex("patron-sin-fecha") { c.patron_sin_fecha = p; }
            if !c.clave.is_empty() && c.permitir_sin_clave { err("--clave y --sin-clave son incompatibles"); return 2; }
            if let Some(p) = ex("puerto") { match p.parse::<u16>() { Ok(p) if p > 0 => c.puerto = p, _ => { err("--puerto: número de 1 a 65535"); return 2 } } }
            let lg: LogRec = { let s = sal.clone(); Arc::new(move |m, e| s(m, e)) };
            match iniciar(&c, lg) {
                Err(e) => { err(&e); 2 }
                Ok(r) => {
                    out(&format!("ESTADO: {}", r.modo));
                    out(&format!("Puerto {}. IP de este PC: {}. Se detiene con Cancelar (o Ctrl+C).", r.puerto, ip_local().unwrap_or_else(|| "desconocida".into())));
                    while !cancelar.load(Ordering::Relaxed) { std::thread::sleep(std::time::Duration::from_millis(200)); }
                    r.detener(); out("Receptor detenido."); 0
                }
            }
        }
        "android" => {
            use organizador_core::adb::*;
            let ex = |k: &str| a.extra.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            let Some(ruta_adb) = ex("adb").or_else(buscar_adb) else { err("No se encontró adb. Pon la carpeta platform-tools junto al programa, define ADB_PATH o usa --adb RUTA."); return 1 };
            let adb = Adb::real(ruta_adb);
            let sub = a.pos.first().cloned().unwrap_or_default();
            match sub.as_str() {
                "dispositivos" => match adb.dispositivos() {
                    Ok(d) if d.is_empty() => { out("No hay móviles conectados (activa la depuración USB o conecta por WiFi)."); 0 }
                    Ok(d) => { for x in d { out(&format!("{} {} [{}]{}", x.serie, x.modelo, x.estado, if x.listo() { "" } else { "  (no listo: acepta la autorización en el móvil)" })); } 0 }
                    Err(e) => { err(&e); 1 }
                },
                "conectar" | "emparejar" => {
                    let r = if sub == "conectar" { a.pos.get(1).ok_or("android conectar HOST:PUERTO").and_then(|h| adb.conectar(h).map_err(|_| "x")).map_err(|e| e.to_string()) }
                        else { match (a.pos.get(1), a.pos.get(2)) { (Some(h), Some(c)) => adb.emparejar(h, c), _ => Err("android emparejar HOST:PUERTO CÓDIGO".into()) } };
                    match r { Ok(m) => { out(&m); 0 } Err(e) => { err(&e); 1 } }
                }
                "importar" => {
                    let serie = match ex("serie") { Some(s) => s, None => match adb.dispositivos() {
                        Ok(d) => { let l: Vec<_> = d.into_iter().filter(|x| x.listo()).collect(); if l.len() == 1 { l[0].serie.clone() } else { err(&format!("Hay {} móviles listos: indica --serie (usa `android dispositivos`).", l.len())); return 2 } }
                        Err(e) => { err(&e); return 1 } } };
                    let Some(dest) = a.destino.first() else { err("android importar necesita --destino CARPETA (el volcado va a una carpeta hermana CARPETA_android_staging)"); return 2 };
                    let base = match ex("staging").map(PathBuf::from).map(Ok).unwrap_or_else(|| staging_para(Path::new(dest))) { Ok(b) => b, Err(e) => { err(&e); return 2 } };
                    let staging = carpeta_movil(&base, &serie);
                    let mut o = OpcionesAdb::default();
                    let raices: Vec<String> = a.extra.iter().filter(|(k, _)| k == "raiz").map(|(_, v)| v.clone()).collect();
                    if !raices.is_empty() { o.raices = raices; }
                    if let Some(h) = ex("hilos") { match h.parse::<usize>() { Ok(h) if (1..=8).contains(&h) => o.hilos = h, _ => { err("--hilos: de 1 a 8"); return 2 } } }
                    o.verificar_hash = !f("sin-verificar-hash");
                    o.borrar_tras_verificar = f("borrar-tras-verificar");
                    o.checkpoint = Some(base.join(format!("checkpoint_{}.json", carpeta_movil(Path::new(""), &serie).display())));
                    let lg: LogAdb = { let s = sal.clone(); Arc::new(move |m, e| s(m, e)) };
                    if f("simular") {
                        match adb.listar(&serie, &o.raices) { Ok(l) => { let mb = l.iter().map(|x| x.tam).sum::<u64>() as f64 / 1_048_576.0; out(&format!("Simulación: {} ficheros ({:.1} MB) se copiarían a {}. No se ha tocado nada.", l.len(), mb, staging.display())); return 0 } Err(e) => { err(&e); return 1 } }
                    }
                    if o.borrar_tras_verificar { out("⚠️ Se borrará cada fichero del móvil SOLO tras verificar su copia por SHA-256."); }
                    if let Some(p) = o.checkpoint.as_ref().and_then(|p| p.parent()) { let _ = std::fs::create_dir_all(p); }
                    match importar(&adb, &serie, &staging, &o, &cancelar, &lg) {
                        Ok(r) => { out(&format!("Resumen: {} copiados ({:.1} MB), {} ya copiados antes, {} errores, {} borrados del móvil.{}{} Carpeta: {}", r.copiados, r.bytes as f64 / 1_048_576.0, r.saltados, r.errores, r.borrados, if r.parado_por_fallos { " PARADO por fallos seguidos (vuelve a lanzar para reanudar)." } else { "" }, if r.cancelado { " Cancelado (se puede reanudar)." } else { "" }, staging.display())); if r.errores > 0 { 1 } else { 0 } }
                        Err(e) => { err(&e); 1 }
                    }
                }
                "exportar" => {
                    let serie = match ex("serie") { Some(s) => s, None => match adb.dispositivos() {
                        Ok(d) => { let l: Vec<_> = d.into_iter().filter(|x| x.listo()).collect(); if l.len() == 1 { l[0].serie.clone() } else { err(&format!("Hay {} móviles listos: indica --serie.", l.len())); return 2 } }
                        Err(e) => { err(&e); return 1 } } };
                    let (Some(o_), Some(rem)) = (a.origen.first(), ex("remoto")) else { err("android exportar --origen CARPETA_PC --remoto CARPETA_MOVIL [--serie S]"); return 2 };
                    let lg: LogAdb = { let s = sal.clone(); Arc::new(move |m, e| s(m, e)) };
                    match exportar(&adb, &serie, Path::new(o_), &rem, &OpcionesAdb::default(), &cancelar, &lg) {
                        Ok(r) => { out(&format!("Resumen: {} enviados ({:.1} MB), {} ya estaban, {} con conflicto (las dos versiones conservadas), {} errores. No se ha pisado ni borrado nada del móvil.", r.enviados, r.bytes as f64 / 1_048_576.0, r.iguales, r.conflictos, r.errores)); if r.errores > 0 { 1 } else { 0 } }
                        Err(e) => { err(&e); 1 }
                    }
                }
                _ => { err(&format!("android: dispositivos | conectar HOST:PUERTO | emparejar HOST:PUERTO CÓDIGO | importar --destino DIR | exportar --origen DIR --remoto RUTA\n\n{AYUDA}")); 2 }
            }
        }
        "regex" => {
            use organizador_core::regex_wizard as rw;
            let sub = a.pos.first().cloned().unwrap_or_default();
            match sub.as_str() {
                "bloques" => { for b in rw::BLOQUES { out(b); } out(&format!("Campos: {}", rw::CAMPOS.join(", "))); 0 }
                "bloque" => {
                    let (Some(n), v) = (a.pos.get(1), a.pos.get(2).cloned().unwrap_or_default()) else { err("regex bloque NOMBRE [VALOR]"); return 2 };
                    match rw::bloque(n, &v) { Some(x) => { out(&x); 0 } None => { err(&format!("Bloque desconocido. Disponibles: {}", rw::BLOQUES.join(", "))); 2 } }
                }
                "combinar" => {
                    if a.pos.len() < 3 { err("regex combinar y|o|no PATRON_A [PATRON_B]"); return 2; }
                    match rw::combinar(&a.pos[1], &a.pos[2], a.pos.get(3).map(|x| x.as_str()).unwrap_or("")) { Some(x) => { out(&x); 0 } None => { err("Operador: y, o, no"); 2 } }
                }
                "probar" => {
                    let Some(expr) = a.pos.get(1).cloned() else { err("regex probar PATRON [--campo C] [--sensible] DIR..."); return 2 };
                    let campo = a.extra.iter().rev().find(|(n, _)| n == "campo").map(|(_, v)| v.clone()).unwrap_or_else(|| "nombre_archivo".into());
                    if !rw::CAMPOS.contains(&campo.as_str()) { err(&format!("--campo: {}", rw::CAMPOS.join(", "))); return 2; }
                    let dirs: Vec<String> = a.pos.iter().skip(2).cloned().collect();
                    if dirs.is_empty() { err("regex probar necesita al menos una carpeta de muestra"); return 2; }
                    let m = rw::muestra(&dirs, 5000);
                    let v = rw::vista_previa(&expr, &campo, !f("sensible"), &m, 300);
                    if let Some(e) = v.error { err(&format!("❌ Expresión no válida: {e}")); return 1; }
                    for r in &v.filas { out(&format!("{} {}  [{}]", if r.coincide { "✅" } else { "—" }, r.nombre, r.valor)); }
                    out(&format!("{} de {} ficheros coinciden.", v.coinciden, v.total));
                    0
                }
                _ => { err(&format!("regex necesita: bloques | bloque | combinar | probar\n\n{AYUDA}")); 2 }
            }
        }
        "discos" => {
            use organizador_core::espacio::{formato_bytes, libre};
            let v = organizador_core::volumenes::volumenes_conectados();
            if v.is_empty() { out("No se pudo leer la lista de discos (solo disponible en Windows)."); return 0; }
            for d in v {
                let esp = match libre(Path::new(&d.raiz)) {
                    Some((l, t)) => format!("{} libres de {}", formato_bytes(l), formato_bytes(t)),
                    None => "espacio no disponible".to_string(),
                };
                out(&format!("{}  {}  serie {}  {}  {}", d.raiz, if d.etiqueta.is_empty() { "(sin nombre)" } else { &d.etiqueta }, d.serie, d.guid, esp));
            }
            0
        }
        "cancelar-apagado" => match organizador_core::apagado::cancelar() { Ok(()) => { out("Apagado cancelado (si había uno programado)."); 0 } Err(e) => { err(&format!("No se pudo cancelar: {e}")); 1 } },
        "sesion" => {
            use organizador_core::sessions::{DiskRef, GestorSesiones, Session};
            let fich = a.sesiones.as_ref().map(PathBuf::from).unwrap_or_else(organizador_core::sessions::fichero_por_defecto);
            let mut g = GestorSesiones::abrir(&fich);
            let sub = a.pos.first().cloned().unwrap_or_default();
            let nombre = a.pos.get(1).cloned().unwrap_or_default();
            match sub.as_str() {
                "listar" => {
                    if g.sesiones().is_empty() { out("No hay sesiones guardadas."); }
                    for s in g.sesiones() { out(&format!("{}  ({} orígenes, {} destinos){}", s.name, s.origenes.len(), s.destinos.len(), if s.last_used.is_empty() { String::new() } else { format!("  último uso: {}", s.last_used) })); }
                    0
                }
                "guardar" => {
                    if nombre.is_empty() || a.origen.is_empty() || a.destino.is_empty() { err(&format!("sesion guardar NOMBRE --origen DIR --destino DIR [opciones]\n\n{AYUDA}")); return 2; }
                    let mut op: Vec<String> = a.flags.iter().filter(|x| *x != "mover" && *x != "apagar-al-terminar").map(|x| format!("--{x}")).collect();
                    if f("mover") { out("ℹ️ --mover no se guarda en la sesión: al usarla tendrás que añadirlo a propósito (sesion usar NOMBRE --mover)."); }
                    for (k, v) in a.extra.iter().filter(|(k, _)| k != "campo") { op.push(format!("--{k}")); op.push(v.clone()); }
                    if let Some(p) = &a.patron { op.push("--patron".into()); op.push(p.clone()); }
                    if let Some(c) = &a.colision { op.push("--colision".into()); op.push(c.clone()); }
                    let s = Session { name: nombre.clone(), origenes: a.origen.iter().map(|p| DiskRef::desde_ruta(p)).collect(), destinos: a.destino.iter().map(|p| DiskRef::desde_ruta(p)).collect(), opciones: op, ..Default::default() };
                    match g.guardar_sesion(s) { Ok(()) => { out(&format!("Sesión «{nombre}» guardada en {}", fich.display())); 0 } Err(e) => { err(&format!("No se pudo guardar: {e}")); 1 } }
                }
                "borrar" => match g.borrar(&nombre) { Ok(true) => { out(&format!("Sesión «{nombre}» borrada.")); 0 } Ok(false) => { err("No existe esa sesión."); 1 } Err(e) => { err(&format!("{e}")); 1 } },
                "usar" => {
                    let Some(s) = g.obtener(&nombre).cloned() else { err(&format!("No existe la sesión «{nombre}».")); return 1; };
                    let mut cargs = vec!["copiar".to_string()];
                    // Identidad de disco: la letra guardada puede ser otra. Nunca se usa un disco distinto al guardado
                    // y, si cambió la letra, se muestra el nombre del disco y se pide confirmación (--confirmar-disco).
                    use organizador_core::volumenes::Resolucion;
                    let vols = organizador_core::volumenes::volumenes_conectados();
                    let (mut bloqueado, mut cambios) = (false, 0);
                    let mut rutas: Vec<(&str, String)> = vec![];
                    for (rol, d) in s.origenes.iter().map(|d| ("--origen", d)).chain(s.destinos.iter().map(|d| ("--destino", d))) {
                        match d.estado_con(&vols) {
                            Resolucion::Misma(p) => rutas.push((rol, p)),
                            Resolucion::Reasignada { ruta, antes, ahora, etiqueta } => {
                                let n = if etiqueta.is_empty() { "(sin nombre)".to_string() } else { format!("«{etiqueta}»") };
                                out(&format!("💽 Disco {n} (serie {}): ahora está en {ahora} (antes {antes}). Se usará {ruta}", d.volume_id));
                                cambios += 1;
                                rutas.push((rol, ruta));
                            }
                            Resolucion::Ausente { etiqueta, ocupada_por } => {
                                let n = if etiqueta.is_empty() { d.path.clone() } else { format!("«{etiqueta}» ({})", d.path) };
                                match ocupada_por {
                                    Some(o) => err(&format!("❌ El disco {n} no está conectado y su letra ahora la usa otro disco: {o}. No se copia nada.")),
                                    None => err(&format!("❌ El disco {n} no está conectado. Conéctalo y repite.")),
                                }
                                bloqueado = true;
                            }
                            Resolucion::Ambigua { candidatos } => {
                                err(&format!("❌ Hay varios discos con la identidad de {} ({}): desconecta los duplicados. No se copia nada.", d.path, candidatos.join(", ")));
                                bloqueado = true;
                            }
                        }
                    }
                    if bloqueado { return 1; }
                    if cambios > 0 && !f("confirmar-disco") {
                        err("⚠️ Comprueba que el nombre del disco es el esperado y repite con --confirmar-disco para continuar. No se ha copiado nada.");
                        return 3;
                    }
                    for (rol, p) in rutas { cargs.push(rol.into()); cargs.push(p); }
                    cargs.extend(s.opciones.iter().cloned());
                    cargs.extend(a.flags.iter().filter(|x| *x != "confirmar-disco").map(|x| format!("--{x}")));
                    out(&format!("▶ Sesión «{nombre}»: {}", cargs.join(" ")));
                    let c = ejecutar(&cargs, sal.clone(), cancelar);
                    let _ = g.marcar_usada(&nombre);
                    c
                }
                _ => { err(&format!("sesion necesita: guardar | listar | usar | borrar\n\n{AYUDA}")); 2 }
            }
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
