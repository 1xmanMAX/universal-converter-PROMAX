//! **Fórmulas**: las ecuaciones de un PDF (artículos de LaTeX) como fórmulas de verdad, no como
//! letras sueltas con superíndices.
//!
//! Se pasa sobre la hoja ya analizada ([`HojaFlujo`]): sus renglones conservan dónde iba cada
//! tramo (x, ancho, línea base, tamaño) y la hoja original tiene las rayas finas que pintan las
//! barras de fracción y de raíz (el análisis de maquetación las junta si están a menos de 3 pt,
//! así que se toman de la original). Con esa geometría se arma el árbol:
//!
//! * **Fracciones**: una raya horizontal fina con texto encima y debajo, dentro de su ancho.
//! * **Raíces**: un `√` con una raya que empieza donde acaba el signo (la barra de encima); lo
//!   que hay debajo de la raya es el radicando.
//! * **Índices**: lo de letra menor desplazado arriba o abajo de la línea base principal y
//!   pegado a una pieza; arriba y abajo a la vez (`W^Q_i`), los dos.
//! * **Operadores grandes** (∑ ∏ ∫): con sus límites encima y debajo o a la derecha, y lo que
//!   abarcan hasta el siguiente signo de relación.
//! * **Delimitadores** que crecen: un paréntesis que encierra una fracción o un operador.
//!
//! Hay dos clases de fórmula:
//!
//! * **Aparte** (*display*): párrafos de una columna, sangrados o centrados, con señales de
//!   matemáticas (signo igual, letras en cursiva, índices, barras, el número «(n)» a la derecha)
//!   y los trozos pequeños que se quedaron sueltos encima o debajo (numerador, denominador). Se
//!   cambian por un [`Bloque::Formula`], una por renglón principal.
//! * **En línea**: dentro de un renglón de texto, rachas de tramos matemáticos que tienen alguna
//!   estructura (índice, fracción, raíz, operador grande). Se cambian por un tramo con
//!   [`Tramo::formula`]. Una sola letra en cursiva (o una llamada de nota, `palabra⁴`) se queda
//!   como texto.

use std::sync::Arc;

use ucx_modelo::{Bloque, Color, Ecuacion, Elemento, Formula, HojaFlujo, Letra, Parrafo, Rect, Renglon, Texto, Tramo, Trazo};

// ───────────────────────────── piezas ─────────────────────────────

/// Una raya horizontal fina (barra de fracción o de raíz), en la hoja.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Raya {
    x0: f32,
    x1: f32,
    y: f32,
    grosor: f32,
}

impl Raya {
    fn ancho(&self) -> f32 {
        self.x1 - self.x0
    }
}

/// Una pieza colocada: un trozo de texto o una caja ya armada (fracción, raíz…).
#[derive(Debug, Clone)]
struct Atomo {
    f: Formula,
    x0: f32,
    x1: f32,
    base: f32,
    tam: f32,
    arriba: f32,
    abajo: f32,
    /// Una caja armada (va en la línea principal aunque su «base» sea aproximada).
    compuesto: bool,
}

impl Atomo {
    fn texto(s: &str, italica: bool, x0: f32, x1: f32, base: f32, tam: f32) -> Atomo {
        Atomo {
            f: Formula::Texto { s: s.to_string(), italica },
            x0,
            x1,
            base,
            tam,
            arriba: base - 0.72 * tam,
            abajo: base + 0.22 * tam,
            compuesto: false,
        }
    }
    fn cx(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
    fn cadena(&self) -> Option<&str> {
        match &self.f {
            Formula::Texto { s, .. } => Some(s),
            _ => None,
        }
    }
    fn es_operador_grande(&self) -> bool {
        self.cadena().is_some_and(|s| s.chars().count() == 1 && s.chars().all(operador_grande))
    }
    fn es_raiz(&self) -> bool {
        self.cadena() == Some("√")
    }
}

fn operador_grande(c: char) -> bool {
    matches!(c, '∑' | '∏' | '∐' | '∫' | '∬' | '∭' | '∮' | '⋃' | '⋂' | '⨁' | '⨂')
}

/// Caracteres que delatan matemáticas.
fn simbolo_matematico(c: char) -> bool {
    matches!(c,
        '=' | '+' | '−' | '×' | '·' | '⋅' | '∑' | '∫' | '√' | '∏' | '≤' | '≥' | '≠' | '±' | '∓' | '∈' | '∉' | '∀' | '∃' | '∂' | '∞' | '≈' | '∼' | '≃' | '≡'
        | '→' | '←' | '↦' | '⇒' | '⇔' | '⊂' | '⊆' | '⊃' | '∪' | '∩' | '∇' | '∅' | '∗' | '∘' | '⊤' | '⊥' | '′' | '∝' | '⟨' | '⟩' | '‖' | 'ℝ' | 'ℕ' | 'ℤ'
        | '<' | '>' | '÷' | '⌊' | '⌋' | '⌈' | '⌉')
        || ('\u{391}'..='\u{3C9}').contains(&c)
        || ('\u{1D400}'..='\u{1D7FF}').contains(&c)
        || letra_de_mate(c)
}

/// Las letras de pizarra, caligráficas y góticas que Unicode puso fuera del bloque matemático.
fn letra_de_mate(c: char) -> bool {
    matches!(c, 'ℂ' | 'ℍ' | 'ℙ' | 'ℚ' | 'ℬ' | 'ℰ' | 'ℱ' | 'ℋ' | 'ℐ' | 'ℒ' | 'ℳ' | 'ℛ' | 'ℭ' | 'ℌ' | 'ℑ' | 'ℜ' | 'ℨ')
}

fn relacion(c: char) -> bool {
    matches!(c, '=' | '<' | '>' | '≤' | '≥' | '≈' | '≠' | '≡' | '∼' | '≃' | '∝' | '∈' | '→' | '⇒' | ',' | ';' | '+' | '−' | '-' | '±')
}

/// Las letras de pizarra que LaTeX pinta con `msbm` (que llega como «Symbol» y sin Unicode).
fn pizarra(c: char) -> Option<char> {
    Some(match c {
        'R' => 'ℝ',
        'N' => 'ℕ',
        'Z' => 'ℤ',
        'Q' => 'ℚ',
        'C' => 'ℂ',
        'P' => 'ℙ',
        'E' => '𝔼',
        _ => return None,
    })
}

/// Una letra latina en negrita matemática (𝐳, 𝐀).
fn negrita_matematica(c: char) -> char {
    let base = match c {
        'A'..='Z' => 0x1D400 + (c as u32 - 'A' as u32),
        'a'..='z' => 0x1D41A + (c as u32 - 'a' as u32),
        _ => return c,
    };
    char::from_u32(base).unwrap_or(c)
}

/// Los átomos de un tramo: se parte en palabras, números y signos (cada uno con su x estimada
/// en proporción a los caracteres), sin los espacios.
fn atomos_de(t: &Tramo, base: f32) -> Vec<Atomo> {
    // (Los espacios del final los añade el análisis entre tramos: no cuentan en el ancho.)
    let cs: Vec<char> = t.texto.trim_end().chars().collect();
    let n = cs.len().max(1) as f32;
    let paso = t.ancho / n;
    let simbolo = &*t.letra.familia == "Symbol";
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let clase = |c: char| -> u8 {
            if c.is_alphabetic() && !simbolo_matematico(c) {
                0
            } else if c.is_ascii_digit() || c == '.' {
                1
            } else {
                2
            }
        };
        let k = clase(c);
        let mut j = i + 1;
        if k < 2 {
            while j < cs.len() && clase(cs[j]) == k && !(k == 1 && cs[j] == '.' && cs.get(j + 1).is_none_or(|x| !x.is_ascii_digit())) {
                j += 1;
            }
        }
        let mut s: String = cs[i..j].iter().collect();
        // La barra de la probabilidad condicionada (`P(y|x)`, `\mid`): entre dos letras.
        if s == "|" && i > 0 && cs[i - 1].is_alphanumeric() && cs.get(i + 1).is_some_and(|c| c.is_alphanumeric()) {
            s = "∣".into();
        }
        if simbolo && k == 0 {
            s = s.chars().map(|c| pizarra(c).unwrap_or(c)).collect();
        }
        // Las letras en negrita (vectores, `\mathbf{z}`): las negritas matemáticas de Unicode.
        let negrita = t.letra.negrita && k == 0 && !simbolo;
        if negrita {
            s = s.chars().map(negrita_matematica).collect();
        }
        let italica = t.letra.cursiva && k == 0 && !simbolo && !negrita;
        let x0 = t.x + paso * i as f32;
        let x1 = t.x + paso * j as f32;
        out.push(Atomo::texto(&s, italica, x0, x1, base, t.letra.tam));
        i = j;
    }
    out
}

// ───────────────────────────── el árbol ─────────────────────────────

/// Arma el árbol de unos átomos y las rayas que hay entre ellos. Devuelve la fórmula y qué
/// rayas usó (sus índices en `rayas`).
fn construir(atomos: Vec<Atomo>, rayas: &[(usize, Raya)], usadas: &mut Vec<usize>) -> Formula {
    let atomos = componer(atomos, rayas, usadas);
    fila(atomos)
}

