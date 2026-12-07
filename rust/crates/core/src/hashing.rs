use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub const BLOQUE_PARCIAL: u64 = 65536;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 completo en streaming. `None` si se cancela a mitad.
pub fn sha256_fichero(path: &Path, cancel: Option<&AtomicBool>) -> std::io::Result<Option<String>> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.map_or(false, |c| c.load(Ordering::Relaxed)) {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some(hex(&h.finalize())))
}

/// Hash de los primeros y últimos 64 KB (criba previa al hash completo).
pub fn hash_parcial(path: &Path, tamano: u64) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BLOQUE_PARCIAL as usize];
    let n = read_full(&mut f, &mut buf)?;
    h.update(&buf[..n]);
    if tamano > 2 * BLOQUE_PARCIAL {
        f.seek(SeekFrom::Start(tamano - BLOQUE_PARCIAL))?;
        let n = read_full(&mut f, &mut buf)?;
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn read_full(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let n = f.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}
