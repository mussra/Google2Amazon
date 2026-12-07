//! Port de la matriz A1-C11 de tests/test_matriz.py (feature/motor-reforzado).
//! Los casos que dependen de ADB (B2, B3, C4, C5 y la parte de volcado de B4) se portan en la
//! fase 4 junto con el cliente ADB; en B4 el volcado se sustituye por una carpeta ya "importada".
use filetime::{set_file_mtime, FileTime};
use organizador_core::config::AppConfig;
use organizador_core::duplicates::*;
use organizador_core::mirror::{MirrorEngine, Opciones, CUARENTENA};
use organizador_core::sync::*;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

type Logs = Arc<Mutex<Vec<(Nivel, String)>>>;

fn w(p: &Path, d: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, d).unwrap();
}
fn wm(p: &Path, d: &[u8], mtime: i64) {
    w(p, d);
    set_file_mtime(p, FileTime::from_unix_time(mtime, 0)).unwrap();
}
fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let q = e.path();
            if q.is_dir() { walk(&q, out) } else { out.push(q) }
        }
    }
}
/// ruta relativa -> contenido (sin la cuarentena del espejo)
fn ficheros(raiz: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut v = vec![];
    walk(raiz, &mut v);
    v.into_iter()
        .map(|x| (x.strip_prefix(raiz).unwrap().to_string_lossy().replace('\\', "/"), x))
        .filter(|(r, _)| !r.contains(CUARENTENA))
        .map(|(r, x)| (r, fs::read(x).unwrap()))
        .collect()
}
fn claves(raiz: &Path) -> Vec<String> { ficheros(raiz).keys().cloned().collect() }
fn valores(raiz: &Path) -> Vec<Vec<u8>> {
    let mut v: Vec<Vec<u8>> = ficheros(raiz).into_values().collect();
    v.sort();
    v
}
fn s(p: &Path) -> String { p.to_string_lossy().to_string() }
fn mtime(p: &Path) -> u64 {
    fs::metadata(p).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn sync_con(t: &Path, origenes: &[PathBuf], destino: &Path, extras: &[PathBuf], f: impl FnOnce(&mut AppConfig)) -> Logs {
    let logs: Logs = Arc::new(Mutex::new(vec![]));
    let mut cfg = AppConfig {
        origen: s(&origenes[0]),
        destino: s(destino),
        destinos_extra: extras.iter().map(|e| s(e)).collect::<Vec<_>>().join("\n"),
        origenes_extra: origenes[1..].iter().map(|e| s(e)).collect::<Vec<_>>().join("\n"),
        patron_renombrado: "{nombre_origen}".into(),
        chk_otros: true, // los tests usan extensiones que no son foto
        chk_videos: true,
        ..Default::default()
    };
    f(&mut cfg);
    let l = logs.clone();
    let mk_log = move || -> LogFn {
        let l = l.clone();
        Box::new(move |m, n| l.lock().unwrap().push((n, m.to_string())))
    };
    let mut eng = SyncEngineMulti::new(cfg, t.join("ck.json"), mk_log, || Box::new(|_| {}));
    eng.iniciar();
    logs
}
fn sync(t: &Path, origenes: &[PathBuf], destino: &Path, f: impl FnOnce(&mut AppConfig)) -> Logs {
    sync_con(t, origenes, destino, &[], f)
}
fn hay_error(l: &Logs) -> bool { l.lock().unwrap().iter().any(|(n, _)| *n == Nivel::Error) }

fn espejo(t: &Path, origen: &str, destinos: &[&str], f: impl FnOnce(&mut Opciones)) {
    let mut o = Opciones::default();
    f(&mut o);
    let d: Vec<String> = destinos.iter().map(|x| s(&t.join(x))).collect();
    MirrorEngine::new(&s(&t.join(origen)), &d, Box::new(|_, _| {}), o).ejecutar(None, false);
}

// ============================ A. EXISTENCIA (1 origen -> 1 destino) ============================
#[test]
fn a1_solo_en_origen_se_copia() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"A");
    sync(t, &[t.join("o")], &t.join("d"), |_| {});
    assert_eq!(claves(&t.join("d")), vec!["a.jpg"]);
    assert_eq!(fs::read(t.join("d/a.jpg")).unwrap(), b"A");
    assert_eq!(claves(&t.join("o")), vec!["a.jpg"]);
}