/// Cambia las fracciones y las raíces por átomos compuestos (de la raya más ancha a la más
/// estrecha: lo de dentro se arma al construir cada parte).
fn componer(mut atomos: Vec<Atomo>, rayas: &[(usize, Raya)], usadas: &mut Vec<usize>) -> Vec<Atomo> {
    // Operadores grandes con los límites encima y debajo (lo que empieza bajo el signo).
    let mut i = 0;
    while i < atomos.len() {
        if !atomos[i].es_operador_grande() || atomos[i].compuesto {
            i += 1;
            continue;
        }
        let op = atomos[i].clone();
        let ancho = op.x1 - op.x0;
        let bajo_el_signo = |a: &Atomo| !a.es_operador_grande() && a.x0 >= op.x0 - 0.6 * op.tam && a.x0 < op.x1 - 0.2 * ancho && a.x1 <= op.x1 + 0.6 * op.tam;
        // El eje de la fórmula sale de la línea base de lo de alrededor (el ∑ grande de LaTeX
        // tiene su origen arriba, no en la línea base).
        let otros: Vec<Atomo> = atomos.iter().filter(|a| !a.es_operador_grande() && !bajo_el_signo(a)).cloned().collect();
        let base = if otros.is_empty() { op.base } else { base_principal(&otros) };
        let eje = base - 0.25 * op.tam;
        // Los límites: lo pequeño encima o debajo del eje que empieza bajo el signo, y lo que va
        // pegado a ello («(x,y) ∈ Z» es más ancho que el ∑).
        let vertical = |a: &Atomo| {
            !a.es_operador_grande()
                && a.tam < 0.9 * op.tam
                && a.x0 >= op.x0 - 3.0 * op.tam
                && a.x1 <= op.x1 + 3.0 * op.tam
                && (a.abajo < eje - 0.3 * op.tam || a.arriba > eje + 0.3 * op.tam)
        };
        let mut elegidos = vec![false; atomos.len()];
        for encima in [true, false] {
            // (Lo que cae bajo otro operador grande es suyo.)
            let de_otro = |a: &Atomo| atomos.iter().enumerate().any(|(j, o)| j != i && o.es_operador_grande() && a.cx() > o.x0 && a.cx() < o.x1);
            let cand: Vec<usize> = (0..atomos.len()).filter(|&k| k != i && vertical(&atomos[k]) && (atomos[k].base < eje) == encima && !de_otro(&atomos[k])).collect();
            for &k in &cand {
                if bajo_el_signo(&atomos[k]) {
                    elegidos[k] = true;
                }
            }
            loop {
                let mut mas = false;
                for &k in &cand {
                    if !elegidos[k]
                        && cand.iter().any(|&m| elegidos[m] && (atomos[k].x0 - atomos[m].x1).max(atomos[m].x0 - atomos[k].x1) < 0.4 * op.tam)
                    {
                        elegidos[k] = true;
                        mas = true;
                    }
                }
                if !mas {
                    break;
                }
            }
        }
        if !elegidos.iter().any(|x| *x) {
            i += 1;
            continue;
        }
        let mut lims = Vec::new();
        let mut resto = Vec::new();
        for (k, a) in atomos.into_iter().enumerate() {
            if k == i {
                continue;
            }
            if elegidos[k] { lims.push(a) } else { resto.push(a) }
        }
        let (sobre, bajo): (Vec<Atomo>, Vec<Atomo>) = lims.into_iter().partition(|a| a.base < eje);
        let x0 = sobre.iter().chain(&bajo).map(|a| a.x0).fold(op.x0, f32::min);
        let x1 = sobre.iter().chain(&bajo).map(|a| a.x1).fold(op.x1, f32::max);
        let arriba = sobre.iter().map(|a| a.arriba).fold(op.arriba, f32::min);
        let abajo = bajo.iter().map(|a| a.abajo).fold(op.abajo, f32::max);
        let f = Formula::Operador {
            op: op.cadena().unwrap_or("∑").to_string(),
            bajo: (!bajo.is_empty()).then(|| Box::new(fila(bajo))),
            sobre: (!sobre.is_empty()).then(|| Box::new(fila(sobre))),
            cuerpo: Box::new(Formula::Fila(Vec::new())),
        };
        atomos = resto;
        atomos.push(Atomo { f, x0, x1, base, tam: op.tam, arriba, abajo, compuesto: true });
        i = 0;
    }
    let mut pendientes: Vec<(usize, Raya)> = rayas.to_vec();
    pendientes.sort_by(|a, b| b.1.ancho().total_cmp(&a.1.ancho()));
    while !pendientes.is_empty() {
        let (id, r) = pendientes.remove(0);
        let tam_cerca = atomos.iter().filter(|a| a.cx() >= r.x0 - 1.0 && a.cx() <= r.x1 + 1.0).map(|a| a.tam).fold(0.0f32, f32::max).max(4.0);
        // ¿Raíz? Un √ que acaba donde empieza la raya, a su altura.
        let raiz = atomos.iter().position(|a| {
            a.es_raiz() && (a.x1 - r.x0).abs() < 1.5 + 0.15 * a.tam && r.y > a.base - 1.3 * a.tam && r.y < a.base + 0.6 * a.tam
        });
        if let Some(ri) = raiz {
            let signo = atomos[ri].clone();
            let dentro = |a: &Atomo| a.cx() > r.x0 - 0.5 && a.cx() < r.x1 + 1.0 && a.base > r.y && a.arriba < r.y + 3.0 * tam_cerca && !a.es_raiz();
            let (radicando, resto): (Vec<Atomo>, Vec<Atomo>) = atomos.into_iter().enumerate().filter(|(i, _)| *i != ri).map(|x| x.1).partition(|a| dentro(a));
            if radicando.is_empty() {
                // Un √ suelto: se queda como signo.
                atomos = resto;
                atomos.push(signo);
                continue;
            }
            // El índice (∛): pequeño, sobre la parte izquierda del signo.
            let (indice, mut resto): (Vec<Atomo>, Vec<Atomo>) = resto.into_iter().partition(|a| {
                a.tam < 0.85 * signo.tam && a.cx() >= signo.x0 - 0.4 * signo.tam && a.cx() <= signo.x0 + 0.6 * (signo.x1 - signo.x0) && a.base < r.y + 0.6 * signo.tam && a.base > r.y - 0.2 * signo.tam
            });
            let (de_dentro, otras): (Vec<(usize, Raya)>, Vec<(usize, Raya)>) =
                pendientes.into_iter().partition(|(_, o)| o.x0 >= r.x0 - 1.0 && o.x1 <= r.x1 + 1.0 && o.y > r.y + 0.3);
            pendientes = otras;
            usadas.push(id);
            let base = base_principal(&radicando);
            let tam = radicando.iter().map(|a| a.tam).fold(0.0f32, f32::max);
            let abajo = radicando.iter().map(|a| a.abajo).fold(f32::MIN, f32::max);
            let f = Formula::Raiz {
                radicando: Box::new(construir(radicando, &de_dentro, usadas)),
                indice: if indice.is_empty() { None } else { Some(Box::new(fila(indice))) },
            };
            resto.push(Atomo { f, x0: signo.x0, x1: r.x1, base, tam, arriba: r.y - r.grosor, abajo, compuesto: true });
            atomos = resto;
            continue;
        }
        // ¿Fracción? Algo encima y algo debajo, dentro de su ancho.
        let en_ancho = |a: &Atomo| a.cx() >= r.x0 - 0.5 && a.cx() <= r.x1 + 0.5;
        let encima = |a: &Atomo| en_ancho(a) && a.base < r.y && a.base > r.y - 3.0 * tam_cerca;
        let debajo = |a: &Atomo| en_ancho(a) && a.base > r.y && a.arriba < r.y + 3.0 * tam_cerca;
        if atomos.iter().any(encima) && atomos.iter().any(debajo) {
            let mut num = Vec::new();
            let mut den = Vec::new();
            let mut resto = Vec::new();
            for a in atomos {
                if encima(&a) {
                    num.push(a);
                } else if debajo(&a) {
                    den.push(a);
                } else {
                    resto.push(a);
                }
            }
            let (de_num, otras): (Vec<(usize, Raya)>, Vec<(usize, Raya)>) =
                pendientes.into_iter().partition(|(_, o)| o.x0 >= r.x0 - 1.0 && o.x1 <= r.x1 + 1.0 && o.y < r.y - 0.3 && o.y > r.y - 3.0 * tam_cerca);
            let (de_den, otras): (Vec<(usize, Raya)>, Vec<(usize, Raya)>) =
                otras.into_iter().partition(|(_, o)| o.x0 >= r.x0 - 1.0 && o.x1 <= r.x1 + 1.0 && o.y > r.y + 0.3 && o.y < r.y + 3.0 * tam_cerca);
            pendientes = otras;
            usadas.push(id);
            let tam = num.iter().chain(&den).map(|a| a.tam).fold(0.0f32, f32::max);
            let arriba = num.iter().map(|a| a.arriba).fold(f32::MAX, f32::min);
            let abajo = den.iter().map(|a| a.abajo).fold(f32::MIN, f32::max);
            let f = Formula::Fraccion { num: Box::new(construir(num, &de_num, usadas)), den: Box::new(construir(den, &de_den, usadas)) };
            // La barra va en el eje matemático, ~¼ de letra sobre la línea base.
            resto.push(Atomo { f, x0: r.x0, x1: r.x1, base: r.y + 0.25 * tam, tam, arriba, abajo, compuesto: true });
            atomos = resto;
        }
    }
    atomos
}

