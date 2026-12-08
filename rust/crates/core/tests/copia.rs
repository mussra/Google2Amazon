//! Port de tests/test_multidestino.py y de los casos de copia de test_casos_uso.py.
use filetime::{set_file_mtime, FileTime};
use organizador_core::config::AppConfig;
use organizador_core::sync::*;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Logs = Arc<Mutex<Vec<(Nivel, String)>>>;

pub fn tree(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = walk(p).into_iter().map(|x| x.strip_prefix(p).unwrap().to_string_lossy().replace('\\', "/")).collect();
    v.sort();
    v
}
fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let q = e.path();
            if q.is_dir() {
                out.extend(walk(&q));
            } else {
                out.push(q);
            }
        }
    }
    out
}
fn w(p: &Path, d: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, d).unwrap();
}
fn mk_logs() -> (Logs, LogFn) {
    let logs: Logs = Arc::new(Mutex::new(vec![]));
    let l2 = logs.clone();
    (logs, Box::new(move |m, n| l2.lock().unwrap().push((n, m.to_string()))))
}
fn sp(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

struct R {
    t: tempfile::TempDir,
    logs: Logs,
    eng: SyncEngine,
}
impl R {
    fn o(&self) -> PathBuf { self.t.path().join("o") }
    fn d(&self, n: &str) -> PathBuf { self.t.path().join(n) }
}

fn montar(files: &[(&str, &[u8])], f: impl FnOnce(&mut AppConfig, &Path)) -> (tempfile::TempDir, AppConfig) {
    let t = tempfile::tempdir().unwrap();
    let o = t.path().join("o");
    fs::create_dir_all(&o).unwrap();
    for (n, d) in files {
        w(&o.join(n), d);
    }
    let mut cfg = AppConfig { origen: sp(&o), destino: sp(&t.path().join("d1")), patron_renombrado: "{nombre_origen}".into(), ..Default::default() };
    f(&mut cfg, t.path());
    (t, cfg)
}

fn run(files: &[(&str, &[u8])], f: impl FnOnce(&mut AppConfig, &Path)) -> R {
    run_con(files, f, None)
}
fn run_con(files: &[(&str, &[u8])], f: impl FnOnce(&mut AppConfig, &Path), cop: Option<CopiadorFn>) -> R {
    let (t, cfg) = montar(files, f);
    let (logs, lf) = mk_logs();
    let mut eng = SyncEngine::new(cfg, t.path().join("ck.json"), lf, Box::new(|_| {}));
    if let Some(c) = cop {
        eng = eng.con_copiador(c);
    }
    eng.iniciar();
    R { t, logs, eng }
}
fn hay_error(r: &R) -> bool { r.logs.lock().unwrap().iter().any(|(n, _)| *n == Nivel::Error) }

#[test]
fn copia_a_tres_destinos() {
    let r = run(&[("a.jpg", b"A"), ("s/b.jpg", b"BB")], |c, t| {
        c.destinos_extra = format!("{}\n{}", sp(&t.join("d2")), sp(&t.join("d3")));
        c.verificar_copia = "hash".into();
    });
    for d in ["d1", "d2", "d3"] {
        assert_eq!(tree(&r.d(d)), vec!["a.jpg", "b.jpg"], "{d}");
    }
    assert_eq!(tree(&r.o()).len(), 2);
}

#[test]
fn mover_borra_origen_solo_si_todos_ok() {
    let r = run(&[("a.jpg", b"A")], |c, t| {
        c.destinos_extra = sp(&t.join("d2"));
        c.modo_mover = true;
    });
    assert!(tree(&r.o()).is_empty());
    assert_eq!(tree(&r.d("d1")), vec!["a.jpg"]);
    assert_eq!(tree(&r.d("d2")), vec!["a.jpg"]);
}

#[test]
fn fallo_en_destino_extra_no_borra_origen_ni_marca_checkpoint() {
    let cop: CopiadorFn = Box::new(|a, b| {
        if b.to_string_lossy().contains("d2") {
            Err(io::Error::new(io::ErrorKind::Other, "disco lleno"))
        } else {
            copia_estandar(a, b)
        }
    });
    let r = run_con(&[("a.jpg", b"A")], |c, t| {
        c.destinos_extra = sp(&t.join("d2"));
        c.modo_mover = true;
    }, Some(cop));
    assert_eq!(tree(&r.o()), vec!["a.jpg"]);
    assert!(hay_error(&r));
    assert!(tree(&r.d("d2")).is_empty());
    assert_eq!(r.eng.resumen.copiados, 0);
}

#[test]
fn copia_corrupta_en_extra_detectada() {
    let cop: CopiadorFn = Box::new(|a, b| {
        copia_estandar(a, b)?;
        if b.to_string_lossy().contains("d2") {
            fs::write(b, b"X")?;
        }
        Ok(())
    });
    let r = run_con(&[("a.jpg", b"A")], |c, t| {
        c.destinos_extra = sp(&t.join("d2"));
        c.modo_mover = true;
        c.verificar_copia = "hash".into();
    }, Some(cop));
    assert_eq!(tree(&r.o()), vec!["a.jpg"]);
    assert!(tree(&r.d("d2")).is_empty());
}

#[test]
fn destino_dentro_del_origen_se_rechaza() {
    let r = run(&[("a.jpg", b"A")], |c, t| c.destinos_extra = sp(&t.join("o").join("copia")));
    assert!(tree(&r.d("d1")).is_empty());
    assert!(r.logs.lock().unwrap().iter().any(|(_, m)| m.contains("no puede")));
}

#[test]
fn destinos_repetidos_se_rechazan() {
    let r = run(&[("a.jpg", b"A")], |c, t| c.destinos_extra = sp(&t.join("d1")));
    assert!(tree(&r.d("d1")).is_empty());
}

#[test]
fn mascaras_en_copia() {
    let r = run(&[("a.jpg", b"A"), ("b.png", b"B"), ("c_thumb.jpg", b"C")], |c, _| {
        c.mascara_incluir = "*.jpg;*.png".into();
        c.mascara_excluir = "*_thumb.*".into();
    });
    assert_eq!(tree(&r.d("d1")), vec!["a.jpg", "b.png"]);
}

#[test]
fn reintento_idempotente_con_destino_identico() {
    let r = run(&[("a.jpg", b"A")], |c, t| c.destinos_extra = sp(&t.join("d2")));
    let (_, lf) = mk_logs();
    let mut e2 = SyncEngine::new(r.eng.cfg.clone(), r.t.path().join("otro.json"), lf, Box::new(|_| {}));
    e2.iniciar();
    assert_eq!(tree(&r.d("d2")).len(), 1);
}

#[test]
fn unico_destino_sigue_funcionando() {
    let r = run(&[("a.jpg", b"A")], |_, _| {});
    assert_eq!(tree(&r.d("d1")), vec!["a.jpg"]);
}

#[test]
fn secuencial_correlativo_con_carpetas_por_fecha() {
    let (t, cfg) = montar(&(0..5).map(|_| ("", &b""[..])).take(0).collect::<Vec<_>>(), |c, _| {
        c.patron_renombrado = "{año}/{mes}/FOTO_{secuencial}".into();
    });
    let o = t.path().join("o");
    for i in 0..5 {
        let p = o.join(format!("f{i}.jpg"));
        w(&p, format!("x{i}").as_bytes());
        set_file_mtime(&p, FileTime::from_unix_time(1_700_000_000, 0)).unwrap();
    }
    let (_, lf) = mk_logs();
    SyncEngine::new(cfg, t.path().join("c.json"), lf, Box::new(|_| {})).iniciar();
    let mut nombres: Vec<String> = tree(&t.path().join("d1")).into_iter().map(|p| p.rsplit('/').next().unwrap().to_string()).collect();
    nombres.sort();
    assert_eq!(nombres, (1..=5).map(|i| format!("FOTO_000{i}.jpg")).collect::<Vec<_>>());
}

fn eng(patron: &str, f: impl FnOnce(&mut AppConfig)) -> (tempfile::TempDir, AppConfig) {
    montar(&[], |c, _| {
        c.patron_renombrado = patron.into();
        f(c)
    })
}

fn lanzar(t: &tempfile::TempDir, cfg: &AppConfig, ck: &str) -> SyncEngine {
    let (_, lf) = mk_logs();
    let mut e = SyncEngine::new(cfg.clone(), t.path().join(ck), lf, Box::new(|_| {}));
    e.iniciar();
    e
}

#[test]
fn copiar_por_defecto_no_borra_y_sin_colisiones() {
    assert!(!AppConfig::default().modo_mover);
    assert!(!AppConfig::default().android_borrar_tras_verificar);
    let (t, cfg) = eng("ARCHIVO_{secuencial}", |_| {});
    for i in 0..30 {
        w(&t.path().join("o").join(format!("f{i}.jpg")), format!("c{i}").as_bytes());
    }
    lanzar(&t, &cfg, "c.json");
    assert_eq!(tree(&t.path().join("o")).len(), 30);
    assert_eq!(tree(&t.path().join("d1")).len(), 30);
}

#[test]
fn segunda_pasada_con_ficheros_previos_sigue_secuencia() {
    let (t, cfg) = eng("ARCHIVO_{secuencial}", |_| {});
    w(&t.path().join("o/a.jpg"), b"1");
    lanzar(&t, &cfg, "c.json");
    w(&t.path().join("o/b.jpg"), b"2");
    lanzar(&t, &cfg, "otro.json");
    let n = tree(&t.path().join("d1"));
    assert_eq!(n.len(), 3, "{n:?}");
    let mut u = n.clone();
    u.dedup();
    assert_eq!(u.len(), 3);
}

#[test]
fn mover_borra_solo_si_identico() {
    let (t, cfg) = eng("ARCHIVO_{secuencial}", |c| c.modo_mover = true);
    w(&t.path().join("o/a.jpg"), b"AAA");
    lanzar(&t, &cfg, "c.json");
    assert!(tree(&t.path().join("o")).is_empty());
    assert_eq!(tree(&t.path().join("d1")).len(), 1);
}

#[test]
fn mover_no_borra_si_copia_corrupta() {
    let (t, cfg) = eng("ARCHIVO_{secuencial}", |c| {
        c.modo_mover = true;
        c.copia_atomica = false;
    });
    w(&t.path().join("o/a.jpg"), b"AAA");
    let (_, lf) = mk_logs();
    let cop: CopiadorFn = Box::new(|a, b| {
        copia_estandar(a, b)?;
        fs::write(b, b"AAX")
    });
    SyncEngine::new(cfg, t.path().join("c.json"), lf, Box::new(|_| {})).con_copiador(cop).iniciar();
    assert!(t.path().join("o/a.jpg").exists());
}

#[test]
fn dry_run_no_toca_nada() {
    let (t, cfg) = eng("ARCHIVO_{secuencial}", |c| {
        c.dry_run = true;
        c.modo_mover = true;
    });
    w(&t.path().join("o/a.jpg"), b"AAA");
    lanzar(&t, &cfg, "c.json");
    assert!(t.path().join("o/a.jpg").exists());
    assert!(tree(&t.path().join("d1")).is_empty());
}

#[test]
fn varios_origenes_a_un_destino() {
    let (t, mut cfg) = montar(&[("a.jpg", b"A")], |_, _| {});
    w(&t.path().join("o2/b.jpg"), b"B");
    cfg.origenes_extra = sp(&t.path().join("o2"));
    let mut m = SyncEngineMulti::new(cfg, t.path().join("ck.json"), || mk_logs().1, || Box::new(|_| {}));
    let r = m.iniciar();
    assert_eq!(r.errores, 0);
    assert_eq!(tree(&t.path().join("d1")), vec!["a.jpg", "b.jpg"]);
}

#[test]
fn colision_distinta_se_renombra_sin_pisar_y_es_idempotente() {
    let (t, cfg) = montar(&[("a.jpg", b"NUEVO")], |_, _| {});
    w(&t.path().join("d1/a.jpg"), b"VIEJO");
    lanzar(&t, &cfg, "c1.json");
    let n1 = tree(&t.path().join("d1"));
    assert_eq!(n1.len(), 2, "{n1:?}");
    assert_eq!(fs::read(t.path().join("d1/a.jpg")).unwrap(), b"VIEJO");
    lanzar(&t, &cfg, "c2.json"); // repetir no multiplica ficheros
    assert_eq!(tree(&t.path().join("d1")).len(), 2);
}

#[test]
fn colision_omitir() {
    let (t, cfg) = montar(&[("a.jpg", b"NUEVO")], |c, _| c.colision = "omitir".into());
    w(&t.path().join("d1/a.jpg"), b"VIEJO");
    let e = lanzar(&t, &cfg, "c.json");
    assert_eq!(tree(&t.path().join("d1")), vec!["a.jpg"]);
    assert_eq!(e.resumen.omitidos, 1);
}

#[test]
fn saltar_mismo_contenido_con_otro_nombre() {
    let (t, cfg) = montar(&[("a.jpg", b"CONTENIDO")], |c, _| c.saltar_mismo_contenido = true);
    w(&t.path().join("d1/otro_nombre.jpg"), b"CONTENIDO");
    lanzar(&t, &cfg, "c.json");
    assert_eq!(tree(&t.path().join("d1")), vec!["otro_nombre.jpg"]);
}

#[test]
fn origen_inexistente_da_error_y_no_crea_nada() {
    let (t, mut cfg) = montar(&[], |_, _| {});
    cfg.origen = sp(&t.path().join("noexiste"));
    let e = lanzar(&t, &cfg, "c.json");
    assert_eq!(e.resumen.errores, 1);
}

#[test]
fn reanuda_con_checkpoint() {
    let (t, cfg) = montar(&[("a.jpg", b"A"), ("b.jpg", b"B")], |_, _| {});
    // primera pasada interrumpida tras 1 fichero
    let (_, lf) = mk_logs();
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n2 = n.clone();
    let mut e = SyncEngine::new(cfg.clone(), t.path().join("ck.json"), lf, Box::new(move |_| {
        n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let flag = e.activo.clone();
    let cop: CopiadorFn = Box::new(move |a, b| {
        let r = copia_estandar(a, b);
        flag.store(false, std::sync::atomic::Ordering::SeqCst); // simula Detener tras la primera
        r
    });
    e = e.con_copiador(cop);
    e.iniciar();
    assert!(t.path().join("ck.json").exists(), "el checkpoint se guarda al detener");
    let e2 = lanzar(&t, &cfg, "ck.json");
    assert_eq!(tree(&t.path().join("d1")), vec!["a.jpg", "b.jpg"]);
    assert!(e2.resumen.copiados <= 1);
}

#[test]
fn renombrado_por_ruta_conserva_subcarpetas_con_barras_normalizadas() {
    let (t, cfg) = eng("{ruta}/{nombre_origen}", |_| {});
    let o = t.path().join("o");
    w(&o.join("viaje").join("dia1").join("a.jpg"), b"A");
    w(&o.join("raiz.jpg"), b"R");
    let (_, lf) = mk_logs();
    SyncEngine::new(cfg, t.path().join("c.json"), lf, Box::new(|_| {})).iniciar();
    let mut v = tree(&t.path().join("d1"));
    v.sort();
    assert_eq!(v, vec!["raiz.jpg", "viaje/dia1/a.jpg"]);
}

#[test]
fn patron_fecha_hora_nombra_por_mtime_y_en_colision_no_pisa() {
    let (t, cfg) = eng("{fecha_hora}", |_| {});
    let o = t.path().join("o");
    for (n, c) in [("a.jpg", "uno"), ("b.jpg", "dos distinto")] {
        let p = o.join(n);
        w(&p, c.as_bytes());
        set_file_mtime(&p, FileTime::from_unix_time(1_662_706_288, 0)).unwrap();
    }
    let (_, lf) = mk_logs();
    SyncEngine::new(cfg, t.path().join("c.json"), lf, Box::new(|_| {})).iniciar();
    let esp = organizador_core::naming::nombre_por_fecha(1_662_706_288);
    let v = tree(&t.path().join("d1"));
    assert_eq!(v.len(), 2, "{v:?}");
    assert!(v.iter().all(|n| n.starts_with(&esp) && n.ends_with(".jpg")), "{v:?}");
    assert!(v.contains(&format!("{esp}.jpg")), "uno conserva el nombre limpio: {v:?}");
    // mtime conservado en la copia
    let m = std::fs::metadata(t.path().join("d1").join(format!("{esp}.jpg"))).unwrap().modified().unwrap();
    assert_eq!(FileTime::from_system_time(m).unix_seconds(), 1_662_706_288);
}

#[test]
fn directorio_correcto_plantilla_por_fecha_mejor() {
    let (t, cfg) = montar(&[("IMG_X.jpg", b"A"), ("2004-01-06_DSC1.jpg", b"B"), ("2004-01-06-2004-01-06_DSC2.jpg", b"C"), ("1980-01-02_old.jpg", b"D"), ("20190203_foto.jpg", b"E")], |c, _| {
        c.patron_renombrado = "{año}_{mes}_{dia}/{fecha}_{nombre_limpio}".into();
        c.fecha_origen = "mejor".into();
    });
    set_file_mtime(t.path().join("o/IMG_X.jpg"), FileTime::from_unix_time(1_588_723_200, 0)).ok(); // 2020-05-06
    lanzar(&t, &cfg, "c.json");
    let d = tree(&t.path().join("d1"));
    assert!(d.contains(&"2004_01_06/2004-01-06_DSC1.jpg".to_string()), "{d:?}");
    assert!(d.contains(&"2004_01_06/2004-01-06_DSC2.jpg".to_string()), "doble fecha -> una sola: {d:?}");
    assert!(d.contains(&"2019_02_03/2019-02-03_foto.jpg".to_string()), "{d:?}");
    assert!(d.contains(&"sin_fecha/1980-01-02_old.jpg".to_string()), "{d:?}");
    assert!(d.iter().any(|x| x.starts_with("2020_05_0") && x.ends_with("_IMG_X.jpg")), "{d:?}");
    // idempotente: segunda pasada no duplica
    lanzar(&t, &cfg, "c.json");
    assert_eq!(tree(&t.path().join("d1")).len(), 5);
}
