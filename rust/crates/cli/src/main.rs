//! Organizador Inteligente (Rust). Con argumentos es una consola; sin argumentos (o con `gui`) abre la interfaz.
use std::process::ExitCode;
use std::sync::{atomic::AtomicBool, Arc};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "gui" || args[0] == "interfaz" {
        let abrir = !args.iter().any(|a| a == "--sin-navegador");
        if let Err(e) = organizador_web::servir(abrir) { eprintln!("No se pudo arrancar la interfaz: {e}"); return ExitCode::from(1); }
        return ExitCode::SUCCESS;
    }
    let sal: organizador_web::comandos::Salida = Arc::new(|m, es_err| if es_err { eprintln!("{m}") } else { println!("{m}") });
    ExitCode::from(organizador_web::comandos::ejecutar(&args, sal, Arc::new(AtomicBool::new(false))) as u8)
}