/// La línea base de un grupo: la de las piezas de letra mayor, la que más ancho suma.
fn base_principal(atomos: &[Atomo]) -> f32 {
    let tmax = atomos.iter().filter(|a| !a.es_operador_grande()).map(|a| a.tam).fold(0.0f32, f32::max);
    let mut mejor = (0.0f32, f32::MIN);
    for a in atomos.iter().filter(|a| a.tam >= 0.85 * tmax && !a.es_operador_grande() && !a.es_raiz()) {
        let peso: f32 = atomos.iter().filter(|b| b.tam >= 0.85 * tmax && (b.base - a.base).abs() < 0.15 * tmax).map(|b| (b.x1 - b.x0).max(0.5) * if b.compuesto { 0.3 } else { 1.0 }).sum();
        if peso > mejor.1 {
            mejor = (a.base, peso);
        }
    }
    if mejor.1 == f32::MIN { atomos.first().map(|a| a.base).unwrap_or(0.0) } else { mejor.0 }
}

/// Una fila: las piezas de la línea principal, cada una con sus índices.
fn fila(mut atomos: Vec<Atomo>) -> Formula {
    if atomos.is_empty() {
        return Formula::Fila(Vec::new());
    }
    atomos.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let tmax = atomos.iter().map(|a| a.tam).fold(0.0f32, f32::max);
    let base = base_principal(&atomos);
    let principal = |a: &Atomo| {
        a.es_operador_grande()
            || a.compuesto && (a.base - base).abs() < if a.tam >= 0.85 * tmax { 0.6 } else { 0.35 } * tmax
            || a.tam >= 0.85 * tmax && (a.base - base).abs() <= 0.25 * tmax
            || (a.base - base).abs() <= 0.06 * tmax
    };
    // Piezas principales con los índices que las siguen.
    let mut grupos: Vec<(Atomo, Vec<Atomo>)> = Vec::new();
    for a in atomos {
        if principal(&a) || grupos.is_empty() {
            grupos.push((a, Vec::new()));
            continue;
        }
        let g = grupos.last_mut().unwrap();
        let fin = g.1.iter().map(|x| x.x1).fold(g.0.x1, f32::max);
        if a.x0 - fin < 0.6 * tmax {
            g.1.push(a);
        } else {
            grupos.push((a, Vec::new()));
        }
    }
    let mut items: Vec<Formula> = Vec::new();
    let mut previo: Option<(f32, bool)> = None;
    for (p, scripts) in grupos {
        // Un hueco de palabra entre dos palabras rectas («where head»).
        let palabra = matches!(&p.f, Formula::Texto { s, italica: false } if s.chars().count() > 1 && s.chars().all(char::is_alphabetic));
        if let Some((fin, pal)) = previo
            && pal
            && palabra
            && p.x0 - fin > 0.2 * p.tam
        {
            items.push(Formula::texto_recto(" "));
        }
        previo = Some((scripts.iter().map(|x| x.x1).fold(p.x1, f32::max), palabra));
        if scripts.is_empty() {
            items.push(p.f);
            continue;
        }
        let referencia = if p.compuesto || p.es_operador_grande() { base } else { p.base };
        let (sup, sub): (Vec<Atomo>, Vec<Atomo>) = scripts.into_iter().partition(|a| a.base < referencia - 0.02 * tmax);
        let sup = (!sup.is_empty()).then(|| Box::new(fila(sup)));
        let sub = (!sub.is_empty()).then(|| Box::new(fila(sub)));
        if p.es_operador_grande() {
            items.push(Formula::Operador { op: p.cadena().unwrap_or("∑").to_string(), bajo: sub, sobre: sup, cuerpo: Box::new(Formula::Fila(Vec::new())) });
            continue;
        }
        // La base del índice es la última letra de una palabra en cursiva («QK^T» → Q, K^T) o
        // la palabra recta entera («head_i», «max_x»).
        let mut base_f = p.f;
        if let Formula::Texto { s, italica: true } = &base_f
            && s.chars().count() > 1
        {
            let corte = s.char_indices().last().map(|x| x.0).unwrap_or(0);
            items.push(Formula::variable(&s[..corte]));
            base_f = Formula::variable(&s[corte..]);
        }
        let base_f = Box::new(base_f);
        items.push(match (sub, sup) {
            (Some(sub), Some(sup)) => Formula::SubSup { base: base_f, sub, sup },
            (Some(sub), None) => Formula::Sub { base: base_f, sub },
            (None, Some(sup)) => Formula::Sup { base: base_f, sup },
            (None, None) => *base_f,
        });
    }
    // Una sola barra en la fila es la de la probabilidad condicionada (`P(x|z)`, `\mid`); dos
    // son un valor absoluto.
    let mut items = items;
    let barras: Vec<usize> = items.iter().enumerate().filter(|(_, f)| matches!(f, Formula::Texto { s, .. } if s == "|")).map(|x| x.0).collect();
    if barras.len() == 1 && barras[0] > 0 && barras[0] + 1 < items.len() {
        items[barras[0]] = Formula::texto_recto("∣");
    }
    let items = delimitadores(items);
    let items = cuerpos_de_operadores(items);
    let items = juntar_textos(items);
    if items.len() == 1 { items.into_iter().next().unwrap() } else { Formula::Fila(items) }
}

fn alta(f: &Formula) -> bool {
    match f {
        Formula::Fraccion { .. } | Formula::Matriz { .. } => true,
        Formula::Operador { bajo, sobre, .. } => bajo.is_some() || sobre.is_some(),
        Formula::Fila(v) => v.iter().any(alta),
        Formula::Sub { base, .. } | Formula::Sup { base, .. } | Formula::SubSup { base, .. } => alta(base),
        Formula::Delimitado { .. } => true,
        _ => false,
    }
}

/// Los paréntesis que encierran algo alto (una fracción) crecen con ello.
fn delimitadores(items: Vec<Formula>) -> Vec<Formula> {
    let cierre_de = |c: &str| match c {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "|" => Some("|"),
        "‖" => Some("‖"),
        "⟨" => Some("⟩"),
        _ => None,
    };
    let es = |f: &Formula, c: &str| matches!(f, Formula::Texto { s, .. } if s == c);
    let mut out: Vec<Formula> = Vec::new();
    let mut i = 0;
    while i < items.len() {
        if let Formula::Texto { s, .. } = &items[i]
            && let Some(cierra) = cierre_de(s)
        {
            // El cierre que le corresponde (contando los anidados del mismo tipo).
            let abre = s.clone();
            let mut nivel = 0;
            let mut fin = None;
            for (j, f) in items.iter().enumerate().skip(i + 1) {
                if es(f, &abre) && abre != cierra {
                    nivel += 1;
                } else if es(f, cierra) {
                    if nivel == 0 {
                        fin = Some(j);
                        break;
                    }
                    nivel -= 1;
                }
            }
            if let Some(j) = fin
                && items[i + 1..j].iter().any(alta)
            {
                let dentro = delimitadores(items[i + 1..j].to_vec());
                let dentro = juntar_textos(dentro);
                let contenido = if dentro.len() == 1 { dentro.into_iter().next().unwrap() } else { Formula::Fila(dentro) };
                out.push(Formula::Delimitado { abre, cierra: cierra.to_string(), contenido: Box::new(contenido) });
                i = j + 1;
                continue;
            }
        }
        out.push(items[i].clone());
        i += 1;
    }
    out
}

/// Lo que abarca un operador grande: lo que le sigue hasta un signo de relación o de suma.
fn cuerpos_de_operadores(items: Vec<Formula>) -> Vec<Formula> {
    let mut out: Vec<Formula> = Vec::new();
    let mut it = items.into_iter().peekable();
    while let Some(f) = it.next() {
        if let Formula::Operador { op, bajo, sobre, cuerpo } = f {
            let mut v = Vec::new();
            // (Dentro de un paréntesis abierto tras el signo no se corta.)
            let mut nivel = 0i32;
            while let Some(sig) = it.peek() {
                let corta = nivel <= 0 && matches!(sig, Formula::Texto { s, .. } if s.chars().next().is_some_and(relacion));
                if corta {
                    break;
                }
                if let Formula::Texto { s, .. } = sig {
                    nivel += s.matches(['(', '[', '{']).count() as i32 - s.matches([')', ']', '}']).count() as i32;
                }
                v.push(it.next().unwrap());
            }
            let cuerpo = if v.is_empty() {
                cuerpo
            } else {
                // (Un ∑ dentro de otro: ∑_x ∑_t …)
                let v = juntar_textos(cuerpos_de_operadores(v));
                Box::new(if v.len() == 1 { v.into_iter().next().unwrap() } else { Formula::Fila(v) })
            };
            out.push(Formula::Operador { op, bajo, sobre, cuerpo });
        } else {
            out.push(f);
        }
    }
    out
}

/// Junta los textos seguidos del mismo estilo (menos piezas en OMML).
fn juntar_textos(items: Vec<Formula>) -> Vec<Formula> {
    let mut out: Vec<Formula> = Vec::new();
    for f in items {
        if let (Some(Formula::Texto { s: a, italica: ia }), Formula::Texto { s: b, italica: ib }) = (out.last_mut(), &f)
            && ia == ib
            // Una palabra recta no se pega a otra (se verían como una sola).
            && !(!*ia && a.ends_with(char::is_alphabetic) && b.starts_with(char::is_alphabetic))
        {
            a.push_str(b);
            continue;
        }
        out.push(f);
    }
    out
}

