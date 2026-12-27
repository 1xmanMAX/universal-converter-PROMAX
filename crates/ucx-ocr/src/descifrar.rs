//! **Descifrar fuentes sin nombres**: hay PDF cuyas fuentes no dicen qué letra es cada glifo (ver
//! [`ucx_pdf::cifrado`]). La página se ve bien, así que se lee con el OCR y cada renglón leído se alinea con los
//! glifos que hay en ese sitio; cada pareja es un voto. Con los votos sale el alfabeto de la fuente, y el texto
//! queda con su letra, su tamaño y su sitio de siempre: del OCR solo se usa qué letra es cada dibujo.

use std::collections::HashMap;

use ucx_modelo::{Elemento, Hojas, Texto};
use ucx_pdf::{Cifras, es_cifra};

use crate::reconocer::LineaOcr;

/// Las páginas que se leen, como mucho: con unas pocas ya salieron casi todas las letras.
const PAGINAS: usize = 6;
const PPP: f32 = 200.0;
/// Las ligaduras que las fuentes dibujan en un solo glifo.
const LIGADURAS: [&str; 9] = ["fi", "fl", "ff", "ffi", "ffl", "ti", "tt", "ft", "tti"];

/// Los glifos sin nombre que ha de tener un renglón para que enseñe letras.
const MIN_CIFRAS: usize = 4;

type Alfabeto = HashMap<char, String>;
type Votos = HashMap<char, HashMap<String, f32>>;

/// Averigua qué letra es cada cifra de `h` y la pone. `pintar(número de página, ppp)` da la página en PNG. Lo que
/// no se averigua (o todo, sin los modelos de OCR) queda con su valor provisional.
pub fn descifrar(h: &mut Hojas, cifras: &Cifras, pintar: impl Fn(u32, f32) -> Option<Vec<u8>>) {
    if cifras.is_empty() {
        return;
    }
    let alfabeto = if crate::hay_modelos() { alfabeto_de(&parejas(h, pintar)) } else { Alfabeto::new() };
    h.cambiar_textos(|t| {
        t.chars().any(es_cifra).then(|| {
            t.chars()
                .map(|c| match (alfabeto.get(&c), cifras.provisional(c)) {
                    (Some(l), _) => l.clone(),
                    (None, Some(p)) => p.to_string(),
                    _ => c.to_string(),
                })
                .collect()
        })
    });
}

/// Los renglones con cifras de las páginas elegidas, con lo que lee el OCR en su sitio (ambos sin espacios).
fn parejas(h: &Hojas, pintar: impl Fn(u32, f32) -> Option<Vec<u8>>) -> Vec<(Vec<char>, Vec<char>)> {
    // Primero, las páginas que más cifras distintas añaden.
    let mut quedan: Vec<(usize, HashMap<char, usize>)> = Vec::new();
    for (i, p) in h.paginas.iter().enumerate() {
        let mut m = HashMap::new();
        for e in &p.elementos {
            if let Elemento::Texto(t) = e {
                for c in t.texto.chars().filter(|&c| es_cifra(c)) {
                    *m.entry(c).or_insert(0) += 1;
                }
            }
        }
        if !m.is_empty() {
            quedan.push((i, m));
        }
    }
    let mut vistas: HashMap<char, usize> = HashMap::new();
    let mut elegidas = Vec::new();
    while elegidas.len() < PAGINAS && !quedan.is_empty() {
        // (Con tres apariciones una letra ya tiene votos de sobra.)
        let valor = |m: &HashMap<char, usize>| m.iter().map(|(c, n)| (*n).min(3usize.saturating_sub(*vistas.get(c).unwrap_or(&0)))).sum::<usize>();
        let k = (0..quedan.len()).max_by_key(|&k| (valor(&quedan[k].1), std::cmp::Reverse(quedan[k].0))).unwrap_or(0);
        if valor(&quedan[k].1) == 0 {
            break;
        }
        let (i, m) = quedan.swap_remove(k);
        for (c, n) in m {
            *vistas.entry(c).or_insert(0) += n;
        }
        elegidas.push(i);
    }
    let mut v = Vec::new();
    for i in elegidas {
        let p = &h.paginas[i];
        let Some(png) = pintar(p.numero, PPP) else { continue };
        let Ok(img) = image::load_from_memory(&png) else { continue };
        let gris = img.into_luma8();
        let (ex, ey) = (p.ancho / gris.width() as f32, p.alto / gris.height() as f32);
        let Ok(lineas) = crate::reconocer_gris_con(&gris, true) else { continue };
        let textos: Vec<&Texto> = p.elementos.iter().filter_map(|e| if let Elemento::Texto(t) = e { Some(t) } else { None }).collect();
        for l in &lineas {
            let g = glifos_en(l, &textos, ex, ey);
            // Un signo suelto entre texto normal (una casilla, una flecha) no es una letra: el OCR se la inventaría.
            if g.iter().filter(|&&c| es_cifra(c)).count() >= MIN_CIFRAS {
                v.push((g, l.texto.chars().filter(|c| !c.is_whitespace()).collect()));
            }
        }
    }
    v
}