#[test]
fn a2_en_ambos_identico_no_duplica_ni_pisa() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"A");
    wm(&t.join("d/a.jpg"), b"A", 1000);
    sync(t, &[t.join("o")], &t.join("d"), |_| {});
    assert_eq!(claves(&t.join("d")), vec!["a.jpg"]);
    assert_eq!(mtime(&t.join("d/a.jpg")), 1000); // no se reescribió
}

#[test]
fn a3_en_ambos_distinto_renombrar_conserva_las_dos() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"NUEVO");
    w(&t.join("d/a.jpg"), b"VIEJO");
    sync(t, &[t.join("o")], &t.join("d"), |c| c.colision = "renombrar".into());
    let f = ficheros(&t.join("d"));
    assert_eq!(f["a.jpg"], b"VIEJO");
    assert_eq!(valores(&t.join("d")), vec![b"NUEVO".to_vec(), b"VIEJO".to_vec()]);
}

#[test]
fn a3b_en_ambos_distinto_omitir_deja_el_destino_intacto() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"NUEVO");
    w(&t.join("d/a.jpg"), b"VIEJO");
    sync(t, &[t.join("o")], &t.join("d"), |c| c.colision = "omitir".into());
    assert_eq!(ficheros(&t.join("d")).into_iter().collect::<Vec<_>>(), vec![("a.jpg".to_string(), b"VIEJO".to_vec())]);
}

#[test]
fn a4_solo_en_destino_se_mantiene_en_copia_y_en_mover() {
    for mover in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let t = d.path();
        w(&t.join("o/a.jpg"), b"A");
        w(&t.join("d/solo_destino.jpg"), b"S");
        sync(t, &[t.join("o")], &t.join("d"), |c| c.modo_mover = mover);
        assert_eq!(ficheros(&t.join("d"))["solo_destino.jpg"], b"S");
    }
}

#[test]
fn a5_mismo_contenido_otro_nombre_por_defecto_se_copia_y_con_opcion_se_salta() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/nuevo.jpg"), b"CONTENIDO");
    w(&t.join("d/otro_nombre.jpg"), b"CONTENIDO");
    sync(t, &[t.join("o")], &t.join("d"), |_| {});
    assert_eq!(claves(&t.join("d")), vec!["nuevo.jpg", "otro_nombre.jpg"]);
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/nuevo.jpg"), b"CONTENIDO");
    w(&t.join("d/otro_nombre.jpg"), b"CONTENIDO");
    sync(t, &[t.join("o")], &t.join("d"), |c| c.saltar_mismo_contenido = true);
    assert_eq!(claves(&t.join("d")), vec!["otro_nombre.jpg"]);
}

#[test]
fn a6_mover_con_contenido_ya_en_destino_borra_origen_solo_tras_verificar() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"A");
    w(&t.join("d/a.jpg"), b"A");
    sync(t, &[t.join("o")], &t.join("d"), |c| c.modo_mover = true);
    assert!(ficheros(&t.join("o")).is_empty());
    assert_eq!(claves(&t.join("d")), vec!["a.jpg"]);
}

#[test]
fn a7_espejo_destino_solo_se_mantiene_y_con_borrado_va_a_cuarentena() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a"), b"A");
    w(&t.join("d/solo"), b"S");
    espejo(t, "o", &["d"], |_| {});
    assert!(ficheros(&t.join("d")).contains_key("solo"));
    espejo(t, "o", &["d"], |o| o.borrar_sobrantes = true);
    assert!(!ficheros(&t.join("d")).contains_key("solo"));
    let mut v = vec![];
    walk(&t.join("d").join(CUARENTENA), &mut v);
    assert_eq!(v.iter().filter(|p| p.file_name().unwrap() == "solo").count(), 1);
}

