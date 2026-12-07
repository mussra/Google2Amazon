use organizador_core::duplicates::*;
use std::sync::atomic::AtomicBool;
fn main() {
    let ruta = std::env::args().nth(1).expect("ruta");
    for modo in [Modo::Tamano, Modo::Completo] {
        let o = DuplicateOptions { incluir_otros: true, incluir_videos: true, incluir_docs: true, modo_criba: modo, max_hilos: 4, ..Default::default() };
        let (g, m) = buscar_duplicados(&[ruta.clone()], &o, &AtomicBool::new(false), &|_| {});
        println!("{modo:?}: {} grupos, {} ficheros, {} hasheados, {:.1} ms", g.len(), m.ficheros, m.hasheados, m.tiempo_ms);
    }
}
