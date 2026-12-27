//! Espacio libre en las unidades que usa una operación: antes, durante y después de copiar.
//!
//! Consultar el espacio es una llamada al sistema (`statvfs` en Linux/macOS, `GetDiskFreeSpaceExW`
//! en Windows): no abre ni lee ningún fichero, tarda microsegundos y no frena la copia.
//! Las rutas se agrupan por unidad (letra en Windows, punto de montaje en Linux) para no repetir
//! la misma unidad cuando hay varias carpetas en el mismo disco.
use std::path::Path;

/// Una unidad de disco implicada en la operación, con los papeles que tiene (origen, destino...).
#[derive(Debug, Clone, PartialEq)]
pub struct Unidad {
    /// Raíz de la unidad: `E:\` en Windows, punto de montaje en Linux (`/`, `/mnt/fotos`).
    pub raiz: String,
    /// Bytes disponibles para el usuario ahora mismo.
    pub libre: u64,
    /// Tamaño total de la unidad.
    pub total: u64,
    /// Papeles sin repetir: `origen`, `destino`, `carpeta`.
    pub roles: Vec<String>,
    /// Primera ruta consultada de esta unidad (para enseñar la carpeta concreta).
    pub ejemplo: String,
}

/// Tamaño legible en español: coma decimal y múltiplos de 1024 (los mismos que enseña Windows).
pub fn formato_bytes(n: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let f = n as f64;
    if f >= TB {
        format!("{:.1} TB", f / TB).replace('.', ",")
    } else if f >= GB {
        format!("{:.1} GB", f / GB).replace('.', ",")
    } else if f >= MB {
        format!("{:.0} MB", f / MB)
    } else {
        format!("{:.0} KB", f / 1024.0)
    }
}

/// Raíz de la unidad de una ruta: `E:\Fotos\a` -> `E:\`; `/mnt/fotos/a` -> `/mnt/fotos`.
pub fn raiz_de(ruta: &str) -> String {
    if let Some((letra, _)) = crate::volumenes::partir_ruta_windows(ruta) {
        return format!("{letra}:\\");
    }
    punto_montaje(Path::new(ruta))
}

/// Bytes libres y totales de la primera ruta que exista subiendo por los padres (el destino puede
/// no estar creado todavía y aun así interesa el espacio de su unidad).
pub fn libre(ruta: &Path) -> Option<(u64, u64)> {
    let mut p = ruta.to_path_buf();
    loop {
        if p.exists() {
            if let Some(v) = sistema::libre_y_total(&p) {
                return Some(v);
            }
        }
        if !p.pop() {
            return None;
        }
    }
}

/// Instantánea del espacio en las unidades de esas rutas. `rutas` son pares (papel, ruta).
/// Se conserva el orden de entrada y se descarta lo que no se pueda consultar.
pub fn instantanea(rutas: &[(String, String)]) -> Vec<Unidad> {
    let mut out: Vec<Unidad> = vec![];
    for (rol, ruta) in rutas {
        let ruta = ruta.trim();
        if ruta.is_empty() {
            continue;
        }
        let Some((libre, total)) = libre(Path::new(ruta)) else { continue };
        let raiz = raiz_de(ruta);
        match out.iter_mut().find(|u| u.raiz.eq_ignore_ascii_case(&raiz)) {
            Some(u) => {
                if !u.roles.iter().any(|r| r == rol) {
                    u.roles.push(rol.clone());
                }
            }
            None => out.push(Unidad { raiz, libre, total, roles: vec![rol.clone()], ejemplo: ruta.to_string() }),
        }
    }
    out
}

fn describir(u: &Unidad) -> String {
    format!("{} ({}) {} libres de {}", u.raiz, u.roles.join(", "), formato_bytes(u.libre), formato_bytes(u.total))
}

/// Texto del espacio antes de empezar (sin el prefijo).
pub fn resumen_antes(u: &[Unidad]) -> String {
    u.iter().map(describir).collect::<Vec<_>>().join(" · ")
}

