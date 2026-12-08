//! Configuración. Los nombres de campo son los mismos que en el JSON de la versión
//! Python (`AppConfig`), así que un fichero de configuración existente se carga tal cual;
//! los campos desconocidos se ignoran y los que faltan toman su valor por defecto.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub idioma: String,
    pub origen: String,
    pub destino: String,
    pub chk_fotos: bool,
    pub chk_videos: bool,
    pub chk_docs: bool,
    pub chk_otros: bool,
    pub modo_mover: bool,
    pub dry_run: bool,
    pub copia_atomica: bool,
    pub colision: String, // "renombrar" | "omitir"
    pub regex_excluir: String,
    pub patron_renombrado: String,
    /// "mtime" (como el original Python) o "mejor" (EXIF > fecha del nombre > modificación; las dudosas se descartan).
    pub fecha_origen: String,
    /// Plantilla para los ficheros sin fecha fiable cuando fecha_origen = "mejor" y la plantilla usa fechas.
    pub patron_sin_fecha: String,
    pub ren_regex_busca: String,
    pub ren_regex_reemplaza: String,
    pub filtro_tamano_min: String,
    pub filtro_tamano_max: String,
    pub origenes_extra: String,
    pub saltar_mismo_contenido: bool,
    pub destinos_extra: String,
    pub verificar_copia: String, // "tamano" | "hash"
    pub mascara_incluir: String,
    pub mascara_excluir: String,
    pub dup_modo_criba: String,
    pub dup_hash_parcial: bool,
    pub dup_incluir_vacios: bool,
    pub dup_reglas: String,
    pub dup_proteger_regex: String,
    pub espejo_borrar_sobrantes: bool,
    pub espejo_comparar: String,
    pub android_roots: String,
    pub android_hilos: u32,
    pub android_verificar_hash: bool,
    pub android_borrar_tras_verificar: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            idioma: "es".into(),
            origen: String::new(),
            destino: String::new(),
            chk_fotos: true,
            chk_videos: false,
            chk_docs: false,
            chk_otros: false,
            modo_mover: false,
            dry_run: false,
            copia_atomica: true,
            colision: "renombrar".into(),
            regex_excluir: r"(?i)\.(tmp|bak|ds_store|thumbs\.db)$".into(),
            patron_renombrado: "{año}/{mes}/{dia}/ARCHIVO_{secuencial}".into(),
            fecha_origen: "mtime".into(),
            patron_sin_fecha: "sin_fecha/{nombre_origen}".into(),
            ren_regex_busca: String::new(),
            ren_regex_reemplaza: String::new(),
            filtro_tamano_min: String::new(),
            filtro_tamano_max: String::new(),
            origenes_extra: String::new(),
            saltar_mismo_contenido: false,
            destinos_extra: String::new(),
            verificar_copia: "tamano".into(),
            mascara_incluir: String::new(),
            mascara_excluir: String::new(),
            dup_modo_criba: "tamano".into(),
            dup_hash_parcial: true,
            dup_incluir_vacios: false,
            dup_reglas: String::new(),
            dup_proteger_regex: String::new(),
            espejo_borrar_sobrantes: false,
            espejo_comparar: "tamano_fecha".into(),
            android_roots: "/sdcard".into(),
            android_hilos: 3,
            android_verificar_hash: true,
            android_borrar_tras_verificar: false,
        }
    }
}

impl AppConfig {
    /// Carga tolerante: ausente o corrupta -> valores por defecto.
    pub fn cargar(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn size_filter_mb(&self) -> (Option<f64>, Option<f64>) {
        let p = |v: &str| v.trim().parse::<f64>().ok();
        (p(&self.filtro_tamano_min), p(&self.filtro_tamano_max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_antigua_sin_campos_nuevos_carga() {
        let c: AppConfig = serde_json::from_str(r#"{"origen":"/a","destino":"/b","viejo":1,"modo_mover":true}"#).unwrap();
        assert_eq!(c.origen, "/a");
        assert!(c.modo_mover);
        assert_eq!(c.android_roots, "/sdcard");
        assert!(!c.espejo_borrar_sobrantes);
    }

    #[test]
    fn corrupta_da_defecto() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.json");
        std::fs::write(&p, "{no json").unwrap();
        assert_eq!(AppConfig::cargar(&p).colision, "renombrar");
        assert_eq!(AppConfig::cargar(&d.path().join("no.json")).idioma, "es");
    }

    #[test]
    fn filtros_de_tamano() {
        let mut c = AppConfig::default();
        c.filtro_tamano_min = " 1.5 ".into();
        c.filtro_tamano_max = "x".into();
        assert_eq!(c.size_filter_mb(), (Some(1.5), None));
    }
}
