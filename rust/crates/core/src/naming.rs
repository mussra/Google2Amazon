//! Patrón de renombrado dinámico (equivale a SyncEngine.resolver_nombre_dinamico).
use chrono::{DateTime, Local};
use fancy_regex::Regex;
use std::path::Path;
use std::time::SystemTime;

/// Traduce el reemplazo estilo Python (\1, \g<nombre>) al de Rust (${1}, ${nombre}).
pub fn reemplazo_python_a_rust(r: &str) -> String {
    let c: Vec<char> = r.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '$' => out.push_str("$$"),
            '\\' if i + 1 < c.len() && c[i + 1].is_ascii_digit() => {
                out.push_str(&format!("${{{}}}", c[i + 1]));
                i += 1;
            }
            '\\' if i + 2 < c.len() && c[i + 1] == 'g' && c[i + 2] == '<' => {
                if let Some(fin) = c[i + 3..].iter().position(|x| *x == '>') {
                    let nombre: String = c[i + 3..i + 3 + fin].iter().collect();
                    out.push_str(&format!("${{{nombre}}}"));
                    i += 3 + fin;
                } else {
                    out.push('\\');
                }
            }
            '\\' if i + 1 < c.len() && c[i + 1] == '\\' => {
                out.push('\\');
                i += 1;
            }
            x => out.push(x),
        }
        i += 1;
    }
    out
}

fn usuario() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default()
}

fn equipo() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()))
        .unwrap_or_default()
}

/// AAAAMMDD_HHMMSS en hora local de una marca de tiempo Unix (nombre "por fecha de la foto").
pub fn nombre_por_fecha(mtime: i64) -> String {
    use chrono::TimeZone;
    Local.timestamp_opt(mtime, 0).single().unwrap_or_else(Local::now).format("%Y%m%d_%H%M%S").to_string()
}

