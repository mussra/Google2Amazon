//! Asistente de expresiones regulares: bloques predefinidos, campos a evaluar y vista previa sobre
//! ficheros de muestra. Usa fancy-regex para admitir lookahead como `re` de Python
//! (los bloques "No contiene" y el operador Y los necesitan).
use fancy_regex::Regex;
use std::path::{Path, PathBuf};

pub const CAMPOS: [&str; 4] = ["nombre_archivo", "directorio_padre", "ruta_completa", "extension"];
pub const BLOQUES: [&str; 8] = ["Empieza por", "Termina en", "Contiene", "No contiene", "Extensión", "Número al final", "Fecha YYYYMMDD", "Cualquier cosa"];

/// Construye el trozo de patrón de un bloque. `None` si el bloque no existe.
pub fn bloque(nombre: &str, valor: &str) -> Option<String> {
    let e = fancy_regex::escape(valor);
    Some(match nombre {
        "Empieza por" => format!("^{e}"),
        "Termina en" => format!("{e}$"),
        "Contiene" => e.to_string(),
        "No contiene" => format!("^(?!.*{e})"),
        "Extensión" => format!("(?:^|\\.){}$", fancy_regex::escape(valor.trim_start_matches('.'))),
        "Número al final" => r"\d+$".into(),
        "Fecha YYYYMMDD" => r"\d{8}".into(),
        "Cualquier cosa" => ".*".into(),
        _ => return None,
    })
}

/// Combina dos patrones: "y" (ambos), "o" (cualquiera). "no" niega uno solo.
pub fn combinar(op: &str, a: &str, b: &str) -> Option<String> {
    match op {
        "y" => Some(format!("(?=.*{a})(?=.*{b})")),
        "o" => Some(format!("{a}|{b}")),
        "no" => Some(format!("^(?!.*{a})")),
        _ => None,
    }
}

pub fn compilar(expr: &str, ignorar_may: bool) -> Result<Regex, String> {
    let p = if ignorar_may { format!("(?i){expr}") } else { expr.to_string() };
    Regex::new(&p).map_err(|e| e.to_string())
}

