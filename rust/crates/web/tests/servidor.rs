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
    let body = serde_json::json!({"cmd":"copiar","origenes":[o.to_str().unwrap()],"destinos":[d.to_str().unwrap()],"hash":true});
    let (c, r) = http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    assert_eq!(c, 200); assert!(r.contains("\"ok\":true"), "{r}");
    let v = esperar(p, &t);
    assert_eq!(v["errores"], 0, "{v}");
    assert!(d.join("a.jpg").exists() && d.join("b.jpg").exists());
    assert_eq!(std::fs::read(o.join("a.jpg")).unwrap().len(), 5000, "el origen no se toca");
    let body = serde_json::json!({"cmd":"duplicados","origenes":[o.to_str().unwrap()]});
    http(p, "POST", "/api/run", None, Some(&t), &body.to_string());
    let v = esperar(p, &t);
    assert_eq!(v["grupos"].as_array().unwrap().len(), 1, "{v}");
    assert!(o.join("a.jpg").exists() && o.join("b.jpg").exists(), "duplicados no borra");
}

#[test]
fn valida_parametros_y_una_tarea_a_la_vez() {
    let (p, t) = organizador_web::iniciar().unwrap();
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), r#"{"cmd":"copiar","origenes":[],"destinos":[]}"#);
    assert!(r.contains("\"ok\":false"), "{r}");
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), r#"{"cmd":"formatear"}"#);
    assert!(r.contains("\"ok\":false"), "{r}");
    let (_, r) = http(p, "POST", "/api/run", None, Some(&t), r#"{"cmd":"espejo","origenes":["a","b"],"destinos":["c"]}"#);
    assert!(r.contains("\"ok\":false"), "{r}");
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
}