#[test]
fn a8_espejo_en_ambos_distinto_actualiza_e_identico_no_toca() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    wm(&t.join("o/igual"), b"I", 500);
    wm(&t.join("d/igual"), b"I", 500);
    wm(&t.join("o/dif"), b"NUEVO", 900);
    wm(&t.join("d/dif"), b"viejo!!", 100);
    espejo(t, "o", &["d"], |_| {});
    let f = ficheros(&t.join("d"));
    assert_eq!(f["igual"], b"I");
    assert_eq!(f["dif"], b"NUEVO");
    assert_eq!(f.len(), 2);
}

// ============================ B1. 2 DISCOS -> 1 DISCO ============================
fn montar_b1(t: &Path) {
    w(&t.join("A/solo_a.jpg"), b"A1");
    w(&t.join("B/solo_b.jpg"), b"B1");
    w(&t.join("A/ambos_igual.jpg"), b"IGUAL");
    w(&t.join("B/ambos_igual.jpg"), b"IGUAL");
    w(&t.join("A/ambos_dist.jpg"), b"DE_A");
    w(&t.join("B/ambos_dist.jpg"), b"DE_B");
}

#[test]
fn b1a_cada_caso_de_existencia_entre_origenes_y_destino_vacio() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    montar_b1(t);
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |_| {});
    let f = ficheros(&t.join("D"));
    assert_eq!(f["solo_a.jpg"], b"A1");
    assert_eq!(f["solo_b.jpg"], b"B1");
    assert_eq!(f.keys().filter(|k| k.starts_with("ambos_igual")).count(), 1);
    let mut dist: Vec<Vec<u8>> = f.iter().filter(|(k, _)| k.starts_with("ambos_dist")).map(|(_, v)| v.clone()).collect();
    dist.sort();
    assert_eq!(dist, vec![b"DE_A".to_vec(), b"DE_B".to_vec()]); // ninguno se pierde
    assert_eq!(ficheros(&t.join("A"))["solo_a.jpg"], b"A1"); // orígenes intactos
}

#[test]
fn b1b_destino_ya_con_ficheros_idempotente() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    montar_b1(t);
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |_| {});
    let antes = ficheros(&t.join("D"));
    for e in fs::read_dir(t).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with("ck") && n.ends_with(".json") {
            fs::remove_file(e.path()).unwrap();
        }
    }
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |_| {});
    assert_eq!(ficheros(&t.join("D")), antes);
}

#[test]
fn b1c_mover_desde_dos_discos() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    montar_b1(t);
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |c| c.modo_mover = true);
    assert!(ficheros(&t.join("A")).is_empty());
    assert!(ficheros(&t.join("B")).is_empty());
    assert_eq!(ficheros(&t.join("D")).len(), 5); // 3 + las 2 versiones distintas
}

#[test]
fn b1d_patron_secuencial_sin_colisiones_entre_origenes() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    for i in 0..3 {
        w(&t.join(format!("A/a{i}.jpg")), format!("a{i}").as_bytes());
        w(&t.join(format!("B/b{i}.jpg")), format!("b{i}").as_bytes());
    }
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |c| c.patron_renombrado = "FOTO_{secuencial}".into());
    let esperado: Vec<String> = (1..=6).map(|i| format!("FOTO_000{i}.jpg")).collect();
    assert_eq!(claves(&t.join("D")), esperado);
}

#[test]
fn b1e_dos_discos_con_saltar_mismo_contenido_no_duplica_con_secuencial() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("A/x.jpg"), b"MISMO");
    w(&t.join("B/y.jpg"), b"MISMO");
    sync(t, &[t.join("A"), t.join("B")], &t.join("D"), |c| {
        c.patron_renombrado = "FOTO_{secuencial}".into();
        c.saltar_mismo_contenido = true;
    });
    assert_eq!(ficheros(&t.join("D")).len(), 1);
}

