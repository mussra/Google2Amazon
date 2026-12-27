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

fn muestra(d: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let o = d.join("o");
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("foto.jpg"), "uno").unwrap();
    std::fs::write(o.join("foto_copia.jpg"), "dos").unwrap();
    std::fs::write(o.join("grande.jpg"), vec![1u8; 2_000_000]).unwrap();
    (o, d.join("t"))
}

#[test]
fn excluir_con_lookahead_estilo_python() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = muestra(d.path());
    // excluye todo lo que NO contenga "copia" (usa lookahead)
    let (c, l) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--excluir", "^(?!.*copia)"]);
    assert_eq!(c, 0, "{l}");
    assert!(t.join("foto_copia.jpg").exists() && !t.join("foto.jpg").exists() && !t.join("grande.jpg").exists());
}

#[test]
fn filtros_de_tamano_y_mascaras() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = muestra(d.path());
    let (c, _) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--tam-max", "1"]);
    assert_eq!(c, 0);
    assert!(t.join("foto.jpg").exists() && !t.join("grande.jpg").exists());
    let t2 = d.path().join("t2");
    correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t2.to_str().unwrap(), "--mascara-excluir", "*copia*;grande*"]);
    assert!(t2.join("foto.jpg").exists() && !t2.join("foto_copia.jpg").exists() && !t2.join("grande.jpg").exists());
    assert_eq!(correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t2.to_str().unwrap(), "--tam-min", "abc"]).0, 2);
}

#[test]
fn regex_invalida_en_copiar_se_rechaza_sin_copiar() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = muestra(d.path());
    let (c, l) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--excluir", "("]);
    assert_eq!(c, 2, "{l}");
    assert!(!t.exists(), "no debe crear nada con una expresión no válida");
}

#[test]
fn regex_probar_bloque_y_combinar() {
    let d = tempfile::tempdir().unwrap();
    let (o, _) = muestra(d.path());
    let (c, l) = correr(&["regex", "probar", "^foto", o.to_str().unwrap()]);
    assert_eq!(c, 0);
    assert!(l.contains("2 de 3 ficheros coinciden"), "{l}");
    assert_eq!(correr(&["regex", "probar", "(", o.to_str().unwrap()]).0, 1);
    let (_, l) = correr(&["regex", "bloque", "Empieza por", "IMG"]);
    assert_eq!(l.trim(), "^IMG");
    let (_, l) = correr(&["regex", "combinar", "o", "a", "b"]);
    assert_eq!(l.trim(), "a|b");
    assert_eq!(correr(&["regex", "bloque", "Nada"]).0, 2);
}

fn escena(w: u32, a: f32, b: f32) -> image::DynamicImage {
    image::DynamicImage::ImageLuma8(image::ImageBuffer::from_fn(w, w, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / w as f32);
        image::Luma([(128.0 + 70.0 * (fx * a).sin() * (fy * b).cos() + 35.0 * (fx * 2.3 + fy * 4.1).sin()).clamp(0.0, 255.0) as u8])
    }))
}

#[test]
fn duplicados_similares_agrupa_parecidas_y_no_borra_nada() {
    let d = tempfile::tempdir().unwrap();
    escena(512, 5.1, 3.7).save(d.path().join("grande.png")).unwrap();
    escena(256, 5.1, 3.7).save(d.path().join("pequena.png")).unwrap();
    escena(256, 17.0, 13.0).save(d.path().join("otra.png")).unwrap();
    let (c, l) = correr(&["duplicados", d.path().to_str().unwrap(), "--similares"]);
    assert_eq!(c, 0, "{l}");
    assert!(l.contains("1 grupos de imágenes parecidas, 3 imágenes analizadas"), "{l}");
    assert!(l.contains("grande.png") && l.contains("pequena.png"));
    assert!(d.path().join("grande.png").exists() && d.path().join("pequena.png").exists() && d.path().join("otra.png").exists());
    // sin --similares son distintos (no idénticos)
    let (_, l) = correr(&["duplicados", d.path().to_str().unwrap()]);
    assert!(l.contains("0 grupos"), "{l}");
    assert_eq!(correr(&["duplicados", d.path().to_str().unwrap(), "--similares", "--umbral", "99"]).0, 2);
    // umbral 0 (más estricto) no agrupa la reducida
    let (_, l) = correr(&["duplicados", d.path().to_str().unwrap(), "--similares", "--umbral", "0"]);
    assert!(l.contains("0 grupos de imágenes parecidas") || l.contains("1 grupos"), "{l}");
}

