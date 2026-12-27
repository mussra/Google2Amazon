use std::io::{Read, Write};
use std::net::TcpStream;

fn http(puerto: u16, metodo: &str, ruta: &str, host: Option<&str>, token: Option<&str>, cuerpo: &str) -> (u16, String) {
    let mut c = TcpStream::connect(("127.0.0.1", puerto)).unwrap();
    let host = host.map(|h| h.to_string()).unwrap_or(format!("127.0.0.1:{puerto}"));
    let mut req = format!("{metodo} {ruta} HTTP/1.1\r\nHost: {host}\r\n");
    if let Some(t) = token { req.push_str(&format!("X-Token: {t}\r\n")); }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{cuerpo}", cuerpo.len()));
    c.write_all(req.as_bytes()).unwrap();
    let mut r = String::new();
    c.read_to_string(&mut r).unwrap();
    let codigo = r.split(' ').nth(1).unwrap().parse().unwrap();
    (codigo, r.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
}

fn esperar(puerto: u16, t: &str) -> serde_json::Value {
    for _ in 0..100 {
        let (_, b) = http(puerto, "GET", "/api/job?desde=0", None, Some(t), "");
        let v: serde_json::Value = serde_json::from_str(&b).unwrap();
        if v["hecho"] == true { return v; }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("la tarea no terminó");
}

#[test]
fn sin_token_o_con_host_ajeno_se_rechaza() {
    let (p, t) = organizador_web::iniciar().unwrap();
    assert_eq!(http(p, "GET", "/api/dir", None, None, "").0, 403);
    assert_eq!(http(p, "GET", "/api/dir", None, Some("otro"), "").0, 403);
    assert_eq!(http(p, "GET", "/api/dir", Some("evil.com"), Some(&t), "").0, 403);
    assert_eq!(http(p, "POST", "/api/run", Some("evil.com"), Some(&t), "{}").0, 403);
    assert_eq!(http(p, "GET", "/", None, Some(&t), "").0, 200);
}

#[test]
fn copia_y_duplicados_por_la_api() {
    let tmp = tempfile::tempdir().unwrap();
    let (o, d) = (tmp.path().join("o"), tmp.path().join("d"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(o.join("a.jpg"), vec![7u8; 5000]).unwrap();
    std::fs::write(o.join("b.jpg"), vec![7u8; 5000]).unwrap();
    let (p, t) = organizador_web::iniciar().unwrap();
    let body = serde_json::json!({"args":["copiar","--origen",o.to_str().unwrap(),"--destino",d.to_str().unwrap(),"--hash"]});
    let (c, r) = http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    assert_eq!(c, 200); assert!(r.contains("\"ok\":true"), "{r}");
    let v = esperar(p, &t);
    assert_eq!(v["errores"], 0, "{v}");
    assert!(d.join("a.jpg").exists() && d.join("b.jpg").exists());
    assert_eq!(std::fs::read(o.join("a.jpg")).unwrap().len(), 5000, "el origen no se toca");
    let body = serde_json::json!({"args":["duplicados",o.to_str().unwrap()]});
    http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    let v = esperar(p, &t);
    assert_eq!(v["grupos"][0]["files"].as_array().unwrap().len(), 2, "{v}");
    assert!(o.join("a.jpg").exists() && o.join("b.jpg").exists(), "duplicados no borra");
    // plan de borrado: conserva a.jpg, elimina b.jpg (definitivo para que el test no dependa de la papelera)
    let (a, b) = (o.join("a.jpg"), o.join("b.jpg"));
    let plan = serde_json::json!([{"conservar":[a.to_str().unwrap()],"eliminar":[b.to_str().unwrap()]}]);
    let (_, r) = http(p, "POST", "/api/plan", None, Some(&t), &plan.to_string());
    let r: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let body = serde_json::json!({"args":["borrar-duplicados","--plan",r["ruta"].as_str().unwrap(),"--simular"]});
    http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    let v = esperar(p, &t);
    assert!(a.exists() && b.exists(), "simular no borra: {v}");
    let body = serde_json::json!({"args":["borrar-duplicados","--plan",r["ruta"].as_str().unwrap(),"--definitivo"]});
    http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    let v = esperar(p, &t);
    assert_eq!(v["errores"], 0, "{v}");
    assert!(a.exists() && !b.exists(), "borra solo lo marcado");
}

#[test]
fn valida_parametros_y_solo_comandos_del_organizador() {
    let (p, t) = organizador_web::iniciar().unwrap();
    // comando desconocido o ajeno: se rechaza sin ejecutar nada
    for cuerpo in [r#"{"args":["formatear"]}"#, r#"{"linea":"cmd /c dir"}"#, r#"{"args":[]}"#, r#"{"linea":"gui"}"#] {
        let (_, r) = http(p, "POST", "/api/run", None, Some(&t), cuerpo);
        assert!(r.contains("\"ok\":false"), "{cuerpo} -> {r}");
    }
    // uso incorrecto: la tarea termina con error y sin tocar nada
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), r#"{"args":["copiar"]}"#);
    assert!(r.contains("\"ok\":true"), "{r}");
    let v = esperar(p, &t);
    assert_eq!(v["errores"], 1, "{v}");
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), r#"{"args":["espejo","--origen","a","--origen","b","--destino","c"]}"#);
    assert!(r.contains("\"ok\":true"));
    assert_eq!(esperar(p, &t)["errores"], 1);
}

#[test]
fn consola_acepta_linea_con_comillas_y_rutas_con_espacios() {
    let tmp = tempfile::tempdir().unwrap();
    let (o, d) = (tmp.path().join("mis fotos"), tmp.path().join("copia final"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(o.join("a.jpg"), vec![1u8; 100]).unwrap();
    let (p, t) = organizador_web::iniciar().unwrap();
    let linea = format!("copiar --origen \"{}\" --destino \"{}\" --simular", o.display(), d.display());
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), &serde_json::json!({"linea": linea}).to_string());
    assert!(r.contains("\"ok\":true"), "{r}");
    let v = esperar(p, &t);
    assert_eq!(v["errores"], 0, "{v}");
    assert!(!d.join("a.jpg").exists(), "--simular no copia");
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), &serde_json::json!({"linea": "version"}).to_string());
    assert!(r.contains("true"));
    assert!(esperar(p, &t)["log"].to_string().contains("organizador"));
}

