//! **Los textos del plano** (TEXT, ATTRIB, MTEXT): su letra, lo que miden y dónde va cada
//! renglón (la colocación de PixPin, `texto.rs`: alineaciones, volteo, MTEXT con sus `\f`, `\C`,
//! `\H`, `\W` y cortado por palabras dentro de su caja).
//!
//! * Un estilo con fuente **SHX** (romans, simplex, txt, isocp…) se escribe con trazos, como lo
//!   imprime AutoCAD: con la SHX del equipo si está (`UCX_SHX`, las carpetas de AutoCAD) y si no
//!   con la de Hershey de PixPin que más se le parece.
//! * Un estilo **TrueType** queda como texto de verdad (se busca y se copia en el PDF) con su
//!   familia; `ucx-fuentes` pone la que mide igual si no está (Liberation por Arial…).
//!
//! La altura de un texto de AutoCAD es la de sus **mayúsculas**: aquí se mide todo en «unidades
//! de mayúscula» (una mayúscula = 1).

use std::collections::HashMap;
use std::sync::Arc;

use crate::escena::{ColorCad, Forma, TextoCad};
use crate::geom::{Afin, Camino};
use crate::shx::Shx;

/// La letra con que se escribe un estilo.
#[derive(Clone)]
pub enum FuenteCad {
    Shx(Arc<Shx>),
    Ttf {
        familia: Arc<str>,
        negrita: bool,
        cursiva: bool,
        mayuscula: f64,
    },
}

/// Lo que mide una mayúscula de Arial / Liberation Sans, en em.
pub const MAYUSCULA_ARIAL: f64 = 0.716;

/// Las fuentes ya resueltas, por su clave (fichero SHX o familia).
pub struct Fuentes {
    cache: HashMap<String, FuenteCad>,
    reserva_shx: Option<Arc<Shx>>,
    /// Las SHX se escriben como texto (Arial Narrow) en vez de con trazos.
    pub shx_como_texto: bool,
}

/// La familia de Windows de un fichero TrueType (`arialn.ttf` → «Arial Narrow»), con negrita y
/// cursiva por el nombre del fichero.
pub fn familia_de_fichero(fichero: &str) -> (String, bool, bool) {
    let f = fichero
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(fichero)
        .to_ascii_lowercase();
    let base = f.split('.').next().unwrap_or(&f).to_string();
    let (familia, n, k): (&str, bool, bool) = match base.as_str() {
        "arial" => ("Arial", false, false),
        "arialbd" => ("Arial", true, false),
        "ariali" => ("Arial", false, true),
        "arialbi" => ("Arial", true, true),
        "arialn" | "arialni" => ("Arial Narrow", false, false),
        "arialnb" | "arialnbi" => ("Arial Narrow", true, false),
        "times" | "timesi" => ("Times New Roman", false, base == "timesi"),
        "timesbd" | "timesbi" => ("Times New Roman", true, false),
        "cour" | "couri" => ("Courier New", false, false),
        "courbd" | "courbi" => ("Courier New", true, false),
        "calibri" | "calibril" | "calibrii" => ("Calibri", false, false),
        "calibrib" | "calibriz" => ("Calibri", true, false),
        "cambria" | "cambriai" => ("Cambria", false, false),
        "cambriab" | "cambriaz" => ("Cambria", true, false),
        "swiss" | "swissl" | "helvetica" | "tahoma" | "verdana" | "segoeui" => {
            ("Arial", false, false)
        }
        "swissb" | "tahomabd" | "verdanab" | "segoeuib" => ("Arial", true, false),
        "swissc" | "swisscl" => ("Arial Narrow", false, false),
        "swisscb" => ("Arial Narrow", true, false),
        _ => return (base, false, false),
    };
    (familia.to_string(), n, k)
}

/// Lo que mide una mayúscula (en em) de la cara con que se pinta una familia.
fn mayuscula_de(familia: &str, negrita: bool, cursiva: bool) -> f64 {
    let lib = ucx_fuentes::Libreria::global();
    let e = lib.elegir(&ucx_modelo::Letra {
        familia: Arc::from(familia),
        tam: 1.0,
        negrita,
        cursiva,
    });
    if e.cara == usize::MAX {
        return MAYUSCULA_ARIAL;
    }
    let cara = lib.cara(e.cara);
    let Some(a) = cara.abierta() else {
        return MAYUSCULA_ARIAL;
    };
    let em = a.cara.units_per_em() as f64;
    a.cara
        .capital_height()
        .map(|h| h as f64 / em)
        .filter(|h| *h > 0.2)
        .or_else(|| {
            a.cara
                .glyph_index('H')
                .and_then(|g| a.cara.glyph_bounding_box(g))
                .map(|b| b.y_max as f64 / em)
                .filter(|h| *h > 0.2 && *h < 1.2)
        })
        .unwrap_or(MAYUSCULA_ARIAL)
}