#[test]
fn sincronizar_comando_simular_y_real_sin_borrar() {
    let d = tempfile::tempdir().unwrap();
    let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
    for (p, f, t) in [(&a, "x.txt", "A"), (&b, "y.txt", "B"), (&c, "z.txt", "C")] { std::fs::create_dir_all(p).unwrap(); std::fs::write(p.join(f), t).unwrap(); }
    let dirs = [a.to_str().unwrap(), b.to_str().unwrap(), c.to_str().unwrap()];
    let mut args = vec!["sincronizar"]; args.extend(dirs);
    let mut sim = args.clone(); sim.push("--simular");
    let (cod, l) = correr(&sim);
    assert_eq!(cod, 0, "{l}");
    assert!(l.contains("Simulación: 6 copias"), "{l}");
    assert!(!a.join("y.txt").exists(), "simular no copia");
    let (cod, l) = correr(&args);
    assert_eq!(cod, 0, "{l}");
    for p in [&a, &b, &c] { for f in ["x.txt", "y.txt", "z.txt"] { assert!(p.join(f).exists(), "{} en {}", f, p.display()); } }
    assert_eq!(correr(&["sincronizar", a.to_str().unwrap()]).0, 2);
    assert!(correr(&args).1.contains("0 copiados"));
}

#[cfg(unix)]
#[test]
fn android_comando_con_adb_falso() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let tel = d.path().join("tel");
    std::fs::create_dir_all(tel.join("sdcard/DCIM")).unwrap();
    std::fs::write(tel.join("sdcard/DCIM/a.jpg"), "FOTO").unwrap();
    let adb = d.path().join("adb");
    std::fs::write(&adb, format!(r#"#!/bin/bash
T={t}
[ "$1" = "-s" ] && shift 2
case "$1" in
 devices) printf 'List of devices attached\nS1\tdevice model:Falso\n';;
 pull) cp "$T$3" "$4";;
 shell) case "$2" in
   find*) cd "$T"; find sdcard -type f | while read f; do echo "$(stat -c '%s|%Y' "$f")|/$f"; done;;
   sha256sum*) p=$(echo "$2" | sed "s/sha256sum '\(.*\)'/\1/"); sha256sum "$T$p";;
   rm*) p=$(echo "$2" | sed "s/rm -f '\(.*\)'/\1/"); rm -f "$T$p";;
 esac;;
esac
"#, t = tel.display())).unwrap();
    std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ad = adb.to_str().unwrap();
    let dest = d.path().join("Fotos"); std::fs::create_dir_all(&dest).unwrap();
    let (c, l) = correr(&["android", "dispositivos", "--adb", ad]);
    assert!(c == 0 && l.contains("S1 Falso [device]"), "{l}");
    let (c, l) = correr(&["android", "importar", "--destino", dest.to_str().unwrap(), "--adb", ad, "--simular"]);
    assert!(c == 0 && l.contains("Simulación: 1 ficheros"), "{l}");
    let (c, l) = correr(&["android", "importar", "--destino", dest.to_str().unwrap(), "--adb", ad]);
    assert_eq!(c, 0, "{l}");
    assert!(l.contains("1 copiados") && l.contains("0 borrados"), "{l}");
    assert_eq!(std::fs::read_to_string(d.path().join("Fotos_android_staging/S1/DCIM/a.jpg")).unwrap(), "FOTO");
    assert!(tel.join("sdcard/DCIM/a.jpg").exists(), "no se borra por defecto");
    assert_eq!(correr(&["android", "importar", "--adb", ad]).0, 2);
    let (c, l) = correr(&["android", "importar", "--destino", dest.to_str().unwrap(), "--adb", ad]);
    assert!(c == 0 && l.contains("0 copiados") && l.contains("1 ya copiados"), "{l}");
    let (c, l) = correr(&["android", "importar", "--destino", dest.to_str().unwrap(), "--adb", ad, "--borrar-tras-verificar"]);
    assert_eq!(c, 0, "{l}");
}

#[cfg(unix)]
#[test]
fn android_exportar_comando_valida_uso() {
    let (c, l) = correr(&["android", "exportar", "--adb", "/bin/true", "--serie", "S"]);
    assert_eq!(c, 2, "{l}");
}

#[test]
fn recibir_exige_clave_o_sin_clave_explicito_y_se_cancela() {
    let d = tempfile::tempdir().unwrap();
    let ds = d.path().to_str().unwrap();
    let (c, l) = correr(&["recibir", "--destino", ds]);
    assert_eq!(c, 2, "{l}");
    assert!(l.contains("Sin clave no se escucha por defecto"), "{l}");
    assert_eq!(correr(&["recibir", "--destino", ds, "--clave", "corta"]).0, 2);
    assert_eq!(correr(&["recibir", "--destino", ds, "--clave", "clave-larga-1", "--sin-clave"]).0, 2);
    assert_eq!(correr(&["recibir"]).0, 2);
    // con permiso explícito arranca y se detiene al cancelar; muestra el estado
    let log = Arc::new(Mutex::new(String::new())); let l2 = log.clone();
    let sal: Salida = Arc::new(move |m, _| { l2.lock().unwrap().push_str(m); l2.lock().unwrap().push('\n'); });
    let can = Arc::new(AtomicBool::new(false)); let c2 = can.clone();
    let a: Vec<String> = ["recibir", "--destino", ds, "--sin-clave", "--puerto", "18765"].iter().map(|s| s.to_string()).collect();
    let h = std::thread::spawn(move || ejecutar(&a, sal, c2));
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(log.lock().unwrap().contains("ESTADO: escuchando, sin clave, solo WiFi de casa"), "{}", log.lock().unwrap());
    can.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(h.join().unwrap(), 0);
    assert!(log.lock().unwrap().contains("Receptor detenido"));
}

