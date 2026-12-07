use organizador_web::comandos::{ejecutar, Salida};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn correr(args: &[&str]) -> (i32, String) {
    let log = Arc::new(Mutex::new(String::new()));
    let l2 = log.clone();
    let sal: Salida = Arc::new(move |m, _| { l2.lock().unwrap().push_str(m); l2.lock().unwrap().push('\n'); });
    let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let c = ejecutar(&a, sal, Arc::new(AtomicBool::new(false)));
    let t = log.lock().unwrap().clone();
    (c, t)
}

#[test]
fn informe_html_y_csv_una_fila_por_fichero() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = (d.path().join("o"), d.path().join("t"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    std::fs::write(o.join("b,\"x\".jpg"), "dos").unwrap();
    let inf = d.path().join("inf");
    let (c, log) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--informe", inf.to_str().unwrap()]);
    assert_eq!(c, 0, "{log}");
    let csv = std::fs::read_to_string(d.path().join("inf.csv")).unwrap();
    assert_eq!(csv.lines().count(), 3, "{csv}");
    assert!(csv.contains("COPIADO"));
    assert!(std::fs::read_to_string(d.path().join("inf.html")).unwrap().contains("Informe de copia"));
}

#[test]
fn sesion_guardar_usar_listar_borrar_y_mover_no_se_guarda() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = (d.path().join("o"), d.path().join("t"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    let sf = d.path().join("ses.json");
    let (c, _) = correr(&["sesion", "guardar", "mis fotos", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--hash", "--mover", "--sesiones", sf.to_str().unwrap()]);
    assert_eq!(c, 0);
    let (_, l) = correr(&["sesion", "listar", "--sesiones", sf.to_str().unwrap()]);
    assert!(l.contains("mis fotos"), "{l}");
    assert!(!std::fs::read_to_string(&sf).unwrap().contains("--mover"), "mover no debe guardarse");
    let (c, l) = correr(&["sesion", "usar", "mis fotos", "--sesiones", sf.to_str().unwrap()]);
    assert_eq!(c, 0, "{l}");
    assert!(t.join("a.jpg").exists() && o.join("a.jpg").exists(), "sin --mover el origen se queda");
    assert!(std::fs::read_to_string(&sf).unwrap().contains("last_used\": \"2"));
    assert_eq!(correr(&["sesion", "usar", "no existe", "--sesiones", sf.to_str().unwrap()]).0, 1);
    assert_eq!(correr(&["sesion", "borrar", "mis fotos", "--sesiones", sf.to_str().unwrap()]).0, 0);
    assert!(correr(&["sesion", "listar", "--sesiones", sf.to_str().unwrap()]).1.contains("No hay sesiones"));
}

#[test]
fn apagado_no_se_pide_en_simulacion() {
    let d = tempfile::tempdir().unwrap();
    let o = d.path().join("o");
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    let (c, l) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", d.path().join("t").to_str().unwrap(), "--simular", "--apagar-al-terminar"]);
    assert_eq!(c, 0);
    assert!(l.contains("No se apaga"), "{l}");
}
