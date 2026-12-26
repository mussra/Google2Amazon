//! Preferencias de la interfaz, separadas de las sesiones con nombre. Nunca guarda claves ni comandos.
use serde_json::{json, Map, Value};
use std::{fs, io::{self, Write}, path::Path};

pub(crate) const PESTANAS: &[&str] = &["copiar", "recibir", "duplicados", "espejo", "sincronizar", "android"];

fn campos(tab: &str) -> (&[&str], &[&str]) {
    match tab {
        "copiar" => (&["todo", "hash", "fecha_mejor", "saltar_iguales", "omitir", "simular", "informe"],
            &["x_excluir", "x_mascara-incluir", "x_mascara-excluir", "x_tam-min", "x_tam-max", "x_renombrar-busca", "x_renombrar-reemplaza"]),
        "recibir" => (&["nombre_fecha"], &[]),
        "duplicados" => (&["todo", "completo", "vacios", "similares"], &["x_umbral"]),
        "espejo" => (&["simular", "contenido", "papelera"], &[]),
        "sincronizar" => (&["contenido", "hash", "simular"], &[]),
        "android" => (&["simular"], &["x_serie", "x_raiz", "x_hilos", "x_wifi"]),
        _ => (&[], &[]),
    }
}

fn filtrar(tab: &str, v: &Value) -> Value {
    let (flags, textos) = campos(tab);
    let mut salida = Map::new();
    for k in ["O", "D"] {
        if let Some(items) = v[k].as_array() {
            salida.insert(k.into(), json!(items.iter().filter_map(Value::as_str).filter(|s| s.len() <= 4096).take(256).collect::<Vec<_>>()));
        }
    }
    if matches!(tab, "copiar" | "recibir") {
        if let Some(s) = v["patron"].as_str().filter(|s| s.len() <= 8192) { salida.insert("patron".into(), json!(s)); }
    }
    let opciones: Map<_, _> = flags.iter().filter_map(|k| v["flags"][*k].as_bool().map(|b| (k.to_string(), json!(b)))).collect();
    let entradas: Map<_, _> = textos.iter().filter_map(|k| v["textos"][*k].as_str().filter(|s| s.len() <= 8192).map(|s| (k.to_string(), json!(s)))).collect();
    salida.insert("flags".into(), Value::Object(opciones));
    salida.insert("textos".into(), Value::Object(entradas));
    Value::Object(salida)
}

pub(crate) fn cargar(path: &Path) -> io::Result<Map<String, Value>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    let v: Value = serde_json::from_slice(&bytes)?;
    if v["version"] != 1 { return Err(io::Error::new(io::ErrorKind::InvalidData, "Versión de preferencias no reconocida")); }
    Ok(PESTANAS.iter().filter_map(|t| v["pestanas"].get(*t).filter(|v| v.is_object()).map(|v| (t.to_string(), filtrar(t, v)))).collect())
}

pub(crate) fn guardar(path: &Path, estados: &mut Map<String, Value>, tab: &str, v: &Value) -> io::Result<()> {
    if !PESTANAS.contains(&tab) || !v.is_object() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "Pestaña u opciones no válidas")); }
    let mut siguientes = estados.clone();
    siguientes.insert(tab.into(), filtrar(tab, v));
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(f.as_file_mut(), &json!({"version":1, "pestanas":siguientes}))?;
    f.flush()?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    *estados = siguientes;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    #[test]
    fn restaura_opciones_y_vacios_sin_clave_ni_permisos_de_riesgo() {
        let dir = tempfile::tempdir().unwrap();
        let ruta = dir.path().join("ultimas.json");
        let mut datos = cargar(&ruta).unwrap();
        assert!(datos.is_empty());
        guardar(&ruta, &mut datos, "copiar", &json!({"O":["E:/Fotos Cámara"], "patron":"{año}/{nombre_origen}", "flags":{"hash":true,"fecha_mejor":false,"mover":true,"apagar":true},"textos":{"x_renombrar-busca":"","x_clave":"credencial"}})).unwrap();
        guardar(&ruta, &mut datos, "recibir", &json!({"D":[],"patron":"","flags":{"sin_clave":true,"nombre_fecha":false}})).unwrap();
        assert!(guardar(&ruta, &mut datos, "consola", &json!({"linea":"no guardar"})).is_err());
        let nuevo = cargar(&ruta).unwrap();
        assert_eq!(nuevo["copiar"]["patron"], "{año}/{nombre_origen}");
        assert_eq!(nuevo["copiar"]["O"][0], "E:/Fotos Cámara");
        assert_eq!(nuevo["copiar"]["flags"],json!({"hash":true,"fecha_mejor":false}));
        assert_eq!(nuevo["copiar"]["textos"],json!({"x_renombrar-busca":""}));
        assert_eq!(nuevo["recibir"]["D"], json!([]));
        assert_eq!(nuevo["recibir"]["patron"], "");
        assert_eq!(nuevo["recibir"]["flags"],json!({"nombre_fecha":false}));
    }
}