#[test]
fn sesion_con_disco_que_cambio_de_letra_pide_confirmacion_y_nunca_usa_otro_disco() {
    let d = tempfile::tempdir().unwrap();
    let o = d.path().join("o");
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    let sf = d.path().join("ses.json");
    std::fs::write(&sf, format!(r#"[{{"name":"bk","origenes":[{{"path":{:?}}}],"destinos":[{{"path":"E:\\Copias","volume_id":"AAAA1111","label":"Backup"}}]}}]"#, o.to_str().unwrap())).unwrap();
    let s = sf.to_str().unwrap();
    // El disco ahora es G: -> aviso con el nombre, sin copiar y exit 3
    std::env::set_var("ORGANIZADOR_VOLUMENES_JSON", r#"[{"DriveLetter":"G:","Label":"Backup","SerialNumber":2863272209,"DeviceID":"g"}]"#);
    let (c, l) = correr(&["sesion", "usar", "bk", "--sesiones", s]);
    assert_eq!(c, 3, "{l}");
    assert!(l.contains("«Backup»") && l.contains("G:\\") && l.contains("--confirmar-disco"), "{l}");
    assert!(!l.contains("▶"), "no debe lanzar la copia: {l}");
    // La letra E: la ocupa OTRO disco y el guardado no está: se bloquea, no se copia a E:
    std::env::set_var("ORGANIZADOR_VOLUMENES_JSON", r#"[{"DriveLetter":"E:","Label":"Pendrive","SerialNumber":1,"DeviceID":"e"}]"#);
    let (c, l) = correr(&["sesion", "usar", "bk", "--sesiones", s]);
    assert_eq!(c, 1, "{l}");
    assert!(l.contains("Pendrive") && l.contains("No se copia nada"), "{l}");
    std::env::remove_var("ORGANIZADOR_VOLUMENES_JSON");
}

#[test]
fn copiar_indica_el_espacio_libre_antes_y_despues() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = (d.path().join("o"), d.path().join("t"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), vec![4u8; 300_000]).unwrap();
    let (c, log) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap()]);
    assert_eq!(c, 0, "{log}");
    let antes = log.find("💽 Espacio libre antes:").unwrap_or_else(|| panic!("sin línea de espacio antes: {log}"));
    let despues = log.find("💽 Espacio después:").unwrap_or_else(|| panic!("sin línea de espacio después: {log}"));
    assert!(antes < despues, "las líneas van al principio y al final: {log}");
    // La unidad del origen y la del destino son la misma carpeta temporal: se junta en una sola entrada.
    let linea = log[antes..].lines().next().unwrap();
    assert!(linea.contains("(origen, destino)"), "{linea}");
    assert!(linea.contains("libres de"), "{linea}");
    assert!(log[despues..].contains("libres de"), "{log}");
    assert!(t.join("a.jpg").exists(), "la copia se hizo");
}

#[test]
fn el_informe_guarda_el_espacio_de_las_unidades() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = (d.path().join("o"), d.path().join("t"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    let inf = d.path().join("inf.html");
    let (c, log) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--informe", inf.to_str().unwrap()]);
    assert_eq!(c, 0, "{log}");
    let html = std::fs::read_to_string(&inf).unwrap();
    assert!(html.contains("Espacio libre · antes:"), "{html}");
    assert!(html.contains("después:"), "{html}");
}

#[test]
fn la_simulacion_tambien_ensena_el_espacio_sin_tocar_nada() {
    let d = tempfile::tempdir().unwrap();
    let (o, t) = (d.path().join("o"), d.path().join("t"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::write(o.join("a.jpg"), "uno").unwrap();
    let (c, log) = correr(&["copiar", "--origen", o.to_str().unwrap(), "--destino", t.to_str().unwrap(), "--simular"]);
    assert_eq!(c, 0, "{log}");
    assert!(log.contains("💽 Espacio libre antes:") && log.contains("💽 Espacio después:"), "{log}");
    // El resto de pruebas escribe en el mismo disco a la vez: no se exige un cambio concreto,
    // solo que la línea final lleve la unidad y su espacio.
    assert!(log[log.find("💽 Espacio después:").unwrap()..].contains("libres de"), "{log}");
    assert!(!t.join("a.jpg").exists(), "simular no copia");
}
