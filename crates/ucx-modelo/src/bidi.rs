//! **Escrituras de derecha a izquierda** (árabe, hebreo): del orden visual al lógico.
//!
//! Un PDF pinta los glifos en su sitio, de izquierda a derecha: el texto árabe o hebreo que se
//! lee de él viene en **orden visual** (la última letra de la palabra primero). Word, LibreOffice
//! y los navegadores esperan el **orden lógico** (el de lectura) y lo vuelven a dar la vuelta al
//! pintarlo con el algoritmo bidireccional de Unicode. Aquí se deshace el orden visual: una
//! versión pequeña y suficiente de la inversa del algoritmo (los números y el texto latino que
//! van dentro de un renglón de derecha a izquierda se leen de izquierda a derecha, y al revés).
//!
//! También decide la dirección de un párrafo (la de la mayoría de sus letras fuertes).

use crate::{Bloque, HojaFlujo, Parrafo, Renglon, Tramo};

/// ¿Es una letra fuerte de derecha a izquierda (hebreo, árabe, siríaco, thaana, n'ko…)? Los
/// dígitos árabes y las marcas (vocales) no lo son: van con lo que tienen al lado.
pub fn es_rtl(c: char) -> bool {
    let u = c as u32;
    if es_marca(c) || es_digito(c) {
        return false;
    }
    match u {
        0x0590..=0x05FF => true,
        0x0600..=0x06FF => !matches!(u, 0x0600..=0x0605 | 0x060C | 0x066B | 0x066C | 0x06DD),
        0x0700..=0x08FF => true,
        0xFB1D..=0xFDFF => true,
        0xFE70..=0xFEFE => true,
        0x10800..=0x10FFF => true,
        0x1E800..=0x1EFFF => true,
        _ => false,
    }
}

/// ¿Es una marca que va sobre la letra anterior (vocales árabes y hebreas, acentos combinables)?
pub fn es_marca(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F
        | 0x0591..=0x05BD | 0x05BF | 0x05C1 | 0x05C2 | 0x05C4 | 0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4
        | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED | 0x08D3..=0x08FF | 0xFB1E | 0xFE20..=0xFE2F
        | 0x200C | 0x200D)
}

fn es_digito(c: char) -> bool {
    c.is_ascii_digit() || matches!(c as u32, 0x0660..=0x0669 | 0x06F0..=0x06F9)
}

/// ¿Es una letra fuerte de izquierda a derecha (latín, griego, cirílico, CJK…)?
pub fn es_ltr(c: char) -> bool {
    c.is_alphabetic() && !es_rtl(c) && !es_marca(c) && !es_digito(c)
}

/// ¿Lleva el texto alguna letra de derecha a izquierda?
pub fn tiene_rtl(s: &str) -> bool {
    s.chars().any(es_rtl)
}

/// ¿Es de derecha a izquierda un texto? (Más letras fuertes de derecha a izquierda que de
/// izquierda a derecha.)
pub fn es_texto_rtl(s: &str) -> bool {
    let (mut r, mut l) = (0usize, 0usize);
    for c in s.chars() {
        if es_rtl(c) {
            r += 1;
        } else if es_ltr(c) {
            l += 1;
        }
    }
    r > l
}

/// ¿Es de derecha a izquierda un párrafo? (Se mira su texto: vale igual en orden visual que en
/// lógico.)
pub fn parrafo_rtl(p: &Parrafo) -> bool {
    let (mut r, mut l) = (0usize, 0usize);
    for t in p.renglones.iter().flat_map(|x| &x.tramos) {
        for c in t.texto.chars() {
            if es_rtl(c) {
                r += 1;
            } else if es_ltr(c) {
                l += 1;
            }
        }
    }
    r > l
}