pub fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Normaliza una ruta relativa para `{ruta}`: `\` a `/`, sin `.`/`..`, sin vacíos ni caracteres inválidos.
pub fn normalizar_ruta(r: &str) -> String {
    r.replace('\\', "/")
        .split('/')
        .map(|s| s.chars().filter(|c| !matches!(c, '*' | '?' | ':' | '"' | '<' | '>' | '|')).collect::<String>())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "." && s != "..")
        .collect::<Vec<_>>()
        .join("/")
}

pub fn resolver_nombre_dinamico(
    patron: &str,
    archivo: &Path,
    secuencial: usize,
    regex_busca: &str,
    regex_reemplaza: &str,
) -> String {
    resolver_nombre_dinamico_ruta(patron, archivo, secuencial, regex_busca, regex_reemplaza, "")
}

/// Datos de un fichero para expandir la plantilla. `fecha_ref` es la fecha que usan {año},{mes},{dia},{fecha},{fecha_fichero}
/// (la de modificación, o la mejor fecha fiable si se pidió; None = sin fecha fiable).
pub struct DatosNombre {
    pub stem: String,
    pub mtime: i64,
    pub fecha_ref: Option<chrono::NaiveDate>,
    pub dir: String,
    pub ruta_rel: String,
}

/// Fórmula original de DirectorioCorrecto. En este preset se limpia cualquier prefijo previo.
pub const PATRON_DIRECTORIO_CORRECTO: &str = "{año}_{mes}_{dia}/{año}-{mes}-{dia}-{nombre_origen}";
pub fn patron_compatible(patron: &str) -> &str {
    match patron {
        PATRON_DIRECTORIO_CORRECTO | "{ano}_{mes}_{dia}/{ano}-{mes}-{dia}-{nombre_origen}" => "{año}_{mes}_{dia}/{año}-{mes}-{dia}-{nombre_limpio}",
        _ => patron,
    }
}

pub const TOKENS_FECHA: [&str; 12] = ["{año}", "{ano}", "{mes}", "{dia}", "{fecha}", "{fecha_fichero}", "{year}", "{month}", "{day}", "{file_date}", "{date}", "{nombre_limpio}"];
/// ¿La plantilla depende de la fecha de referencia? (si no, no hace falta "sin fecha")
pub fn usa_fecha(patron: &str) -> bool { TOKENS_FECHA.iter().any(|t| patron.contains(t)) }

/// Igual que `resolver_nombre_dinamico`, con `{ruta}` = carpeta del fichero relativa al origen
/// (sin el nombre), con `/` como separador. Vacía si el fichero está en la raíz del origen.
pub fn resolver_nombre_dinamico_ruta(
    patron: &str,
    archivo: &Path,
    secuencial: usize,
    regex_busca: &str,
    regex_reemplaza: &str,
    ruta_rel: &str,
) -> String {
    let mtime = std::fs::metadata(archivo).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
    let mtime: DateTime<Local> = mtime.into();
    let d = DatosNombre {
        stem: stem(archivo),
        mtime: mtime.timestamp(),
        fecha_ref: Some(mtime.date_naive()),
        dir: archivo.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        ruta_rel: ruta_rel.to_string(),
    };
    expandir(patron, &d, secuencial, regex_busca, regex_reemplaza)
}

pub fn expandir(patron: &str, d: &DatosNombre, secuencial: usize, regex_busca: &str, regex_reemplaza: &str) -> String {
    use chrono::TimeZone;
    let f_mtime: DateTime<Local> = Local.timestamp_opt(d.mtime, 0).single().unwrap_or_else(Local::now);
    let f_actual: DateTime<Local> = Local::now();
    let mut nombre_base = d.stem.clone();
    if !regex_busca.is_empty() {
        if let Ok(re) = Regex::new(regex_busca) {
            if let Ok(limpio) = re.try_replacen(&nombre_base, 0, reemplazo_python_a_rust(regex_reemplaza).as_str()) {
                nombre_base = limpio.into_owned();
            }
        }
    }
    let limpio = crate::fechas::sin_prefijo_fecha(&nombre_base).unwrap_or(&nombre_base).to_string();
    let seq = format!("{secuencial:04}");
    let fmt = |d: &DateTime<Local>, f: &str| d.format(f).to_string();
    let dir = d.dir.clone();
    let ruta_rel = d.ruta_rel.as_str();
    let fr = |f: &str| d.fecha_ref.map(|x| x.format(f).to_string()).unwrap_or_else(|| "sin_fecha".into());
    let tokens: Vec<(&str, String)> = vec![
        ("{nombre_origen}", nombre_base.clone()),
        ("{secuencial}", seq.clone()),
        ("{fecha_fichero}", fr("%Y_%m_%d")),
        ("{fecha}", fr("%Y-%m-%d")),
        ("{date}", fr("%Y-%m-%d")),
        ("{nombre_limpio}", limpio),
        ("{año}", fr("%Y")),
        ("{ano}", fr("%Y")),
        ("{mes}", fr("%m")),
        ("{dia}", fr("%d")),
        ("{fecha_actual}", fmt(&f_actual, "%Y_%m_%d")),
        ("{directorio}", dir.clone()),
        ("{usuario}", usuario()),
        ("{equipo}", equipo()),
        ("{source_name}", nombre_base),
        ("{sequential}", seq),
        ("{file_date}", fr("%Y_%m_%d")),
        ("{year}", fr("%Y")),
        ("{month}", fr("%m")),
        ("{day}", fr("%d")),
        ("{current_date}", fmt(&f_actual, "%Y_%m_%d")),
        ("{root_folder}", dir),
        ("{fecha_hora}", fmt(&f_mtime, "%Y%m%d_%H%M%S")),
        ("{datetime}", fmt(&f_mtime, "%Y%m%d_%H%M%S")),
        ("{hora_fichero}", fmt(&f_mtime, "%H%M%S")),
        ("{file_time}", fmt(&f_mtime, "%H%M%S")),
        ("{ruta}", normalizar_ruta(ruta_rel)),
        ("{ruta_relativa}", normalizar_ruta(ruta_rel)),
        ("{path}", normalizar_ruta(ruta_rel)),
    ];
    let mut r = patron_compatible(patron).to_string();
    for (t, v) in tokens {
        r = r.replace(t, &v);
    }
    let r: String = r.chars().filter(|c| !matches!(c, '\\' | '*' | '?' | ':' | '"' | '<' | '>' | '|')).collect();
    // {ruta} vacía puede dejar "//" o "/" inicial: se colapsan.
    let mut limpio = String::new();
    for (i, parte) in r.split('/').enumerate() {
        if parte.is_empty() && i > 0 && limpio.is_empty() { continue; }
        if parte.is_empty() { continue; }
        if !limpio.is_empty() { limpio.push('/'); }
        limpio.push_str(parte);
    }
    if r.ends_with('/') && !limpio.is_empty() { limpio.push('/'); }
    limpio.trim().to_string()
}

/// Ensayo de la fórmula con datos ficticios, sin consultar carpetas ni destinos.
pub fn ejemplo_plantilla(patron: &str, busca: &str, reemplaza: &str) -> Result<(String, String), String> {
    if !busca.is_empty() { crate::regex_wizard::compilar(busca, false)?; }
    let muestra = "PXL_20240829_145800712_MP";
    let d = DatosNombre {
        stem: muestra.into(),
        mtime: 1_724_943_480,
        fecha_ref: chrono::NaiveDate::from_ymd_opt(2024, 8, 29),
        dir: "Camera".into(),
        ruta_rel: "DCIM/Camera".into(),
    };
    let patron = if patron.is_empty() { "{nombre_origen}" } else { patron };
    Ok((format!("{muestra}.jpg"), format!("{}.jpg", expandir(patron, &d, 1, busca, reemplaza))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ejemplo_del_editor_usa_alias_y_regex_real() {
        let (_, r) = ejemplo_plantilla("{ruta_relativa}/{ano}_{nombre_origen}", "(?<=PXL_)20240829_", "").unwrap();
        assert_eq!(r, "DCIM/Camera/2024_PXL_145800712_MP.jpg");
        assert!(ejemplo_plantilla("{nombre_origen}", "[", "").is_err());
    }

    #[test]
    fn reemplazo() {
        assert_eq!(reemplazo_python_a_rust(r"\1_x\g<n>$"), "${1}_x${n}$$");
    }

    #[test]
    fn tokens_y_caracteres_invalidos() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("foto uno.jpg");
        std::fs::write(&f, b"x").unwrap();
        let r = resolver_nombre_dinamico("{nombre_origen}_{secuencial}?*", &f, 7, "", "");
        assert_eq!(r, "foto uno_0007");
        let r = resolver_nombre_dinamico("{sequential}-{source_name}", &f, 12, "uno", "dos");
        assert_eq!(r, "0012-foto dos");
        let r = resolver_nombre_dinamico("{año}/{mes}/{dia}", &f, 1, "", "");
        assert_eq!(r.split('/').count(), 3);
    }

    #[test]
    fn ruta_relativa_normalizada() {
        assert_eq!(normalizar_ruta(r"a\b/../c:/./d"), "a/b/c/d");
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.jpg");
        std::fs::write(&f, b"x").unwrap();
        let r = resolver_nombre_dinamico_ruta("{ruta}/{nombre_origen}", &f, 1, "", "", r"viaje\dia1");
        assert_eq!(r, "viaje/dia1/x");
        let r = resolver_nombre_dinamico_ruta("{ruta}/{nombre_origen}", &f, 1, "", "", "");
        assert_eq!(r, "x");
    }

    #[test]
    fn fecha_hora_de_modificacion_como_aaaammdd_hhmmss() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("IMG_9.jpg");
        std::fs::write(&f, b"x").unwrap();
        filetime::set_file_mtime(&f, filetime::FileTime::from_unix_time(1_662_706_288, 0)).unwrap();
        let esperado = nombre_por_fecha(1_662_706_288);
        assert_eq!(resolver_nombre_dinamico("{fecha_hora}", &f, 1, "", ""), esperado);
        assert_eq!(esperado.len(), 15);
        assert_eq!(&esperado[8..9], "_");
        assert_eq!(resolver_nombre_dinamico("{fecha_hora}_{hora_fichero}", &f, 1, "", ""), format!("{esperado}_{}", &esperado[9..]));
    }

    #[test]
    fn regex_con_grupos_estilo_python() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("IMG_123.jpg");
        std::fs::write(&f, b"x").unwrap();
        let r = resolver_nombre_dinamico("{nombre_origen}", &f, 1, r"IMG_(\d+)", r"foto-\1");
        assert_eq!(r, "foto-123");
    }
}
