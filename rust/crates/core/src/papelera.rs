//! Papelera del sistema (equivalente a send2trash de Python) y borrado permanente.
//! Nunca borra de forma permanente si la papelera falla: devuelve el error.
use std::io;
use std::path::Path;

/// Envía un fichero a la papelera del sistema. Si no se puede, devuelve error y el fichero queda donde estaba.
pub fn enviar(ruta: &Path) -> io::Result<()> {
    let r = ruta.canonicalize()?;
    trash::delete(&r).map_err(|e| io::Error::new(io::ErrorKind::Other, format!("papelera: {e}")))
}

/// Método elegido en la configuración de duplicados: "Enviar a la Papelera (Seguro)" o
/// "Eliminación Destructiva Permanente" (mismos textos que Python). Devuelve Ok(true) si se envió a la
/// papelera y Ok(false) si fue permanente.
pub fn eliminar(ruta: &Path, metodo: &str) -> io::Result<bool> {
    if metodo.contains("Papelera") || metodo.contains("Trash") {
        enviar(ruta)?;
        Ok(true)
    } else {
        std::fs::remove_file(ruta)?;
        Ok(false)
    }
}