impl Default for Fuentes {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Fuentes {
    pub fn nuevo() -> Self {
        Self {
            cache: HashMap::new(),
            reserva_shx: crate::shx::de_reserva("romans.shx").map(Arc::new),
            shx_como_texto: false,
        }
    }

    fn ttf(familia: &str, negrita: bool, cursiva: bool) -> FuenteCad {
        FuenteCad::Ttf {
            familia: Arc::from(familia),
            negrita,
            cursiva,
            mayuscula: mayuscula_de(familia, negrita, cursiva),
        }
    }

    /// La fuente de `clave`: «romans.shx», «arial.ttf», o «ttf:Familia|n|k» (de un `\f` de MTEXT).
    pub fn fuente(&mut self, clave: &str) -> FuenteCad {
        let c = clave.trim().to_ascii_lowercase();
        if let Some(f) = self.cache.get(&c) {
            return f.clone();
        }
        let f = if let Some(resto) = clave.trim().strip_prefix("ttf:") {
            let mut partes = resto.split('|');
            let familia = partes.next().unwrap_or("Arial").to_string();
            let n = partes.next() == Some("1");
            let k = partes.next() == Some("1");
            Self::ttf(&familia, n, k)
        } else if c.ends_with(".ttf") || c.ends_with(".otf") || c.ends_with(".ttc") {
            let (familia, n, k) = familia_de_fichero(&c);
            Self::ttf(&familia, n, k)
        } else if self.shx_como_texto {
            Self::ttf("Arial Narrow", false, false)
        } else {
            // Una SHX (o un nombre sin extensión: «txt»).
            let shx = crate::shx::buscar(&c, &carpetas_shx())
                .and_then(|r| crate::shx::abrir(&r))
                .filter(|s| !s.unifont || s.tiene('A'))
                .or_else(|| crate::shx::de_reserva(if c.is_empty() { "txt" } else { &c }))
                .or_else(|| crate::shx::de_reserva("romans.shx"));
            match shx {
                Some(s) => FuenteCad::Shx(Arc::new(s)),
                None => Self::ttf("Arial Narrow", false, false),
            }
        };
        self.cache.insert(c, f.clone());
        f
    }

    /// Lo que mide `texto` en unidades de mayúscula.
    pub fn ancho(&mut self, clave: &str, texto: &str) -> f64 {
        match self.fuente(clave) {
            FuenteCad::Shx(s) => texto
                .chars()
                .map(|ch| {
                    s.letra(ch)
                        .or_else(|| self.reserva_shx.as_ref().and_then(|r| r.letra(ch)))
                        .map(|l| l.avance as f64)
                        .unwrap_or(0.6)
                })
                .sum(),
            FuenteCad::Ttf {
                familia,
                negrita,
                cursiva,
                mayuscula,
            } => medir_ttf(&familia, negrita, cursiva, texto) / mayuscula,
        }
    }

    /// Escribe una línea en coordenadas locales (x a la derecha, base en y = 0, una mayúscula =
    /// 1) llevadas al plano con `m`.
    pub fn escribir(
        &mut self,
        clave: &str,
        texto: &str,
        m: &Afin,
        color: ColorCad,
        salida: &mut Vec<(Forma, ColorCad)>,
    ) {
        if texto.trim().is_empty() {
            return;
        }
        match self.fuente(clave) {
            FuenteCad::Shx(s) => {
                let mut c = Camino::nuevo();
                let mut x = 0.0f64;
                for ch in texto.chars() {
                    let l = s
                        .letra(ch)
                        .or_else(|| self.reserva_shx.as_ref().and_then(|r| r.letra(ch)));
                    let Some(l) = l else {
                        x += 0.6;
                        continue;
                    };
                    for t in &l.trazos {
                        let pts: Vec<[f64; 2]> = t
                            .iter()
                            .map(|p| m.punto(x + p[0] as f64, p[1] as f64, 0.0))
                            .collect();
                        if pts.len() >= 2 {
                            c.mover(pts[0]);
                            for q in &pts[1..] {
                                c.linea(*q);
                            }
                        }
                    }
                    x += l.avance as f64;
                }
                if !c.vacio() {
                    salida.push((Forma::Letras(c), color));
                }
            }
            FuenteCad::Ttf {
                familia,
                negrita,
                cursiva,
                mayuscula,
            } => {
                // De em (y arriba) al plano: una mayúscula = 1 en local → em = 1/mayúscula.
                let k = 1.0 / mayuscula;
                let local = Afin::escala(k, k, 1.0);
                let mm = m.por(&local);
                let ancho = medir_ttf(&familia, negrita, cursiva, texto);
                salida.push((
                    Forma::Texto(TextoCad {
                        texto: texto.to_string(),
                        m: mm.plano(0.0),
                        familia,
                        negrita,
                        cursiva,
                        ancho,
                    }),
                    color,
                ));
            }
        }
    }