pub fn valor_campo(p: &Path, campo: &str) -> String {
    match campo {
        "nombre_archivo" => p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        "extension" => p.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        "directorio_padre" => p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        "ruta_completa" => p.to_string_lossy().to_string(),
        _ => p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fila { pub nombre: String, pub valor: String, pub coincide: bool }

#[derive(Debug, Default)]
pub struct Vista { pub filas: Vec<Fila>, pub coinciden: usize, pub total: usize, pub error: Option<String> }

/// Vista previa: máximo `max_filas` filas, pero cuenta las coincidencias de todos los ficheros dados.
pub fn vista_previa(expr: &str, campo: &str, ignorar_may: bool, archivos: &[PathBuf], max_filas: usize) -> Vista {
    let mut v = Vista { total: archivos.len(), ..Default::default() };
    let re = match compilar(expr, ignorar_may) { Ok(r) => r, Err(e) => { v.error = Some(e); return v; } };
    for p in archivos {
        let val = valor_campo(p, campo);
        let c = !expr.is_empty() && re.is_match(&val).unwrap_or(false);
        if c { v.coinciden += 1; }
        if v.filas.len() < max_filas {
            v.filas.push(Fila { nombre: p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), valor: val, coincide: c });
        }
    }
    v
}

/// Ficheros de muestra bajo las carpetas dadas (hasta `max`).
pub fn muestra(dirs: &[String], max: usize) -> Vec<PathBuf> {
    let mut o = Vec::new();
    for d in dirs {
        for e in walkdir::WalkDir::new(d).into_iter().flatten() {
            if e.file_type().is_file() { o.push(e.path().to_path_buf()); if o.len() >= max { return o; } }
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(e: &str, c: &str, ig: bool, f: &[&str]) -> Vec<bool> {
        let fs: Vec<PathBuf> = f.iter().map(PathBuf::from).collect();
        vista_previa(e, c, ig, &fs, 100).filas.iter().map(|x| x.coincide).collect()
    }
    #[test]
    fn bloques_basicos() {
        assert_eq!(m(&bloque("Empieza por", "IMG").unwrap(), "nombre_archivo", true, &["/a/img_1.jpg", "/a/foto.jpg"]), vec![true, false]);
        assert_eq!(m(&bloque("Empieza por", "IMG").unwrap(), "nombre_archivo", false, &["/a/img_1.jpg", "/a/IMG_2.jpg"]), vec![false, true]);
        assert_eq!(m(&bloque("Termina en", "_edit").unwrap(), "nombre_archivo", true, &["/a/x_edit.png", "/a/x.png"]), vec![true, false]);
        assert_eq!(m(&bloque("Contiene", "a.b").unwrap(), "nombre_archivo", true, &["/a/xa.by.png", "/a/xaxby.png"]), vec![true, false], "el punto es literal");
        assert_eq!(m(&bloque("Número al final", "").unwrap(), "nombre_archivo", true, &["/a/foto12.png", "/a/foto.png"]), vec![true, false]);
        assert_eq!(m(&bloque("Fecha YYYYMMDD", "").unwrap(), "nombre_archivo", true, &["/a/20240131_x.png", "/a/2024_x.png"]), vec![true, false]);
        assert!(bloque("Inventado", "x").is_none());
    }
    #[test]
    fn extension_vale_con_campo_extension_y_con_nombre_completo() {
        let b = bloque("Extensión", ".JPG").unwrap();
        assert_eq!(m(&b, "extension", true, &["/a/x.jpg", "/a/x.png"]), vec![true, false]);
        assert_eq!(m(&b, "ruta_completa", true, &["/a/x.jpg", "/a/x.png", "/a/xjpg"]), vec![true, false, false]);
    }
    #[test]
    fn no_contiene_usa_lookahead() {
        assert_eq!(m(&bloque("No contiene", "copia").unwrap(), "nombre_archivo", true, &["/a/foto.jpg", "/a/foto_copia.jpg"]), vec![true, false]);
    }
    #[test]
    fn combinar_y_o_no() {
        let a = bloque("Contiene", "playa").unwrap(); let b = bloque("Contiene", "2024").unwrap();
        let f = ["/x/playa_2024", "/x/playa_2023", "/x/monte_2024"];
        assert_eq!(m(&combinar("y", &a, &b).unwrap(), "nombre_archivo", true, &f), vec![true, false, false]);
        assert_eq!(m(&combinar("o", &a, &b).unwrap(), "nombre_archivo", true, &f), vec![true, true, true]);
        assert_eq!(m(&combinar("no", &a, "").unwrap(), "nombre_archivo", true, &f), vec![false, false, true]);
        assert!(combinar("xor", "a", "b").is_none());
    }
    #[test]
    fn campos() {
        let p = Path::new("/fotos/viaje/IMG_01.jpg");
        assert_eq!(valor_campo(p, "nombre_archivo"), "IMG_01");
        assert_eq!(valor_campo(p, "extension"), "jpg");
        assert_eq!(valor_campo(p, "directorio_padre"), "viaje");
        assert_eq!(valor_campo(p, "ruta_completa"), "/fotos/viaje/IMG_01.jpg");
    }
    #[test]
    fn regex_invalida_da_error_y_vacia_no_coincide_nada() {
        let v = vista_previa("(", "nombre_archivo", true, &[PathBuf::from("/a/b")], 10);
        assert!(v.error.is_some() && v.filas.is_empty());
        assert_eq!(m("", "nombre_archivo", true, &["/a/b"]), vec![false]);
    }
    #[test]
    fn cuenta_todo_pero_limita_filas() {
        let fs: Vec<PathBuf> = (0..500).map(|i| PathBuf::from(format!("/a/f{i}.jpg"))).collect();
        let v = vista_previa("f", "nombre_archivo", true, &fs, 300);
        assert_eq!((v.filas.len(), v.coinciden, v.total), (300, 500, 500));
    }
}