// ───────────────────────────── las rayas de la hoja ─────────────────────────────

fn rayas_de(els: &[Elemento], dx: f32, dy: f32, out: &mut Vec<Raya>) {
    for e in els {
        match e {
            Elemento::Linea { desde, hasta, trazo } => {
                if (desde.1 - hasta.1).abs() < 0.3 && trazo.grosor < 1.6 && (desde.0 - hasta.0).abs() > 2.0 {
                    out.push(Raya { x0: desde.0.min(hasta.0) + dx, x1: desde.0.max(hasta.0) + dx, y: (desde.1 + hasta.1) / 2.0 + dy, grosor: trazo.grosor });
                }
            }
            Elemento::Rect { rect, relleno: Some(_), borde: None } => {
                if rect.alto > 0.0 && rect.alto <= 1.6 && rect.ancho > 2.0 {
                    out.push(Raya { x0: rect.x + dx, x1: rect.derecha() + dx, y: rect.y + rect.alto / 2.0 + dy, grosor: rect.alto });
                }
            }
            Elemento::Trayecto { figuras, relleno: Some(_), .. } if figuras.len() == 1 => {
                let f = &figuras[0];
                let mut c = (f.inicio.0, f.inicio.1, f.inicio.0, f.inicio.1);
                let mut recto = true;
                for t in &f.tramos {
                    match t {
                        ucx_modelo::TramoTrayecto::Linea(x, y) => c = (c.0.min(*x), c.1.min(*y), c.2.max(*x), c.3.max(*y)),
                        _ => recto = false,
                    }
                }
                if recto && c.3 - c.1 > 0.0 && c.3 - c.1 <= 1.6 && c.2 - c.0 > 2.0 {
                    out.push(Raya { x0: c.0 + dx, x1: c.2 + dx, y: (c.1 + c.3) / 2.0 + dy, grosor: c.3 - c.1 });
                }
            }
            Elemento::Grupo { transformada: m, elementos, .. } => {
                if (m[0] - 1.0).abs() < 1e-3 && m[1].abs() < 1e-3 && m[2].abs() < 1e-3 && (m[3] - 1.0).abs() < 1e-3 {
                    rayas_de(elementos, dx + m[4], dy + m[5], out);
                }
            }
            Elemento::Efecto { elementos, .. } => rayas_de(elementos, dx, dy, out),
            _ => {}
        }
    }
}

// ───────────────────────────── la pasada ─────────────────────────────

/// Reconoce las fórmulas de una hoja ya analizada: las de aparte pasan a [`Bloque::Formula`] y
/// las de dentro del texto a tramos con fórmula. Las rayas que eran barras de fracción o de raíz
/// dejan de pintarse como dibujo.
pub fn reconocer(h: &mut HojaFlujo) {
    // (`UCX_SIN_FORMULAS`: sin esta pasada, para comparar.)
    if std::env::var_os("UCX_SIN_FORMULAS").is_some() {
        return;
    }
    let Some(original) = h.original.clone() else { return };
    let mut rayas = Vec::new();
    rayas_de(&original.elementos, 0.0, 0.0, &mut rayas);
    let rayas: Vec<(usize, Raya)> = rayas.into_iter().filter(|r| r.ancho() < 0.45 * h.ancho).enumerate().collect();
    let mut usadas: Vec<usize> = Vec::new();
    let cuerpo = tam_del_cuerpo(h);
    for f in &mut h.franjas {
        for (ci, col) in f.bloques.iter_mut().enumerate() {
            let c = f.columnas.get(ci).copied().unwrap_or((h.margenes[0], h.ancho - h.margenes[2]));
            reunir_sueltos(col);
            aparte(col, c, cuerpo, &rayas, &mut usadas);
            for b in col.iter_mut() {
                if let Bloque::Parrafo(p) = b {
                    en_linea(p, &rayas, &mut usadas);
                }
            }
        }
    }
    if usadas.is_empty() {
        return;
    }
    // Las rayas usadas ya van en la fórmula: fuera de los dibujos (el análisis las pudo juntar
    // con otras cercanas, así que se quita todo segmento que caiga sobre ellas).
    let usadas: Vec<Raya> = rayas.iter().filter(|(i, _)| usadas.contains(i)).map(|x| x.1).collect();
    let tapada = |e: &Elemento| -> bool {
        match e {
            Elemento::Linea { desde, hasta, .. } if (desde.1 - hasta.1).abs() < 0.5 => {
                let (x0, x1, y) = (desde.0.min(hasta.0), desde.0.max(hasta.0), desde.1);
                usadas.iter().any(|r| (r.y - y).abs() < 3.5 && x0 >= r.x0 - 3.5 && x1 <= r.x1 + 3.5)
                    && usadas.iter().filter(|r| (r.y - y).abs() < 3.5).map(|r| r.x0).fold(f32::MAX, f32::min) - 3.5 <= x0
            }
            _ => false,
        }
    };
    for b in &mut h.flotantes {
        if let Bloque::Dibujo(d) = b
            && d.elementos.iter().any(tapada)
        {
            d.elementos.retain(|e| !tapada(e));
            d.caja = caja_de_lineas(&d.elementos).unwrap_or(Rect::nuevo(d.caja.x, d.caja.y, 0.0, 0.0));
        }
    }
    h.flotantes.retain(|b| !matches!(b, Bloque::Dibujo(d) if d.elementos.is_empty()));
}

/// El tamaño de letra del cuerpo de la hoja (el que más caracteres tiene).
fn tam_del_cuerpo(h: &HojaFlujo) -> f32 {
    let mut cuenta: Vec<(i32, usize)> = Vec::new();
    for b in h.bloques() {
        if let Bloque::Parrafo(p) = b {
            for t in p.renglones.iter().flat_map(|r| &r.tramos) {
                let k = (t.letra.tam * 2.0).round() as i32;
                let n = t.texto.chars().count();
                match cuenta.iter_mut().find(|x| x.0 == k) {
                    Some(x) => x.1 += n,
                    None => cuenta.push((k, n)),
                }
            }
        }
    }
    cuenta.into_iter().max_by_key(|x| x.1).map(|x| x.0 as f32 / 2.0).unwrap_or(10.0)
}

/// ¿Es un renglón un trozo de fórmula que se quedó suelto (un `√` o un `∑` más alto que su
/// renglón, los índices de un final de renglón)? Pocas piezas, todas matemáticas o pequeñas.
fn suelto(a: &Renglon, tam_b: f32) -> bool {
    a.tramos.len() <= 8
        && a.tramos.iter().map(|t| t.texto.trim().chars().count()).sum::<usize>() <= 24
        && a.tramos.iter().all(|t| {
            let s = t.texto.trim();
            // Matemáticas de verdad: un tramo matemático, o un índice corto (sin espacios) de
            // letra menor, pero no diminuta (un rótulo junto a un título enorme no lo es).
            t.letra.tam <= tam_b * 1.05
                && t.letra.tam >= 0.4 * tam_b
                && (tramo_matematico(t) || t.letra.tam < 0.85 * tam_b && s.chars().count() <= 6 && !s.contains(' '))
        })
}

/// Si el renglón suelto `a` cabe en `b` (base cercana, sin pisar su texto): sus tramos con su
/// desplazamiento respecto a la base de `b`.
fn cabe_en(a: &Renglon, b: &Renglon) -> bool {
    let tam_b = tam_r(b);
    // (Hasta algo más de una letra: el límite de un ∑ en línea cae bajo el renglón.)
    if a.tramos.is_empty() || b.tramos.is_empty() || (a.base - b.base).abs() >= 1.15 * tam_b || !suelto(a, tam_b) {
        return false;
    }
    // (Bajo o sobre un ∑ sí: son sus límites.)
    let grande = |o: &Tramo| o.texto.chars().any(operador_grande);
    let pisa = a.tramos.iter().any(|t| b.tramos.iter().filter(|o| o.sube.abs() <= 0.5 && !grande(o)).any(|o| t.x < o.x + o.ancho - 0.5 && o.x < t.x + t.ancho - 0.5));
    // Pegado (a menos de ~0,3 de letra) a una pieza del renglón, o bajo/sobre un ∑: un trozo
    // lejano es otra cosa.
    let pegado = a.tramos.iter().any(|t| {
        b.tramos.iter().any(|o| {
            let hueco = (t.x - (o.x + o.ancho)).max(o.x - (t.x + t.ancho));
            hueco <= 0.35 * tam_b || grande(o) && hueco < 0.0
        })
    });
    !pisa && pegado
}

fn meter_en(a: Renglon, b: &mut Renglon) {
    if std::env::var_os("UCX_DEPURAR_FORMULAS").is_some() {
        eprintln!("suelto «{}» ({:.1}) → renglón «{}» ({:.1})", a.texto(), a.base, b.texto().chars().take(50).collect::<String>(), b.base);
    }
    for mut t in a.tramos {
        t.sube = b.base - (a.base - t.sube);
        b.tramos.push(t);
    }
    b.tramos.sort_by(|x, y| x.x.total_cmp(&y.x));
    let x0 = b.tramos.iter().map(|t| t.x).fold(f32::MAX, f32::min);
    let x1 = b.tramos.iter().map(|t| t.x + t.ancho).fold(f32::MIN, f32::max);
    b.caja = Rect::nuevo(x0, b.caja.y, x1 - x0, b.caja.alto);
}