#[test]
fn b1f_origen_ilegible_no_impide_el_otro() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("B/b.jpg"), b"B");
    let logs = sync(t, &[t.join("NO_EXISTE"), t.join("B")], &t.join("D"), |_| {});
    assert_eq!(claves(&t.join("D")), vec!["b.jpg"]);
    assert!(hay_error(&logs));
}

#[test]
fn b1g_origen_igual_a_destino_o_dentro_rechazado() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("A/a.jpg"), b"A");
    w(&t.join("D/x.jpg"), b"X");
    let logs = sync(t, &[t.join("A"), t.join("D")], &t.join("D"), |_| {}); // el 2º origen es el propio destino
    assert!(logs.lock().unwrap().iter().any(|(_, m)| m.contains("no puede")));
    assert_eq!(claves(&t.join("D")), vec!["a.jpg", "x.jpg"]);
}

// ============================ B4. (origen ya importado) -> 2 DISCOS ============================
const STAGING: &str = "D1_android_staging";

#[test]
fn b4a_no_existe_en_ninguno_se_copia_a_los_dos_verificado() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join(STAGING).join("M/DCIM/a.jpg"), b"A");
    w(&t.join(STAGING).join("M/DCIM/b.jpg"), b"BB");
    sync_con(t, &[t.join(STAGING)], &t.join("D1"), &[t.join("D2")], |c| c.verificar_copia = "hash".into());
    for dd in ["D1", "D2"] {
        assert_eq!(valores(&t.join(dd)), vec![b"A".to_vec(), b"BB".to_vec()], "{dd}");
    }
}

#[test]
fn b4b_existe_en_un_disco_y_en_el_otro_no() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join(STAGING).join("a.jpg"), b"A");
    w(&t.join("D1/a.jpg"), b"A"); // ya en D1, no en D2
    sync_con(t, &[t.join(STAGING)], &t.join("D1"), &[t.join("D2")], |_| {});
    assert_eq!(claves(&t.join("D1")), vec!["a.jpg"]);
    assert_eq!(claves(&t.join("D2")), vec!["a.jpg"]);
}

#[test]
fn b4c_existe_distinto_en_un_disco_se_conservan_ambas_versiones() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join(STAGING).join("a.jpg"), b"DEL_MOVIL");
    w(&t.join("D2/a.jpg"), b"OTRA_COSA"); // distinto en D2
    sync_con(t, &[t.join(STAGING)], &t.join("D1"), &[t.join("D2")], |_| {});
    assert_eq!(ficheros(&t.join("D1"))["a.jpg"], b"DEL_MOVIL");
    assert_eq!(valores(&t.join("D2")), vec![b"DEL_MOVIL".to_vec(), b"OTRA_COSA".to_vec()]);
}

#[test]
fn b4d_solo_en_destino_se_mantiene_y_el_origen_no_se_toca() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join(STAGING).join("a.jpg"), b"A");
    w(&t.join("D1/solo_d1.jpg"), b"S1");
    w(&t.join("D2/solo_d2.jpg"), b"S2");
    sync_con(t, &[t.join(STAGING)], &t.join("D1"), &[t.join("D2")], |_| {});
    assert_eq!(ficheros(&t.join("D1"))["solo_d1.jpg"], b"S1");
    assert_eq!(ficheros(&t.join("D2"))["solo_d2.jpg"], b"S2");
    assert_eq!(ficheros(&t.join(STAGING)).len(), 1);
}

