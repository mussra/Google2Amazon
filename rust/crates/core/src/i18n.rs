//! Textos de la interfaz (es/en). Mismas claves y textos que copyfiles_app/localization.py,
//! generados desde ese fichero (src/i18n.json). Si falta una clave se devuelve la clave tal cual.
use std::collections::HashMap;
use std::sync::OnceLock;

static TABLAS: OnceLock<HashMap<String, HashMap<String, String>>> = OnceLock::new();

fn tablas() -> &'static HashMap<String, HashMap<String, String>> {
    TABLAS.get_or_init(|| serde_json::from_str(include_str!("i18n.json")).expect("i18n.json válido"))
}

#[derive(Debug, Clone)]
pub enum Arg {
    Int(i64),
    Num(f64),
    Txt(String),
}
impl From<i64> for Arg { fn from(v: i64) -> Self { Arg::Int(v) } }
impl From<usize> for Arg { fn from(v: usize) -> Self { Arg::Int(v as i64) } }
impl From<f64> for Arg { fn from(v: f64) -> Self { Arg::Num(v) } }
impl From<&str> for Arg { fn from(v: &str) -> Self { Arg::Txt(v.to_string()) } }

pub struct Translator {
    pub lang: String,
}

impl Translator {
    pub fn new(lang: &str) -> Self {
        Self { lang: if tablas().contains_key(lang) { lang.to_string() } else { "es".to_string() } }
    }
    pub fn set_language(&mut self, lang: &str) { *self = Self::new(lang); }
    pub fn idiomas() -> Vec<String> {
        let mut v: Vec<String> = tablas().keys().cloned().collect();
        v.sort();
        v
    }
    pub fn claves(lang: &str) -> Vec<String> {
        let mut v: Vec<String> = tablas().get(lang).map(|t| t.keys().cloned().collect()).unwrap_or_default();
        v.sort();
        v
    }

    /// Texto sin argumentos.
    pub fn t(&self, clave: &str) -> String {
        self.tr(clave, &[])
    }

    /// Texto con argumentos `{nombre}` y `{nombre:.2f}`. Si falta un argumento o la plantilla no es
    /// válida, devuelve la plantilla sin formatear (igual que Python).
    pub fn tr(&self, clave: &str, args: &[(&str, Arg)]) -> String {
        let tabla = tablas().get(&self.lang).or_else(|| tablas().get("es"));
        let plantilla = tabla.and_then(|t| t.get(clave)).cloned().unwrap_or_else(|| clave.to_string());
        if args.is_empty() {
            return plantilla;
        }
        formatear(&plantilla, args).unwrap_or(plantilla)
    }
}

fn formatear(p: &str, args: &[(&str, Arg)]) -> Option<String> {
    let mut out = String::new();
    let mut it = p.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' if it.peek() == Some(&'{') => { it.next(); out.push('{'); }
            '}' if it.peek() == Some(&'}') => { it.next(); out.push('}'); }
            '{' => {
                let mut campo = String::new();
                loop {
                    match it.next()? {
                        '}' => break,
                        x => campo.push(x),
                    }
                }
                let (nombre, spec) = match campo.split_once(':') { Some((a, b)) => (a, Some(b)), None => (campo.as_str(), None) };
                let (_, v) = args.iter().find(|(k, _)| *k == nombre)?;
                out.push_str(&dar_formato(v, spec)?);
            }
            '}' => return None,
            x => out.push(x),
        }
    }
    Some(out)
}

fn dar_formato(v: &Arg, spec: Option<&str>) -> Option<String> {
    match spec {
        None | Some("") => Some(match v { Arg::Int(i) => i.to_string(), Arg::Num(n) => py_float(*n), Arg::Txt(s) => s.clone() }),
        Some(sp) => {
            let dec: usize = sp.strip_prefix('.')?.strip_suffix('f')?.parse().ok()?;
            let n = match v { Arg::Int(i) => *i as f64, Arg::Num(n) => *n, Arg::Txt(_) => return None };
            Some(format!("{n:.dec$}"))
        }
    }
}

fn py_float(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e16 { format!("{n:.1}") } else { n.to_string() }
}