    /// Un TEXT o un ATTRIB: una línea con su alineación (`h`: 0 izquierda, 1 centro, 2 derecha,
    /// 3 alineado, 4 medio, 5 ajustado; `v`: 0 base, 1 abajo, 2 medio, 3 arriba). `t` lleva del
    /// sistema del texto (OCS, con el volteo) al plano.
    #[allow(clippy::too_many_arguments)]
    pub fn simple(
        &mut self,
        texto: &str,
        ins: [f64; 3],
        alineado: Option<[f64; 3]>,
        alto: f64,
        giro: f64,
        ancho: f64,
        oblicuo: f64,
        h: u8,
        v: u8,
        clave: &str,
        color: ColorCad,
        t: &Afin,
        salida: &mut Vec<(Forma, ColorCad)>,
    ) {
        let texto = texto.trim_end();
        if texto.is_empty() || !(alto > 0.0) || !alto.is_finite() {
            return;
        }
        let ancho = if ancho > 0.0 && ancho.is_finite() {
            ancho
        } else {
            1.0
        };
        let mut escala_y = alto;
        let mut escala_x = escala_y * ancho;
        let largo_u = self.ancho(clave, texto);
        let mut giro = giro;
        let ancla = match alineado {
            Some(a) if h != 0 || v != 0 => a,
            _ => ins,
        };
        let (mut dx, mut dy) = (0.0, 0.0);
        if (h == 3 || h == 5)
            && let Some(a) = alineado
        {
            let (vx, vy) = (a[0] - ins[0], a[1] - ins[1]);
            let largo = (vx * vx + vy * vy).sqrt();
            if largo > 1e-12 && largo_u > 0.0 {
                giro = vy.atan2(vx);
                escala_x = largo / largo_u;
                if h == 3 {
                    escala_y = escala_x / ancho;
                }
            }
            let m = t
                .por(&Afin::traslacion(ins[0], ins[1], ins[2]))
                .por(&Afin::giro_z(giro))
                .por(&Afin::escala(escala_x, escala_y, 1.0))
                .por(&oblicua(oblicuo));
            self.escribir(clave, texto, &m, color, salida);
            return;
        }
        let largo = largo_u * escala_x;
        match h {
            1 | 4 => dx = -largo / 2.0,
            2 => dx = -largo,
            _ => {}
        }
        match (h, v) {
            (4, _) | (_, 2) => dy = -alto / 2.0,
            (_, 1) => dy = alto * 0.3,
            (_, 3) => dy = -alto,
            _ => {}
        }
        let m = t
            .por(&Afin::traslacion(ancla[0], ancla[1], ancla[2]))
            .por(&Afin::giro_z(giro))
            .por(&Afin::traslacion(dx, dy, 0.0))
            .por(&Afin::escala(escala_x, escala_y, 1.0))
            .por(&oblicua(oblicuo));
        self.escribir(clave, texto, &m, color, salida);
    }

