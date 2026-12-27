//! **Tildes, eñes y signos de apertura** para el texto en castellano.
//!
//! El modelo de reconocimiento de `ocrs` solo conoce el alfabeto latino básico (ASCII). Lo que no
//! conoce lo lee, casi siempre, como «?» (así se entrenó: todo carácter fuera del alfabeto se
//! enseñó como «?»), y a veces como la letra sin tilde: «canci?n», «a?o», «compa??a», «iQu?» (¡Qué),
//! «cancion». Aquí se arregla con un diccionario de ~16 000 palabras con tilde o eñe
//! (`palabras_es.txt`, de wordfreq, CC-BY-SA 4.0, generado por `tools/ocr/generar_diccionario.py`):
//!
//! * «canci?n» → «canción»: la clave con «?» donde iba la letra que falta.
//! * «llegar?» → «llegará» solo si sigue una minúscula: si no, el «?» es el de la pregunta.
//! * «cancion» → «canción»: solo si la forma con tilde es diez veces más frecuente (no toca «esta»,
//!   «mas», «que», «solo», «publico» sí → «público»).
//! * Los signos de apertura: «iQué», «;Qué» o «?Cuándo» al empezar frase; y si faltan, se ponen al
//!   principio de la frase que acaba en «?» o «!».
//!
//! Para el inglés, [`limpiar`] solo cambia el «?» entre letras por un apóstrofo («don?t»: el
//! apóstrofo tipográfico ’ tampoco está en el alfabeto).

use std::collections::HashMap;
use std::sync::OnceLock;

/// Palabras vacías muy frecuentes de cada idioma: el que más tenga gana.
const ES: &[&str] = &[
    "de", "la", "que", "el", "en", "los", "se", "del", "las", "por", "un", "para", "con", "una", "su", "al", "lo", "como", "mas", "pero", "sus", "le",
    "ya", "o", "este", "porque", "esta", "entre", "cuando", "muy", "sin", "sobre", "hasta", "hay", "donde", "desde", "todo", "nos", "durante",
    "todos", "les", "ni", "contra", "otros", "ese", "eso", "ante", "ellos", "esto", "antes", "algunos", "unos", "otro", "es", "son", "y",
];
const EN: &[&str] = &[
    "the", "of", "and", "to", "in", "is", "that", "for", "it", "as", "was", "with", "be", "by", "on", "not", "he", "this", "are", "or", "his",
    "from", "at", "which", "but", "have", "an", "they", "you", "were", "will", "we", "our", "their", "has", "been", "would", "there", "its",
];

/// `true` si el texto parece castellano (más palabras vacías del castellano que del inglés).
pub fn parece_espanol(texto: &str) -> bool {
    let (mut es, mut en) = (0, 0);
    for p in texto.split(|c: char| !c.is_alphabetic()).filter(|p| !p.is_empty()) {
        let p = p.to_lowercase();
        es += usize::from(ES.contains(&p.as_str()));
        en += usize::from(EN.contains(&p.as_str()));
    }
    es >= 3 && es * 2 > en * 3
}

/// Cuánto parece un texto leído: las letras de las palabras verosímiles (de tres o más letras, sin
/// signos dentro ni mayúsculas en medio, con vocales y consonantes), y el doble si es una palabra
/// vacía del castellano o del inglés. Boca abajo el modelo saca trozos sueltos que no suman.
pub(crate) fn legibilidad(texto: &str) -> f32 {
    texto
        .split_whitespace()
        .map(|p| p.trim_matches(|c: char| !c.is_alphanumeric()))
        .map(|p| {
            let n = p.chars().count();
            let baja = p.to_lowercase();
            if ES.contains(&baja.as_str()) || EN.contains(&baja.as_str()) {
                return n as f32 * 2.0;
            }
            let vocales = baja.chars().filter(|c| "aeiouáéíóú?".contains(*c)).count();
            let seguido = p.chars().zip(p.chars().skip(1)).all(|(a, b)| !(a.is_lowercase() && b.is_uppercase()));
            if n >= 3 && seguido && p.chars().all(|c| c.is_alphabetic() || c == '?') && vocales > 0 && vocales < n { n as f32 } else { 0.0 }
        })
        .sum()
}

/// Clave → (palabra, el «?» final puede ser el de la pregunta).
fn diccionario() -> &'static HashMap<&'static str, (&'static str, bool)> {
    static D: OnceLock<HashMap<&'static str, (&'static str, bool)>> = OnceLock::new();
    D.get_or_init(|| {
        include_str!("palabras_es.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut c = l.split('\t');
                Some((c.next()?, (c.next()?, c.next()? == "1")))
            })
            .collect()
    })
}

