//! Port de tests/test_espejo.py (12 casos).
use filetime::{set_file_mtime, FileTime};
use organizador_core::mirror::*;
use organizador_core::sync::{copia_estandar, CopiadorFn};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn w(p: &Path, d: &[u8], mtime: Option<i64>) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, d).unwrap();
    if let Some(m) = mtime {
        set_file_mtime(p, FileTime::from_unix_time(m, 0)).unwrap();
    }
}
fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let q = e.path();
            if q.is_dir() { walk(&q, out) } else { out.push(q) }
        }
    }
}
fn tree(p: &Path) -> Vec<String> {
    let mut v = vec![];
    walk(p, &mut v);
    let mut r: Vec<String> = v.into_iter().map(|x| x.strip_prefix(p).unwrap().to_string_lossy().replace('\\', "/")).filter(|s| !s.contains(CUARENTENA)).collect();
    r.sort();
    r
}
fn s(p: &Path) -> String { p.to_string_lossy().to_string() }
fn eng(t: &Path, dos: bool, f: impl FnOnce(&mut Opciones)) -> MirrorEngine {
    let mut o = Opciones::default();
    f(&mut o);
    let mut d = vec![s(&t.join("d1"))];
    if dos { d.push(s(&t.join("d2"))); }
    MirrorEngine::new(&s(&t.join("o")), &d, Box::new(|_, _| {}), o)
}

#[test]
fn copia_nuevos_actualiza_y_es_idempotente() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", Some(1000));
    w(&t.join("o/s/b.txt"), b"BB", Some(1000));
    let r = eng(t, false, |_| {}).ejecutar(None, false);
    assert_eq!((r.copiados, r.errores), (2, 0));
    assert_eq!(tree(&t.join("d1")), vec!["a.txt", "s/b.txt"]);
    let mt = fs::metadata(t.join("d1/a.txt")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert_eq!(mt, 1000);
    let r2 = eng(t, false, |_| {}).ejecutar(None, false);
    assert_eq!((r2.copiados, r2.actualizados, r2.iguales), (0, 0, 2));
    w(&t.join("o/a.txt"), b"AAAA", Some(2000));
    let r3 = eng(t, false, |_| {}).ejecutar(None, false);
    assert_eq!(r3.actualizados, 1);
    assert_eq!(fs::read(t.join("d1/a.txt")).unwrap(), b"AAAA");
}

#[test]
fn sobrantes_no_se_tocan_por_defecto() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d1/viejo.txt"), b"V", None);
    let r = eng(t, false, |_| {}).ejecutar(None, false);
    assert_eq!(r.borrados, 0);
    assert!(t.join("d1/viejo.txt").exists());
}

#[test]
fn borrar_sobrantes_cuarentena_reversible() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d1/sub/viejo.txt"), b"V", None);
    let r = eng(t, false, |o| o.borrar_sobrantes = true).ejecutar(None, false);
    assert_eq!(r.borrados, 1);
    assert!(!t.join("d1/sub").exists());
    let mut v = vec![];
    walk(&t.join("d1").join(CUARENTENA), &mut v);
    let q: Vec<_> = v.iter().filter(|p| p.file_name().unwrap() == "viejo.txt").collect();
    assert_eq!(q.len(), 1);
    assert_eq!(fs::read(q[0]).unwrap(), b"V");
    let r2 = eng(t, false, |o| o.borrar_sobrantes = true).ejecutar(None, false);
    assert_eq!((r2.borrados, r2.errores), (0, 0));
}

#[test]
fn borrado_permanente() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d1/viejo.txt"), b"V", None);
    eng(t, false, |o| { o.borrar_sobrantes = true; o.modo_borrado = ModoBorrado::Permanente; }).ejecutar(None, false);
    assert_eq!(tree(&t.join("d1")), vec!["a.txt"]);
    assert!(!t.join("d1").join(CUARENTENA).exists());
}

#[test]
fn origen_vacio_no_vacia_el_destino() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    fs::create_dir_all(t.join("o")).unwrap();
    w(&t.join("d1/importante.txt"), b"I", None);
    let r = eng(t, false, |o| o.borrar_sobrantes = true).ejecutar(None, false);
    assert!(r.errores > 0);
    assert!(t.join("d1/importante.txt").exists());
}

#[test]
fn origen_inexistente() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("d1/importante.txt"), b"I", None);
    let r = eng(t, false, |o| o.borrar_sobrantes = true).ejecutar(None, false);
    assert!(r.errores > 0);
    assert!(t.join("d1/importante.txt").exists());
}