/// Texto del espacio al terminar, con lo que ha cambiado en cada unidad.
pub fn resumen_despues(antes: &[Unidad], ahora: &[Unidad]) -> String {
    let mut partes = vec![];
    for a in antes {
        match ahora.iter().find(|x| x.raiz.eq_ignore_ascii_case(&a.raiz)) {
            Some(d) => {
                let dif = d.libre as i64 - a.libre as i64;
                let cambio = if dif == 0 {
                    "sin cambios".to_string()
                } else if dif < 0 {
                    format!("{} menos", formato_bytes(dif.unsigned_abs()))
                } else {
                    format!("{} más", formato_bytes(dif as u64))
                };
                partes.push(format!("{} ({}) {} libres de {} · {}", d.raiz, a.roles.join(", "), formato_bytes(d.libre), formato_bytes(d.total), cambio));
            }
            None => partes.push(format!("{} ({}) ahora no disponible", a.raiz, a.roles.join(", "))),
        }
    }
    partes.join(" · ")
}

/// Línea para el registro y la consola, antes de empezar. Vacía si no hay unidades.
pub fn linea_antes(u: &[Unidad]) -> String {
    if u.is_empty() {
        return String::new();
    }
    format!("💽 Espacio libre antes: {}", resumen_antes(u))
}

/// Línea para el registro y la consola, al terminar. Vacía si no había unidades al empezar.
pub fn linea_despues(antes: &[Unidad], ahora: &[Unidad]) -> String {
    if antes.is_empty() {
        return String::new();
    }
    format!("💽 Espacio después: {}", resumen_despues(antes, ahora))
}

#[cfg(windows)]
mod sistema {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            directorio: *const u16,
            libre_para_llamante: *mut u64,
            total: *mut u64,
            libre_total: *mut u64,
        ) -> i32;
    }

    pub fn libre_y_total(p: &Path) -> Option<(u64, u64)> {
        let mut w: Vec<u16> = p.as_os_str().encode_wide().collect();
        w.push(0);
        let (mut libre, mut total, mut libre_total) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut libre, &mut total, &mut libre_total) };
        if ok == 0 {
            None
        } else {
            Some((libre, total))
        }
    }
}