#[test]
fn dividir_lineas() {
    use organizador_web::comandos::{dividir, es_destructivo};
    assert_eq!(dividir(r#"copiar --origen "C:\mis fotos" --hash"#).unwrap(), ["copiar", "--origen", r"C:\mis fotos", "--hash"]);
    assert_eq!(dividir(r#"a "" b"#).unwrap(), ["a", "", "b"]);
    assert!(dividir(r#"a "b"#).is_err());
    assert!(es_destructivo(&dividir("copiar --mover").unwrap()));
    assert!(!es_destructivo(&dividir("copiar --mover --simular").unwrap()));
    assert!(!es_destructivo(&dividir("copiar --hash").unwrap()));
}

#[test]
fn explorador_de_carpetas_lista_solo_directorios() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("f.txt"), "x").unwrap();
    let (p, t) = organizador_web::iniciar().unwrap();
    let ruta = tmp.path().to_str().unwrap().replace('/', "%2F");
    let (_, r) = http(p, "GET", &format!("/api/dir?path={ruta}"), None, Some(&t), "");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["dirs"], serde_json::json!(["sub"]));
    assert_eq!(v["ficheros"], 1);
    // Ruta escrita a mano que no existe, o que es un fichero: error (la GUI lo muestra y no la acepta)
    for mala in [tmp.path().join("no_existe"), tmp.path().join("f.txt")] {
        let q = mala.to_str().unwrap().replace('/', "%2F");
        let (_, r) = http(p, "GET", &format!("/api/dir?path={q}"), None, Some(&t), "");
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert!(v["error"].is_string(), "{r}");
    }
}

#[test]
fn el_espacio_libre_se_ve_antes_y_durante_la_copia() {
    let tmp = tempfile::tempdir().unwrap();
    let (o, d) = (tmp.path().join("o"), tmp.path().join("d"));
    std::fs::create_dir_all(&o).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(o.join("a.jpg"), vec![3u8; 200_000]).unwrap();
    let (p, t) = organizador_web::iniciar().unwrap();
    // Antes de empezar: la pestaña pregunta por las carpetas elegidas.
    let cuerpo = serde_json::json!({"rutas":[{"rol":"origen","ruta":o.to_str().unwrap()},{"rol":"destino","ruta":d.to_str().unwrap()}]});
    let (c, r) = http(p, "POST", "/api/espacio", None, Some(&t), &cuerpo.to_string());
    assert_eq!(c, 200, "{r}");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["unidades"].as_array().unwrap().len(), 1, "{v}");
    assert!(v["unidades"][0]["total"].as_u64().unwrap() > 0, "{v}");
    // Sin token no se consulta.
    assert_eq!(http(p, "POST", "/api/espacio", None, None, &cuerpo.to_string()).0, 403);
    // Durante y después: el trabajo lleva las unidades y su papel.
    let body = serde_json::json!({"args":["copiar","--origen",o.to_str().unwrap(),"--destino",d.to_str().unwrap(),"--hash"]});
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    assert!(r.contains("\"ok\":true"), "{r}");
    let v = esperar(p, &t);
    let antes = v["discos"]["antes"].as_array().unwrap();
    assert_eq!(antes.len(), 1, "{v}");
    let roles: Vec<&str> = antes[0]["roles"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    assert_eq!(roles, vec!["origen", "destino"], "{v}");
    assert!(v["discos"]["ahora"][0]["libre"].as_u64().is_some(), "{v}");
    let log: String = v["log"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect::<Vec<_>>().join("\n");
    assert!(log.contains("Espacio libre antes:") && log.contains("Espacio después:"), "{log}");
    assert!(d.join("a.jpg").exists());
}
