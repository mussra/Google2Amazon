//! Port de tests/test_duplicados.py (Cribas). Mismos datos y mismas aserciones.
use organizador_core::duplicates::*;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn w(p: &Path, d: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, d).unwrap();
}
fn buscar(t: &Path, f: impl FnOnce(&mut DuplicateOptions)) -> (Vec<Vec<FileNode>>, Metricas) {
    let mut o = DuplicateOptions { incluir_otros: true, ..Default::default() };
    f(&mut o);
    buscar_duplicados(&[t.to_string_lossy().to_string()], &o, &AtomicBool::new(false), &|_| {})
}
fn nombres(g: &[FileNode]) -> Vec<String> {
    let mut v: Vec<String> = g.iter().map(|n| n.path.rsplit('/').next().unwrap().to_string()).collect();
    v.sort();
    v
}
fn montar(t: &Path) {
    w(&t.join("a/x.jpg"), &[b'A'; 1000]);
    w(&t.join("b/x_copia.jpg"), &[b'A'; 1000]);
    w(&t.join("a/mismo_tam.jpg"), &[b'B'; 1000]);
    w(&t.join("a/unico.jpg"), &[b'C'; 5000]);
    let big = vec![b'H'; 200000];
    w(&t.join("a/big1.bin"), &big);
    let mut b2 = big.clone();
    *b2.last_mut().unwrap() = b'X';
    w(&t.join("b/big2.bin"), &b2);
}

#[test]
fn criba_tamano_encuentra_solo_duplicados_reales_y_hashea_menos() {
    let d = tempfile::tempdir().unwrap();
    montar(d.path());
    let (dup, met) = buscar(d.path(), |o| {
        o.modo_criba = Modo::Tamano;
        o.hash_parcial = false;
    });
    assert_eq!(dup.len(), 1);
    assert_eq!(nombres(&dup[0]), vec!["x.jpg", "x_copia.jpg"]);
    // Python cuenta 7 porque su checkpoint (dk.json) cae dentro del mismo directorio de prueba;
    // aquí hay 6 ficheros reales.
    assert_eq!(met.ficheros, 6);
    assert!(met.hasheados < 6);
}

#[test]
fn modo_completo_hashea_todo_y_da_mismo_resultado() {
    let d = tempfile::tempdir().unwrap();
    montar(d.path());
    let (dup, met) = buscar(d.path(), |o| o.modo_criba = Modo::Completo);
    assert_eq!(met.hasheados, met.ficheros);
    assert_eq!(dup.len(), 1);
}

#[test]
fn hash_parcial_descarta_grandes_distintos() {
    let d = tempfile::tempdir().unwrap();
    let a = vec![b'H'; 300000];
    w(&d.path().join("g1.bin"), &a);
    let mut b = a.clone();
    b[0] = b'Z';
    w(&d.path().join("g2.bin"), &b);
    let (dup, met) = buscar(d.path(), |_| {});
    assert!(dup.is_empty());
    assert_eq!(met.hasheados, 0);
}

#[test]
fn hash_parcial_no_da_falsos_positivos_si_difieren_en_medio() {
    let d = tempfile::tempdir().unwrap();
    let a = vec![b'H'; 300000];
    let mut b = a.clone();
    b[150000] = 0;
    w(&d.path().join("g1.bin"), &a);
    w(&d.path().join("g2.bin"), &b);
    let (dup, _) = buscar(d.path(), |_| {});
    assert!(dup.is_empty());
}

#[test]
fn mascaras_y_vacios() {
    let d = tempfile::tempdir().unwrap();
    let t = d.path();
    w(&t.join("a.jpg"), &[b'1'; 10]);
    w(&t.join("b.jpg"), &[b'1'; 10]);
    w(&t.join("a.tmp"), &[b'1'; 10]);
    w(&t.join("vacio1.jpg"), b"");
    w(&t.join("vacio2.jpg"), b"");
    let (dup, _) = buscar(t, |o| o.mascara_excluir = "*.tmp".into());
    assert_eq!(dup.len(), 1);
    assert_eq!(nombres(&dup[0]), vec!["a.jpg", "b.jpg"]);
    let (dup2, _) = buscar(t, |o| o.mascara_incluir = "b.*".into());
    assert!(dup2.is_empty());
    // con incluir_vacios los vacíos forman un grupo más
    let (dup3, _) = buscar(t, |o| {
        o.mascara_excluir = "*.tmp".into();
        o.incluir_vacios = true;
    });
    assert_eq!(dup3.len(), 2);
}

#[test]
fn varios_hilos_mismo_resultado() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..30 {
        w(&d.path().join(format!("d{i}/f.jpg")), format!("{}", i % 5).repeat(50).as_bytes());
    }
    let (r1, _) = buscar(d.path(), |o| o.max_hilos = 1);
    let (r8, _) = buscar(d.path(), |o| o.max_hilos = 8);
    assert_eq!(r1, r8);
    assert_eq!(r1.len(), 5);
}

#[test]
fn cancelar_devuelve_vacio() {
    let d = tempfile::tempdir().unwrap();
    montar(d.path());
    let o = DuplicateOptions { incluir_otros: true, ..Default::default() };
    let (dup, _) = buscar_duplicados(&[d.path().to_string_lossy().to_string()], &o, &AtomicBool::new(true), &|_| {});
    assert!(dup.is_empty());
}

#[test]
fn cache_de_hashes_reutiliza_invalida_al_cambiar_y_sobrevive_a_corrupcion() {
    use organizador_core::hash_cache::HashCache;
    let d = tempfile::tempdir().unwrap();
    let t = d.path().join("o");
    w(&t.join("a.bin"), &[b'A'; 3000]);
    w(&t.join("b.bin"), &[b'A'; 3000]);
    w(&t.join("c.bin"), &[b'C'; 3000]);
    let ck = d.path().join("hashes.json");
    let ejecutar = |c: &HashCache| {
        let mut o = DuplicateOptions { incluir_otros: true, modo_criba: Modo::Completo, ..Default::default() };
        o.hash_parcial = false;
        buscar_duplicados_con_cache(&[t.to_string_lossy().to_string()], &o, &AtomicBool::new(false), &|_| {}, Some(c))
    };
    let c1 = HashCache::abrir(&ck);
    let (g1, m1) = ejecutar(&c1);
    assert_eq!((g1.len(), m1.desde_cache), (1, 0));
    // segunda pasada con la caché reabierta desde disco: nada se vuelve a leer
    let c2 = HashCache::abrir(&ck);
    assert_eq!(c2.len(), 3);
    let (g2, m2) = ejecutar(&c2);
    assert_eq!((g2.len(), m2.desde_cache), (1, 3));
    // un fichero cambia (mismo tamaño, otro contenido, mtime distinto): se recalcula y deja de ser duplicado
    std::thread::sleep(std::time::Duration::from_millis(20));
    w(&t.join("b.bin"), &[b'B'; 3000]);
    let (g3, m3) = ejecutar(&c2);
    assert_eq!((g3.len(), m3.desde_cache), (0, 2));
    // caché corrupta: se ignora y se reconstruye sin error
    fs::write(&ck, b"{no es json").unwrap();
    let c3 = HashCache::abrir(&ck);
    assert!(c3.is_empty());
    let (g4, m4) = ejecutar(&c3);
    assert_eq!((g4.len(), m4.desde_cache), (0, 0));
    assert_eq!(HashCache::abrir(&ck).len(), 3);
}