    /// Un MTEXT: sus párrafos con el formato de cada trozo, con su punto de enganche (1
    /// arriba-izquierda … 9 abajo-derecha) y, si tiene ancho de caja, cortados por palabras.
    #[allow(clippy::too_many_arguments)]
    pub fn multilinea(
        &mut self,
        parrafos: &[Vec<Trozo>],
        ins: [f64; 3],
        alto: f64,
        giro: f64,
        enganche: u8,
        caja: f64,
        interlineado: f64,
        clave: &str,
        color: ColorCad,
        t: &Afin,
        salida: &mut Vec<(Forma, ColorCad)>,
    ) {
        if !(alto > 0.0) || !alto.is_finite() {
            return;
        }
        struct Pieza {
            texto: String,
            fuente: String,
            color: ColorCad,
            alto: f64,
            escala_x: f64,
            ancho: f64,
            ancho_sin_espacio: f64,
        }
        let alto_de = |tr: &Trozo| match tr.alto {
            Some((true, f)) if f > 0.0 => alto * f,
            Some((false, a)) if a > 0.0 => a,
            _ => alto,
        };
        let mut renglones: Vec<Vec<Pieza>> = Vec::new();
        for p in parrafos {
            let mut estrechar = 1.0;
            if caja > 0.0 && caja.is_finite() {
                let mut total = 0.0;
                for tr in p {
                    let fuente = tr.fuente.clone().unwrap_or_else(|| clave.to_string());
                    total += self.ancho(&fuente, tr.texto.trim_end())
                        * alto_de(tr)
                        * tr.ancho.filter(|w| *w > 0.0).unwrap_or(1.0);
                }
                if total > caja && total <= caja * 1.08 {
                    estrechar = caja / total;
                }
            }
            let mut renglon: Vec<Pieza> = Vec::new();
            let mut ancho_renglon = 0.0;
            for tr in p {
                let fuente = tr.fuente.clone().unwrap_or_else(|| clave.to_string());
                let alto_t = alto_de(tr);
                let wf = tr.ancho.filter(|w| *w > 0.0).unwrap_or(1.0) * estrechar;
                for palabra in tr.texto.split_inclusive(' ') {
                    let ancho = self.ancho(&fuente, palabra) * alto_t * wf;
                    let ancho_sin = self.ancho(&fuente, palabra.trim_end()) * alto_t * wf;
                    if caja > 0.0
                        && caja.is_finite()
                        && !renglon.is_empty()
                        && ancho_renglon + ancho_sin > caja * 1.01
                    {
                        renglones.push(std::mem::take(&mut renglon));
                        ancho_renglon = 0.0;
                    }
                    ancho_renglon += ancho;
                    renglon.push(Pieza {
                        texto: palabra.to_string(),
                        fuente: fuente.clone(),
                        color: tr.color.unwrap_or(color),
                        alto: alto_t,
                        escala_x: alto_t * wf,
                        ancho,
                        ancho_sin_espacio: ancho_sin,
                    });
                }
            }
            renglones.push(renglon);
        }
        let paso = 5.0 / 3.0
            * if interlineado > 0.0 && interlineado.is_finite() {
                interlineado
            } else {
                1.0
            };
        let altos: Vec<f64> = renglones
            .iter()
            .map(|r| r.iter().map(|p| p.alto).fold(alto, f64::max))
            .collect();
        let total: f64 = altos.first().copied().unwrap_or(alto)
            + altos.iter().skip(1).map(|a| a * paso).sum::<f64>();
        let col = (enganche.clamp(1, 9) - 1) % 3;
        let fila = (enganche.clamp(1, 9) - 1) / 3;
        let primero = altos.first().copied().unwrap_or(alto);
        let mut y = match fila {
            0 => -primero,
            1 => total / 2.0 - primero,
            _ => total - primero,
        };
        for (i, r) in renglones.iter().enumerate() {
            if i > 0 {
                y -= altos[i] * paso;
            }
            let ancho: f64 = r.iter().map(|p| p.ancho).sum::<f64>()
                - r.last().map_or(0.0, |p| p.ancho - p.ancho_sin_espacio);
            let mut x = match col {
                0 => 0.0,
                1 => -ancho / 2.0,
                _ => -ancho,
            };
            // Las piezas seguidas con la misma letra, color y alto van juntas (un texto por
            // renglón en el PDF, no uno por palabra).
            let mut k = 0;
            while k < r.len() {
                let p = &r[k];
                let mut texto = p.texto.clone();
                let mut ancho_junto = p.ancho;
                let mut j = k + 1;
                while j < r.len()
                    && r[j].fuente == p.fuente
                    && r[j].color == p.color
                    && r[j].alto == p.alto
                    && r[j].escala_x == p.escala_x
                {
                    texto.push_str(&r[j].texto);
                    ancho_junto += r[j].ancho;
                    j += 1;
                }
                if !texto.trim().is_empty() {
                    let m = t
                        .por(&Afin::traslacion(ins[0], ins[1], ins[2]))
                        .por(&Afin::giro_z(giro))
                        .por(&Afin::traslacion(x, y, 0.0))
                        .por(&Afin::escala(p.escala_x, p.alto, 1.0));
                    self.escribir(&p.fuente, texto.trim_end(), &m, p.color, salida);
                }
                x += ancho_junto;
                k = j;
            }
        }
    }
}

fn carpetas_shx() -> Vec<std::path::PathBuf> {
    static C: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
    C.get_or_init(crate::shx::carpetas).clone()
}

/// Lo que mide `texto` en em con la cara con que se pinta.
fn medir_ttf(familia: &str, negrita: bool, cursiva: bool, texto: &str) -> f64 {
    use ucx_fuentes::Medidor;
    let mut v = Vec::new();
    ucx_fuentes::Libreria::global().avances(
        texto,
        &ucx_modelo::Letra {
            familia: Arc::from(familia),
            tam: 1.0,
            negrita,
            cursiva,
        },
        &mut v,
    );
    v.iter().map(|a| *a as f64).sum()
}

fn oblicua(angulo: f64) -> Afin {
    let mut a = Afin::IDENTIDAD;
    if angulo.is_finite() && angulo.abs() > 1e-9 && angulo.abs() < 1.4 {
        a.m[0][1] = angulo.tan();
    }
    a
}

/// **El volteo de un TEXT** (DXF 71): 2 al revés (espejo en x), 4 cabeza abajo (espejo en y),
/// alrededor de su punto de justificación y en su giro, como AutoCAD (de PixPin).
pub fn volteo_de_texto(
    flags: i16,
    ins: [f64; 3],
    alineado: Option<[f64; 3]>,
    h: u8,
    v: u8,
    giro: f64,
) -> Afin {
    let fx = if flags & 2 != 0 { -1.0 } else { 1.0 };
    let fy = if flags & 4 != 0 { -1.0 } else { 1.0 };
    if fx > 0.0 && fy > 0.0 {
        return Afin::IDENTIDAD;
    }
    let a = match alineado {
        Some(a) if h != 0 || v != 0 => a,
        _ => ins,
    };
    Afin::traslacion(a[0], a[1], a[2])
        .por(&Afin::giro_z(giro))
        .por(&Afin::escala(fx, fy, 1.0))
        .por(&Afin::giro_z(-giro))
        .por(&Afin::traslacion(-a[0], -a[1], -a[2]))
}

/// Un trozo de un MTEXT con su formato: su letra (clave de [`Fuentes`]), su color, su alto
/// (factor o absoluto) y su ancho.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trozo {
    pub texto: String,
    pub fuente: Option<String>,
    pub color: Option<ColorCad>,
    pub alto: Option<(bool, f64)>,
    pub ancho: Option<f64>,
}