/// Pone una palabra con la mayúscula como `molde` («CANCI?N» → «CANCIÓN», «Canci?n» → «Canción»).
fn como(molde: &str, p: &str) -> String {
    let letras: Vec<char> = molde.chars().filter(|c| c.is_alphabetic()).collect();
    if letras.len() > 1 && letras.iter().all(|c| c.is_uppercase()) {
        p.to_uppercase()
    } else if letras.first().is_some_and(|c| c.is_uppercase()) {
        let mut c = p.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
    } else {
        p.to_string()
    }
}

/// Una palabra (letras y «?») corregida; `sigue` es el siguiente carácter que no es espacio.
fn palabra(t: &str, sigue: Option<char>) -> String {
    let d = diccionario();
    let clave = t.to_lowercase();
    if let Some(&(p, ambigua)) = d.get(clave.as_str()) {
        // Tras «terminar?» una minúscula o «. , ; :» dicen que el «?» era una letra.
        if !ambigua || sigue.is_some_and(|c| c.is_lowercase() || c.is_numeric() || matches!(c, '.' | ',' | ';' | ':')) {
            return como(t, p);
        }
    }
    // El «?» final que no es letra es el signo de la pregunta.
    // (Si queda otro «?» al final, ese ya es letra: «qu??» → «qué?».)
    if let Some(raiz) = t.strip_suffix('?')
        && raiz.chars().any(char::is_alphabetic)
    {
        return format!("{}?", palabra(raiz, Some('a')));
    }
    if !t.contains('?') {
        return t.to_string();
    }
    // Una palabra que no está: cada «?» por la letra más probable según dónde está.
    let cs: Vec<char> = clave.chars().collect();
    let mut out = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c != '?' {
            out.push(c);
            continue;
        }
        let ant = i.checked_sub(1).map(|j| cs[j]);
        let sig = cs.get(i + 1).copied();
        let vocal = |c: Option<char>| c.is_some_and(|c| "aeiou".contains(c));
        out.push(match (ant, sig) {
            (_, Some('n')) if i + 2 == cs.len() => 'ó',
            (Some(_), Some(_)) if vocal(ant) && vocal(sig) => 'ñ',
            (_, Some(s)) if vocal(Some(s)) => 'í',
            _ => 'é',
        });
    }
    como(t, &out)
}

/// Devuelve tildes, eñes y «¿ ¡» a un texto en castellano leído por el OCR. Los saltos de renglón
/// se conservan (se puede pasar una página entera y volver a partirla por renglones).
/// El modelo lee «²» y «³» como «?»: tras una unidad («m», «cm», «kg/cm», «m/s»...) que sigue a
/// un número, un «?» seguido de espacio o puntuación es un exponente, no una pregunta.
fn exponentes(texto: &str) -> String {
    const UNIDADES: [&str; 10] = ["mm", "cm", "dm", "m", "km", "ft", "in", "pie", "pulg", "s"];
    let cs: Vec<char> = texto.chars().collect();
    let mut out = String::with_capacity(texto.len());
    for (i, &c) in cs.iter().enumerate() {
        if c == '?' && i > 0 && cs.get(i + 1).is_none_or(|n| n.is_whitespace() || matches!(n, '.' | ',' | ';' | ')' | ':')) {
            // La palabra de delante, hasta un espacio.
            let ini = cs[..i].iter().rposition(|c| c.is_whitespace()).map_or(0, |p| p + 1);
            let palabra: String = cs[ini..i].iter().collect();
            let unidad = palabra.rsplit('/').next().unwrap_or("");
            let con_numero = palabra.contains('/') || palabra.chars().next().is_some_and(|c| c.is_ascii_digit()) || cs[..ini].iter().rev().skip_while(|c| c.is_whitespace()).next().is_some_and(|c| c.is_ascii_digit());
            if UNIDADES.contains(&unidad) && con_numero {
                out.push('²');
                continue;
            }
        }
        out.push(c);
    }
    out
}

