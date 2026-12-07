//! Imágenes similares por hash perceptual (pHash, como imagehash.phash de Python): imagen en gris 32x32,
//! DCT, 64 bits de baja frecuencia comparados con la mediana. Dos imágenes son "similares" si la distancia
//! de Hamming es <= umbral (por defecto 10 de 64). Los grupos se forman por cadena (Union-Find).
//! No decodifica HEIC (se omite y se cuenta).
use image::imageops::FilterType;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub const UMBRAL_DEFECTO: u32 = 10;
pub const EXTS: [&str; 7] = ["jpg", "jpeg", "png", "gif", "bmp", "tiff", "webp"];

pub fn es_imagen(p: &Path) -> bool {
    p.extension().map(|e| EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

fn dct_1d(v: &[f64; 32]) -> [f64; 32] {
    let mut o = [0f64; 32];
    for k in 0..32 {
        let mut s = 0.0;
        for (n, x) in v.iter().enumerate() {
            s += x * (std::f64::consts::PI * (2 * n + 1) as f64 * k as f64 / 64.0).cos();
        }
        o[k] = s;
    }
    o
}

pub fn phash_imagen(img: &image::DynamicImage) -> u64 {
    let g = img.resize_exact(32, 32, FilterType::Lanczos3).to_luma8();
    let mut m = [[0f64; 32]; 32];
    for y in 0..32 { for x in 0..32 { m[y][x] = g.get_pixel(x as u32, y as u32).0[0] as f64; } }
    let mut filas = [[0f64; 32]; 32];
    for y in 0..32 { filas[y] = dct_1d(&m[y]); }
    let mut d = [[0f64; 32]; 32];
    for x in 0..32 {
        let mut col = [0f64; 32];
        for y in 0..32 { col[y] = filas[y][x]; }
        let c = dct_1d(&col);
        for y in 0..32 { d[y][x] = c[y]; }
    }
    // como imagehash: filas 0..8, columnas 1..9
    let mut bajos = [0f64; 64];
    for y in 0..8 { for x in 0..8 { bajos[y * 8 + x] = d[y][x + 1]; } }
    let mut ord = bajos.to_vec();
    ord.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = (ord[31] + ord[32]) / 2.0;
    let mut h = 0u64;
    for (i, v) in bajos.iter().enumerate() { if *v > med { h |= 1 << (63 - i); } }
    h
}

pub fn phash_fichero(p: &Path) -> Option<u64> {
    let img = image::open(p).ok()?;
    Some(phash_imagen(&img))
}

pub fn distancia(a: u64, b: u64) -> u32 { (a ^ b).count_ones() }

pub fn hex(h: u64) -> String { format!("{h:016x}") }

/// Agrupa por similitud encadenada. Devuelve grupos de índices (de 2 o más), cada uno ordenado.
pub fn agrupar(hashes: &[u64], umbral: u32) -> Vec<Vec<usize>> {
    let n = hashes.len();
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(p: &mut Vec<usize>, mut x: usize) -> usize { while p[x] != x { p[x] = p[p[x]]; x = p[x]; } x }
    for i in 0..n {
        for j in i + 1..n {
            if distancia(hashes[i], hashes[j]) <= umbral {
                let (a, b) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if a != b { padre[b] = a; }
            }
        }
    }
    let mut mapa: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in 0..n { let r = raiz(&mut padre, i); mapa.entry(r).or_default().push(i); }
    mapa.into_values().filter(|g| g.len() >= 2).collect()
}

#[derive(Debug, Default)]
pub struct ResultadoSimilares { pub grupos: Vec<Vec<(String, u64)>>, pub sin_leer: usize, pub analizadas: usize }

/// Busca imágenes similares en las rutas: (ruta, tamaño) ya filtrados por el índice.
pub fn buscar(ficheros: &[(String, u64)], umbral: u32, cancel: &AtomicBool) -> ResultadoSimilares {
    use rayon::prelude::*;
    let imgs: Vec<&(String, u64)> = ficheros.iter().filter(|(p, _)| es_imagen(Path::new(p))).collect();
    let hs: Vec<Option<u64>> = imgs.par_iter().map(|(p, _)| if cancel.load(Ordering::Relaxed) { None } else { phash_fichero(Path::new(p)) }).collect();
    let mut r = ResultadoSimilares::default();
    let mut validos: Vec<(&(String, u64), u64)> = vec![];
    for (f, h) in imgs.iter().zip(hs) { match h { Some(h) => validos.push((*f, h)), None => r.sin_leer += 1 } }
    r.analizadas = validos.len();
    let solo: Vec<u64> = validos.iter().map(|(_, h)| *h).collect();
    for g in agrupar(&solo, umbral) {
        let mut v: Vec<(String, u64)> = g.iter().map(|&i| (validos[i].0 .0.clone(), validos[i].0 .1)).collect();
        v.sort();
        r.grupos.push(v);
    }
    r.grupos.sort_by(|a, b| a[0].0.cmp(&b[0].0));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageBuffer, Luma, Rgb};

    fn degradado(w: u32, h: u32, f: impl Fn(u32, u32) -> u8) -> DynamicImage {
        DynamicImage::ImageLuma8(ImageBuffer::from_fn(w, h, |x, y| Luma([f(x, y)])))
    }
    fn escena(w: u32, h: u32, brillo: i32) -> DynamicImage {
        // escena suave (como una foto: poca energia en alta frecuencia)
        DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let t = 128.0 + 70.0 * (fx * 5.1).sin() * (fy * 3.7).cos() + 35.0 * (fx * 2.3 + fy * 4.1).sin();
            let v = (t as i32 + brillo).clamp(0, 255) as u8;
            Rgb([v, v, v])
        }))
    }
    #[test]
    fn misma_imagen_a_otro_tamano_y_con_algo_mas_de_brillo_es_similar() {
        let a = phash_imagen(&escena(640, 480, 0));
        let b = phash_imagen(&escena(320, 240, 0));
        let c = phash_imagen(&escena(640, 480, 12));
        assert!(distancia(a, b) <= 4, "{}", distancia(a, b));
        assert!(distancia(a, c) <= UMBRAL_DEFECTO, "{}", distancia(a, c));
    }
    #[test]
    fn imagenes_distintas_no_son_similares() {
        let a = phash_imagen(&escena(256, 256, 0));
        let b = phash_imagen(&degradado(256, 256, |x, y| ((x * 7 + y * 13) % 256) as u8));
        let c = phash_imagen(&degradado(256, 256, |x, _| (x % 2 * 255) as u8));
        assert!(distancia(a, b) > UMBRAL_DEFECTO, "{}", distancia(a, b));
        assert!(distancia(b, c) > UMBRAL_DEFECTO || distancia(a, c) > UMBRAL_DEFECTO);
    }
    #[test]
    fn agrupar_encadena_y_ignora_solitarias() {
        let g = agrupar(&[0b0, 0b1, 0b11, u64::MAX], 1);
        assert_eq!(g, vec![vec![0, 1, 2]]);
        assert!(agrupar(&[0, u64::MAX], 10).is_empty());
        assert!(agrupar(&[], 10).is_empty());
    }
    #[test]
    fn buscar_en_disco_agrupa_y_cuenta_ilegibles() {
        let d = tempfile::tempdir().unwrap();
        let mut f = vec![];
        for (n, im) in [("a.png", escena(640, 480, 0)), ("b.png", escena(320, 240, 0)), ("c.png", degradado(200, 200, |x, y| ((x * 7 + y * 13) % 256) as u8))] {
            let p = d.path().join(n); im.save(&p).unwrap(); f.push((p.to_string_lossy().to_string(), std::fs::metadata(&p).unwrap().len()));
        }
        let roto = d.path().join("roto.jpg"); std::fs::write(&roto, "no soy una imagen").unwrap();
        f.push((roto.to_string_lossy().to_string(), 17));
        f.push((d.path().join("nota.txt").to_string_lossy().to_string(), 1));
        let r = buscar(&f, UMBRAL_DEFECTO, &AtomicBool::new(false));
        assert_eq!(r.grupos.len(), 1);
        assert_eq!(r.grupos[0].len(), 2);
        assert!(r.grupos[0][0].0.ends_with("a.png") && r.grupos[0][1].0.ends_with("b.png"));
        assert_eq!((r.sin_leer, r.analizadas), (1, 3));
    }
}
