//! Borrado de duplicados decidido por el usuario (conservar / eliminar por grupo).
//! Antes de tocar cada fichero se comprueba que sigue habiendo al menos una copia conservada con el
//! MISMO contenido (SHA-256). Si no, no se toca y se cuenta como error. Por defecto va a la papelera.
use crate::hashing::sha256_fichero;
use crate::papelera;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanGrupo {
    pub conservar: Vec<String>,
    pub eliminar: Vec<String>,
    /// Grupo de imágenes parecidas (no idénticas): se comprueba el pHash en vez del SHA-256.
    pub similar: bool,
    pub umbral: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Resultado {
    pub eliminados: usize,
    pub bytes: u64,
    pub errores: usize,
}

/// Lee el plan: `[{"conservar": [rutas], "eliminar": [rutas]}, ...]`.
pub fn leer_plan(texto: &str) -> Result<Vec<PlanGrupo>, String> {
    let v: Value = serde_json::from_str(texto).map_err(|e| format!("Plan no válido: {e}"))?;
    let arr = v.as_array().ok_or("El plan debe ser una lista de grupos")?;
    let lista = |g: &Value, k: &str| -> Result<Vec<String>, String> {
        match g.get(k) {
            None => Ok(vec![]),
            Some(x) => x.as_array().ok_or(format!("«{k}» debe ser una lista"))?.iter()
                .map(|s| s.as_str().map(String::from).ok_or(format!("«{k}» solo admite rutas de texto"))).collect(),
        }
    };
    arr.iter().map(|g| Ok(PlanGrupo { conservar: lista(g, "conservar")?, eliminar: lista(g, "eliminar")?, similar: g.get("similar").and_then(|x| x.as_bool()).unwrap_or(false), umbral: g.get("umbral").and_then(|x| x.as_u64()).map(|x| x.min(64) as u32).unwrap_or(crate::similares::UMBRAL_DEFECTO) })).collect()
}

pub fn aplicar(plan: &[PlanGrupo], definitivo: bool, simular: bool, cancel: &AtomicBool, log: &dyn Fn(&str, bool)) -> Resultado {
    let mut r = Resultado::default();
    for (i, g) in plan.iter().enumerate() {
        if g.eliminar.is_empty() { continue; }
        let n = i + 1;
        if g.conservar.is_empty() {
            log(&format!("❌ Grupo {n}: no hay ningún fichero marcado para conservar. No se toca nada de este grupo."), true);
            r.errores += g.eliminar.len();
            continue;
        }
        let conservar: HashSet<&String> = g.conservar.iter().collect();
        // hash de las copias conservadas que existen (SHA-256, o pHash en grupos de imágenes parecidas)
        let mut hashes: Vec<String> = Vec::new();
        let mut perceptuales: Vec<u64> = Vec::new();
        for c in &g.conservar {
            if g.similar {
                if let Some(h) = crate::similares::phash_fichero(Path::new(c)) { perceptuales.push(h); }
            } else if let Ok(Some(h)) = sha256_fichero(Path::new(c), Some(cancel)) { hashes.push(h); }
        }
        let hashes_vacio = if g.similar { perceptuales.is_empty() } else { hashes.is_empty() };
        if hashes_vacio {
            log(&format!("❌ Grupo {n}: las copias a conservar no existen o no se pueden leer. No se toca nada de este grupo."), true);
            r.errores += g.eliminar.len();
            continue;
        }
        for e in &g.eliminar {
            if std::sync::atomic::AtomicBool::load(cancel, std::sync::atomic::Ordering::Relaxed) {
                log("Cancelado.", true);
                return r;
            }
            if conservar.contains(e) {
                log(&format!("❌ {e}: está marcado a la vez para conservar y eliminar. No se toca."), true);
                r.errores += 1;
                continue;
            }
            let p = Path::new(e);
            let tam = match std::fs::metadata(p) { Ok(m) if m.is_file() => m.len(), _ => { log(&format!("❌ {e}: ya no existe o no es un fichero."), true); r.errores += 1; continue; } };
            if g.similar {
                match crate::similares::phash_fichero(p) {
                    Some(h) if perceptuales.iter().any(|k| crate::similares::distancia(*k, h) <= g.umbral) => {}
                    Some(_) => { log(&format!("❌ {e}: ya no se parece a ninguna imagen conservada (umbral {}). No se toca.", g.umbral), true); r.errores += 1; continue; }
                    None => { log(&format!("❌ {e}: no se pudo leer como imagen. No se toca."), true); r.errores += 1; continue; }
                }
            } else { match sha256_fichero(p, Some(cancel)) {
                Ok(Some(h)) if hashes.contains(&h) => {}
                Ok(_) => { log(&format!("❌ {e}: su contenido NO coincide con ninguna copia conservada. No se toca."), true); r.errores += 1; continue; }
                Err(er) => { log(&format!("❌ {e}: no se pudo leer ({er}). No se toca."), true); r.errores += 1; continue; }
            } }
            if simular {
                log(&format!("🔎 SIMULACIÓN: se eliminaría {e}"), false);
                r.eliminados += 1; r.bytes += tam;
                continue;
            }
            let res = if definitivo { std::fs::remove_file(p) } else { papelera::enviar(p) };
            match res {
                Ok(()) => { log(&format!("🗑️ {}: {e}", if definitivo { "ELIMINADO" } else { "a la papelera" }), false); r.eliminados += 1; r.bytes += tam; }
                Err(er) => { log(&format!("❌ {e}: {er}. El fichero sigue donde estaba."), true); r.errores += 1; }
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sin_log() -> impl Fn(&str, bool) { |_, _| {} }

    #[test]
    fn no_borra_si_no_hay_conservado() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a"); fs::write(&a, "x").unwrap();
        let p = vec![PlanGrupo { conservar: vec![], eliminar: vec![a.to_string_lossy().into()], ..Default::default() }];
        let r = aplicar(&p, true, false, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.errores), (0, 1));
        assert!(a.exists());
    }
    #[test]
    fn no_borra_si_el_conservado_falta_o_difiere() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        fs::write(&a, "uno").unwrap(); fs::write(&b, "otro").unwrap();
        let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s(&c)], eliminar: vec![s(&a)], ..Default::default() }, PlanGrupo { conservar: vec![s(&b)], eliminar: vec![s(&a)], ..Default::default() }];
        let r = aplicar(&p, true, false, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.errores), (0, 2));
        assert!(a.exists() && b.exists());
    }
    #[test]
    fn no_borra_si_esta_en_ambas_listas() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a"); fs::write(&a, "x").unwrap();
        let s = a.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s.clone()], eliminar: vec![s], ..Default::default() }];
        let r = aplicar(&p, true, false, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.errores), (0, 1));
        assert!(a.exists());
    }
    #[test]
    fn simular_no_borra_nada_pero_cuenta() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, "igual").unwrap(); fs::write(&b, "igual").unwrap();
        let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s(&a)], eliminar: vec![s(&b)], ..Default::default() }];
        let r = aplicar(&p, true, true, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.bytes, r.errores), (1, 5, 0));
        assert!(a.exists() && b.exists());
    }
    #[test]
    fn borra_definitivo_solo_el_marcado_y_deja_el_conservado() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        for f in [&a, &b, &c] { fs::write(f, "igual").unwrap(); }
        let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s(&a)], eliminar: vec![s(&b), s(&c)], ..Default::default() }];
        let r = aplicar(&p, true, false, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.errores), (2, 0));
        assert!(a.exists() && !b.exists() && !c.exists());
    }
    #[test]
    fn papelera_falla_y_no_pierde_el_fichero_o_lo_envia() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, "igual").unwrap(); fs::write(&b, "igual").unwrap();
        let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s(&a)], eliminar: vec![s(&b)], ..Default::default() }];
        let r = aplicar(&p, false, false, &AtomicBool::new(false), &sin_log());
        assert!(a.exists());
        // o fue a la papelera, o falló y sigue ahí: nunca se pierde sin rastro
        assert!(r.eliminados + r.errores == 1);
        if r.errores == 1 { assert!(b.exists()); } else { assert!(!b.exists()); }
    }
    #[test]
    fn grupo_similar_borra_solo_si_se_parece_y_nunca_si_es_otra_imagen() {
        use image::{DynamicImage, ImageBuffer, Luma};
        let img = |w: u32, f: &dyn Fn(f32, f32) -> f32| DynamicImage::ImageLuma8(ImageBuffer::from_fn(w, w, |x, y| Luma([f(x as f32 / w as f32, y as f32 / w as f32).clamp(0.0, 255.0) as u8])));
        let escena = |fx: f32, fy: f32| 128.0 + 70.0 * (fx * 5.1).sin() * (fy * 3.7).cos() + 35.0 * (fx * 2.3 + fy * 4.1).sin();
        let otra = |fx: f32, fy: f32| 128.0 + 90.0 * (fx * 17.0).sin() * (fy * 13.0).cos();
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a.png"), d.path().join("b.png"), d.path().join("c.png"));
        img(512, &escena).save(&a).unwrap(); img(256, &escena).save(&b).unwrap(); img(256, &otra).save(&c).unwrap();
        let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
        let p = vec![PlanGrupo { conservar: vec![s(&a)], eliminar: vec![s(&b), s(&c)], similar: true, umbral: 10 }];
        let r = aplicar(&p, true, false, &AtomicBool::new(false), &sin_log());
        assert_eq!((r.eliminados, r.errores), (1, 1));
        assert!(a.exists() && !b.exists() && c.exists(), "la parecida se borra; la distinta se respeta");
        // el mismo plan en modo exacto NO borraría la parecida (contenido distinto)
        let (a2, b2) = (d.path().join("a2.png"), d.path().join("b2.png"));
        img(512, &escena).save(&a2).unwrap(); img(256, &escena).save(&b2).unwrap();
        let p = vec![PlanGrupo { conservar: vec![s(&a2)], eliminar: vec![s(&b2)], ..Default::default() }];
        assert_eq!(aplicar(&p, true, false, &AtomicBool::new(false), &sin_log()).errores, 1);
        assert!(b2.exists());
    }
    #[test]
    fn lee_plan() {
        let p = leer_plan(r#"[{"conservar":["a"],"eliminar":["b","c"]}]"#).unwrap();
        assert_eq!(p[0].eliminar.len(), 2);
        assert!(leer_plan("{}").is_err());
        assert!(leer_plan(r#"[{"eliminar":[1]}]"#).is_err());
    }
}
