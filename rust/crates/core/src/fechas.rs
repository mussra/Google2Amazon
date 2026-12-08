//! Fecha "buena" de una foto para las plantillas de nombre ({año}, {fecha}, {nombre_limpio}...).
//! Orden de confianza: EXIF (captura) > fecha en el nombre original > fecha de modificación. Una fecha
//! dudosa (anterior a 1990, p. ej. 1980-01-02 de FAT/ZIP, o futura) se descarta; si no queda ninguna, "sin_fecha".
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use regex::Regex;
use std::path::Path;

pub const CARPETA_SIN_FECHA: &str = "sin_fecha";

/// Dudosa: anterior al 1-1-1990 o posterior a mañana.
pub fn fiable(d: NaiveDate) -> bool {
    let hoy = Local::now().date_naive();
    d >= NaiveDate::from_ymd_opt(1990, 1, 1).unwrap() && d <= hoy + chrono::Duration::days(1)
}

fn ymd(a: &str, m: &str, d: &str) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(a.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

/// Fecha de captura del EXIF (DateTimeOriginal, si no DateTimeDigitized, si no DateTime). Solo formatos con EXIF
/// (JPEG, TIFF, HEIC, PNG, WebP); en vídeos y otros devuelve None. La hora EXIF es local y no se convierte.
pub fn fecha_exif(p: &Path) -> Option<NaiveDate> {
    let f = std::fs::File::open(p).ok()?;
    let ex = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(f)).ok()?;
    let re = Regex::new(r"(\d{4})\D(\d{2})\D(\d{2})").unwrap();
    for t in [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime] {
        if let Some(fl) = ex.get_field(t, exif::In::PRIMARY) {
            let s = fl.display_value().to_string();
            if let Some(c) = re.captures(&s) {
                if let Some(d) = ymd(&c[1], &c[2], &c[3]) { if fiable(d) { return Some(d); } }
            }
        }
    }
    None
}

/// Fecha dentro del nombre original: AAAA-MM-DD / AAAA_MM_DD / AAAA.MM.DD al principio, o AAAAMMDD (IMG_20040106_..., 20220909_085128).
pub fn fecha_de_nombre(nombre: &str) -> Option<NaiveDate> {
    let a = Regex::new(r"^(\d{4})[-_.](\d{2})[-_.](\d{2})(?:\D|$)").unwrap();
    if let Some(c) = a.captures(nombre) { if let Some(d) = ymd(&c[1], &c[2], &c[3]) { if fiable(d) { return Some(d); } } }
    let b = Regex::new(r"(?:^|\D)((?:19|20)\d{2})(\d{2})(\d{2})(?:\D|$)").unwrap();
    let c = b.captures(nombre)?;
    ymd(&c[1], &c[2], &c[3]).filter(|d| fiable(*d))
}

pub fn fecha_mtime(mtime: i64) -> Option<NaiveDate> {
    Local.timestamp_opt(mtime, 0).single().map(|d| d.date_naive()).filter(|d| fiable(*d))
}

/// La mejor fecha fiable: EXIF, luego nombre, luego mtime (segundos Unix). None = sin fecha.
pub fn mejor_fecha(fichero: &Path, nombre_original: &str, mtime: Option<i64>) -> Option<NaiveDate> {
    if let Some(d) = fecha_exif(fichero) { return Some(d); }
    if let Some(d) = fecha_de_nombre(nombre_original) { return Some(d); }
    // El nombre trae una fecha pero es dudosa (p. ej. 1980-01-02): "sin fecha", no se inventa otra con la modificación.
    if nombre_con_fecha_dudosa(nombre_original) { return None; }
    mtime.and_then(fecha_mtime)
}

fn nombre_con_fecha_dudosa(nombre: &str) -> bool {
    let a = Regex::new(r"^(\d{4})[-_.](\d{2})[-_.](\d{2})(?:\D|$)").unwrap();
    if let Some(c) = a.captures(nombre) { return ymd(&c[1], &c[2], &c[3]).is_some(); }
    let b = Regex::new(r"(?:^|\D)((?:19|20)\d{2})(\d{2})(\d{2})(?:\D|$)").unwrap();
    b.captures(nombre).map(|c| ymd(&c[1], &c[2], &c[3]).is_some()).unwrap_or(false)
}

