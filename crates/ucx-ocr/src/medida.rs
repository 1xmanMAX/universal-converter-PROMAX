//! **Tasa de error de caracteres** (CER): para medir el OCR contra el texto que de verdad hay.

/// Distancia de edición (Levenshtein) entre dos textos, por caracteres.
pub fn distancia(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut fila: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diag = fila[0];
        fila[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let arriba = fila[j + 1];
            fila[j + 1] = (diag + usize::from(ca != cb)).min(fila[j] + 1).min(arriba + 1);
            diag = arriba;
        }
    }
    fila[b.len()]
}

/// Los espacios y saltos seguidos como un solo espacio (el OCR no sabe de saltos de página).
pub fn normalizar(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// CER = distancia de edición / longitud de la referencia, con los espacios normalizados.
pub fn tasa_error_caracteres(referencia: &str, leido: &str) -> f32 {
    let (r, l) = (normalizar(referencia), normalizar(leido));
    distancia(&r, &l) as f32 / r.chars().count().max(1) as f32
}

/// Lo mismo sin distinguir tildes ni eñes (para separar lo que falla del modelo de lo que falla
/// por no tener esas letras).
pub fn tasa_error_sin_tildes(referencia: &str, leido: &str) -> f32 {
    tasa_error_caracteres(&sin_tildes(referencia), &sin_tildes(leido))
}

pub fn sin_tildes(t: &str) -> String {
    t.chars()
        .filter_map(|c| {
            Some(match c {
                'á' | 'à' | 'ä' | 'â' => 'a',
                'é' | 'è' | 'ë' | 'ê' => 'e',
                'í' | 'ì' | 'ï' | 'î' => 'i',
                'ó' | 'ò' | 'ö' | 'ô' => 'o',
                'ú' | 'ù' | 'ü' | 'û' => 'u',
                'Á' => 'A',
                'É' => 'E',
                'Í' => 'I',
                'Ó' => 'O',
                'Ú' | 'Ü' => 'U',
                'ñ' => 'n',
                'Ñ' => 'N',
                '¿' | '¡' => return None,
                c => c,
            })
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn mide() {
        assert_eq!(super::distancia("canción", "cancion"), 1);
        assert!((super::tasa_error_caracteres("ab  cd", "ab cx") - 0.2).abs() < 1e-6);
        assert_eq!(super::tasa_error_sin_tildes("¿Qué año?", "Que ano?"), 0.0);
    }
}
