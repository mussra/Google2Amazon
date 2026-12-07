//! Máscaras de nombre (globs) de inclusión y exclusión. Varias máscaras se separan
//! con ';' o salto de línea. No distingue mayúsculas. Equivale a filters.py.

pub fn parse_mascaras(texto: &str) -> Vec<String> {
    texto
        .split(|c| c == ';' || c == '\n')
        .map(|m| m.trim().to_lowercase())
        .filter(|m| !m.is_empty())
        .collect()
}

/// fnmatch.fnmatchcase: `*`, `?`, `[seq]`, `[!seq]`.
pub fn fnmatch(patron: &str, texto: &str) -> bool {
    let p: Vec<char> = patron.chars().collect();
    let t: Vec<char> = texto.chars().collect();
    fn rec(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => {
                let mut rest = p;
                while rest.first() == Some(&'*') {
                    rest = &rest[1..];
                }
                if rest.is_empty() {
                    return true;
                }
                (0..=t.len()).any(|i| rec(rest, &t[i..]))
            }
            Some('?') => !t.is_empty() && rec(&p[1..], &t[1..]),
            Some('[') => {
                if t.is_empty() {
                    return false;
                }
                // buscar el ']' de cierre (el primer carácter tras [ o [! puede ser ']')
                let mut i = 1;
                let neg = p.get(i) == Some(&'!');
                if neg {
                    i += 1;
                }
                let ini = i;
                if p.get(i) == Some(&']') {
                    i += 1;
                }
                while i < p.len() && p[i] != ']' {
                    i += 1;
                }
                if i >= p.len() {
                    // sin cierre: '[' literal
                    return t[0] == '[' && rec(&p[1..], &t[1..]);
                }
                let set = &p[ini..i];
                let mut ok = false;
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        if set[k] <= t[0] && t[0] <= set[k + 2] {
                            ok = true;
                        }
                        k += 3;
                    } else {
                        if set[k] == t[0] {
                            ok = true;
                        }
                        k += 1;
                    }
                }
                ok != neg && rec(&p[i + 1..], &t[1..])
            }
            Some(c) => !t.is_empty() && t[0] == *c && rec(&p[1..], &t[1..]),
        }
    }
    rec(&p, &t)
}

#[derive(Debug, Clone, Default)]
pub struct MaskFilter {
    incluir: Vec<String>,
    excluir: Vec<String>,
}

impl MaskFilter {
    pub fn new(incluir: &str, excluir: &str) -> Self {
        Self { incluir: parse_mascaras(incluir), excluir: parse_mascaras(excluir) }
    }

    pub fn acepta(&self, nombre: &str) -> bool {
        let n = nombre.to_lowercase();
        if self.excluir.iter().any(|m| fnmatch(m, &n)) {
            return false;
        }
        if !self.incluir.is_empty() {
            return self.incluir.iter().any(|m| fnmatch(m, &n));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascaras() {
        let m = MaskFilter::new("*.jpg;IMG_*", "*_thumb.*");
        assert!(m.acepta("IMG_1.PNG"));
        assert!(m.acepta("a.JPG"));
        assert!(!m.acepta("a_thumb.jpg"));
        assert!(!m.acepta("doc.txt"));
        assert!(MaskFilter::default().acepta("lo que sea"));
    }

    #[test]
    fn glob_como_fnmatch() {
        assert!(fnmatch("*.j?g", "a.jpg"));
        assert!(fnmatch("[a-c]*", "bar"));
        assert!(!fnmatch("[!a-c]*", "bar"));
        assert!(fnmatch("a[]]b", "a]b"));
        assert!(fnmatch("[", "["));
        assert!(fnmatch("**", ""));
        assert!(!fnmatch("a*b", "ac"));
        assert!(fnmatch("*a*b*", "xxaxxbxx"));
    }

    #[test]
    fn separadores() {
        assert_eq!(parse_mascaras(" *.A ; ;b*\nc"), vec!["*.a", "b*", "c"]);
    }
}