/// Junta a su renglón los trozos de fórmula que el análisis dejó en un renglón (o un párrafo)
/// propio: un `√` o un `∑` cuya línea base está más alta que la del texto, los índices del
/// final de un renglón.
fn reunir_sueltos(col: &mut Vec<Bloque>) {
    // Dentro de cada párrafo.
    for b in col.iter_mut() {
        let Bloque::Parrafo(p) = b else { continue };
        let mut i = 0;
        while i < p.renglones.len() && p.renglones.len() > 1 {
            let destino = [i + 1, i.wrapping_sub(1)]
                .into_iter()
                .filter(|&j| j < p.renglones.len() && cabe_en(&p.renglones[i], &p.renglones[j]))
                .min_by(|&x, &y| (p.renglones[x].base - p.renglones[i].base).abs().total_cmp(&(p.renglones[y].base - p.renglones[i].base).abs()));
            match destino {
                Some(j) => {
                    // El borde izquierdo del párrafo (en la hoja), para rehacer las sangrías.
                    let izq = p.renglones[0].caja.x - p.sangria_primera;
                    let col0 = izq - p.sangria;
                    let a = p.renglones.remove(i);
                    let j = if j > i { j - 1 } else { j };
                    meter_en(a, &mut p.renglones[j]);
                    if i == 0 {
                        if p.renglones.len() == 1 {
                            p.sangria = (p.renglones[0].caja.x - col0).max(0.0);
                            p.sangria_primera = 0.0;
                        } else {
                            p.sangria_primera = p.renglones[0].caja.x - izq;
                        }
                    }
                    let x0 = p.renglones.iter().map(|r| r.caja.x).fold(f32::MAX, f32::min);
                    let x1 = p.renglones.iter().map(|r| r.caja.derecha()).fold(f32::MIN, f32::max);
                    let y0 = p.renglones[0].caja.y;
                    p.caja = Rect::nuevo(x0, y0, x1 - x0, p.caja.abajo().max(y0) - y0);
                    i = i.saturating_sub(1);
                }
                None => i += 1,
            }
        }
    }
    // Un párrafo de un solo renglón suelto junto a un renglón del párrafo de al lado.
    let mut i = 0;
    while i < col.len() {
        let Bloque::Parrafo(p) = &col[i] else {
            i += 1;
            continue;
        };
        if p.renglones.len() != 1 || p.titulo.is_some() {
            i += 1;
            continue;
        }
        let a = &p.renglones[0];
        let mut destino = None;
        for j in [i + 1, i.wrapping_sub(1), i + 2, i.wrapping_sub(2)] {
            if let Some(Bloque::Parrafo(q)) = col.get(j)
                && let Some(k) = q.renglones.iter().position(|b| cabe_en(a, b))
            {
                destino = Some((j, k));
                break;
            }
        }
        match destino {
            Some((j, k)) => {
                let Bloque::Parrafo(p) = col.remove(i) else { unreachable!() };
                let j = if j > i { j - 1 } else { j };
                if let Bloque::Parrafo(q) = &mut col[j] {
                    meter_en(p.renglones.into_iter().next().unwrap(), &mut q.renglones[k]);
                }
            }
            None => i += 1,
        }
    }
}

fn caja_de_lineas(els: &[Elemento]) -> Option<Rect> {
    let mut c = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for e in els {
        let r = match e {
            Elemento::Linea { desde, hasta, .. } => Rect::nuevo(desde.0.min(hasta.0), desde.1.min(hasta.1), (desde.0 - hasta.0).abs().max(0.5), (desde.1 - hasta.1).abs().max(0.5)),
            Elemento::Rect { rect, .. } | Elemento::Imagen { rect, .. } => *rect,
            _ => return None,
        };
        c = (c.0.min(r.x), c.1.min(r.y), c.2.max(r.derecha()), c.3.max(r.abajo()));
    }
    (c.0 <= c.2).then(|| Rect::nuevo(c.0, c.1, c.2 - c.0, c.3 - c.1))
}

fn tam_r(r: &Renglon) -> f32 {
    r.tramos.iter().map(|t| t.letra.tam).fold(0.0, f32::max).max(1.0)
}

/// «(1)», «(2.3)», «(4a)»: un número de ecuación.
fn es_numero(s: &str) -> bool {
    let s = s.trim();
    let Some(d) = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) else { return false };
    !d.is_empty() && d.len() <= 6 && d.chars().next().is_some_and(|c| c.is_ascii_digit()) && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

/// Las rayas que caen en una caja.
fn rayas_en(rayas: &[(usize, Raya)], x0: f32, x1: f32, y0: f32, y1: f32) -> Vec<(usize, Raya)> {
    rayas.iter().filter(|(_, r)| r.x0 >= x0 - 1.0 && r.x1 <= x1 + 1.0 && r.y >= y0 && r.y <= y1).copied().collect()
}

/// Lo matemático que tiene un renglón: cuántas señales (letras en cursiva sueltas, símbolos,
/// índices) y cuántas palabras de texto corrido.
fn señales(r: &Renglon) -> (usize, usize) {
    let mut mates = 0;
    let mut palabras = 0;
    for t in &r.tramos {
        // (Las llamadas de nota de una tabla de cifras, «3.6∗ 18.7∗», no son matemáticas.)
        if t.sube.abs() > 0.5 && t.texto.trim().chars().all(|c| "∗*†‡§¶".contains(c)) {
            continue;
        }
        if t.sube.abs() > 0.5 {
            mates += 1;
        }
        mates += t.texto.chars().filter(|c| simbolo_matematico(*c)).count();
        for w in t.texto.split(|c: char| !c.is_alphabetic()) {
            let n = w.chars().count();
            if n == 0 {
                continue;
            }
            if t.letra.cursiva && n <= 2 {
                mates += 1;
            // (En cursiva también: una nota al pie en cursiva, «C_ADJ is connected between…», es
            // texto. «model» o «softmax» en un índice, no.)
            } else if n >= 3 && (!t.letra.cursiva || t.sube.abs() <= 0.5) {
                palabras += 1;
            }
        }
    }
    (mates, palabras)
}

