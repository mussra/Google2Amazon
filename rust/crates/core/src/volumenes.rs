//! Identidad de volumen: reconoce un disco por su número de serie / GUID y no por la letra de unidad,
//! que Windows puede cambiar al reconectarlo. La lógica de resolución es pura (recibe la lista de
//! volúmenes conectados) para poder probarla sin Windows; solo `volumenes_conectados` toca el sistema.
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Volumen {
    /// Raíz con letra, p. ej. `E:\`.
    pub raiz: String,
    /// Número de serie de volumen en hex mayúsculas sin guion (8 dígitos), p. ej. `A1B2C3D4`.
    pub serie: String,
    /// GUID del volumen (`\\?\Volume{...}\`), distinto por partición; vacío si no se pudo leer.
    pub guid: String,
    /// Nombre del disco tal como lo ve el usuario (puede estar vacío).
    pub etiqueta: String,
}

#[derive(Deserialize)]
struct Fila {
    #[serde(rename = "DriveLetter")]
    letra: Option<String>,
    #[serde(rename = "Label")]
    etiqueta: Option<String>,
    #[serde(rename = "SerialNumber")]
    serie: Option<i64>,
    #[serde(rename = "DeviceID")]
    guid: Option<String>,
}

pub fn serie_hex(n: i64) -> String {
    format!("{:08X}", n as u32)
}

/// Interpreta la salida JSON de PowerShell (`ConvertTo-Json`: objeto suelto si hay un solo volumen, lista si varios).
pub fn parsear_volumenes_json(t: &str) -> Vec<Volumen> {
    let t = t.trim().trim_start_matches('\u{feff}');
    if t.is_empty() {
        return vec![];
    }
    let filas: Vec<Fila> = match serde_json::from_str::<Vec<Fila>>(t) {
        Ok(v) => v,
        Err(_) => serde_json::from_str::<Fila>(t).map(|f| vec![f]).unwrap_or_default(),
    };
    filas
        .into_iter()
        .filter_map(|f| {
            let letra = f.letra?.trim().trim_end_matches(':').to_uppercase();
            if letra.len() != 1 {
                return None;
            }
            Some(Volumen { raiz: format!("{letra}:\\"), serie: f.serie.map(serie_hex).unwrap_or_default(), guid: f.guid.unwrap_or_default(), etiqueta: f.etiqueta.unwrap_or_default().trim().to_string() })
        })
        .collect()
}

/// Volúmenes con letra conectados ahora. Solo Windows (PowerShell, independiente del idioma); en otros
/// sistemas devuelve vacío. Gancho de pruebas: si existe ORGANIZADOR_VOLUMENES_JSON se usa ese JSON
/// (mismo formato que la salida de PowerShell) en vez de consultar el sistema.
pub fn volumenes_conectados() -> Vec<Volumen> {
    if let Ok(j) = std::env::var("ORGANIZADOR_VOLUMENES_JSON") {
        return parsear_volumenes_json(&j);
    }
    consultar_sistema()
}

#[cfg(windows)]
fn consultar_sistema() -> Vec<Volumen> {
    use std::os::windows::process::CommandExt;
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-CimInstance Win32_Volume | Where-Object { $_.DriveLetter } | Select-Object DriveLetter,Label,SerialNumber,DeviceID | ConvertTo-Json -Compress";
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(0x0800_0000).output();
    match out {
        Ok(o) if o.status.success() => parsear_volumenes_json(&String::from_utf8_lossy(&o.stdout)),
        _ => vec![],
    }
}
#[cfg(not(windows))]
fn consultar_sistema() -> Vec<Volumen> {
    vec![]
}