/// El carácter simétrico (los paréntesis se pintan girados en un texto de derecha a izquierda).
fn espejo(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        c => c,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Clase {
    R,
    L,
    D,
    N,
}

fn clase(c: char) -> Clase {
    if es_rtl(c) {
        Clase::R
    } else if es_digito(c) {
        Clase::D
    } else if es_ltr(c) {
        Clase::L
    } else {
        Clase::N
    }
}

/// Un grupo: una letra con sus marcas (en orden visual las marcas van detrás de su letra).
#[derive(Clone)]
struct Grupo {
    chars: Vec<char>,
    pieza: usize,
    clase: Clase,
}

fn grupos(piezas: &[&str]) -> Vec<Grupo> {
    let mut out: Vec<Grupo> = Vec::new();
    for (i, p) in piezas.iter().enumerate() {
        for c in p.chars() {
            if es_marca(c)
                && let Some(u) = out.last_mut()
                && u.pieza == i
            {
                u.chars.push(c);
                continue;
            }
            out.push(Grupo { chars: vec![c], pieza: i, clase: clase(c) });
        }
    }
    out
}

/// Orden lógico de unos grupos en orden visual con base de derecha a izquierda: las rachas de
/// izquierda a derecha (latín, números y lo neutro entre ellos) siguen en su orden; el resto se
/// invierte (y los paréntesis se dan la vuelta).
fn logico_rtl(gs: Vec<Grupo>) -> Vec<Grupo> {
    let n = gs.len();
    let mut unidades: Vec<Vec<Grupo>> = Vec::new();
    let mut i = 0;
    while i < n {
        if matches!(gs[i].clase, Clase::L | Clase::D) {
            // Hasta el último L/D antes del siguiente R.
            let mut fin = i;
            let mut j = i + 1;
            while j < n && gs[j].clase != Clase::R {
                if matches!(gs[j].clase, Clase::L | Clase::D) {
                    fin = j;
                }
                j += 1;
            }
            unidades.push(gs[i..=fin].to_vec());
            i = fin + 1;
        } else {
            let mut g = gs[i].clone();
            if g.clase == Clase::N {
                for c in &mut g.chars {
                    *c = espejo(*c);
                }
            }
            unidades.push(vec![g]);
            i += 1;
        }
    }
    unidades.into_iter().rev().flatten().collect()
}

/// Orden lógico con base de izquierda a derecha: cada racha de derecha a izquierda (de una letra
/// R a la última R sin letras latinas en medio) se ordena como un texto de derecha a izquierda.
fn logico_ltr(gs: Vec<Grupo>) -> Vec<Grupo> {
    let n = gs.len();
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        if gs[i].clase == Clase::R {
            let mut fin = i;
            let mut j = i + 1;
            while j < n && gs[j].clase != Clase::L {
                if gs[j].clase == Clase::R {
                    fin = j;
                }
                j += 1;
            }
            out.extend(logico_rtl(gs[i..=fin].to_vec()));
            i = fin + 1;
        } else {
            out.push(gs[i].clone());
            i += 1;
        }
    }
    out
}

/// Pasa al orden lógico un renglón dado en orden visual como piezas (de izquierda a derecha).
/// Devuelve los trozos en orden lógico con el índice de la pieza de la que sale cada uno (una
/// pieza puede quedar partida en varios trozos).
pub fn visual_a_logico(piezas: &[&str], rtl: bool) -> Vec<(usize, String)> {
    let gs = grupos(piezas);
    let gs = if rtl { logico_rtl(gs) } else { logico_ltr(gs) };
    let mut out: Vec<(usize, String)> = Vec::new();
    for g in gs {
        match out.last_mut() {
            Some((p, s)) if *p == g.pieza => s.extend(g.chars.iter()),
            _ => out.push((g.pieza, g.chars.iter().collect())),
        }
    }
    out
}

/// Un texto en orden visual, al lógico.
pub fn texto_a_logico(s: &str, rtl: bool) -> String {
    visual_a_logico(&[s], rtl).into_iter().map(|(_, t)| t).collect()
}

/// Invierte el orden de los grupos (letra con sus marcas) de un texto: lo que hace falta para
/// meter en un texto en orden visual una ligadura que se descompone en orden lógico (لا).
pub fn invertir_grupos(s: &str) -> String {
    let gs = grupos(&[s]);
    gs.into_iter().rev().flat_map(|g| g.chars).collect()
}

/// Pasa al orden lógico los tramos de un renglón (que vienen en orden visual, de izquierda a
/// derecha). Si el renglón no lleva nada de derecha a izquierda y la base es de izquierda a
/// derecha, no cambia.
pub fn renglon_a_logico(r: &mut Renglon, rtl: bool) {
    if r.tramos.iter().any(|t| t.formula.is_some()) {
        return;
    }
    if !rtl && !r.tramos.iter().any(|t| tiene_rtl(&t.texto)) {
        return;
    }
    let piezas: Vec<&str> = r.tramos.iter().map(|t| t.texto.as_str()).collect();
    let trozos = visual_a_logico(&piezas, rtl);
    let nuevos: Vec<Tramo> = trozos
        .into_iter()
        .map(|(i, s)| {
            let mut t = r.tramos[i].clone();
            // Un trozo de un tramo partido mide su parte (en proporción a sus letras).
            let total = t.texto.chars().count();
            let n = s.chars().count();
            if n < total && total > 0 {
                t.ancho *= n as f32 / total as f32;
            }
            t.texto = s;
            t
        })
        .collect();
    r.tramos = nuevos;
}

