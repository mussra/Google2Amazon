//! Sincronización omnidireccional bajo demanda entre N carpetas: cada carpeta acaba con todos los ficheros
//! de todas. NUNCA borra nada. Si un mismo fichero (misma ruta relativa) tiene contenido distinto en dos
//! carpetas, se conservan las dos versiones: la ajena se copia con un nombre `_CONFLICTO_<hash>`.
//! El nombre depende del contenido, así que repetir la operación no multiplica copias.
//! Cada copia va a un .tmp, se verifica (tamaño y SHA-256) y se renombra; 3 intentos con espera creciente.
use crate::hashing::sha256_fichero;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use walkdir::WalkDir;

pub type CopiadorFn = Arc<dyn Fn(&Path, &Path) -> io::Result<()> + Send + Sync>;
pub type LogOmni = Arc<dyn Fn(&str, bool) + Send + Sync>;

#[derive(Clone)]
pub struct OmniOpciones {
    /// Detecta ficheros con el mismo contenido aunque cambien de nombre o carpeta (no los vuelve a copiar).
    pub contenido: bool,
    /// Compara por hash todos los ficheros con la misma ruta (si no, tamaño y fecha, y hash solo si dudan).
    pub hash: bool,
    pub exclusiones: Vec<String>,
    pub hilos: usize,
    pub reintentos: u32,
    pub espera_ms: u64,
}
impl Default for OmniOpciones {
    fn default() -> Self { Self { contenido: false, hash: false, exclusiones: vec![], hilos: 4, reintentos: 3, espera_ms: 1000 } }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diff { pub origen: PathBuf, pub destino: PathBuf, pub rel: String, pub tamano: u64, pub conflicto: bool }

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ResumenOmni { pub copiados: usize, pub conflictos: usize, pub errores: usize, pub pendientes: usize }

struct Fich { abs: PathBuf, tam: u64, mtime: i64 }

fn indexar(raiz: &Path, o: &OmniOpciones, cancel: &AtomicBool) -> BTreeMap<String, Fich> {
    let excl: Vec<String> = o.exclusiones.iter().filter(|e| !e.is_empty()).map(|e| e.to_lowercase()).collect();
    let mut m = BTreeMap::new();
    for e in WalkDir::new(raiz).follow_links(false).into_iter().flatten() {
        if cancel.load(Ordering::Relaxed) { return BTreeMap::new(); }
        if !e.file_type().is_file() { continue; }
        let p = e.path();
        let nombre = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if nombre.ends_with(".tmp") || nombre.ends_with(".part") { continue; }
        let d = p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default();
        if excl.iter().any(|x| d.contains(x.as_str())) { continue; }
        let Ok(md) = e.metadata() else { continue };
        let Ok(rel) = p.strip_prefix(raiz) else { continue };
        let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        m.insert(rel.to_string_lossy().replace('\\', "/"), Fich { abs: p.to_path_buf(), tam: md.len(), mtime });
    }
    m
}

fn con_sufijo(rel: &str, sufijo: &str) -> String {
    let p = Path::new(rel);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let nuevo = format!("{stem}{sufijo}{ext}");
    match p.parent() { Some(d) if !d.as_os_str().is_empty() => format!("{}/{}", d.to_string_lossy().replace('\\', "/"), nuevo), _ => nuevo }
}

fn hash(p: &Path, cancel: &AtomicBool) -> Option<String> { sha256_fichero(p, Some(cancel)).ok().flatten() }

pub fn analizar(dirs: &[String], o: &OmniOpciones, cancel: &AtomicBool, log: &LogOmni) -> Vec<Diff> {
    let raices: Vec<PathBuf> = dirs.iter().map(PathBuf::from).filter(|p| p.is_dir()).collect();
    if raices.len() < 2 { log("❌ Se necesitan al menos 2 carpetas existentes.", true); return vec![]; }
    log(&format!("🔍 Indexando {} carpetas...", raices.len()), false);
    let idx: Vec<BTreeMap<String, Fich>> = raices.iter().map(|r| { let i = indexar(r, o, cancel); log(&format!("  📂 {} → {} ficheros", r.display(), i.len()), false); i }).collect();
    if cancel.load(Ordering::Relaxed) { return vec![]; }
    // hashes bajo demanda
    let mut cache: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut hash_de = |p: &Path, cache: &mut HashMap<PathBuf, Option<String>>| -> Option<String> {
        cache.entry(p.to_path_buf()).or_insert_with(|| hash(p, cancel)).clone()
    };
    // índice de contenido por carpeta, solo para tamaños que se repiten entre carpetas (prefiltro)
    let mut tam_dirs: HashMap<u64, HashSet<usize>> = HashMap::new();
    for (i, ix) in idx.iter().enumerate() { for f in ix.values() { tam_dirs.entry(f.tam).or_default().insert(i); } }
    let mut contenido: Vec<HashSet<String>> = vec![HashSet::new(); raices.len()];
    let mut diffs = vec![];
    let mut conf_hechos: HashSet<(usize, String)> = HashSet::new();
    for (i, ri) in raices.iter().enumerate() {
        for (j, rj) in raices.iter().enumerate() {
            if i == j { continue; }
            for (rel, fo) in &idx[i] {
                if cancel.load(Ordering::Relaxed) { return vec![]; }
                let esta_conflicto = rel.contains("_CONFLICTO_");
                let revisar_contenido = o.contenido || esta_conflicto;
                let ya_en_destino = |hc: &mut dyn FnMut(&Path) -> Option<String>, cont: &mut Vec<HashSet<String>>| -> bool {
                    if !revisar_contenido { return false; }
                    if tam_dirs.get(&fo.tam).map(|s| s.contains(&j) && s.len() >= 2).unwrap_or(false) {
                        if cont[j].is_empty() || !cont[j].contains("\u{0}listo") {
                            for f in idx[j].values() { if let Some(h) = hc(&f.abs) { cont[j].insert(format!("{}:{}", f.tam, h)); } }
                            cont[j].insert("\u{0}listo".into());
                        }
                        if let Some(h) = hc(&fo.abs) { return cont[j].contains(&format!("{}:{}", fo.tam, h)); }
                    }
                    false
                };
                match idx[j].get(rel) {
                    None => {
                        let mut hc = |p: &Path| hash_de(p, &mut cache);
                        if ya_en_destino(&mut hc, &mut contenido) { continue; }
                        diffs.push(Diff { origen: fo.abs.clone(), destino: rj.join(rel), rel: rel.clone(), tamano: fo.tam, conflicto: false });
                    }
                    Some(fd) => {
                        let distinto = if fo.tam != fd.tam { true }
                            else if o.hash || (fo.mtime - fd.mtime).abs() > 2 { hash_de(&fo.abs, &mut cache) != hash_de(&fd.abs, &mut cache) || hash_de(&fo.abs, &mut cache).is_none() }
                            else { false };
                        if !distinto { continue; }
                        let Some(h) = hash_de(&fo.abs, &mut cache) else { continue };
                        // ¿el destino ya tiene este contenido con otro nombre? entonces no hace falta guardarlo
                        let nuevo_rel = con_sufijo(rel, &format!("_CONFLICTO_{}", &h[..8]));
                        if idx[j].contains_key(&nuevo_rel) { continue; }
                        let mut ya = false;
                        for f in idx[j].values() { if f.tam == fo.tam && hash_de(&f.abs, &mut cache).as_deref() == Some(h.as_str()) { ya = true; break; } }
                        if ya || !conf_hechos.insert((j, nuevo_rel.clone())) { continue; }
                        diffs.push(Diff { origen: fo.abs.clone(), destino: rj.join(&nuevo_rel), rel: nuevo_rel, tamano: fo.tam, conflicto: true });
                    }
                }
            }
            let _ = ri;
        }
    }
    let conf = diffs.iter().filter(|d| d.conflicto).count();
    log(&format!("✅ Análisis: {} copias necesarias{}", diffs.len(), if conf > 0 { format!(" ({conf} conflictos: se conservan las dos versiones)") } else { String::new() }), false);
    diffs
}

fn copia_estandar(a: &Path, b: &Path) -> io::Result<()> { crate::sync::copia_estandar(a, b) }

fn copiar_uno(d: &Diff, o: &OmniOpciones, copiador: &CopiadorFn, cancel: &AtomicBool) -> io::Result<()> {
    let mut ultimo = io::Error::new(io::ErrorKind::Other, "sin intentos");
    for intento in 1..=o.reintentos.max(1) {
        if cancel.load(Ordering::Relaxed) { return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelado")); }
        if let Some(p) = d.destino.parent() { std::fs::create_dir_all(p)?; }
        let mut s = d.destino.as_os_str().to_os_string(); s.push(".tmp");
        let tmp = PathBuf::from(s);
        let r = (|| -> io::Result<()> {
            copiador(&d.origen, &tmp)?;
            if std::fs::metadata(&d.origen)?.len() != std::fs::metadata(&tmp)?.len() { return Err(io::Error::new(io::ErrorKind::Other, "tamaño distinto tras copiar")); }
            if sha256_fichero(&d.origen, None)? != sha256_fichero(&tmp, None)? { return Err(io::Error::new(io::ErrorKind::Other, "SHA-256 distinto tras copiar")); }
            if d.destino.exists() { return Err(io::Error::new(io::ErrorKind::AlreadyExists, "el destino apareció mientras tanto: no se pisa")); }
            std::fs::rename(&tmp, &d.destino)
        })();
        let _ = std::fs::remove_file(&tmp);
        match r {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
            Err(e) => { ultimo = e; if intento < o.reintentos { std::thread::sleep(std::time::Duration::from_millis(o.espera_ms * (1 << (intento - 1)))); } }
        }
    }
    Err(ultimo)
}

pub fn sincronizar(diffs: &[Diff], o: &OmniOpciones, copiador: Option<CopiadorFn>, cancel: &AtomicBool, log: &LogOmni) -> ResumenOmni {
    let copiador: CopiadorFn = copiador.unwrap_or_else(|| Arc::new(copia_estandar));
    let pool = rayon::ThreadPoolBuilder::new().num_threads(o.hilos.clamp(1, 16)).build().unwrap();
    let res: Vec<(bool, bool)> = pool.install(|| diffs.par_iter().map(|d| {
        if cancel.load(Ordering::Relaxed) { return (false, false); }
        match copiar_uno(d, o, &copiador, cancel) {
            Ok(()) => { log(&format!("{} {} → {}", if d.conflicto { "⚠️ CONFLICTO (se conservan las dos versiones)" } else { "✅" }, d.rel, d.destino.parent().map(|p| p.display().to_string()).unwrap_or_default()), false); (true, true) }
            Err(e) => { log(&format!("❌ {}: {e}", d.rel), true); (false, true) }
        }
    }).collect());
    let mut r = ResumenOmni::default();
    for ((ok, intentado), d) in res.iter().zip(diffs) {
        if *ok { r.copiados += 1; if d.conflicto { r.conflictos += 1; } } else if *intentado { r.errores += 1; } else { r.pendientes += 1; }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicUsize;
    fn lg() -> LogOmni { Arc::new(|_, _| {}) }
    fn o() -> OmniOpciones { OmniOpciones { espera_ms: 0, ..Default::default() } }
    fn w(d: &Path, rel: &str, c: &str) { let p = d.join(rel); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, c).unwrap(); }
    fn s(p: &Path) -> String { p.to_string_lossy().to_string() }
    fn ejecutar(dirs: &[String], op: &OmniOpciones) -> ResumenOmni {
        let c = AtomicBool::new(false);
        let d = analizar(dirs, op, &c, &lg());
        sincronizar(&d, op, None, &c, &lg())
    }
    fn listar(d: &Path) -> Vec<String> { let mut v: Vec<String> = WalkDir::new(d).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| e.path().strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/")).collect(); v.sort(); v }

    #[test]
    fn dos_carpetas_quedan_con_todo_y_no_se_borra_nada() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "x.txt", "1"); w(&a, "sub/y.txt", "2"); w(&b, "z.txt", "3");
        let r = ejecutar(&[s(&a), s(&b)], &o());
        assert_eq!((r.copiados, r.errores), (3, 0));
        assert_eq!(listar(&a), vec!["sub/y.txt", "x.txt", "z.txt"]);
        assert_eq!(listar(&b), listar(&a));
        // idempotente
        assert_eq!(ejecutar(&[s(&a), s(&b)], &o()).copiados, 0);
    }
    #[test]
    fn tres_carpetas_todo_en_todas() {
        let t = tempfile::tempdir().unwrap(); let d: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| t.path().join(n)).collect();
        w(&d[0], "a.txt", "A"); w(&d[1], "b.txt", "B"); w(&d[2], "c.txt", "C");
        let r = ejecutar(&d.iter().map(|p| s(p)).collect::<Vec<_>>(), &o());
        assert_eq!((r.copiados, r.errores), (6, 0));
        for p in &d { assert_eq!(listar(p), vec!["a.txt", "b.txt", "c.txt"]); }
    }
    #[test]
    fn conflicto_conserva_las_dos_versiones_y_es_idempotente() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "f.txt", "version A"); w(&b, "f.txt", "version B distinta");
        let r = ejecutar(&[s(&a), s(&b)], &o());
        assert_eq!((r.copiados, r.conflictos, r.errores), (2, 2, 0));
        assert_eq!(fs::read_to_string(a.join("f.txt")).unwrap(), "version A");
        assert_eq!(fs::read_to_string(b.join("f.txt")).unwrap(), "version B distinta");
        assert_eq!(listar(&a).len(), 2); assert_eq!(listar(&b).len(), 2);
        let todo_a: Vec<String> = listar(&a).iter().map(|n| fs::read_to_string(a.join(n)).unwrap()).collect();
        assert!(todo_a.contains(&"version A".into()) && todo_a.contains(&"version B distinta".into()));
        for _ in 0..2 { assert_eq!(ejecutar(&[s(&a), s(&b)], &o()).copiados, 0, "repetir no multiplica copias"); }
        assert_eq!(listar(&a).len(), 2);
    }
    #[test]
    fn por_contenido_no_recopia_ficheros_renombrados() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "foto.jpg", "contenido"); w(&b, "otro_nombre.jpg", "contenido");
        let mut op = o(); op.contenido = true;
        assert_eq!(ejecutar(&[s(&a), s(&b)], &op).copiados, 0);
        assert_eq!(listar(&a), vec!["foto.jpg"]);
        // por ruta (sin contenido) se copian las dos
        assert_eq!(ejecutar(&[s(&a), s(&b)], &o()).copiados, 2);
    }
    #[test]
    fn simular_es_solo_analizar() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "x.txt", "1"); fs::create_dir_all(&b).unwrap();
        let d = analizar(&[s(&a), s(&b)], &o(), &AtomicBool::new(false), &lg());
        assert_eq!(d.len(), 1);
        assert!(listar(&b).is_empty());
    }
    #[test]
    fn reintenta_errores_transitorios_y_no_deja_parciales() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "x.txt", "dato"); fs::create_dir_all(&b).unwrap();
        let c = AtomicBool::new(false);
        let d = analizar(&[s(&a), s(&b)], &o(), &c, &lg());
        let n = Arc::new(AtomicUsize::new(0)); let n2 = n.clone();
        let cop: CopiadorFn = Arc::new(move |x, y| { if n2.fetch_add(1, Ordering::SeqCst) < 2 { fs::write(y, "par")?; Err(io::Error::new(io::ErrorKind::Other, "fallo transitorio")) } else { fs::copy(x, y).map(|_| ()) } });
        let r = sincronizar(&d, &o(), Some(cop), &c, &lg());
        assert_eq!((r.copiados, r.errores), (1, 0));
        assert_eq!(fs::read_to_string(b.join("x.txt")).unwrap(), "dato");
        assert!(!b.join("x.txt.tmp").exists());
        // si siempre falla: error y sin parcial
        let (a2, b2) = (t.path().join("a2"), t.path().join("b2"));
        w(&a2, "y.txt", "d"); fs::create_dir_all(&b2).unwrap();
        let d = analizar(&[s(&a2), s(&b2)], &o(), &c, &lg());
        let mala: CopiadorFn = Arc::new(|_, y| { fs::write(y, "x")?; Err(io::Error::new(io::ErrorKind::Other, "disco roto")) });
        let r = sincronizar(&d, &o(), Some(mala), &c, &lg());
        assert_eq!((r.copiados, r.errores), (0, 1));
        assert!(listar(&b2).is_empty());
    }
    #[test]
    fn copia_corrupta_se_detecta_y_no_se_publica() {
        let t = tempfile::tempdir().unwrap(); let (a, b) = (t.path().join("a"), t.path().join("b"));
        w(&a, "x.txt", "12345"); fs::create_dir_all(&b).unwrap();
        let c = AtomicBool::new(false);
        let d = analizar(&[s(&a), s(&b)], &o(), &c, &lg());
        let corrupta: CopiadorFn = Arc::new(|_, y| fs::write(y, "54321"));
        let r = sincronizar(&d, &o(), Some(corrupta), &c, &lg());
        assert_eq!((r.copiados, r.errores), (0, 1));
        assert!(!b.join("x.txt").exists());
    }
    #[test]
    fn menos_de_dos_carpetas_no_hace_nada_y_cancelar_para() {
        let t = tempfile::tempdir().unwrap();
        w(t.path(), "a/x", "1");
        assert!(analizar(&[s(&t.path().join("a"))], &o(), &AtomicBool::new(false), &lg()).is_empty());
        assert!(analizar(&[s(&t.path().join("a")), s(&t.path().join("no"))], &o(), &AtomicBool::new(false), &lg()).is_empty());
        w(t.path(), "b/y", "2");
        assert!(analizar(&[s(&t.path().join("a")), s(&t.path().join("b"))], &o(), &AtomicBool::new(true), &lg()).is_empty());
    }
}
