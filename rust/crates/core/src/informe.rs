//! Informe de una operación de copia en HTML y CSV, sin dependencias externas.
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct EntradaInforme {
    pub timestamp: String,
    pub accion: String, // COPIADO | MOVIDO | OMITIDO | ERROR
    pub origen: String,
    pub destino: String,
    pub bytes: u64,
    pub ok: bool,
    pub detalle: String,
}

pub fn ahora() -> String { chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string() }

pub fn escapar_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn csv_campo(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

pub fn generar_csv(e: &[EntradaInforme]) -> String {
    let mut o = String::from("Timestamp,Accion,Origen,Destino,Bytes,OK,Detalle\n");
    for x in e {
        o.push_str(&[csv_campo(&x.timestamp), csv_campo(&x.accion), csv_campo(&x.origen), csv_campo(&x.destino), x.bytes.to_string(), x.ok.to_string(), csv_campo(&x.detalle)].join(","));
        o.push('\n');
    }
    o
}

pub fn generar_html(e: &[EntradaInforme], origenes: &[String], destinos: &[String]) -> String {
    generar_html_con_espacio(e, origenes, destinos, &[], &[])
}

/// Igual que `generar_html`, añadiendo el espacio libre de las unidades antes y después de la copia.
pub fn generar_html_con_espacio(e: &[EntradaInforme], origenes: &[String], destinos: &[String], antes: &[crate::espacio::Unidad], despues: &[crate::espacio::Unidad]) -> String {
    let ok = e.iter().filter(|x| x.ok && x.accion != "OMITIDO").count();
    let om = e.iter().filter(|x| x.accion == "OMITIDO").count();
    let er = e.iter().filter(|x| !x.ok).count();
    let mb = e.iter().filter(|x| x.ok).map(|x| x.bytes).sum::<u64>() as f64 / 1_048_576.0;
    let filas: String = e.iter().enumerate().map(|(i, x)| format!(
        "<tr class=\"{}\"><td>{}</td><td>{}</td><td><b>{}</b></td><td>{}</td><td>{}</td><td>{:.2} MB</td><td>{}</td></tr>\n",
        if x.ok { "ok" } else { "err" }, i + 1, escapar_html(&x.timestamp), escapar_html(&x.accion), escapar_html(&x.origen),
        if x.destino.is_empty() { "—".into() } else { escapar_html(&x.destino) }, x.bytes as f64 / 1_048_576.0, escapar_html(&x.detalle))).collect();
    format!("<!DOCTYPE html>\n<html lang=\"es\"><head><meta charset=\"UTF-8\"><title>Informe del Organizador</title>\n<style>body{{font-family:Segoe UI,Arial,sans-serif;margin:32px;background:#f5f5f5}}h1{{color:#1b5e20}}.summary{{display:flex;gap:24px;margin:16px 0}}.card{{background:#fff;border-radius:8px;padding:16px 24px;box-shadow:0 1px 4px #0002}}.val{{font-size:2em;font-weight:bold}}.ok{{color:#2e7d32}}.err{{color:#b71c1c}}table{{width:100%;border-collapse:collapse;background:#fff}}th{{background:#37474f;color:#fff;padding:8px;text-align:left}}td{{padding:6px 10px;border-bottom:1px solid #eee;font-size:.85em}}tr.err td{{background:#fff5f5}}</style></head><body>\n<h1>Informe de copia</h1><p>Generado: <b>{}</b> | Orígenes: <b>{}</b> | Destinos: <b>{}</b></p>\n{}\n<div class=\"summary\"><div class=\"card\"><div class=\"val ok\">{}</div>Copiados/movidos</div><div class=\"card\"><div class=\"val\">{}</div>Omitidos</div><div class=\"card\"><div class=\"val err\">{}</div>Errores</div><div class=\"card\"><div class=\"val\">{:.1} MB</div>Transferidos</div></div>\n<table><tr><th>#</th><th>Hora</th><th>Acción</th><th>Origen</th><th>Destino</th><th>Tamaño</th><th>Detalle</th></tr>\n{}</table></body></html>\n",
        ahora(), escapar_html(&origenes.join(", ")), escapar_html(&destinos.join(", ")), bloque_espacio(antes, despues), ok, om, er, mb, filas)
}

fn bloque_espacio(antes: &[crate::espacio::Unidad], despues: &[crate::espacio::Unidad]) -> String {
    if antes.is_empty() {
        return String::new();
    }
    format!(
        "<p class=\"esp\">Espacio libre · antes: <b>{}</b><br>después: <b>{}</b></p>",
        escapar_html(&crate::espacio::resumen_antes(antes)),
        escapar_html(&crate::espacio::resumen_despues(antes, despues))
    )
}

/// Escribe el informe. Si la ruta acaba en .csv escribe CSV, si acaba en .html escribe HTML; en otro caso ambos (.html y .csv).
pub fn escribir(ruta: &Path, e: &[EntradaInforme], origenes: &[String], destinos: &[String]) -> std::io::Result<Vec<String>> {
    escribir_con_espacio(ruta, e, origenes, destinos, &[], &[])
}

/// Igual que `escribir`, con el espacio libre de las unidades antes y después (solo va al HTML).
pub fn escribir_con_espacio(ruta: &Path, e: &[EntradaInforme], origenes: &[String], destinos: &[String], antes: &[crate::espacio::Unidad], despues: &[crate::espacio::Unidad]) -> std::io::Result<Vec<String>> {
    let ext = ruta.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut hechos = vec![];
    if ext != "csv" {
        let p = if ext == "html" { ruta.to_path_buf() } else { ruta.with_extension("html") };
        std::fs::write(&p, generar_html_con_espacio(e, origenes, destinos, antes, despues))?; hechos.push(p.to_string_lossy().into());
    }
    if ext != "html" {
        let p = if ext == "csv" { ruta.to_path_buf() } else { ruta.with_extension("csv") };
        std::fs::write(&p, generar_csv(e))?; hechos.push(p.to_string_lossy().into());
    }
    Ok(hechos)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(a: &str, o: &str, ok: bool) -> EntradaInforme { EntradaInforme { timestamp: "t".into(), accion: a.into(), origen: o.into(), destino: "d".into(), bytes: 1048576, ok, detalle: String::new() } }
    #[test]
    fn html_escapa_y_cuenta() {
        let h = generar_html(&[e("COPIADO", "<script>alert(1)</script>.jpg", true), e("OMITIDO", "b", true), e("ERROR", "c", false)], &["o&o".into()], &["d".into()]);
        assert!(!h.contains("<script>alert") && h.contains("&lt;script&gt;") && h.contains("o&amp;o"));
        assert!(h.contains(">1</div>Copiados") && h.contains(">1</div>Omitidos") && h.contains(">1</div>Errores"));
    }
    #[test]
    fn csv_con_comas_y_comillas() {
        let c = generar_csv(&[e("COPIADO", "a,\"b\".jpg", true)]);
        assert_eq!(c.lines().count(), 2);
        assert!(c.contains("\"a,\"\"b\"\".jpg\""));
    }
    #[test]
    fn una_entrada_por_fila_y_formatos() {
        let d = tempfile::tempdir().unwrap();
        let v = escribir(&d.path().join("inf"), &[e("COPIADO", "a", true)], &[], &[]).unwrap();
        assert_eq!(v.len(), 2);
        assert!(d.path().join("inf.html").exists() && d.path().join("inf.csv").exists());
        let v = escribir(&d.path().join("x.csv"), &[], &[], &[]).unwrap();
        assert_eq!(v.len(), 1);
    }
}
