//! **Cómo es una letra por su dibujo**: con remates o de palo seco, y si es negrita.
//!
//! Un PDF trae muchas letras que no están en el equipo que abre el Word y cuyo nombre no dice
//! nada («AdvOT483a8203») o lo dice a medias («FranklinGothicLTPro-Dm», «Impact»). Lo que sí
//! trae es su dibujo: de los contornos de unas pocas letras salen
//!
//! * el **grosor del trazo** (2 · área / perímetro, que no depende de lo estrecha que sea la
//!   letra), que se compara con el de Arial o Times New Roman redonda y negrita, y
//! * los **remates**: una «I» de palo seco es un rectángulo macizo; con remates no llena su caja.
//!
//! Solo se usa para las familias que no se conocen (ver [`corregir`]): las demás mandan por su
//! nombre.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hayro_interpret::kurbo::{BezPath, ParamCurveArclen, Shape};
use ucx_fuentes::{Clase, Letra, Libreria};
use ucx_modelo::{Elemento, Pagina};

/// Lo medido de una letra (familia, negrita y cursiva según su nombre).
#[derive(Debug, Clone, Default)]
pub struct Perfil {
    vistos: HashSet<char>,
    /// Grosor (en em) de cada letra vista.
    grosor: Vec<(char, f32)>,
    /// Cuánto llenan su caja la «I» y la «l».
    i_mayuscula: Option<f32>,
    ele: Option<f32>,
    /// `/Flags` del descriptor (1: ancho fijo; 2: con remates).
    pub flags: u32,
}

pub type Clave = (Arc<str>, bool, bool);
pub type Perfiles = HashMap<Clave, Perfil>;

fn grosor(p: &BezPath) -> f32 {
    let perimetro: f64 = p.segments().map(|s| s.arclen(1.0)).sum();
    if perimetro < 1.0 { 0.0 } else { (2.0 * p.area().abs() / perimetro) as f32 }
}

fn llenado(p: &BezPath) -> f32 {
    let c = p.bounding_box();
    (p.area().abs() / c.area().max(1.0)) as f32
}

impl Perfil {
    /// Si falta por medir esta letra (solo se miden las latinas, unas cuantas).
    pub fn falta(&self, c: char) -> bool {
        c.is_ascii_alphabetic() && !self.vistos.contains(&c) && (self.vistos.len() < 24 || matches!(c, 'I' | 'l'))
    }

    /// Mide el contorno de una letra (en milésimas de em).
    pub fn medir(&mut self, c: char, contorno: &BezPath) {
        self.vistos.insert(c);
        if contorno.elements().is_empty() {
            return;
        }
        match c {
            'I' => self.i_mayuscula = Some(llenado(contorno)),
            'l' => self.ele = Some(llenado(contorno)),
            _ => {}
        }
        self.grosor.push((c, grosor(contorno) / 1000.0));
    }

    fn juntar(&mut self, o: &Perfil) {
        self.vistos.extend(&o.vistos);
        self.grosor.extend(&o.grosor);
        self.i_mayuscula = self.i_mayuscula.or(o.i_mayuscula);
        self.ele = self.ele.or(o.ele);
        self.flags |= o.flags;
    }

    /// La clase por el dibujo; `None` si no hay con qué decidir.
    fn clase(&self) -> Option<Clase> {
        if self.flags & 1 != 0 {
            return Some(Clase::Fija);
        }
        // (Verdana y Tahoma tienen remates en la «I» pero no en la «l»; Calibri y otras tienen
        // cola en la «l» pero la «I» lisa: basta con una maciza.)
        match (self.i_mayuscula, self.ele) {
            (None, None) => None,
            (a, b) if a.is_some_and(|x| x > 0.9) || b.is_some_and(|x| x > 0.9) => Some(Clase::PaloSeco),
            (Some(_), _) => Some(Clase::Remates),
            (None, Some(l)) => Some(if l < 0.62 { Clase::Remates } else { Clase::PaloSeco }),
        }
    }