#[cfg(unix)]
mod sistema {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn libre_y_total(p: &Path) -> Option<(u64, u64)> {
        let c = CString::new(p.as_os_str().as_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        let bloque = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
        Some((st.f_bavail as u64 * bloque, st.f_blocks as u64 * bloque))
    }
}

#[cfg(not(any(windows, unix)))]
mod sistema {
    use std::path::Path;
    pub fn libre_y_total(_p: &Path) -> Option<(u64, u64)> {
        None
    }
}

/// Punto de montaje más largo que contiene la ruta (Linux/macOS). Si no se puede leer la tabla de
/// montajes se usa `/`: el número de bytes libres no cambia, solo se agruparía de más.
#[cfg(unix)]
fn punto_montaje(p: &Path) -> String {
    let tabla = std::fs::read_to_string("/proc/self/mounts")
        .or_else(|_| std::fs::read_to_string("/etc/mtab"))
        .unwrap_or_default();
    let ruta = p.to_string_lossy().to_string();
    let mut mejor = "/".to_string();
    for linea in tabla.lines() {
        let campos: Vec<&str> = linea.split_whitespace().collect();
        if campos.len() < 2 {
            continue;
        }
        let m = desescapar_montaje(campos[1]);
        let encaja = m == "/" || ruta == m || ruta.starts_with(&format!("{}/", m.trim_end_matches('/')));
        if encaja && m.len() > mejor.len() {
            mejor = m;
        }
    }
    mejor
}

#[cfg(not(unix))]
fn punto_montaje(_p: &Path) -> String {
    String::new()
}

/// `/proc/mounts` escapa espacios, tabuladores, saltos de línea y la barra invertida.
#[cfg(unix)]
fn desescapar_montaje(s: &str) -> String {
    s.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(raiz: &str, libre: u64, total: u64, roles: &[&str]) -> Unidad {
        Unidad { raiz: raiz.into(), libre, total, roles: roles.iter().map(|r| r.to_string()).collect(), ejemplo: format!("{raiz}carpeta") }
    }

    #[test]
    fn formato_en_espanol_con_coma_y_gb_de_1024() {
        assert_eq!(formato_bytes(0), "0 KB");
        assert_eq!(formato_bytes(5 * 1024 * 1024), "5 MB");
        assert_eq!(formato_bytes(1024 * 1024 * 1024), "1,0 GB");
        assert_eq!(formato_bytes(931 * 1024 * 1024 * 1024 + 512 * 1024 * 1024), "931,5 GB");
        assert_eq!(formato_bytes(4 * 1024 * 1024 * 1024 * 1024), "4,0 TB");
    }

    #[test]
    fn raiz_de_letra_de_unidad_y_de_punto_de_montaje() {
        assert_eq!(raiz_de(r"E:\Fotos\2024"), r"E:\");
        assert_eq!(raiz_de("e:/fotos"), r"E:\");
        assert!(raiz_de("/tmp/algo").starts_with('/'));
    }

    #[test]
    fn consulta_el_espacio_de_una_carpeta_real() {
        let d = tempfile::tempdir().unwrap();
        let (libre, total) = libre(d.path()).expect("statvfs de una carpeta temporal");
        assert!(total > 0 && libre <= total, "{libre} de {total}");
    }

    #[test]
    fn agrupa_por_unidad_y_junta_los_papeles() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("origen"), d.path().join("destino"));
        std::fs::create_dir_all(&a).unwrap();
        let rutas = vec![("origen".to_string(), a.to_string_lossy().to_string()), ("destino".to_string(), b.to_string_lossy().to_string())];
        let u = instantanea(&rutas);
        // Las dos carpetas están en la misma unidad: una sola entrada con los dos papeles.
        assert_eq!(u.len(), 1, "{u:?}");
        assert_eq!(u[0].roles, vec!["origen".to_string(), "destino".to_string()]);
        // El destino aún no existe: se consulta su carpeta padre y aun así da números.
        assert!(u[0].total > 0);
    }

    #[test]
    fn rutas_vacias_se_ignoran_y_una_que_no_existe_usa_su_unidad() {
        assert!(instantanea(&[]).is_empty());
        assert!(instantanea(&[("origen".into(), "  ".into())]).is_empty());
        // El destino puede no estar creado todavía: se consulta la unidad de la primera carpeta
        // que sí existe (aquí, la raíz), que es la unidad donde se va a escribir.
        let u = instantanea(&[("destino".into(), "/no/existe/de/verdad/xyz".into())]);
        assert_eq!(u.len(), 1, "{u:?}");
        assert!(u[0].total > 0 && u[0].roles == vec!["destino".to_string()]);
    }

    #[test]
    fn lineas_antes_y_despues_con_el_cambio() {
        let antes = vec![u(r"E:\", 120 * 1024 * 1024 * 1024, 931 * 1024 * 1024 * 1024, &["destino"]), u(r"C:\", 45 * 1024 * 1024 * 1024, 476 * 1024 * 1024 * 1024, &["origen"])];
        let ahora = vec![u(r"E:\", 117 * 1024 * 1024 * 1024, 931 * 1024 * 1024 * 1024, &["destino"]), u(r"C:\", 45 * 1024 * 1024 * 1024, 476 * 1024 * 1024 * 1024, &["origen"])];
        let a = linea_antes(&antes);
        assert!(a.starts_with("💽 Espacio libre antes: E:\\ (destino) 120,0 GB libres de 931,0 GB"), "{a}");
        assert!(a.contains("C:\\ (origen) 45,0 GB libres de 476,0 GB"), "{a}");
        let d = linea_despues(&antes, &ahora);
        assert!(d.contains("E:\\ (destino) 117,0 GB libres de 931,0 GB · 3,0 GB menos"), "{d}");
        assert!(d.contains("C:\\ (origen) 45,0 GB libres de 476,0 GB · sin cambios"), "{d}");
        assert!(linea_antes(&[]).is_empty() && linea_despues(&[], &[]).is_empty());
    }

    #[test]
    fn unidad_que_desaparece_se_dice_y_no_se_inventa() {
        let antes = vec![u(r"F:\", 10, 100, &["destino"])];
        let d = linea_despues(&antes, &[]);
        assert!(d.contains("F:\\ (destino) ahora no disponible"), "{d}");
    }

    #[test]
    fn el_espacio_que_sube_se_muestra_como_mas() {
        let antes = vec![u(r"E:\", 1000 * 1024 * 1024, 2000 * 1024 * 1024, &["destino"])];
        let ahora = vec![u(r"E:\", 1500 * 1024 * 1024, 2000 * 1024 * 1024, &["destino"])];
        assert!(resumen_despues(&antes, &ahora).contains("500 MB más"));
    }
}