/// Pasa al orden lógico todos los renglones de un párrafo, con su dirección. Devuelve si es de
/// derecha a izquierda.
pub fn parrafo_a_logico(p: &mut Parrafo) -> bool {
    let rtl = parrafo_rtl(p);
    if rtl || p.renglones.iter().any(|r| r.tramos.iter().any(|t| tiene_rtl(&t.texto))) {
        for r in &mut p.renglones {
            renglon_a_logico(r, rtl);
        }
    }
    rtl
}

/// Pasa al orden lógico todos los párrafos de una hoja en flujo (también los de las tablas y
/// los flotantes) que lleven texto de derecha a izquierda.
pub fn hoja_a_logico(h: &mut HojaFlujo) {
    fn bloque(b: &mut Bloque) {
        match b {
            Bloque::Parrafo(p) => {
                parrafo_a_logico(p);
            }
            Bloque::Tabla(t) => {
                for c in &mut t.celdas {
                    for p in &mut c.parrafos {
                        parrafo_a_logico(p);
                    }
                }
            }
            _ => {}
        }
    }
    for f in &mut h.franjas {
        for b in f.bloques.iter_mut().flatten() {
            bloque(b);
        }
    }
    for b in &mut h.flotantes {
        bloque(b);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn rev(s: &str) -> String {
        s.chars().rev().collect()
    }

    #[test]
    fn arabe_en_orden_visual_pasa_a_logico() {
        let logico = "وثيقة اختبار";
        assert_eq!(texto_a_logico(&rev(logico), true), logico);
    }

    #[test]
    fn los_numeros_y_el_latin_siguen_de_izquierda_a_derecha() {
        // Lógico: «السعر 125 دينار» → visual: «رانيد 125 رعسلا».
        let visual = format!("{} 125 {}", rev("دينار"), rev("السعر"));
        assert_eq!(texto_a_logico(&visual, true), "السعر 125 دينار");
        // Dentro de un párrafo latino, solo la racha árabe se invierte.
        let visual = format!("el precio es 125 {} y la fecha 13/12/2024.", rev("دينار"));
        assert_eq!(texto_a_logico(&visual, false), "el precio es 125 دينار y la fecha 13/12/2024.");
    }

    #[test]
    fn las_vocales_siguen_a_su_letra() {
        // «شَمس» en visual: س م (ش َ) — la marca va tras su letra.
        let visual = "سم\u{0634}\u{064E}";
        assert_eq!(texto_a_logico(visual, true), "\u{0634}\u{064E}مس");
    }

    #[test]
    fn hebreo_con_parentesis() {
        let logico = "שלום (עולם)";
        let visual: String = rev(logico).chars().map(espejo).collect();
        assert_eq!(texto_a_logico(&visual, true), logico);
    }

    #[test]
    fn los_tramos_se_reordenan_y_conservan_su_formato() {
        use crate::{Color, Letra, Rect};
        let tramo = |s: &str, x: f32, negrita: bool| {
            let mut letra = Letra::nueva("Arial", 10.0);
            letra.negrita = negrita;
            Tramo { texto: s.into(), letra, color: Color::NEGRO, x, ancho: 30.0, subrayado: false, tachado: false, sube: 0.0, enlace: None, resaltado: None, formula: None }
        };
        let mut r = Renglon { base: 10.0, caja: Rect::nuevo(0.0, 0.0, 60.0, 10.0), tramos: vec![tramo(&rev("عالم"), 0.0, false), tramo(&format!(" {}", rev("مرحبا")), 30.0, true)] };
        renglon_a_logico(&mut r, true);
        let t: Vec<(&str, bool)> = r.tramos.iter().map(|t| (t.texto.as_str(), t.letra.negrita)).collect();
        assert_eq!(t, vec![("مرحبا ", true), ("عالم", false)]);
    }
}