    /// Si su trazo se parece más al de la negrita de `familia` que al de la redonda.
    fn negrita(&self, familia: &str) -> Option<bool> {
        let lib = Libreria::global();
        let cara = |n: bool| {
            let mut l = Letra::nueva(familia, 1.0);
            l.negrita = n;
            lib.cara(lib.elegir(&l).cara)
        };
        let (redonda, negrita) = (cara(false), cara(true));
        let (mut g, mut r, mut n, mut k) = (0.0, 0.0, 0.0, 0);
        for &(c, x) in &self.grosor {
            if let (Some(a), Some(b)) = (contorno_de(&redonda, c), contorno_de(&negrita, c)) {
                g += x;
                r += a;
                n += b;
                k += 1;
            }
        }
        if std::env::var_os("UCX_DEPURAR").is_some() {
            eprintln!("  trazo {:.4} (redonda {:.4}, negrita {:.4}, {k} letras)", g / k as f32, r / k as f32, n / k as f32);
        }
        (k >= 4).then_some(g > 0.45 * r + 0.55 * n)
    }
}

/// El grosor (en em) de una letra de una cara conocida.
fn contorno_de(cara: &ucx_fuentes::Cara, c: char) -> Option<f32> {
    struct Pluma(BezPath);
    impl ucx_fuentes::Contorno for Pluma {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to((x as f64, y as f64));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to((x as f64, y as f64));
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            self.0.quad_to((x1 as f64, y1 as f64), (x as f64, y as f64));
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            self.0.curve_to((x1 as f64, y1 as f64), (x2 as f64, y2 as f64), (x as f64, y as f64));
        }
        fn close(&mut self) {
            self.0.close_path();
        }
    }
    let a = cara.abierta()?;
    let g = a.cara.glyph_index(c)?;
    let mut p = Pluma(BezPath::new());
    a.cara.outline_glyph(g, &mut p)?;
    Some(grosor(&p.0) / a.em)
}

/// Con lo medido en todo el documento: apunta la clase de las familias que no se conocen y pone
/// en negrita el texto de las que lo son sin que su nombre lo diga.
pub fn corregir(perfiles: Vec<Perfiles>, paginas: &mut [(usize, Pagina)]) {
    let mut todos = Perfiles::new();
    for m in perfiles {
        for (k, p) in m {
            todos.entry(k).or_default().juntar(&p);
        }
    }
    let lib = Libreria::global();
    // La clase es de la familia: la dice su cara redonda si la hay (en cursiva la «I» se inclina
    // y no llena su caja aunque no tenga remates).
    let mut claves: Vec<&Clave> = todos.keys().collect();
    claves.sort_by_key(|k| (k.2, k.1, k.0.clone()));
    let mut clases: HashMap<Arc<str>, Clase> = HashMap::new();
    let mut negritas: HashSet<Clave> = HashSet::new();
    for k in claves {
        if lib.familia_disponible(&ucx_fuentes::nombre_office(&k.0)) {
            continue;
        }
        let p = &todos[k];
        if !k.2 && !clases.contains_key(&k.0) && let Some(c) = p.clase() {
            clases.insert(k.0.clone(), c);
            ucx_fuentes::anotar_clase(&k.0, c);
        }
        let similar = if ucx_fuentes::es_fija(&k.0) {
            "Courier New"
        } else if ucx_fuentes::es_serif(&k.0) {
            "Times New Roman"
        } else {
            "Arial"
        };
        if std::env::var_os("UCX_DEPURAR").is_some() {
            eprintln!("letra {k:?}: I {:?} l {:?} flags {} → {similar}", p.i_mayuscula, p.ele, p.flags);
        }
        if !k.1 && p.negrita(similar) == Some(true) {
            negritas.insert(k.clone());
        }
    }
    if negritas.is_empty() {
        return;
    }
    fn poner(els: &mut [Elemento], negritas: &HashSet<Clave>) {
        for e in els {
            match e {
                Elemento::Texto(t) => {
                    if negritas.contains(&(t.letra.familia.clone(), t.letra.negrita, t.letra.cursiva)) {
                        t.letra.negrita = true;
                    }
                }
                Elemento::Grupo { elementos, .. } | Elemento::Efecto { elementos, .. } => poner(elementos, negritas),
                _ => {}
            }
        }
    }
    for (_, p) in paginas {
        poner(&mut p.elementos, &negritas);
    }
}