/// Las fórmulas aparte de una columna.
fn aparte(col: &mut Vec<Bloque>, c: (f32, f32), cuerpo: f32, rayas: &[(usize, Raya)], usadas: &mut Vec<usize>) {
    let ancho_col = (c.1 - c.0).max(1.0);
    // ¿Es un párrafo de fórmula (o un trozo suelto de una)?
    let tipo = |p: &Parrafo| -> u8 {
        if p.titulo.is_some() || p.renglones.is_empty() || p.renglones.len() > 4 {
            return 0;
        }
        // El número de la ecuación, solo (cuando el análisis lo separó).
        if p.renglones.len() == 1 && p.renglones[0].tramos.len() == 1 && es_numero(&p.renglones[0].tramos[0].texto) {
            return 1;
        }
        let mut fuerte = false;
        for r in &p.renglones {
            let tam = tam_r(r);
            let texto = r.texto();
            // (En negrita, palabras: un título; una letra en negrita es un vector.)
            if texto.chars().count() > 110 || r.tramos.iter().any(|t| t.letra.negrita && t.texto.chars().filter(|c| c.is_alphabetic()).count() > 1) {
                return 0;
            }
            // Un elemento de una lista tampoco («• Memorized Secret (Section 5.1.1)», con el
            // subrayado de su enlace, que parece una barra de fracción).
            if texto.trim_start().starts_with(['•', '▪', '■', '●', '◦', '–']) && texto.chars().filter(|c| c.is_alphabetic()).count() > 3 {
                return 0;
            }
            // Una fórmula aparte va en la letra del cuerpo (o mayor), sus índices aparte.
            let tam_fuerte = tam >= 0.85 * cuerpo;
            let (m, pal) = señales(r);
            let numero = r.tramos.len() >= 2 && r.tramos.last().is_some_and(|t| es_numero(&t.texto)) && {
                let n = r.tramos.len();
                r.tramos[n - 1].x - (r.tramos[n - 2].x + r.tramos[n - 2].ancho) > 1.5 * tam
            };
            let sangrado = r.caja.x > c.0 + 1.5 * tam || numero;
            let corto = r.caja.ancho < 0.9 * ancho_col;
            let barra = rayas.iter().any(|(_, ry)| ry.x0 >= r.caja.x - 2.0 && ry.x1 <= r.caja.derecha() + 2.0 && ry.y > r.base - 2.2 * tam && ry.y < r.base + 1.2 * tam);
            // (Un trozo sin letras —«2 ) (»— es de fórmula si va junto a una.)
            if !sangrado || !corto || pal > 4 || m == 0 && !barra && !numero && texto.chars().any(char::is_alphabetic) {
                return 0;
            }
            // (Dos rótulos sueltos junto a unas rayas son una figura, no una fórmula.)
            let poco = texto.chars().filter(|c| !c.is_whitespace()).count() < 3;
            if tam_fuerte && !poco && (numero || barra && (pal <= 2 || texto.contains('=')) || texto.contains('=') && m >= 2 || m >= 4 && pal <= 2) {
                fuerte = true;
            }
        }
        if fuerte { 2 } else { 1 }
    };
    // Una tabla sin líneas hecha de trozos de fórmula (la fórmula y su número en columnas)
    // cuenta como sus párrafos.
    let tipos: Vec<u8> = col
        .iter()
        .map(|b| match b {
            Bloque::Parrafo(p) => tipo(p),
            Bloque::Tabla(t) if !t.con_lineas => {
                let ts: Vec<u8> = t.celdas.iter().flat_map(|c| &c.parrafos).map(&tipo).collect();
                if std::env::var_os("UCX_DEPURAR_FORMULAS").is_some() {
                    for (p, x) in t.celdas.iter().flat_map(|c| &c.parrafos).zip(&ts) {
                        eprintln!("celda {x} «{}» {} renglones", p.texto(), p.renglones.len());
                    }
                }
                if !ts.is_empty() && ts.iter().all(|x| *x > 0) && ts.contains(&2) { 2 } else { 0 }
            }
            _ => 0,
        })
        .collect();
    // Grupos de párrafos seguidos y cercanos con al menos uno fuerte.
    let mut grupos: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < col.len() {
        if tipos[i] == 0 {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < col.len() && tipos[j] > 0 {
            let (a, b) = (col[j - 1].caja(), col[j].caja());
            let tam = if let Bloque::Parrafo(p) = &col[j] { p.renglones.iter().map(tam_r).fold(0.0, f32::max) } else { 10.0 };
            if b.y - a.abajo() > 1.2 * tam {
                break;
            }
            j += 1;
        }
        if tipos[i..j].contains(&2) {
            grupos.push((i, j));
        }
        i = j;
    }
    for &(i, j) in grupos.iter().rev() {
        let ps: Vec<&Parrafo> = col[i..j]
            .iter()
            .flat_map(|b| match b {
                Bloque::Parrafo(p) => vec![p],
                Bloque::Tabla(t) => t.celdas.iter().flat_map(|c| &c.parrafos).collect(),
                _ => Vec::new(),
            })
            .collect();
        let ecuaciones = ecuaciones_de(&ps, c, rayas, usadas);
        if ecuaciones.is_empty() {
            continue;
        }
        col.splice(i..j, ecuaciones.into_iter().map(Bloque::Formula));
    }
}

/// Las ecuaciones de un grupo de párrafos: una por cada renglón principal.
fn ecuaciones_de(ps: &[&Parrafo], c: (f32, f32), rayas: &[(usize, Raya)], usadas: &mut Vec<usize>) -> Vec<Ecuacion> {
    let mut atomos: Vec<Atomo> = Vec::new();
    let mut elementos: Vec<Elemento> = Vec::new();
    let mut numeros: Vec<(f32, Tramo)> = Vec::new();
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    // Los números de ecuación: «(n)» a la derecha de todo lo demás, con un hueco.
    let todos: Vec<&Tramo> = ps.iter().flat_map(|p| p.renglones.iter().flat_map(|r| &r.tramos)).collect();
    let es_numero_de_ec = |t: &Tramo| {
        es_numero(&t.texto) && todos.iter().filter(|o| !std::ptr::eq(**o, t) && !es_numero(&o.texto)).all(|o| t.x - (o.x + o.ancho) > 1.5 * t.letra.tam)
    };
    for p in ps {
        for r in &p.renglones {
            for t in &r.tramos {
                let base = r.base - t.sube;
                elementos.push(Elemento::Texto(texto_de(t, base)));
                if es_numero_de_ec(t) {
                    numeros.push((base, t.clone()));
                    continue;
                }
                let a = atomos_de(t, base);
                for x in &a {
                    x0 = x0.min(x.x0);
                    x1 = x1.max(x.x1);
                    y0 = y0.min(x.arriba);
                    y1 = y1.max(x.abajo);
                }
                atomos.extend(a);
            }
        }
    }
    if atomos.is_empty() {
        return Vec::new();
    }
    let tmax = atomos.iter().map(|a| a.tam).fold(0.0f32, f32::max);
    let mis_rayas = rayas_en(rayas, x0, x1, y0 - 0.5 * tmax, y1 + 0.5 * tmax);
    let mut mias = Vec::new();
    if std::env::var_os("UCX_DEPURAR_FORMULAS").is_some() {
        for a in &atomos {
            eprintln!("átomo {:?} x {:.1}..{:.1} base {:.1} tam {:.1}", a.f, a.x0, a.x1, a.base, a.tam);
        }
        eprintln!("rayas {mis_rayas:?}");
    }
    let compuestos = componer(atomos, &mis_rayas, &mut mias);
    for (_, r) in mis_rayas.iter().filter(|(i, _)| mias.contains(i)) {
        elementos.push(Elemento::Linea { desde: (r.x0, r.y), hasta: (r.x1, r.y), trazo: Trazo::solido(Color::NEGRO, r.grosor) });
    }
    // Los renglones principales: las bases de las piezas de letra mayor que quedan.
    let mut bases: Vec<f32> = compuestos.iter().filter(|a| a.tam >= 0.85 * tmax && !a.es_operador_grande() && !a.compuesto).map(|a| a.base).collect();
    bases.sort_by(f32::total_cmp);
    let mut lineas: Vec<f32> = Vec::new();
    for b in bases {
        match lineas.last_mut() {
            Some(u) if b - *u < 0.6 * tmax => {}
            _ => lineas.push(b),
        }
    }
    if lineas.is_empty() {
        lineas.push(base_principal(&compuestos));
    }
    let mut por_linea: Vec<Vec<Atomo>> = vec![Vec::new(); lineas.len()];
    for a in compuestos {
        let k = (0..lineas.len()).min_by(|&i, &j| (lineas[i] - a.base).abs().total_cmp(&(lineas[j] - a.base).abs())).unwrap_or(0);
        por_linea[k].push(a);
    }
    // Un renglón sin letras ni números (unos paréntesis grandes sueltos) va con el más cercano.
    let con_algo = |v: &Vec<Atomo>| v.iter().any(|a| !matches!(&a.f, Formula::Texto { s, .. } if !s.chars().any(char::is_alphanumeric)));
    while lineas.len() > 1 {
        let Some(k) = (0..lineas.len()).find(|&k| !con_algo(&por_linea[k])) else { break };
        let v = por_linea.remove(k);
        let b = lineas.remove(k);
        let j = (0..lineas.len()).min_by(|&x, &y| (lineas[x] - b).abs().total_cmp(&(lineas[y] - b).abs())).unwrap_or(0);
        por_linea[j].extend(v);
    }
    usadas.extend(mias);
    let centro_col = (c.0 + c.1) / 2.0;
    let mut out = Vec::new();
    for (k, atomos) in por_linea.into_iter().enumerate() {
        if atomos.is_empty() {
            continue;
        }
        let ax0 = atomos.iter().map(|a| a.x0).fold(f32::MAX, f32::min);
        let ax1 = atomos.iter().map(|a| a.x1).fold(f32::MIN, f32::max);
        let ay0 = atomos.iter().map(|a| a.arriba).fold(f32::MAX, f32::min);
        let ay1 = atomos.iter().map(|a| a.abajo).fold(f32::MIN, f32::max);
        let tam = atomos.iter().filter(|a| !a.es_operador_grande()).map(|a| a.tam).fold(0.0f32, f32::max).max(1.0);
        let letra = ps
            .iter()
            .flat_map(|p| p.renglones.iter().flat_map(|r| r.tramos.iter()))
            .find(|t| (t.letra.tam - tam).abs() < 0.3 && !t.letra.cursiva)
            .or_else(|| ps[0].renglones[0].tramos.first())
            .map(|t| t.letra.clone())
            .unwrap_or_else(|| Letra::nueva("Times New Roman", tam));
        // El número va con el renglón principal más cercano.
        let cercano = |b: f32| (0..lineas.len()).min_by(|&i, &j| (lineas[i] - b).abs().total_cmp(&(lineas[j] - b).abs())).unwrap_or(0);
        let numero_t = numeros.iter().find(|(b, _)| cercano(*b) == k).map(|x| &x.1);
        let numero = numero_t.map(|t| t.texto.trim().to_string());
        let derecha_numero = numero_t.map(|t| t.x + t.ancho).unwrap_or(c.1);
        let formula = fila(atomos);
        let centrada = ((ax0 + ax1) / 2.0 - centro_col).abs() < 0.04 * (c.1 - c.0) + 3.0;
        out.push(Ecuacion {
            caja: Rect::nuevo(ax0, ay0, ax1 - ax0, ay1 - ay0),
            formula: Arc::new(formula),
            numero,
            derecha_numero,
            centrada,
            tam,
            base: lineas[k],
            letra,
            // Lo pintado va con la primera (las salidas fijas lo dibujan tal cual).
            elementos: if k == 0 { elementos.clone() } else { Vec::new() },
        });
    }
    out
}

fn texto_de(t: &Tramo, base: f32) -> Texto {
    Texto {
        x: t.x,
        y: base,
        letra: t.letra.clone(),
        color: t.color,
        texto: t.texto.clone(),
        subrayado: None,
        tachado: false,
        espaciado: 0.0,
        extra_espacio: 0.0,
        ancho: t.ancho,
        campo: None,
        enlace: None,
    }
}

/// ¿Puede un tramo ser parte de una fórmula en línea?
fn tramo_matematico(t: &Tramo) -> bool {
    let s = t.texto.trim();
    // (En negrita solo una letra suelta: un vector, `\mathbf{z}`.)
    if s.is_empty() || t.letra.negrita && s.chars().filter(|c| c.is_alphanumeric()).count() > 1 {
        return false;
    }
    // Con palabras de texto corrido no lo es (salvo las de las funciones: max, softmax, log…);
    // en cursiva, con dos palabras (un enunciado en cursiva, no variables).
    let funcion = |w: &str| matches!(w, "max" | "min" | "softmax" | "log" | "exp" | "sin" | "cos" | "tan" | "lim" | "sup" | "inf" | "det" | "arg" | "argmax" | "argmin" | "tanh" | "sgn" | "Pr" | "diag" | "var" | "Var" | "Cov" | "ReLU");
    let palabras = s.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() >= 3 && !funcion(w)).count();
    let prosa = if t.letra.cursiva { palabras >= 2 } else { palabras >= 1 };
    if prosa {
        return false;
    }
    if s.chars().any(simbolo_matematico) || &*t.letra.familia == "Symbol" {
        return true;
    }
    // Cursiva corta: variables («d», «QK», «Q, K, V»), no una palabra enfatizada; o una letra
    // en negrita.
    t.letra.negrita && s.chars().count() == 1 && s.chars().all(char::is_alphabetic)
        || t.letra.cursiva && s.split(|c: char| !c.is_alphanumeric()).all(|w| w.chars().count() <= 3)
}