#[test]
fn simulacion_no_toca_nada() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d1/viejo.txt"), b"V", None);
    let e = eng(t, false, |o| o.borrar_sobrantes = true);
    let plan = e.planificar();
    assert_eq!((plan.cuenta("copiar"), plan.cuenta("borrar")), (1, 1));
    e.ejecutar(Some(plan), true);
    assert_eq!(tree(&t.join("d1")), vec!["viejo.txt"]);
}

#[test]
fn dos_destinos() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d2/otro.txt"), b"O", None);
    let r = eng(t, true, |o| { o.borrar_sobrantes = true; o.modo_borrado = ModoBorrado::Permanente; }).ejecutar(None, false);
    assert_eq!(tree(&t.join("d1")), vec!["a.txt"]);
    assert_eq!(tree(&t.join("d2")), vec!["a.txt"]);
    assert_eq!(r.borrados, 1);
}

#[test]
fn comparar_por_contenido_detecta_mismo_tamano_y_fecha() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.bin"), b"AAAA", Some(5000));
    w(&t.join("d1/a.bin"), b"AAAB", Some(5000));
    assert_eq!(eng(t, false, |_| {}).planificar().cuenta("actualizar"), 0);
    assert_eq!(eng(t, false, |o| o.comparar_contenido = true).planificar().cuenta("actualizar"), 1);
}

#[test]
fn mascaras_no_copian_ni_borran() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.jpg"), b"A", None);
    w(&t.join("o/b.tmp"), b"T", None);
    w(&t.join("d1/c.tmp"), b"C", None);
    eng(t, false, |o| { o.borrar_sobrantes = true; o.modo_borrado = ModoBorrado::Permanente; o.mascara_excluir = "*.tmp".into(); }).ejecutar(None, false);
    assert_eq!(tree(&t.join("d1")), vec!["a.jpg", "c.tmp"]);
}

#[test]
fn destino_dentro_del_origen_o_raiz_rechazado() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    let mk = |dst: String| MirrorEngine::new(&s(&t.join("o")), &[dst], Box::new(|_, _| {}), Opciones::default());
    assert!(mk(s(&t.join("o/copia"))).validar().is_some());
    assert!(mk(s(t)).validar().is_some());
    assert!(mk("/".into()).validar().is_some());
}

#[test]
fn fallo_de_copia_no_borra_sobrantes_y_no_deja_part() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"A", None);
    w(&t.join("d1/viejo.txt"), b"V", None);
    let cop: CopiadorFn = Box::new(|_, _| Err(io::Error::new(io::ErrorKind::Other, "disco lleno")));
    let e = eng(t, false, |o| { o.borrar_sobrantes = true; o.modo_borrado = ModoBorrado::Permanente; }).con_copiador(cop);
    let r = e.ejecutar(None, false);
    assert!(r.errores > 0);
    assert!(!tree(&t.join("d1")).iter().any(|p| p.ends_with(".part")));
    assert!(t.join("d1/viejo.txt").exists());
    assert!(t.join("o/a.txt").exists());
}

#[test]
fn copia_corrupta_no_se_coloca() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a.txt"), b"AAA", None);
    let cop: CopiadorFn = Box::new(|a, b| { copia_estandar(a, b)?; fs::write(b, b"AAX") });
    let r = eng(t, false, |_| {}).con_copiador(cop).ejecutar(None, false);
    assert!(r.errores > 0);
    assert!(tree(&t.join("d1")).is_empty());
}

#[test]
fn borrado_a_papelera_del_sistema_o_error_sin_perder_el_fichero() {
    // Con HOME y XDG_DATA_HOME aislados la "papelera" es una carpeta temporal en Linux.
    let h = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", h.path());
    std::env::set_var("XDG_DATA_HOME", h.path().join("share"));
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("o/a"), b"A", Some(100));
    w(&t.join("d1/solo"), b"S", Some(100));
    let r = eng(t, false, |o| {
        o.borrar_sobrantes = true;
        o.modo_borrado = ModoBorrado::Papelera;
    })
    .ejecutar(None, false);
    if r.errores == 0 {
        assert!(!t.join("d1/solo").exists());
        assert!(!tree(&t.join("d1")).contains(&"solo".to_string()));
        assert!(h.path().join("share/Trash/files/solo").exists(), "debe estar en la papelera");
    } else {
        // entorno sin papelera: no se pierde nada
        assert!(t.join("d1/solo").exists());
    }
    assert_eq!(fs::read(t.join("d1/a")).unwrap(), b"A");
}

#[test]
fn eliminar_permanente_y_metodo_papelera() {
    use organizador_core::papelera::eliminar;
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("x");
    fs::write(&f, b"x").unwrap();
    assert_eq!(eliminar(&f, "Eliminación Destructiva Permanente").unwrap(), false);
    assert!(!f.exists());
    assert!(eliminar(&d.path().join("no_existe"), "Enviar a la Papelera (Seguro)").is_err());
}