/// Los párrafos de un MTEXT con el formato de cada trozo (con el lector de MTEXT de la
/// librería, como PixPin).
pub fn parrafos_de_mtext(valor: &str) -> Vec<Vec<Trozo>> {
    use acadrust::entities::mtext_format::{MTextColor, MTextScalar};
    let doc = acadrust::entities::mtext_format::parse_mtext(valor, true);
    let mut v: Vec<Vec<Trozo>> = doc
        .paragraphs
        .iter()
        .map(|p| {
            p.spans
                .iter()
                .map(|s| {
                    let pr = &s.properties;
                    let texto = match &s.stacking {
                        Some(st) if !st.numerator.is_empty() || !st.denominator.is_empty() => {
                            format!("{}{}/{}", s.text, st.numerator, st.denominator)
                        }
                        _ => s.text.clone(),
                    };
                    let color = match (pr.color_rgb, pr.color) {
                        (Some((r, g, b)), _) => Some(ColorCad::Rgb(r, g, b)),
                        (None, Some(MTextColor::TrueColor(c))) => {
                            Some(ColorCad::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
                        }
                        (None, Some(MTextColor::Index(i))) if i > 0 && i < 256 => {
                            crate::escena::de_color(&acadrust::types::Color::Index(i as u8))
                        }
                        _ => None,
                    };
                    Trozo {
                        texto,
                        fuente: pr.font.as_ref().map(|f| {
                            let n = f.name.trim().trim_matches('"');
                            if n.to_ascii_lowercase().ends_with(".shx") {
                                n.to_string()
                            } else {
                                format!("ttf:{}|{}|{}", n, f.bold as u8, f.italic as u8)
                            }
                        }),
                        color,
                        alto: pr.height.map(|h| match h {
                            MTextScalar::Factor(f) => (true, f),
                            MTextScalar::Absolute(a) => (false, a),
                        }),
                        ancho: pr.width_factor,
                    }
                })
                .collect()
        })
        .collect();
    if v.is_empty() {
        v.push(Vec::new());
    }
    v
}

/// El texto de un TEXT con sus `%%d`, `%%c`… ya cambiados.
pub fn texto_plano(valor: &str) -> String {
    let doc = acadrust::entities::mtext_format::parse_plain_text(valor);
    doc.paragraphs
        .iter()
        .map(|p| p.spans.iter().map(|s| s.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}