#[test]
fn b4e_un_disco_lleno_no_borra_nada_del_origen() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join(STAGING).join("a.jpg"), b"A");
    let d2 = s(&t.join("D2"));
    let cop: CopiadorFn = Box::new(move |a, b| {
        if b.to_string_lossy().contains(&d2) {
            Err(io::Error::new(io::ErrorKind::Other, "disco lleno"))
        } else {
            copia_estandar(a, b)
        }
    });
    // el copiador inyectable se pasa al SyncEngine directamente (SyncEngineMulti usa el estándar)
    let cfg = AppConfig {
        origen: s(&t.join(STAGING)),
        destino: s(&t.join("D1")),
        destinos_extra: s(&t.join("D2")),
        patron_renombrado: "{nombre_origen}".into(),
        chk_otros: true,
        modo_mover: true,
        ..Default::default()
    };
    let logs: Logs = Arc::new(Mutex::new(vec![]));
    let l = logs.clone();
    let mut eng = SyncEngine::new(cfg, t.join("ck.json"), Box::new(move |m, n| l.lock().unwrap().push((n, m.to_string()))), Box::new(|_| {}))
        .con_copiador(cop);
    eng.iniciar();
    assert_eq!(ficheros(&t.join(STAGING)).len(), 1); // el volcado intermedio se conserva
    assert!(hay_error(&logs));
}

#[test]
fn b4f_espejo_de_carpeta_importada_a_dos_discos_con_estados_distintos() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    wm(&t.join("S/a"), b"A", 100);
    wm(&t.join("S/b"), b"B", 100);
    wm(&t.join("D1/a"), b"A", 100); // D1 ya tiene a
    wm(&t.join("D2/b"), b"viejo", 5); // D2 tiene b distinto y un extra
    w(&t.join("D2/extra"), b"E");
    espejo(t, "S", &["D1", "D2"], |_| {});
    let f1 = ficheros(&t.join("D1"));
    assert_eq!((f1["a"].clone(), f1["b"].clone(), f1.len()), (b"A".to_vec(), b"B".to_vec(), 2));
    let f2 = ficheros(&t.join("D2"));
    assert_eq!((f2["a"].clone(), f2["b"].clone(), f2["extra"].clone(), f2.len()), (b"A".to_vec(), b"B".to_vec(), b"E".to_vec(), 3));
}

// ============================ C. TAMAÑOS (vacío / pequeño / grande) ============================
fn grande() -> Vec<u8> {
    // 20 MiB pseudoaleatorios deterministas (xorshift), sin depender de `rand`
    let mut x: u64 = 0x9E3779B97F4A7C15;
    (0..20 * 1024 * 1024)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}
fn casos() -> Vec<(&'static str, Vec<u8>)> {
    vec![("vacio.bin", vec![]), ("pequeno.bin", b"x".to_vec()), ("grande.bin", grande())]
}
fn casos_map() -> BTreeMap<String, Vec<u8>> {
    casos().into_iter().map(|(n, d)| (n.to_string(), d)).collect()
}

#[test]
fn c1_copia_y_verificacion_hash_de_vacio_pequeno_grande() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    for (n, dat) in casos() {
        w(&t.join("o").join(n), &dat);
    }
    sync(t, &[t.join("o")], &t.join("d"), |c| c.verificar_copia = "hash".into());
    assert_eq!(ficheros(&t.join("d")), casos_map());
}

#[test]
fn c2_mover_vacio_pequeno_grande_borra_origen_tras_verificar() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    for (n, dat) in casos() {
        w(&t.join("o").join(n), &dat);
    }
    sync_con(t, &[t.join("o")], &t.join("d"), &[t.join("d2")], |c| c.modo_mover = true);
    assert!(ficheros(&t.join("o")).is_empty());
    assert_eq!(ficheros(&t.join("d")), casos_map());
    assert_eq!(ficheros(&t.join("d2")), casos_map());
}

#[test]
fn c3_vacios_con_mismo_contenido_no_se_saltan_aunque_este_activa_la_opcion() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/__init__.py"), b"");
    w(&t.join("d/otro.txt"), b"");
    sync(t, &[t.join("o")], &t.join("d"), |c| c.saltar_mismo_contenido = true);
    assert_eq!(claves(&t.join("d")), vec!["__init__.py", "otro.txt"]);
}

