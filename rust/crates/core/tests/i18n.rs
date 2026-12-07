//! Port de tests/test_localization (comportamiento del Translator) y comparación con la tabla de Python.
use organizador_core::i18n::*;

#[test]
fn claves_en_y_es_coinciden() {
    assert_eq!(Translator::idiomas(), vec!["en", "es"]);
    assert_eq!(Translator::claves("es"), Translator::claves("en"));
    assert!(Translator::claves("es").len() > 50);
}

#[test]
fn idioma_desconocido_cae_a_es_y_clave_faltante_se_devuelve_tal_cual() {
    let t = Translator::new("xx");
    assert_eq!(t.lang, "es");
    assert_eq!(t.t("no_existe"), "no_existe");
}

#[test]
fn formato_con_argumentos_igual_que_python() {
    let en = Translator::new("en");
    assert_eq!(
        en.tr("metrics_text", &[("ficheros", 12usize.into()), ("directorios", 3usize.into()), ("tiempo", 1.2345f64.into())]),
        "Metrics: Scanned: 12 | Directories: 3 | Time: 1.23 ms"
    );
    assert_eq!(
        en.tr("msg_dry_body", &[("ficheros", 3usize.into()), ("megas", 2.5f64.into())]),
        "Simulation finished. 3 duplicates would be processed (2.50 MB)."
    );
    // falta un argumento: se devuelve la plantilla sin tocar, como Python
    let es = Translator::new("es");
    assert!(es.tr("metrics_text", &[("ficheros", 1usize.into())]).contains("{directorios}"));
    // cambiar de idioma
    let mut t = Translator::new("es");
    t.set_language("en");
    assert_eq!(t.lang, "en");
    assert_eq!(t.t("lbl_modo_color"), "Interface Theme:");
}
