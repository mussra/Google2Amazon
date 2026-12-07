//! Apagado del equipo al terminar. Nunca se programa si hubo errores (mejora sobre la rama original).
use std::process::Command;

/// Programa y argumentos para apagar con retardo (segundos) en la plataforma actual.
pub fn comando_apagado(segundos: u32) -> (String, Vec<String>) {
    if cfg!(windows) { ("shutdown".into(), vec!["/s".into(), "/t".into(), segundos.to_string()]) }
    else if cfg!(target_os = "macos") { ("shutdown".into(), vec!["-h".into(), format!("+{}", (segundos / 60).max(1))]) }
    else { ("shutdown".into(), vec![format!("+{}", (segundos / 60).max(1))]) }
}
pub fn comando_cancelar() -> (String, Vec<String>) {
    if cfg!(windows) { ("shutdown".into(), vec!["/a".into()]) } else { ("shutdown".into(), vec!["-c".into()]) }
}
/// Decide si se debe apagar: solo si se pidió y no hubo errores ni cancelación.
pub fn debe_apagar(pedido: bool, errores: usize, cancelado: bool) -> bool { pedido && errores == 0 && !cancelado }

pub fn programar(segundos: u32) -> std::io::Result<()> { let (p, a) = comando_apagado(segundos); Command::new(p).args(a).spawn().map(|_| ()) }
pub fn cancelar() -> std::io::Result<()> { let (p, a) = comando_cancelar(); Command::new(p).args(a).status().map(|_| ()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solo_apaga_sin_errores() {
        assert!(debe_apagar(true, 0, false));
        assert!(!debe_apagar(true, 1, false));
        assert!(!debe_apagar(true, 0, true));
        assert!(!debe_apagar(false, 0, false));
    }
    #[test]
    fn comando_con_retardo() {
        let (p, a) = comando_apagado(120);
        assert_eq!(p, "shutdown");
        assert!(a.iter().any(|x| x.contains("120") || x.contains("+2")));
    }
}