/// Quita un prefijo de fecha ya puesto (AAAA-MM-DD_, AAAAMMDD_ o la doble AAAA-MM-DD-AAAA-MM-DD_) y devuelve el resto.
pub fn sin_prefijo_fecha(nombre: &str) -> Option<&str> {
    let re = Regex::new(r"^(?:\d{4}[-_.]\d{2}[-_.]\d{2}|\d{8})(?:-\d{4}-\d{2}-\d{2})?[_-]").unwrap();
    re.find(nombre).map(|m| &nombre[m.end()..]).filter(|r| !r.is_empty())
}

pub fn es_tmp(nombre: &str) -> bool { nombre.to_lowercase().ends_with(".tmp") }

#[cfg(test)]
pub mod pruebas {
    use std::io::Cursor;
    /// JPEG mínimo con EXIF (DateTimeOriginal) para pruebas.
    pub fn jpeg_con_exif(fecha: &str) -> Vec<u8> {
        let mut w = exif::experimental::Writer::new();
        let f = exif::Field { tag: exif::Tag::DateTimeOriginal, ifd_num: exif::In::PRIMARY, value: exif::Value::Ascii(vec![fecha.as_bytes().to_vec()]) };
        w.push_field(&f);
        let mut tiff = Cursor::new(Vec::new());
        w.write(&mut tiff, false).unwrap();
        let tiff = tiff.into_inner();
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend(((tiff.len() + 8) as u16).to_be_bytes());
        j.extend(b"Exif\0\0");
        j.extend(&tiff);
        j.extend([0xFF, 0xD9]);
        j
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(a: i32, m: u32, dd: u32) -> NaiveDate { NaiveDate::from_ymd_opt(a, m, dd).unwrap() }

    #[test]
    fn exif_manda_sobre_nombre_y_mtime_y_las_dudosas_se_descartan() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("IMG_20200101_000000.jpg");
        std::fs::write(&p, pruebas::jpeg_con_exif("2004:01:06 10:11:12")).unwrap();
        assert_eq!(fecha_exif(&p), Some(d(2004, 1, 6)));
        assert_eq!(mejor_fecha(&p, "IMG_20200101_000000.jpg", Some(1_662_706_288)), Some(d(2004, 1, 6)));
        let q = t.path().join("x.jpg");
        std::fs::write(&q, pruebas::jpeg_con_exif("1980:01:02 00:00:00")).unwrap();
        assert_eq!(fecha_exif(&q), None, "1980 es dudosa");
        assert_eq!(mejor_fecha(&q, "IMG_20200101_000000.jpg", None), Some(d(2020, 1, 1)), "cae al nombre");
        let sin = t.path().join("v.mp4");
        std::fs::write(&sin, b"no exif").unwrap();
        assert_eq!(mejor_fecha(&sin, "v.mp4", Some(1_662_706_288)), fecha_mtime(1_662_706_288), "vídeo: mtime");
        assert_eq!(mejor_fecha(&sin, "v.mp4", Some(315_619_200)), None, "1980-01-02 de mtime: sin fecha");
    }

    #[test]
    fn fecha_en_el_nombre() {
        assert_eq!(fecha_de_nombre("2004-01-06_DSC00494.jpg"), Some(d(2004, 1, 6)));
        assert_eq!(fecha_de_nombre("IMG_20220909_085128.jpg"), Some(d(2022, 9, 9)));
        assert_eq!(fecha_de_nombre("x202209091.jpg"), None, "9 dígitos seguidos no es AAAAMMDD");
        assert_eq!(fecha_de_nombre("DSC00494.jpg"), None);
        assert_eq!(fecha_de_nombre("19800102_x.jpg"), None, "dudosa");
        assert_eq!(fecha_de_nombre("20221345_x.jpg"), None, "fecha imposible");
    }

    #[test]
    fn prefijo_de_fecha_se_quita_una_o_dos_veces() {
        assert_eq!(sin_prefijo_fecha("2004-01-06_DSC00494"), Some("DSC00494"));
        assert_eq!(sin_prefijo_fecha("2004-01-06-2004-01-06_DSC00494"), Some("DSC00494"));
        assert_eq!(sin_prefijo_fecha("DSC00494"), None);
        assert!(es_tmp("X.TMP") && !es_tmp("a.tmpl"));
    }
}