pub fn restaurar(texto: &str) -> String {
    let texto = exponentes(texto);
    let texto = texto.as_str();
    let cs: Vec<char> = texto.chars().collect();
    let mut out = String::with_capacity(texto.len() + 16);
    let mut i = 0;
    let sigue_desde = |j: usize| cs[j..].iter().copied().find(|c| !c.is_whitespace());
    // ¿Qué cierra la frase que empieza en `j`: una pregunta o una exclamación?
    let cierre = |j: usize| -> Option<char> {
        for k in j..cs.len() {
            // Un «?» pegado a una letra y seguido de minúscula es una tilde («Qu? sorpresa»).
            let letra = cs[k] == '?' && k > 0 && cs[k - 1].is_alphabetic() && sigue_desde(k + 1).is_some_and(char::is_lowercase);
            if matches!(cs[k], '?' | '!') && !letra && !cs.get(k + 1).is_some_and(|c| c.is_alphabetic() || *c == '?') {
                return Some(if cs[k] == '!' { '¡' } else { '¿' });
            }
            if cs[k] == '.' {
                break;
            }
        }
        None
    };
    while i < cs.len() {
        let c = cs[i];
        let inicio_frase = i == 0 || cs[..i].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|c| matches!(c, '.' | '!' | '?' | ':' | ';'));
        let tras_espacio = i == 0 || cs[i - 1].is_whitespace();
        // La «y» suelta que el modelo lee «V», «v» o «?» entre dos palabras en minúscula.
        if tras_espacio
            && matches!(c, 'V' | 'v' | '?')
            && cs.get(i + 1) == Some(&' ')
            && i >= 2
            && cs[i - 2].is_lowercase()
            && cs.get(i + 2).is_some_and(|c| c.is_lowercase())
        {
            out.push('y');
            i += 1;
            continue;
        }
        // Signos de apertura mal leídos: «iQué», «;Qué», «?Cuándo» (pegados a una mayúscula).
        if tras_espacio && matches!(c, 'i' | ';' | '?' | 'j') && cs.get(i + 1).is_some_and(|c| c.is_uppercase()) && (c != 'i' && c != 'j' || inicio_frase || cs[..i].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ',' | '.' | '!' | '?'))) {
            // Sin una pregunta o exclamación que cierre la frase no es un signo de apertura: un «?»
            // es una mota o una casilla mal leída («2. ?Resumen») y se quita; «i», «j» o «;» se quedan.
            match cierre(i + 1) {
                Some(_) if c == '?' => out.push('¿'),
                Some(s) => out.push(s),
                None if c == '?' => {}
                None => out.push(c),
            }
            i += 1;
            continue;
        }
        // «?» dentro de palabra, o al empezarla seguido de minúscula («?ltima», «?rea»), es letra.
        if c.is_alphabetic() || (c == '?' && cs.get(i + 1).is_some_and(|c| c.is_lowercase() || (c.is_alphabetic() && i > 0 && cs[i - 1].is_alphabetic()))) {
            let ini = i;
            while i < cs.len() && (cs[i].is_alphabetic() || cs[i] == '?') {
                i += 1;
            }
            let mut t: String = cs[ini..i].iter().collect();
            // «Ia», «Ilegar»: la «l» leída como «I» (en castellano no hay palabras así).
            if t.len() >= 2 && t.starts_with('I') && t[1..].chars().all(|c| c.is_lowercase() || c == '?') && (!inicio_frase || t.starts_with("Il")) {
                t.replace_range(0..1, "l");
            }
            if t == "EI" {
                t = "El".into();
            }
            out.push_str(&palabra(&t, if i < cs.len() { sigue_desde(i) } else { None }));
            continue;
        }
        out.push(c);
        i += 1;
    }
    minusculas(&abrir_signos(&out), ES)
}

/// Las letras que en minúscula y en mayúscula tienen la misma forma (solo cambia el tamaño) y que
/// el modelo confunde: «que Se repartieron», «acuerdos Con cinco».
const AMBIGUAS: &str = "cosuvwxz";

/// Pone en minúscula una palabra vacía («Se», «Con», «So») que el modelo leyó con mayúscula en
/// medio de una frase: tras una palabra en minúscula o una coma, con la inicial de forma ambigua.
fn minusculas(t: &str, vacias: &[&str]) -> String {
    let mut out = String::with_capacity(t.len());
    let mut previo: Option<char> = None; // último carácter que no es espacio
    let mut resto = t;
    while !resto.is_empty() {
        let ini = resto.find(|c: char| c.is_alphabetic()).unwrap_or(resto.len());
        let (antes, desde) = resto.split_at(ini);
        out.push_str(antes);
        if let Some(c) = antes.chars().rev().find(|c| !c.is_whitespace()) {
            previo = Some(c);
        }
        let fin = desde.find(|c: char| !c.is_alphabetic()).unwrap_or(desde.len());
        let (w, sigue) = desde.split_at(fin);
        if w.is_empty() {
            break;
        }
        let mut cs = w.chars();
        let primera = cs.next().unwrap_or(' ');
        let baja = w.to_lowercase();
        let cambiar = primera.is_uppercase()
            && cs.all(|c| c.is_lowercase())
            && AMBIGUAS.contains(primera.to_ascii_lowercase())
            && vacias.contains(&baja.as_str())
            && previo.is_some_and(|p| p.is_lowercase() || p == ',');
        out.push_str(if cambiar { &baja } else { w });
        previo = w.chars().last();
        resto = sigue;
    }
    out
}

