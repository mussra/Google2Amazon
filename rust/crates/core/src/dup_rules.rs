//! Reglas con regex para decidir qué copia de un grupo de duplicados se MANTIENE.
//! Equivale a dup_rules.py. Diferencia conocida: el motor `regex` de Rust no admite
//! lookahead/lookbehind ni retroreferencias (Python sí); una regla así se rechaza al
//! validar con un error claro, nunca se ignora en silencio.
use regex::{Regex, RegexBuilder};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ReglaInvalida {
    #[error("{0}")]
    Msg(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Regla {
    pub tipo: String,
    pub patron: String,
}

const TIPOS_REGEX: [&str; 4] = ["preferir_ruta", "evitar_ruta", "preferir_nombre", "evitar_nombre"];
const TIPOS_SIMPLES: [&str; 6] = [
    "mas_antiguo", "mas_reciente", "nombre_mas_corto", "nombre_mas_largo", "ruta_mas_corta",
    "ruta_mas_larga",
];

fn rx(p: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(p).case_insensitive(true).build()
}

pub fn validar_regex(patron: &str) -> Option<String> {
    if patron.is_empty() {
        return None;
    }
    rx(patron).err().map(|e| e.to_string())
}

pub fn parsear_reglas(texto: &str) -> Result<Vec<Regla>, ReglaInvalida> {
    let mut out = vec![];
    for (i, linea) in texto.lines().enumerate() {
        let n = i + 1;
        let linea = linea.trim();
        if linea.is_empty() || linea.starts_with('#') {
            continue;
        }
        let (tipo, patron) = match linea.split_once(':') {
            Some((t, p)) => (t.trim().to_lowercase(), p.trim().to_string()),
            None => (linea.trim().to_lowercase(), String::new()),
        };
        if TIPOS_REGEX.contains(&tipo.as_str()) {
            if patron.is_empty() {
                return Err(ReglaInvalida::Msg(format!("Línea {n}: '{tipo}' necesita una expresión regular")));
            }
            if let Some(e) = validar_regex(&patron) {
                return Err(ReglaInvalida::Msg(format!("Línea {n}: regex inválida ({e})")));
            }
        } else if !TIPOS_SIMPLES.contains(&tipo.as_str()) {
            return Err(ReglaInvalida::Msg(format!("Línea {n}: tipo de regla desconocido '{tipo}'")));
        }
        out.push(Regla { tipo, patron });
    }
    Ok(out)
}

fn basename(p: &str) -> &str {
    p.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(p)
}

fn mtime(p: &str) -> f64 {
    std::fs::metadata(Path::new(p))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(f64::INFINITY)
}

fn acotar(cands: Vec<String>, r: &Regla) -> Vec<String> {
    let t = r.tipo.as_str();
    if TIPOS_REGEX.contains(&t) {
        let re = rx(&r.patron).expect("validada al parsear");
        let campo = |p: &str| -> String { if t.ends_with("ruta") { p.to_string() } else { basename(p).to_string() } };
        let (coinc, resto): (Vec<_>, Vec<_>) = cands.iter().cloned().partition(|p| re.is_match(&campo(p)));
        return if t.starts_with("preferir") {
            if coinc.is_empty() { cands } else { coinc }
        } else if resto.is_empty() {
            cands
        } else {
            resto
        };
    }
    let clave = |p: &str| -> f64 {
        match t {
            "mas_antiguo" => mtime(p),
            "mas_reciente" => -mtime(p),
            "nombre_mas_corto" => basename(p).chars().count() as f64,
            "nombre_mas_largo" => -(basename(p).chars().count() as f64),
            "ruta_mas_corta" => p.chars().count() as f64,
            _ => -(p.chars().count() as f64),
        }
    };
    let mejor = cands.iter().map(|p| clave(p)).fold(f64::INFINITY, f64::min);
    cands.into_iter().filter(|p| clave(p) == mejor).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Mantener,
    Eliminar,
}

/// {ruta: Mantener|Eliminar}. Siempre queda al menos una en Mantener; determinista
/// (desempata por orden alfabético, igual que Python).
pub fn decidir_grupo(rutas: &[String], reglas: &[Regla], proteger_regex: &str) -> BTreeMap<String, Accion> {
    let mut out = BTreeMap::new();
    if rutas.is_empty() {
        return out;
    }
    let mut cands: Vec<String> = rutas.to_vec();
    cands.sort();
    for r in reglas {
        cands = acotar(cands, r);
    }
    let keeper = cands[0].clone();
    let prot = if proteger_regex.is_empty() { None } else { rx(proteger_regex).ok() };
    for p in rutas {
        let protegida = prot.as_ref().map_or(false, |r| r.is_match(p));
        out.insert(p.clone(), if *p == keeper || protegida { Accion::Mantener } else { Accion::Eliminar });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use filetime::{set_file_mtime, FileTime};

    fn r() -> Vec<String> {
        vec!["/f/Originales/a.jpg".into(), "/f/Descargas/a (1).jpg".into(), "/f/Backup/copia_a.jpg".into()]
    }
    fn mant(d: &BTreeMap<String, Accion>) -> Vec<String> {
        d.iter().filter(|(_, a)| **a == Accion::Mantener).map(|(p, _)| p.clone()).collect()
    }

    #[test]
    fn preferir_y_evitar_ruta() {
        let d = decidir_grupo(&r(), &parsear_reglas("preferir_ruta: originales").unwrap(), "");
        assert_eq!(mant(&d), vec!["/f/Originales/a.jpg"]);
        let d = decidir_grupo(&r(), &parsear_reglas("evitar_ruta: descargas|backup").unwrap(), "");
        assert_eq!(mant(&d), vec!["/f/Originales/a.jpg"]);
    }

    #[test]
    fn nombre_y_orden_de_reglas() {
        let reglas = parsear_reglas("evitar_nombre: \\(\\d+\\)\nnombre_mas_corto").unwrap();
        assert_eq!(mant(&decidir_grupo(&r(), &reglas, "")), vec!["/f/Originales/a.jpg"]);
    }

    #[test]
    fn regla_sin_coincidencias_no_vacia_candidatos() {
        let d = decidir_grupo(&r(), &parsear_reglas("preferir_ruta: NOEXISTE").unwrap(), "");
        assert_eq!(mant(&d).len(), 1);
    }

    #[test]
    fn evitar_todo_siempre_deja_una() {
        let d = decidir_grupo(&r(), &parsear_reglas("evitar_ruta: .").unwrap(), "");
        assert_eq!(mant(&d).len(), 1);
    }

    #[test]
    fn proteger_nunca_elimina() {
        let d = decidir_grupo(&r(), &parsear_reglas("preferir_ruta: descargas").unwrap(), "backup");
        assert_eq!(d["/f/Backup/copia_a.jpg"], Accion::Mantener);
        assert_eq!(d["/f/Descargas/a (1).jpg"], Accion::Mantener);
        assert_eq!(d["/f/Originales/a.jpg"], Accion::Eliminar);
    }

    #[test]
    fn fecha() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.jpg");
        let b = t.path().join("b.jpg");
        std::fs::write(&a, b"1").unwrap();
        std::fs::write(&b, b"1").unwrap();
        set_file_mtime(&a, FileTime::from_unix_time(2000, 0)).unwrap();
        set_file_mtime(&b, FileTime::from_unix_time(1000, 0)).unwrap();
        let (sa, sb) = (a.to_string_lossy().to_string(), b.to_string_lossy().to_string());
        let d = decidir_grupo(&[sa.clone(), sb.clone()], &parsear_reglas("mas_antiguo").unwrap(), "");
        assert_eq!(d[&sb], Accion::Mantener);
        let d = decidir_grupo(&[sa.clone(), sb.clone()], &parsear_reglas("mas_reciente").unwrap(), "");
        assert_eq!(d[&sa], Accion::Mantener);
    }

    #[test]
    fn determinista() {
        let mut inv = r();
        inv.reverse();
        assert_eq!(decidir_grupo(&r(), &[], ""), decidir_grupo(&inv, &[], ""));
    }

    #[test]
    fn errores() {
        for malo in ["preferir_ruta", "preferir_ruta: [", "inventada: x", "preferir_ruta: (?=a)a"] {
            assert!(parsear_reglas(malo).is_err(), "{malo}");
        }
        assert_eq!(parsear_reglas("# comentario\n\nmas_antiguo"), parsear_reglas("mas_antiguo"));
    }

    #[test]
    fn regex_con_dos_puntos() {
        let r = parsear_reglas("preferir_ruta: C:\\\\Fotos").unwrap();
        assert_eq!(r[0].patron, "C:\\\\Fotos");
    }
}