/// Los glifos (de izquierda a derecha, sin espacios) de los textos que caen en el renglón leído.
fn glifos_en(l: &LineaOcr, textos: &[&Texto], ex: f32, ey: f32) -> Vec<char> {
    let (izq, der, base) = (l.caja.x * ex, l.caja.derecha() * ex, l.base * ey);
    let mut v: Vec<&&Texto> = textos
        .iter()
        .filter(|t| {
            let dentro = (t.x + t.ancho).min(der) - t.x.max(izq);
            (t.y - base).abs() < 0.35 * t.letra.tam && dentro > 0.6 * t.ancho.max(0.1)
        })
        .collect();
    v.sort_by(|a, b| a.x.total_cmp(&b.x));
    v.iter().flat_map(|t| t.texto.chars()).filter(|c| !c.is_whitespace()).collect()
}

fn alfabeto_de(parejas: &[(Vec<char>, Vec<char>)]) -> Alfabeto {
    let mut alfabeto = Alfabeto::new();
    // En la primera vuelta solo enseñan los renglones con tantas letras como glifos; en las siguientes lo ya sabido
    // sirve de ancla y aparecen las ligaduras y las letras de los renglones mal leídos.
    for vuelta in 0..4 {
        let mut votos = Votos::new();
        for (g, o) in parejas {
            if vuelta == 0 && g.len() != o.len() {
                continue;
            }
            let (coste, pasos) = alinear(g, o, &alfabeto);
            if coste > 0.36 * g.len() as f32 {
                continue;
            }
            for (c, l) in pasos {
                *votos.entry(c).or_default().entry(l).or_insert(0.0) += 1.0;
            }
        }
        alfabeto = votos
            .into_iter()
            .filter_map(|(c, v)| {
                let total: f32 = v.values().sum();
                let (l, n) = v.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
                (n >= 0.5 * total).then_some((c, l))
            })
            .collect();
    }
    alfabeto
}

/// Alinea los glifos con lo leído (distancia de edición, lo desconocido vale por cualquier cosa). Devuelve el coste y
/// las parejas de las cifras.
fn alinear(g: &[char], o: &[char], alfabeto: &Alfabeto) -> (f32, Vec<(char, String)>) {
    let (n, m) = (g.len(), o.len());
    let mut d = vec![vec![(f32::MAX, 0usize, 0usize); m + 1]; n + 1];
    d[0][0].0 = 0.0;
    for i in 0..=n {
        for j in 0..=m {
            let aqui = d[i][j].0;
            if aqui == f32::MAX {
                continue;
            }
            let mut mejorar = |a: usize, b: usize, coste: f32| {
                let c = &mut d[i + a][j + b];
                if aqui + coste < c.0 - 1e-6 {
                    *c = (aqui + coste, a, b);
                }
            };
            if i < n {
                mejorar(1, 0, 1.0);
                for largo in 1..=3.min(m - j) {
                    let leido: String = o[j..j + largo].iter().collect();
                    let sabido = if es_cifra(g[i]) { alfabeto.get(&g[i]).cloned() } else { Some(g[i].to_string()) };
                    let coste = match sabido {
                        Some(s) if s == leido => 0.0,
                        Some(s) if largo == 1 && s.to_lowercase() == leido.to_lowercase() => 0.25,
                        Some(_) if largo == 1 => 0.7,
                        None if largo == 1 => 0.35,
                        // Un glifo nuevo por dos o tres letras: solo si es una ligadura.
                        _ if es_cifra(g[i]) && LIGADURAS.contains(&leido.as_str()) => 0.5,
                        _ => continue,
                    };
                    mejorar(1, largo, coste);
                }
            }
            if j < m {
                mejorar(0, 1, 1.0);
            }
        }
    }
    let (mut i, mut j) = (n, m);
    let mut pasos = Vec::new();
    while i > 0 || j > 0 {
        let (_, a, b) = d[i][j];
        if a == 1 && b > 0 && es_cifra(g[i - 1]) {
            pasos.push((g[i - 1], o[j - b..j].iter().collect()));
        }
        i -= a;
        j -= b;
    }
    (d[n][m].0, pasos)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// «�fi» en cifra: cada letra, un código; la ligadura «fi», un solo glifo.
    fn cifrar(s: &str) -> Vec<char> {
        s.replace("fi", "\u{1}").chars().filter(|c| *c != ' ').map(|c| char::from_u32(0x10_0000 + c as u32).unwrap()).collect()
    }

    #[test]
    fn saca_el_alfabeto_a_pesar_de_los_errores_del_ocr() {
        let casos = [
            // (lo que pone, lo que lee el OCR)
            ("user acceptance of technology has been", "user acceptance of technology has been"),
            ("an important field of study for over", "an important field of study for over"),
            ("two decades now although many models", "two decades now although many mode1s"),
            ("have been proposed to explain and", "have been proposed to exp1ain and"),
            ("predict the use of a system simple", "predict the use of a system simple"),
            ("the final definition of the file is", "the final defnition of the file is"),
            ("models that explain the final field", "models that explain the final field"),
        ];
        let p: Vec<_> = casos.iter().map(|(g, o)| (cifrar(g), o.chars().filter(|c| *c != ' ').collect())).collect();
        let a = alfabeto_de(&p);
        for c in "abcdefhilmnoprstuvwxy".chars() {
            let k = char::from_u32(0x10_0000 + c as u32).unwrap();
            assert_eq!(a.get(&k).map(String::as_str), Some(c.to_string().as_str()), "{c}");
        }
        assert_eq!(a.get(&'\u{100001}').map(String::as_str), Some("fi"));
    }
}