#[test]
fn c6_espejo_vacio_pequeno_grande_y_cambio_de_vacio_a_contenido() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    for (n, dat) in casos() {
        wm(&t.join("o").join(n), &dat, 100);
    }
    espejo(t, "o", &["d"], |_| {});
    assert_eq!(ficheros(&t.join("d")), casos_map());
    wm(&t.join("o/vacio.bin"), b"YA NO VACIO", 200);
    espejo(t, "o", &["d"], |_| {});
    assert_eq!(ficheros(&t.join("d"))["vacio.bin"], b"YA NO VACIO");
}

fn dup(t: &Path, f: impl FnOnce(&mut DuplicateOptions)) -> Vec<Vec<FileNode>> {
    let mut o = DuplicateOptions { incluir_otros: true, ..Default::default() };
    f(&mut o);
    buscar_duplicados(&[s(&t.join("o"))], &o, &AtomicBool::new(false), &|_| {}).0
}
fn grupos(g: &[Vec<FileNode>]) -> Vec<Vec<String>> {
    let mut v: Vec<Vec<String>> = g
        .iter()
        .map(|x| {
            let mut n: Vec<String> = x.iter().map(|f| f.path.rsplit('/').next().unwrap().to_string()).collect();
            n.sort();
            n
        })
        .collect();
    v.sort();
    v
}
fn g(x: &[&[&str]]) -> Vec<Vec<String>> {
    x.iter().map(|a| a.iter().map(|s| s.to_string()).collect()).collect()
}

#[test]
fn c7_duplicados_vacios_se_ignoran_por_defecto_en_modo_tamano_y_completo() {
    for modo in [Modo::Tamano, Modo::Completo] {
        let d = tempfile::tempdir().unwrap();
        let t = d.path();
        w(&t.join("o/v1"), b"");
        w(&t.join("o/v2"), b"");
        w(&t.join("o/p1"), b"x");
        w(&t.join("o/p2"), b"x");
        let r = dup(t, |o| o.modo_criba = modo);
        assert_eq!(grupos(&r), g(&[&["p1", "p2"]]), "{modo:?}");
    }
}

#[test]
fn c8_duplicados_vacios_incluidos_si_se_pide() {
    for modo in [Modo::Tamano, Modo::Completo] {
        let d = tempfile::tempdir().unwrap();
        let t = d.path();
        w(&t.join("o/v1"), b"");
        w(&t.join("o/v2"), b"");
        w(&t.join("o/unico"), b"x");
        let r = dup(t, |o| {
            o.modo_criba = modo;
            o.incluir_vacios = true;
        });
        assert_eq!(grupos(&r), g(&[&["v1", "v2"]]), "{modo:?}");
    }
}

#[test]
fn c9_vacio_unico_no_forma_grupo_y_vacio_no_se_confunde_con_pequeno() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/v1"), b"");
    w(&t.join("o/p"), b"\x00");
    let r = dup(t, |o| o.incluir_vacios = true);
    assert!(r.is_empty());
}

#[test]
fn c10_duplicados_grandes_identicos_y_casi_identicos() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    let gr = grande();
    let mut casi = gr.clone();
    let m = casi.len() / 2;
    casi[m] ^= 0xFF;
    w(&t.join("o/g1"), &gr);
    w(&t.join("o/g2"), &gr);
    w(&t.join("o/g3"), &casi);
    for modo in [Modo::Tamano, Modo::Completo] {
        let r = dup(t, |o| o.modo_criba = modo);
        assert_eq!(grupos(&r), g(&[&["g1", "g2"]]), "{modo:?}");
    }
}

#[test]
fn c11_mascaras_y_vacios_en_duplicados_no_rompen() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.tmp"), b"");
    w(&t.join("o/b.tmp"), b"");
    let r = dup(t, |o| {
        o.incluir_vacios = true;
        o.mascara_excluir = "*.tmp".into();
    });
    assert!(r.is_empty());
}