/// Une de un tramo de texto: signos y números cortos que van entre dos tramos matemáticos.
fn tramo_union(t: &Tramo) -> bool {
    let s = t.texto.trim();
    !s.is_empty() && s.chars().count() <= 4 && s.chars().all(|c| "=+-−×·,.()[]/:;|0123456789".contains(c))
}

/// Parte un tramo de texto que empieza con lo que acaba una fórmula («= 64. Due to…») en la
/// parte de la fórmula y la de texto (con su x en proporción a los caracteres).
fn partir_cola(r: &mut Renglon) {
    let mut i = 1;
    while i < r.tramos.len() {
        let t = &r.tramos[i];
        let previo_mate = tramo_matematico(&r.tramos[i - 1]) || r.tramos[i - 1].sube.abs() > 0.5;
        // («= 2048.» también: el punto es de la frase.)
        let con_punto = tramo_matematico(t) && t.texto.trim_end().ends_with(['.', ',', ';']);
        if !previo_mate || t.letra.cursiva || t.sube.abs() > 0.5 || t.formula.is_some() || tramo_matematico(t) && !con_punto {
            i += 1;
            continue;
        }
        let cs: Vec<char> = t.texto.trim_end().chars().collect();
        let mut k = cs.iter().position(|c| !"=+−-×·<>≤≥≠0123456789 ,.()/".contains(*c)).unwrap_or(cs.len());
        while k > 0 && " ,.;".contains(cs[k - 1]) {
            k -= 1;
        }
        let cabeza: String = cs[..k].iter().collect();
        let sigue_numero = r.tramos[i - 1].texto.trim_end().ends_with(|c: char| c.is_ascii_digit() || c == '.') && cabeza.chars().next().is_some_and(|c| c.is_ascii_digit());
        let cierra = cabeza.trim_start().starts_with([')', ']']);
        if k == 0 || k == cs.len() && t.texto.trim_end().len() == t.texto.len() || !(cabeza.chars().any(|c| "=+−×·<>≤≥≠".contains(c)) || sigue_numero || cierra) {
            i += 1;
            continue;
        }
        let cs: Vec<char> = t.texto.chars().collect();
        let n = t.texto.trim_end().chars().count().max(1) as f32;
        let paso = t.ancho / n;
        let mut cola = t.clone();
        cola.texto = cs[k..].iter().collect();
        cola.x = t.x + paso * k as f32;
        cola.ancho = (t.ancho - paso * k as f32).max(0.0);
        let t = &mut r.tramos[i];
        t.texto = cabeza;
        t.ancho = paso * k as f32;
        r.tramos.insert(i + 1, cola);
        i += 2;
    }
}

