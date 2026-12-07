//! Contador global de bytes copiados, para mostrar progreso real en la interfaz.
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub static BYTES_COPIADOS: AtomicU64 = AtomicU64::new(0);

pub fn reiniciar() { BYTES_COPIADOS.store(0, Ordering::Relaxed); }
pub fn leer() -> u64 { BYTES_COPIADOS.load(Ordering::Relaxed) }

/// Copia por trozos de 1 MiB sumando al contador. Devuelve los bytes copiados.
pub fn copiar(origen: &Path, destino: &Path) -> io::Result<u64> {
    let mut r = File::open(origen)?;
    let mut w = File::create(destino)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 { break; }
        w.write_all(&buf[..n])?;
        total += n as u64;
        BYTES_COPIADOS.fetch_add(n as u64, Ordering::Relaxed);
    }
    w.flush()?;
    if let Ok(m) = std::fs::metadata(origen) { let _ = std::fs::set_permissions(destino, m.permissions()); }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copia_y_cuenta_bytes() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::write(&a, vec![7u8; 2_500_000]).unwrap();
        let antes = leer();
        assert_eq!(copiar(&a, &b).unwrap(), 2_500_000);
        assert!(leer() >= antes + 2_500_000);
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    }
    #[test]
    fn origen_inexistente_da_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(copiar(&d.path().join("no"), &d.path().join("x")).is_err());
        assert!(!d.path().join("x").exists());
    }
}