/// Para el texto que no es castellano: el «?» entre letras es un apóstrofo («don?t»).
pub fn limpiar(texto: &str) -> String {
    let cs: Vec<char> = texto.chars().collect();
    let t: String = cs
        .iter()
        .enumerate()
        .map(|(i, &c)| if c == '?' && i > 0 && cs[i - 1].is_alphabetic() && cs.get(i + 1).is_some_and(|c| c.is_alphabetic()) { '\'' } else { c })
        .collect();
    minusculas(&t, EN_MINUSCULAS)
}

/// Palabras vacías del inglés con inicial de forma ambigua (ver [`minusculas`]).
const EN_MINUSCULAS: &[&str] = &["of", "on", "or", "our", "so", "such", "some", "used", "using", "upon", "over", "would", "was", "were", "with", "we", "which", "while", "can", "could", "since", "should", "only", "other", "to"];

/// Pone «¿»/«¡» al principio de la frase que acaba en «?»/«!» si no los tiene.
fn abrir_signos(t: &str) -> String {
    let cs: Vec<char> = t.chars().collect();
    let mut inserciones: Vec<(usize, char)> = Vec::new();
    // Fin de frase: «. ! ? : ;» seguidos de espacio (no «1.250»).
    let fin = |k: usize| matches!(cs[k], '.' | '!' | '?' | ':' | ';') && cs.get(k + 1).is_none_or(|c| c.is_whitespace()) || matches!(cs[k], '¿' | '¡');
    for (i, &c) in cs.iter().enumerate() {
        let abre = match c {
            '?' => '¿',
            '!' => '¡',
            _ => continue,
        };
        // Solo un signo limpio: tras letra, cifra o comillas y antes de espacio o del final.
        let antes = i > 0 && (cs[i - 1].is_alphanumeric() || matches!(cs[i - 1], '"' | '\'' | ')' | '»'));
        if !antes || !cs.get(i + 1).is_none_or(|c| c.is_whitespace() || matches!(c, '"' | ')' | '»')) {
            continue;
        }
        let mut j = i;
        while j > 0 && !fin(j - 1) {
            j -= 1;
        }
        if j > 0 && cs[j - 1] == abre {
            continue;
        }
        // (Una casilla al principio no es parte de la pregunta: «☐ ¿Cumple?».)
        while j < i && (cs[j].is_whitespace() || matches!(cs[j], '☐' | '☑' | '☒')) {
            j += 1;
        }
        if j < i && cs[j] != abre {
            inserciones.push((j, abre));
        }
    }
    if inserciones.is_empty() {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len() + inserciones.len() * 2);
    let mut k = 0;
    for (i, &c) in cs.iter().enumerate() {
        while k < inserciones.len() && inserciones[k].0 == i {
            out.push(inserciones[k].1);
            k += 1;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn devuelve_tildes_y_signos() {
        assert_eq!(restaurar("La canci?n m?s dif?cil. ?Cu?ndo llegar?\nel cami?n?"), "La canción más difícil. ¿Cuándo llegará\nel camión?");
        assert_eq!(restaurar("INFORMACI?N del Ni?o y la compa??a"), "INFORMACIÓN del Niño y la compañía");
        assert_eq!(restaurar("Hola. iQu? sorpresa! Bien"), "Hola. ¡Qué sorpresa! Bien");
        assert_eq!(restaurar("Lo dijo: ;Qu? hora es?"), "Lo dijo: ¿Qué hora es?");
        assert_eq!(restaurar("la cancion de esta noche"), "la canción de esta noche");
        assert_eq!(restaurar("Que sorpresa!"), "¡Que sorpresa!");
        assert!(parece_espanol("La construcción del puente comenzó en enero y terminará el próximo año"));
        assert!(!parece_espanol("The bridge construction started in January and will finish next year"));
        assert_eq!(restaurar("Se revisó Ia dirección V el teléfono. Ilegar?"), "Se revisó la dirección y el teléfono. ¿llegar?");
        assert_eq!(limpiar("I don?t know?"), "I don't know?");
        // Un «?» que no abre ninguna pregunta es una mota.
        assert_eq!(restaurar("2. ?Resumen econ?mico"), "2. Resumen económico");
        assert_eq!(restaurar("acuerdos Con cinco ayuntamientos, que Se repartieron. Con todo"), "acuerdos con cinco ayuntamientos, que se repartieron. Con todo");
        assert_eq!(limpiar("results Of the model. Of course"), "results of the model. Of course");
        assert_eq!(restaurar("☐ Cumple?"), "☐ ¿Cumple?");
    }
}

#[cfg(test)]
mod pruebas_exponentes {
    #[test]
    fn la_unidad_al_cuadrado_no_es_una_pregunta() {
        assert_eq!(super::exponentes("de 210 kg/cm? según"), "de 210 kg/cm² según");
        assert_eq!(super::exponentes("son 25 m? de losa"), "son 25 m² de losa");
        assert_eq!(super::exponentes("¿Cumple? Sí"), "¿Cumple? Sí");
    }
}