/// Letra de unidad y resto de una ruta estilo Windows (`E:\Fotos\a` -> ("E", "Fotos\a")).
pub fn partir_ruta_windows(p: &str) -> Option<(char, String)> {
    let mut c = p.chars();
    let l = c.next()?;
    if !l.is_ascii_alphabetic() || c.next()? != ':' {
        return None;
    }
    Some((l.to_ascii_uppercase(), p[2..].trim_start_matches(['\\', '/']).to_string()))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Resolucion {
    /// La ruta guardada sigue siendo válida (misma letra, mismo disco) o no hay identidad con la que comparar.
    Misma(String),
    /// El disco está conectado con otra letra. `ruta` es la nueva; hay que mostrar `etiqueta` al usuario.
    Reasignada { ruta: String, antes: String, ahora: String, etiqueta: String },
    /// El disco no está conectado. Si la letra guardada la ocupa OTRO disco se indica en `ocupada_por`:
    /// nunca se usa esa ruta, para no copiar al disco equivocado.
    Ausente { etiqueta: String, ocupada_por: Option<String> },
    /// Varios volúmenes con la misma identidad (discos clonados): no se elige uno solo.
    Ambigua { candidatos: Vec<String> },
}

/// Resuelve la ruta guardada contra los volúmenes conectados. Casa primero por GUID (si se guardó) y si no por serie.
pub fn resolver(path: &str, volume_id: &str, volume_guid: &str, etiqueta_guardada: &str, vols: &[Volumen]) -> Resolucion {
    let sin_id = volume_id.is_empty() || volume_id == "UNKNOWN";
    let Some((letra, resto)) = partir_ruta_windows(path) else { return Resolucion::Misma(path.to_string()) };
    if sin_id && volume_guid.is_empty() {
        return Resolucion::Misma(path.to_string());
    }
    if vols.is_empty() {
        // Sin lista (no se pudo consultar): no se puede afirmar nada; se conserva la ruta, como antes.
        return Resolucion::Misma(path.to_string());
    }
    let coincide = |v: &Volumen| if !volume_guid.is_empty() && !v.guid.is_empty() { v.guid.eq_ignore_ascii_case(volume_guid) } else { !sin_id && v.serie.eq_ignore_ascii_case(volume_id) };
    let letra_s = format!("{letra}:\\");
    let en_letra = vols.iter().find(|v| v.raiz.eq_ignore_ascii_case(&letra_s));
    if en_letra.map(coincide) == Some(true) {
        return Resolucion::Misma(path.to_string());
    }
    let cands: Vec<&Volumen> = vols.iter().filter(|v| coincide(v)).collect();
    match cands.len() {
        0 => Resolucion::Ausente { etiqueta: etiqueta_guardada.to_string(), ocupada_por: en_letra.map(|v| if v.etiqueta.is_empty() { format!("{} (sin nombre)", v.raiz) } else { format!("{} ({})", v.etiqueta, v.raiz) }) },
        1 => {
            let v = cands[0];
            let ruta = if resto.is_empty() { v.raiz.clone() } else { format!("{}{}", v.raiz, resto) };
            Resolucion::Reasignada { ruta, antes: letra_s, ahora: v.raiz.clone(), etiqueta: if v.etiqueta.is_empty() { etiqueta_guardada.to_string() } else { v.etiqueta.clone() } }
        }
        _ => Resolucion::Ambigua { candidatos: cands.iter().map(|v| v.raiz.clone()).collect() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(r: &str, s: &str, g: &str, e: &str) -> Volumen { Volumen { raiz: r.into(), serie: s.into(), guid: g.into(), etiqueta: e.into() } }

    #[test]
    fn parsea_lista_y_objeto_unico_con_serie_firmada() {
        let lista = r#"[{"DriveLetter":"C:","Label":"Sistema","SerialNumber":1234,"DeviceID":"\\\\?\\Volume{a}\\"},{"DriveLetter":"e:","Label":"Fotos ñ","SerialNumber":-1412584499,"DeviceID":"\\\\?\\Volume{b}\\"},{"DriveLetter":null,"Label":"x","SerialNumber":1,"DeviceID":"z"}]"#;
        let p = parsear_volumenes_json(lista);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].serie, "000004D2");
        assert_eq!(p[1].raiz, "E:\\");
        assert_eq!(p[1].serie, serie_hex(-1412584499));
        assert_eq!(p[1].etiqueta, "Fotos ñ");
        let uno = parsear_volumenes_json("\u{feff}{\"DriveLetter\":\"D:\",\"Label\":null,\"SerialNumber\":255,\"DeviceID\":\"g\"}");
        assert_eq!(uno, vec![v("D:\\", "000000FF", "g", "")]);
        assert!(parsear_volumenes_json("").is_empty());
        assert!(parsear_volumenes_json("basura").is_empty());
    }

    #[test]
    fn misma_letra_mismo_disco() {
        let vols = [v("E:\\", "AAAA1111", "g1", "Backup")];
        assert_eq!(resolver(r"E:\Fotos", "AAAA1111", "", "Backup", &vols), Resolucion::Misma(r"E:\Fotos".into()));
    }

    #[test]
    fn cambia_la_letra_se_encuentra_por_serie_y_se_muestra_el_nombre() {
        let vols = [v("C:\\", "1", "", "Sistema"), v("G:\\", "AAAA1111", "g1", "Backup")];
        match resolver(r"E:\Fotos\2024", "aaaa1111", "", "", &vols) {
            Resolucion::Reasignada { ruta, antes, ahora, etiqueta } => {
                assert_eq!(ruta, r"G:\Fotos\2024");
                assert_eq!((antes.as_str(), ahora.as_str(), etiqueta.as_str()), ("E:\\", "G:\\", "Backup"));
            }
            o => panic!("{o:?}"),
        }
        // raíz del disco
        assert!(matches!(resolver(r"E:\", "AAAA1111", "", "", &vols), Resolucion::Reasignada { ruta, .. } if ruta == "G:\\"));
    }

    #[test]
    fn la_letra_guardada_ocupada_por_otro_disco_nunca_se_usa() {
        let vols = [v("E:\\", "BBBB2222", "g2", "Pendrive")];
        match resolver(r"E:\Fotos", "AAAA1111", "", "Backup", &vols) {
            Resolucion::Ausente { etiqueta, ocupada_por } => {
                assert_eq!(etiqueta, "Backup");
                assert_eq!(ocupada_por.as_deref(), Some("Pendrive (E:\\)"));
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn guid_manda_sobre_serie_y_discos_clonados_son_ambiguos() {
        // misma serie en dos particiones: el GUID desempata
        let vols = [v("F:\\", "AAAA1111", "g1", "A"), v("H:\\", "AAAA1111", "g2", "B")];
        assert!(matches!(resolver(r"E:\x", "AAAA1111", "g2", "", &vols), Resolucion::Reasignada { ahora, .. } if ahora == "H:\\"));
        // sin GUID guardado: ambiguo, no se elige
        assert!(matches!(resolver(r"E:\x", "AAAA1111", "", "", &vols), Resolucion::Ambigua { candidatos } if candidatos == vec!["F:\\".to_string(), "H:\\".to_string()]));
    }

    #[test]
    fn sin_identidad_o_sin_lista_se_conserva_la_ruta() {
        let vols = [v("G:\\", "AAAA1111", "", "")];
        assert_eq!(resolver(r"E:\x", "", "", "", &vols), Resolucion::Misma(r"E:\x".into()));
        assert_eq!(resolver(r"E:\x", "UNKNOWN", "", "", &vols), Resolucion::Misma(r"E:\x".into()));
        assert_eq!(resolver(r"E:\x", "AAAA1111", "", "", &[]), Resolucion::Misma(r"E:\x".into()));
        // rutas no Windows no se tocan
        assert_eq!(resolver("/mnt/disco", "AAAA1111", "", "", &vols), Resolucion::Misma("/mnt/disco".into()));
    }
}