/// Las fórmulas en línea de un párrafo.
fn en_linea(p: &mut Parrafo, rayas: &[(usize, Raya)], usadas: &mut Vec<usize>) {
    for r in &mut p.renglones {
        partir_cola(r);
        let tam = tam_r(r);
        let n = r.tramos.len();
        if n < 2 {
            continue;
        }
        // Rayas que cruzan el renglón (barras de fracción o raíz en línea).
        let mis_rayas: Vec<(usize, Raya)> = rayas
            .iter()
            .filter(|(i, ry)| !usadas.contains(i) && ry.x0 >= r.caja.x - 2.0 && ry.x1 <= r.caja.derecha() + 2.0 && ry.y > r.base - 1.6 * tam && ry.y < r.base + 0.8 * tam && ry.ancho() < 8.0 * tam)
            .copied()
            .collect();
        let bajo_raya = |t: &Tramo| mis_rayas.iter().any(|(_, ry)| t.x + t.ancho / 2.0 > ry.x0 - 0.5 && t.x + t.ancho / 2.0 < ry.x1 + 0.5);
        let mates: Vec<bool> = r.tramos.iter().map(|t| tramo_matematico(t) || t.sube.abs() > 0.5 && bajo_raya(t)).collect();
        // Rachas de tramos matemáticos (con signos sueltos entre ellos), pegados.
        let mut rachas: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < n {
            if !mates[i] {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            let mut fin = r.tramos[i].x + r.tramos[i].ancho;
            loop {
                if j >= n {
                    break;
                }
                let pegado = r.tramos[j].x - fin < 0.7 * tam;
                fin = fin.max(r.tramos[j].x + r.tramos[j].ancho);
                if !pegado {
                    break;
                }
                let t = &r.tramos[j];
                // Un índice va con lo suyo.
                let indice = t.sube.abs() > 0.5 && t.letra.tam < 0.9 * tam;
                if mates[j] || indice && (mates[j - 1] || t.letra.cursiva) {
                    j += 1;
                } else if tramo_union(t) && j + 1 < n && (mates[j + 1] || r.tramos[j + 1].sube.abs() > 0.5) {
                    j += 1;
                } else if t.texto.trim().chars().all(|c| c == ')' || c == ']') && !t.texto.trim().is_empty() && {
                    let dentro: String = r.tramos[i..j].iter().map(|x| x.texto.as_str()).collect();
                    dentro.matches(['(', '[']).count() > dentro.matches([')', ']']).count()
                } {
                    // El paréntesis que cierra uno abierto en la fórmula.
                    j += 1;
                } else if t.texto.trim().chars().all(|c| c.is_ascii_digit()) && !t.texto.trim().is_empty() && r.tramos[j - 1].texto.trim_end().ends_with(|c: char| c.is_ascii_digit() || c == '.') {
                    // La cola de un número partido en dos tramos («= 0» «.» «1»).
                    j += 1;
                } else {
                    break;
                }
            }
            rachas.push((i, j));
            i = j;
        }
        if std::env::var_os("UCX_DEPURAR_FORMULAS").is_some() {
            eprintln!("renglón {:.1}: {:?} rachas {rachas:?}", r.base, r.tramos.iter().zip(&mates).map(|(t, m)| format!("{}{}", t.texto, if *m { "✓" } else { "" })).collect::<Vec<_>>());
        }
        // Solo las que tienen estructura (índices, barras, raíz, operador grande).
        let mut nuevos: Vec<(usize, usize, Tramo)> = Vec::new();
        for (mut i, j) in rachas {
            // Un índice cuya base es la palabra de texto de antes («Pr(Class_i|Object)») se queda
            // con ella, como texto bajado: en la fórmula perdería su sitio.
            while i + 1 < j && i > 0 && r.tramos[i].sube.abs() > 0.5 && !bajo_raya(&r.tramos[i]) && r.tramos[i].x - (r.tramos[i - 1].x + r.tramos[i - 1].ancho) < 0.15 * tam {
                i += 1;
            }
            let ts = &r.tramos[i..j];
            // Un índice con su base en la racha.
            let con_indice = ts.iter().any(|t| t.sube.abs() > 0.5) && ts.iter().any(|t| t.sube.abs() <= 0.5);
            let con_raya = ts.iter().any(bajo_raya);
            let con_signo = ts.iter().any(|t| t.texto.chars().any(|c| c == '√' || operador_grande(c)));
            // Las llamadas de nota (∗ † ‡ ¹) no son fórmulas.
            let solo_nota = ts.iter().all(|t| {
                let s = t.texto.trim();
                s.chars().all(|c| "∗†‡§¶*,".contains(c)) || t.sube.abs() > 0.5 && !t.letra.cursiva && s.chars().all(|c| c.is_ascii_digit() || c == ',')
            });
            if !(con_indice || con_raya || con_signo) || solo_nota {
                continue;
            }
            let x0 = ts.iter().map(|t| t.x).fold(f32::MAX, f32::min);
            let x1 = ts.iter().map(|t| t.x + t.ancho).fold(f32::MIN, f32::max);
            let mut atomos = Vec::new();
            for t in ts {
                atomos.extend(atomos_de(t, r.base - t.sube));
            }
            let suyas: Vec<(usize, Raya)> = mis_rayas.iter().filter(|(_, ry)| ry.x0 >= x0 - 1.5 && ry.x1 <= x1 + 1.5).copied().collect();
            let mut mias = Vec::new();
            let formula = construir(atomos, &suyas, &mut mias);
            // Una raya cerca que no era de la fórmula (la de las notas al pie) no la hace fórmula.
            if !(con_indice || con_signo || !mias.is_empty()) {
                continue;
            }
            usadas.extend(mias);
            let principal = ts.iter().filter(|t| t.sube.abs() <= 0.5).max_by(|a, b| a.letra.tam.total_cmp(&b.letra.tam)).unwrap_or(&ts[0]);
            let mut texto = formula.texto().replace(' ', "");
            if ts[0].texto.starts_with(' ') {
                texto.insert(0, ' ');
            }
            if ts[ts.len() - 1].texto.ends_with(' ') {
                texto.push(' ');
            }
            let mut letra = principal.letra.clone();
            letra.tam = tam.max(letra.tam).min(ts.iter().map(|t| t.letra.tam).fold(0.0, f32::max));
            nuevos.push((
                i,
                j,
                Tramo {
                    texto,
                    letra,
                    color: principal.color,
                    x: x0,
                    ancho: x1 - x0,
                    subrayado: false,
                    tachado: false,
                    sube: 0.0,
                    enlace: ts[0].enlace.clone(),
                    resaltado: None,
                    formula: Some(Arc::new(formula)),
                },
            ));
        }
        for (i, j, t) in nuevos.into_iter().rev() {
            r.tramos.splice(i..j, [t]);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn tramo(s: &str, x: f32, ancho: f32, tam: f32, cursiva: bool, sube: f32) -> Tramo {
        Tramo {
            texto: s.into(),
            letra: Letra { familia: Arc::from("Times New Roman"), tam, negrita: false, cursiva },
            color: Color::NEGRO,
            x,
            ancho,
            subrayado: false,
            tachado: false,
            sube,
            enlace: None,
            resaltado: None,
            formula: None,
        }
    }

    fn parrafo_de(r: Renglon) -> Parrafo {
        Parrafo {
            caja: r.caja,
            renglones: vec![r],
            alineacion: ucx_modelo::Alineacion::Izquierda,
            sangria: 0.0,
            sangria_primera: 0.0,
            sangria_derecha: 0.0,
            antes: 0.0,
            interlineado: 11.0,
            titulo: None,
            lista: None,
            tabulaciones: Vec::new(),
            fondo: None,
        }
    }

    fn at(t: &Tramo, base: f32) -> Vec<Atomo> {
        atomos_de(t, base)
    }

    #[test]
    fn indices_abajo_y_arriba() {
        // W^Q_i ∈ ℝ^{d_model}
        let mut a = Vec::new();
        a.extend(at(&tramo("W", 285.9, 9.4, 10.0, true, 0.0), 213.3));
        a.extend(at(&tramo("Q", 296.7, 6.3, 7.0, true, 0.0), 208.5));
        a.extend(at(&tramo("i", 295.3, 2.8, 7.0, true, 0.0), 216.1));
        a.extend(at(&tramo("∈", 306.2, 6.6, 10.0, true, 0.0), 213.3));
        let mut r = tramo("R", 315.6, 7.2, 10.0, false, 0.0);
        r.letra.familia = Arc::from("Symbol");
        a.extend(at(&r, 213.3));
        a.extend(at(&tramo("d", 322.8, 4.1, 7.0, true, 0.0), 209.7));
        a.extend(at(&tramo("model", 327.0, 12.5, 5.0, false, 0.0), 210.7));
        let f = construir(a, &[], &mut Vec::new());
        assert_eq!(f.texto(), "W_i^Q∈ℝ^d_model");
        assert_eq!(f.latex(), "{W}_{i}^{Q}\\in {\\mathbb{R}}^{{d}_{\\mathrm{model}}}");
    }

    #[test]
    fn fraccion_con_raiz_y_parentesis() {
        // softmax( QK^T / √d_k ) V, con las rayas como en el artículo de arXiv.
        let mut a = Vec::new();
        a.extend(at(&tramo("softmax(", 310.0, 45.6, 10.0, false, 0.0), 480.8));
        a.extend(at(&tramo("QK", 355.6, 16.3, 10.0, true, 0.0), 474.0));
        a.extend(at(&tramo("T", 372.7, 4.7, 7.0, true, 0.0), 470.4));
        a.extend(at(&tramo("√", 358.1, 8.3, 10.0, true, 0.0), 480.5));
        a.extend(at(&tramo("d", 366.4, 5.2, 10.0, true, 0.0), 488.2));
        a.extend(at(&tramo("k", 371.6, 4.2, 7.0, true, 0.0), 489.7));
        a.extend(at(&tramo(")", 380.1, 3.9, 10.0, false, 0.0), 480.8));
        a.extend(at(&tramo("V", 384.0, 5.8, 10.0, true, 0.0), 480.8));
        let rayas = [(0, Raya { x0: 355.6, x1: 378.9, y: 478.3, grosor: 0.4 }), (1, Raya { x0: 366.4, x1: 376.5, y: 480.3, grosor: 0.4 })];
        let mut usadas = Vec::new();
        let f = construir(a, &rayas, &mut usadas);
        usadas.sort();
        assert_eq!(usadas, vec![0, 1]);
        assert_eq!(f.texto(), "softmax((QK^T)/√d_k)V");
        let Formula::Fila(v) = &f else { panic!("{f:?}") };
        assert!(matches!(&v[1], Formula::Delimitado { contenido, .. } if matches!(**contenido, Formula::Fraccion { .. })), "{f:?}");
        assert_eq!(f.latex(), "\\mathrm{softmax}\\left( \\frac{Q{K}^{T}}{\\sqrt{{d}_{k}}}\\right) V");
    }

    #[test]
    fn suma_con_limites_a_la_derecha() {
        // q·k = ∑_{i=1}^{d_k} q_i k_i (en una nota al pie).
        let mut a = Vec::new();
        a.extend(at(&tramo("=", 349.1, 7.2, 9.0, false, 0.0), 720.0));
        a.extend(at(&tramo("∑", 358.9, 9.7, 9.0, false, 0.0), 713.3));
        a.extend(at(&tramo("d", 368.6, 3.8, 6.0, true, 0.0), 715.7));
        a.extend(at(&tramo("k", 372.4, 3.8, 5.0, true, 0.0), 717.1));
        a.extend(at(&tramo("i", 368.6, 2.7, 6.0, true, 0.0), 722.7));
        a.extend(at(&tramo("=1", 371.2, 9.2, 6.0, false, 0.0), 722.7));
        a.extend(at(&tramo("q", 382.5, 4.1, 9.0, true, 0.0), 720.0));
        a.extend(at(&tramo("i", 386.6, 2.7, 6.0, true, 0.0), 721.0));
        a.extend(at(&tramo("k", 389.8, 4.8, 9.0, true, 0.0), 720.0));
        a.extend(at(&tramo("i", 394.6, 2.7, 6.0, true, 0.0), 721.0));
        let f = construir(a, &[], &mut Vec::new());
        assert_eq!(f.texto(), "=∑_(i=1)^d_k▒(q_ik_i)");
        assert_eq!(f.latex(), "=\\sum_{i=1}^{{d}_{k}} {q}_{i}{k}_{i}");
    }

    #[test]
    fn una_formula_en_linea_y_una_llamada_de_nota() {
        let r = Renglon {
            base: 100.0,
            caja: Rect::nuevo(100.0, 92.0, 300.0, 10.0),
            tramos: vec![
                tramo("dimension ", 100.0, 40.0, 10.0, false, 0.0),
                tramo("d", 140.5, 5.2, 10.0, true, 0.0),
                tramo("k", 145.7, 4.2, 7.0, true, -1.5),
                tramo(" and gradients", 151.0, 60.0, 10.0, false, 0.0),
                tramo("4", 211.2, 3.5, 7.0, false, 3.6),
                tramo(" end", 215.0, 20.0, 10.0, false, 0.0),
            ],
        };
        let mut p = parrafo_de(r);
        en_linea(&mut p, &[], &mut Vec::new());
        let ts = &p.renglones[0].tramos;
        assert_eq!(ts.len(), 5, "{ts:#?}");
        assert_eq!(ts[1].formula.as_ref().unwrap().texto(), "d_k");
        assert!(ts[3].formula.is_none() && ts[3].texto == "4");
    }

    #[test]
    fn un_indice_de_una_palabra_se_queda_con_ella() {
        // «Pr(Class_i|Object)»: la i, un tramo bajado tras la palabra; la barra, texto.
        let ts = vec![tramo("Pr(Class", 10.0, 40.0, 10.0, false, 0.0), tramo("i", 50.2, 2.8, 7.0, true, -1.5), tramo("|", 53.5, 2.8, 10.0, true, 0.0), tramo("Object)", 56.5, 32.0, 10.0, false, 0.0)];
        let mut p = parrafo_de(Renglon { base: 100.0, caja: Rect::nuevo(10.0, 90.0, 78.5, 12.0), tramos: ts });
        en_linea(&mut p, &[], &mut Vec::new());
        let r = &p.renglones[0];
        assert!(r.tramos.iter().all(|t| t.formula.is_none()));
        assert_eq!(r.texto(), "Pr(Class".to_string() + "i|Object)");
        assert!(r.tramos[1].sube < -0.5);
    }

    #[test]
    fn numeros_de_ecuacion() {
        assert!(es_numero("(1)") && es_numero("(2.3)") && es_numero("(4a)"));
        assert!(!es_numero("(a)") && !es_numero("1") && !es_numero("(x+1)"));
    }
}

