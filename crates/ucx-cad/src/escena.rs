//! **Del plano a primitivas vectoriales** ([`Escena`]): se recorre un espacio (el modelo o una
//! presentación), se despliegan los bloques (punto base, escala, giro, espejo y filas y
//! columnas de MINSERT), se resuelven las capas, los colores (por capa, por bloque, el 7 que
//! cambia con el papel), los grosores y los tipos de línea, y cada cosa queda como un camino con
//! curvas de Bézier, un relleno con agujeros o un texto, en coordenadas del plano.
//!
//! Es el recorrido de PixPin (`convertir.rs`: el OCS con su eje arbitrario, la capa «0» que
//! hereda la del bloque, los colores *ByBlock*, el punto base del INSERT y el MINSERT girado),
//! pero sin trocear: arcos, círculos, elipses y *bulges* se quedan curvas.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use acadrust::CadDocument;
use acadrust::entities::{BoundaryEdge, EntityType};
use acadrust::types::{Color, LineWeight, Matrix3, Vector3};

use crate::geom::{self, Afin, Camino};
use crate::texto::{Fuentes, Trozo};

/// Un color del plano ya resuelto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorCad {
    Rgb(u8, u8, u8),
    /// El 7 de AutoCAD: negro en papel blanco, blanco en fondo oscuro.
    Tinta,
    /// El color del papel (WIPEOUT).
    Fondo,
}

impl ColorCad {
    /// En RGB sobre un fondo claro u oscuro.
    pub fn rgb(self, oscuro: bool) -> (u8, u8, u8) {
        match self {
            ColorCad::Rgb(r, g, b) => (r, g, b),
            ColorCad::Tinta => {
                if oscuro {
                    (255, 255, 255)
                } else {
                    (0, 0, 0)
                }
            }
            ColorCad::Fondo => {
                if oscuro {
                    (33, 40, 48)
                } else {
                    (255, 255, 255)
                }
            }
        }
    }
}

/// Un color de AutoCAD (índice o RGB) resuelto; `None` si es por capa o por bloque.
pub fn de_color(c: &Color) -> Option<ColorCad> {
    match c {
        Color::Index(7) => Some(ColorCad::Tinta),
        Color::Rgb { r, g, b } => Some(ColorCad::Rgb(*r, *g, *b)),
        Color::Index(_) => c.rgb().map(|(r, g, b)| ColorCad::Rgb(r, g, b)),
        _ => None,
    }
}

// Para `proxy.rs` (copiado de PixPin, que usa colores empaquetados).
pub(crate) fn rgba(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16 | 0xff00_0000
}
pub(crate) const COLOR_7: u32 = 0x00ff_ffff;
fn de_rgba(c: u32) -> ColorCad {
    if c == COLOR_7 {
        ColorCad::Tinta
    } else {
        ColorCad::Rgb(c as u8, (c >> 8) as u8, (c >> 16) as u8)
    }
}

/// Un texto TrueType colocado: `m` lleva de em (x a la derecha, y arriba, base en y = 0) al
/// plano. `ancho` es lo que mide en em.
#[derive(Debug, Clone, PartialEq)]
pub struct TextoCad {
    pub texto: String,
    pub m: geom::Plana,
    pub familia: Arc<str>,
    pub negrita: bool,
    pub cursiva: bool,
    pub ancho: f64,
}

/// Lo que se pinta.
#[derive(Debug, Clone, PartialEq)]
pub enum Forma {
    /// Un trazo (ya con las rayas de su tipo de línea).
    Trazo(Camino),
    /// Las letras de una fuente SHX: trazos finos.
    Letras(Camino),
    /// Un relleno (par-impar: las figuras de dentro son agujeros).
    Relleno(Camino),
    Texto(TextoCad),
    Punto([f64; 2]),
}

/// Una cosa del plano con su capa, su color y su grosor.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitiva {
    /// Índice en [`crate::Dibujo::capas`].
    pub capa: u32,
    pub color: ColorCad,
    /// Grosor de línea en mm; negativo = el de por defecto.
    pub grosor: f32,
    /// Ancho de una polilínea gruesa, en unidades del plano (0 = el grosor de línea).
    pub ancho: f64,
    pub forma: Forma,
    pub caja: [f64; 4],
}

/// Lo de un espacio (el modelo o una presentación).
#[derive(Debug, Clone, Default)]
pub struct Escena {
    pub prims: Vec<Primitiva>,
    pub caja: Option<[f64; 4]>,
}

impl Escena {
    /// La caja para encuadrar: la de todo, salvo que unas pocas cosas sueltas muy lejos la
    /// agranden mucho (entonces, la de casi todo).
    pub fn caja_util(&self, visible: impl Fn(u32) -> bool) -> Option<[f64; 4]> {
        let cajas: Vec<&[f64; 4]> = self
            .prims
            .iter()
            .filter(|p| visible(p.capa))
            .map(|p| &p.caja)
            .collect();
        let total = cajas.iter().fold(None, |a, c| Some(geom::unir(a, **c)))?;
        if cajas.len() < 50 {
            return Some(total);
        }
        let mut xs: Vec<f64> = cajas.iter().map(|c| (c[0] + c[2]) / 2.0).collect();
        let mut ys: Vec<f64> = cajas.iter().map(|c| (c[1] + c[3]) / 2.0).collect();
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let q = |v: &[f64], f: f64| v[((v.len() - 1) as f64 * f) as usize];
        let (x0, x1, y0, y1) = (q(&xs, 0.005), q(&xs, 0.995), q(&ys, 0.005), q(&ys, 0.995));
        let lado = (x1 - x0).max(y1 - y0).max(1e-9);
        if (total[2] - total[0]).max(total[3] - total[1]) < 20.0 * lado {
            return Some(total);
        }
        let dentro = [
            x0 - lado * 0.6,
            y0 - lado * 0.6,
            x1 + lado * 0.6,
            y1 + lado * 0.6,
        ];
        cajas
            .iter()
            .filter(|c| geom::se_tocan(c, &dentro))
            .fold(None, |a, c| Some(geom::unir(a, **c)))
    }
}

/// Una capa del plano.
#[derive(Debug, Clone, PartialEq)]
pub struct CapaCad {
    pub nombre: String,
    pub color: ColorCad,
    /// Encendida y sin congelar.
    pub visible: bool,
    pub imprimible: bool,
}

/// Una ventana de una presentación: un trozo del modelo puesto en el papel.
#[derive(Debug, Clone, PartialEq)]
pub struct Ventana {
    /// Centro, ancho y alto en el papel.
    pub centro: [f64; 2],
    pub ancho: f64,
    pub alto: f64,
    /// El punto del modelo que cae en el centro y el alto de modelo que se ve.
    pub vista_centro: [f64; 2],
    pub vista_alto: f64,
    /// Giro de la vista (radianes).
    pub giro: f64,
    /// Capas congeladas en esta ventana (índices).
    pub congeladas: Vec<u32>,
    /// Un recorte que no es rectangular (en el papel), si lo tiene.
    pub recorte: Option<Vec<[f64; 2]>>,
}

impl Ventana {
    /// Del modelo al papel.
    pub fn a_papel(&self) -> geom::Plana {
        let k = if self.vista_alto > 0.0 {
            self.alto / self.vista_alto
        } else {
            1.0
        };
        let (s, c) = self.giro.sin_cos();
        let (a, b, cc, d) = (c * k, s * k, -s * k, c * k);
        let (vx, vy) = (self.vista_centro[0], self.vista_centro[1]);
        [
            a,
            b,
            cc,
            d,
            self.centro[0] - (a * vx + cc * vy),
            self.centro[1] - (b * vx + d * vy),
        ]
    }
}

/// Una presentación (espacio papel).
#[derive(Debug, Clone)]
pub struct Presentacion {
    pub nombre: String,
    pub orden: i16,
    /// Tamaño del papel en mm (ancho, alto), si el plano lo dice.
    pub papel: Option<[f64; 2]>,
    pub escena: Escena,
    pub ventanas: Vec<Ventana>,
}

// ------------------------------------------------------------------ recorrer

#[derive(Clone)]
struct Contexto<'a> {
    m: Afin,
    capa: Option<&'a str>,
    color: ColorCad,
    grosor: f32,
    tipo_linea: Option<&'a str>,
    profundidad: u32,
}

const PROFUNDIDAD_MAX: u32 = 32;
const MINSERT_MAX: usize = 20_000;
/// Rayas como mucho por entidad con tipo de línea: más, y se ve continua.
const RAYAS_MAX: usize = 20_000;

pub struct Convertidor<'d> {
    doc: &'d CadDocument,
    pub fuentes: Fuentes,
    pub capas: Vec<CapaCad>,
    indice_capa: HashMap<String, u32>,
    abiertos: HashSet<String>,
    copias_minsert: usize,
    salida: Vec<Primitiva>,
    /// Tolerancia de cuerda para trocear (rayas, sombreados), según lo que mide el plano.
    tol: f64,
    pub sin_dibujar: std::collections::BTreeMap<String, usize>,
    /// Para no pasarse de memoria con un plano enorme.
    pub max_primitivas: usize,
    /// Las ventanas encontradas al recorrer una presentación.
    ventanas: Vec<(u32, Ventana)>,
}

impl<'d> Convertidor<'d> {
    pub fn nuevo(doc: &'d CadDocument, fuentes: Fuentes) -> Self {
        let mut c = Self {
            doc,
            fuentes,
            capas: Vec::new(),
            indice_capa: HashMap::new(),
            abiertos: HashSet::new(),
            copias_minsert: 0,
            salida: Vec::new(),
            tol: 0.0,
            sin_dibujar: Default::default(),
            max_primitivas: 5_000_000,
            ventanas: Vec::new(),
        };
        for l in doc.layers.iter() {
            c.capa(&l.name);
        }
        c
    }

    /// El índice de una capa (la crea si el plano no la tiene en su tabla).
    fn capa(&mut self, nombre: &str) -> u32 {
        let clave = nombre.to_lowercase();
        if let Some(i) = self.indice_capa.get(&clave) {
            return *i;
        }
        let l = self.doc.layers.get(nombre);
        let color = l
            .and_then(|l| de_color(&l.color))
            .unwrap_or(ColorCad::Tinta);
        let visible = l.is_none_or(|l| l.is_visible());
        let i = self.capas.len() as u32;
        self.capas.push(CapaCad {
            nombre: nombre.to_string(),
            color,
            visible,
            imprimible: l.is_none_or(|l| l.is_plottable),
        });
        self.indice_capa.insert(clave, i);
        i
    }

    fn raiz(&self) -> Contexto<'d> {
        Contexto {
            m: Afin::IDENTIDAD,
            capa: None,
            color: ColorCad::Tinta,
            grosor: -1.0,
            tipo_linea: None,
            profundidad: 0,
        }
    }

    /// El espacio modelo.
    pub fn modelo(&mut self) -> Escena {
        let doc = self.doc;
        let (a, b) = (
            &doc.header.model_space_extents_min,
            &doc.header.model_space_extents_max,
        );
        let lado = (b.x - a.x).max(b.y - a.y);
        self.tol = if lado.is_finite() && lado > 0.0 && lado < 1e12 {
            lado * 2e-5
        } else {
            0.0
        };
        let raiz = self.raiz();
        for e in doc.model_space_entities() {
            if self.salida.len() >= self.max_primitivas {
                break;
            }
            self.entidad(e, &raiz);
        }
        self.terminar()
    }

    /// El contenido de un bloque de espacio papel (una presentación) y sus ventanas.
    pub fn papel(&mut self, bloque: &str) -> (Escena, Vec<Ventana>) {
        let doc = self.doc;
        self.ventanas.clear();
        self.tol = 0.0;
        let raiz = self.raiz();
        for e in doc.entities_in_block(bloque) {
            self.entidad(e, &raiz);
        }
        let mut v = std::mem::take(&mut self.ventanas);
        v.sort_by_key(|(id, _)| *id);
        // La ventana 1 es la del propio papel: no enseña el modelo.
        (
            self.terminar(),
            v.into_iter()
                .filter(|(id, _)| *id != 1)
                .map(|(_, v)| v)
                .collect(),
        )
    }

    fn terminar(&mut self) -> Escena {
        let prims = std::mem::take(&mut self.salida);
        let caja = prims.iter().fold(None, |a, p| Some(geom::unir(a, p.caja)));
        Escena { prims, caja }
    }

    fn no_dibujado(&mut self, que: &str) {
        *self.sin_dibujar.entry(que.to_string()).or_default() += 1;
    }

    fn capa_efectiva<'a>(comun_capa: &'a str, cx: &Contexto<'a>) -> &'a str {
        match (comun_capa, cx.capa) {
            ("0", Some(c)) => c,
            (c, _) => c,
        }
    }

    fn color_de(&self, c: &Color, capa: &str, del_bloque: ColorCad) -> ColorCad {
        match c {
            Color::ByBlock => del_bloque,
            Color::ByLayer | Color::None => self
                .doc
                .layers
                .get(capa)
                .and_then(|l| de_color(&l.color))
                .unwrap_or(ColorCad::Tinta),
            c => de_color(c).unwrap_or(ColorCad::Tinta),
        }
    }

    fn grosor_de(&self, lw: &LineWeight, capa: &str, del_bloque: f32) -> f32 {
        match lw {
            LineWeight::ByBlock => del_bloque,
            LineWeight::Default => -1.0,
            LineWeight::Value(v) if *v >= 0 => *v as f32 / 100.0,
            LineWeight::Value(_) | LineWeight::ByLayer => {
                match self.doc.layers.get(capa).map(|l| &l.line_weight) {
                    Some(LineWeight::Value(v)) if *v >= 0 => *v as f32 / 100.0,
                    _ => -1.0,
                }
            }
        }
    }

    /// El tipo de línea efectivo (`None` = continua).
    fn tipo_de<'a>(&self, nombre: &'a str, capa: &str, cx: &Contexto<'a>) -> Option<&'a str>
    where
        'd: 'a,
    {
        let doc: &'d CadDocument = self.doc;
        let n = nombre.trim();
        let n = if n.is_empty() || n.eq_ignore_ascii_case("bylayer") {
            doc.layers
                .get(capa)
                .map(|l| l.line_type.as_str())
                .unwrap_or("Continuous")
        } else if n.eq_ignore_ascii_case("byblock") {
            cx.tipo_linea.unwrap_or("Continuous")
        } else {
            n
        };
        (!n.eq_ignore_ascii_case("continuous") && !n.is_empty()).then_some(n)
    }

    /// El patrón de un tipo de línea en unidades del plano.
    fn patron(&self, tipo: Option<&str>, escala_entidad: f64, m: &Afin) -> Option<Vec<f64>> {
        let lt = self.doc.line_types.get(tipo?)?;
        if lt.elements.len() < 2 {
            return None;
        }
        let ltscale = if self.doc.header.linetype_scale > 0.0 {
            self.doc.header.linetype_scale
        } else {
            1.0
        };
        let e = if escala_entidad > 0.0 && escala_entidad.is_finite() {
            escala_entidad
        } else {
            1.0
        };
        let k = ltscale * e * m.escala_media();
        let v: Vec<f64> = lt.elements.iter().map(|x| x.length * k).collect();
        v.iter().any(|x| *x > 0.0).then_some(v)
    }

    fn entidad<'a>(&mut self, e: &'a EntityType, cx: &Contexto<'a>)
    where
        'd: 'a,
    {
        let comun = e.common();
        if comun.invisible {
            return;
        }
        let capa: &'a str = Self::capa_efectiva(comun.layer.as_str(), cx);
        let color = self.color_de(&comun.color, capa, cx.color);
        let grosor = self.grosor_de(&comun.line_weight, capa, cx.grosor);
        let tipo = self.tipo_de(comun.linetype.as_str(), capa, cx);
        let patron = self.patron(tipo, comun.linetype_scale, &cx.m);
        let ic = self.capa(capa);
        let antes = self.salida.len();
        let mut formas: Vec<(Forma, ColorCad)> = Vec::new();
        let mut ancho = 0.0;
        let m = cx.m;
        match e {
            EntityType::Line(l) => {
                formas.push((
                    Forma::Trazo(Camino::polilinea(&[m.p3(&l.start), m.p3(&l.end)])),
                    color,
                ));
            }
            EntityType::Point(p) => formas.push((Forma::Punto(m.p3(&p.location)), color)),
            EntityType::Circle(k) => {
                let t = m.por(&ocs(&k.normal));
                formas.push((
                    Forma::Trazo(
                        geom::circulo([k.center.x, k.center.y], k.radius)
                            .transformar(&t, k.center.z),
                    ),
                    color,
                ));
            }
            EntityType::Arc(a) => {
                let t = m.por(&ocs(&a.normal));
                let mut barrido = a.end_angle - a.start_angle;
                while barrido <= 0.0 {
                    barrido += std::f64::consts::TAU;
                }
                let mut c = Camino::nuevo();
                geom::arco_bezier(
                    &mut c,
                    [a.center.x, a.center.y],
                    a.radius,
                    a.start_angle,
                    barrido.min(std::f64::consts::TAU),
                    true,
                );
                formas.push((Forma::Trazo(c.transformar(&t, a.center.z)), color));
            }
            EntityType::Ellipse(el) => {
                // En WCS: el eje menor sale de la normal por el mayor. Se pinta en un sistema
                // propio (centro, eje mayor, eje menor) que la afín lleva al plano.
                let n = &el.normal;
                let a = &el.major_axis;
                let menor = Vector3::new(
                    n.y * a.z - n.z * a.y,
                    n.z * a.x - n.x * a.z,
                    n.x * a.y - n.y * a.x,
                );
                let largo_n = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt().max(1e-300);
                let r = el.minor_axis_ratio;
                let local = Afin {
                    m: [
                        [a.x, menor.x / largo_n * r, 0.0, el.center.x],
                        [a.y, menor.y / largo_n * r, 0.0, el.center.y],
                        [a.z, menor.z / largo_n * r, 1.0, el.center.z],
                    ],
                };
                let t = m.por(&local);
                let mut barrido = el.end_parameter - el.start_parameter;
                while barrido <= 1e-12 {
                    barrido += std::f64::consts::TAU;
                }
                let mut c = Camino::nuevo();
                geom::arco_bezier(
                    &mut c,
                    [0.0, 0.0],
                    1.0,
                    el.start_parameter,
                    barrido.min(std::f64::consts::TAU),
                    true,
                );
                if barrido >= std::f64::consts::TAU - 1e-9 {
                    c.cerrar();
                }
                formas.push((Forma::Trazo(c.transformar(&t, 0.0)), color));
            }
            EntityType::LwPolyline(p) => {
                let t = m.por(&ocs(&p.normal));
                let v: Vec<([f64; 2], f64)> = p
                    .vertices
                    .iter()
                    .map(|v| ([v.location.x, v.location.y], v.bulge))
                    .collect();
                let c = geom::polilinea_bulges(&v, p.is_closed).transformar(&t, p.elevation);
                let w = if p.constant_width > 0.0 {
                    p.constant_width
                } else {
                    let n = p.vertices.len().max(1) as f64;
                    p.vertices
                        .iter()
                        .map(|v| (v.start_width + v.end_width) / 2.0)
                        .sum::<f64>()
                        / n
                };
                if w > 0.0 && w.is_finite() {
                    ancho = w * t.escala_media();
                }
                formas.push((Forma::Trazo(c), color));
            }
            EntityType::Polyline2D(p) => {
                let t = m.por(&ocs(&p.normal));
                let v: Vec<([f64; 2], f64)> = p
                    .vertices
                    .iter()
                    .filter(|v| v.flags.bits() & 16 == 0)
                    .map(|v| ([v.location.x, v.location.y], v.bulge))
                    .collect();
                let c =
                    geom::polilinea_bulges(&v, p.flags.is_closed()).transformar(&t, p.elevation);
                formas.push((Forma::Trazo(c), color));
            }
            EntityType::Polyline3D(p) => {
                let mut pts: Vec<_> = p.vertices.iter().map(|v| m.p3(&v.position)).collect();
                if p.flags.closed && pts.len() > 2 {
                    pts.push(pts[0]);
                }
                formas.push((Forma::Trazo(Camino::polilinea(&pts)), color));
            }
            EntityType::Spline(s) => {
                let c = if s.control_points.len() >= 2 {
                    let cp: Vec<[f64; 3]> =
                        s.control_points.iter().map(|c| [c.x, c.y, c.z]).collect();
                    let pts: Vec<[f64; 2]> =
                        geom::spline(s.degree.max(1) as usize, &s.knots, &cp, &s.weights)
                            .iter()
                            .map(|q| m.punto(q[0], q[1], q[2]))
                            .collect();
                    Camino::polilinea(&pts)
                } else {
                    let fp: Vec<[f64; 2]> = s.fit_points.iter().map(|c| [c.x, c.y]).collect();
                    geom::por_puntos(&fp).transformar(&m, 0.0)
                };
                formas.push((Forma::Trazo(c), color));
            }
            EntityType::Solid(s) => {
                let t = m.por(&ocs(&s.normal));
                let p: Vec<[f64; 2]> = [
                    &s.first_corner,
                    &s.second_corner,
                    &s.fourth_corner,
                    &s.third_corner,
                ]
                .iter()
                .map(|v| t.p3(v))
                .collect();
                // El orden de un SOLID es 1-2-4-3.
                let mut c = Camino::polilinea(&p);
                c.cerrar();
                formas.push((Forma::Relleno(c), color));
            }
            EntityType::Face3D(f) => {
                let p: Vec<[f64; 2]> = [
                    &f.first_corner,
                    &f.second_corner,
                    &f.third_corner,
                    &f.fourth_corner,
                    &f.first_corner,
                ]
                .iter()
                .map(|v| m.p3(v))
                .collect();
                formas.push((Forma::Trazo(Camino::polilinea(&p)), color));
            }
            EntityType::Leader(l) => {
                let pts: Vec<_> = l.vertices.iter().map(|v| m.p3(v)).collect();
                formas.push((Forma::Trazo(Camino::polilinea(&pts)), color));
                if l.arrow_enabled && pts.len() >= 2 {
                    let largo = if l.arrow_size > 0.0 {
                        l.arrow_size
                    } else {
                        self.doc.header.dim_arrow_size.max(0.0)
                    };
                    if let Some(f) = flecha(pts[1], pts[0], largo * m.escala_media()) {
                        formas.push((Forma::Relleno(f), color));
                    }
                }
            }
            EntityType::MultiLeader(ml) => {
                for raiz in &ml.context.leader_roots {
                    for linea in &raiz.lines {
                        let pts: Vec<_> = linea.points.iter().map(|v| m.p3(v)).collect();
                        if pts.len() >= 2 {
                            if let Some(f) = flecha(
                                pts[1],
                                pts[0],
                                ml.arrowhead_size.max(0.0) * m.escala_media(),
                            ) {
                                formas.push((Forma::Relleno(f), color));
                            }
                        }
                        let mut pts = pts;
                        pts.push(m.p3(&raiz.connection_point));
                        formas.push((Forma::Trazo(Camino::polilinea(&pts)), color));
                    }
                }
                let t = &ml.context;
                if !t.text_string.is_empty() {
                    let lineas = crate::texto::parrafos_de_mtext(&t.text_string);
                    let clave = self.fuente_de("");
                    let z = Vector3::new(0., 0., 1.);
                    let tt = m.por(&ocs(&z));
                    let ins = [t.text_location.x, t.text_location.y, t.text_location.z];
                    self.fuentes.multilinea(
                        &lineas,
                        ins,
                        t.text_height,
                        0.0,
                        1,
                        0.0,
                        1.0,
                        &clave,
                        color,
                        &tt,
                        &mut formas,
                    );
                }
            }
            EntityType::Insert(ins) => {
                self.insertar(ins, capa, color, grosor, comun.linetype.as_str(), cx);
                return;
            }
            EntityType::Dimension(d) => {
                let b = d.base();
                if !b.block_name.is_empty()
                    && self.doc.block_records.get(&b.block_name).is_some()
                    && cx.profundidad < PROFUNDIDAD_MAX
                {
                    let hijo = Contexto {
                        m,
                        capa: Some(capa),
                        color,
                        grosor,
                        tipo_linea: tipo,
                        profundidad: cx.profundidad + 1,
                    };
                    self.bloque(&b.block_name, &hijo);
                } else {
                    self.no_dibujado("DIMENSION sin bloque");
                }
                return;
            }
            EntityType::Hatch(h) => self.sombreado(h, color, &m, &mut formas),
            EntityType::Text(t) => {
                let texto = crate::texto::texto_plano(&t.value);
                let alt = t.alignment_point.as_ref().map(|a| [a.x, a.y, a.z]);
                let ins = [
                    t.insertion_point.x,
                    t.insertion_point.y,
                    t.insertion_point.z,
                ];
                let (h, v) = (t.horizontal_alignment as u8, t.vertical_alignment as u8);
                let tt = m.por(&ocs(&t.normal)).por(&crate::texto::volteo_de_texto(
                    t.generation_flags,
                    ins,
                    alt,
                    h,
                    v,
                    t.rotation,
                ));
                let clave = self.fuente_de(&t.style);
                self.fuentes.simple(
                    &texto,
                    ins,
                    alt,
                    t.height,
                    t.rotation,
                    t.width_factor,
                    t.oblique_angle,
                    h,
                    v,
                    &clave,
                    color,
                    &tt,
                    &mut formas,
                );
            }
            EntityType::MText(t) => {
                let (ins, ap) = (
                    [
                        t.insertion_point.x,
                        t.insertion_point.y,
                        t.insertion_point.z,
                    ],
                    t.attachment_point as u8,
                );
                self.mtext(
                    &t.value,
                    &t.style,
                    ins,
                    t.height,
                    t.rotation,
                    t.dwg_x_direction.as_ref(),
                    ap,
                    t.rectangle_width,
                    t.line_spacing_factor,
                    &t.normal,
                    color,
                    &m,
                    &mut formas,
                );
            }
            EntityType::AttributeEntity(a) => self.atributo(a, color, &m, &mut formas),
            EntityType::Block(_)
            | EntityType::BlockEnd(_)
            | EntityType::Seqend(_)
            | EntityType::AttributeDefinition(_) => {}
            EntityType::Viewport(v) => {
                self.ventana(v);
                return;
            }
            EntityType::MLine(ml) => {
                // Cada elemento del estilo es una línea paralela: el vértice más su inglete por el
                // primer parámetro de su tramo.
                let n = ml
                    .vertices
                    .iter()
                    .map(|v| v.segments.len())
                    .max()
                    .unwrap_or(0);
                let cerrada = ml.is_closed() && ml.vertices.len() >= 3;
                let mut c = Camino::nuevo();
                for k in 0..n {
                    let mut pts: Vec<[f64; 2]> = ml
                        .vertices
                        .iter()
                        .filter_map(|v| {
                            let d = *v.segments.get(k)?.parameters.first()?;
                            Some(m.punto(
                                v.position.x + v.miter.x * d,
                                v.position.y + v.miter.y * d,
                                v.position.z + v.miter.z * d,
                            ))
                        })
                        .collect();
                    if cerrada && pts.len() > 2 {
                        pts.push(pts[0]);
                    }
                    c.anadir(&Camino::polilinea(&pts));
                }
                formas.push((Forma::Trazo(c), color));
            }
            EntityType::Table(tb) => {
                // Una tabla es como un INSERT de su bloque anónimo (*T), en su punto y su dirección.
                if !tb.block_name.is_empty()
                    && self.doc.block_records.get(&tb.block_name).is_some()
                    && cx.profundidad < PROFUNDIDAD_MAX
                {
                    let d = &tb.horizontal_direction;
                    let giro = if d.x.abs() + d.y.abs() > 1e-12 {
                        d.y.atan2(d.x)
                    } else {
                        0.0
                    };
                    let p = &tb.insertion_point;
                    let mt = m
                        .por(&ocs(&tb.normal))
                        .por(&Afin::traslacion(p.x, p.y, p.z))
                        .por(&Afin::giro_z(giro));
                    let hijo = Contexto {
                        m: mt,
                        capa: Some(capa),
                        color,
                        grosor,
                        tipo_linea: tipo,
                        profundidad: cx.profundidad + 1,
                    };
                    self.bloque(&tb.block_name, &hijo);
                } else {
                    self.no_dibujado("ACAD_TABLE sin bloque");
                }
                return;
            }
            EntityType::Wipeout(w) => {
                let (o, u, v) = (&w.insertion_point, &w.u_vector, &w.v_vector);
                let (sx, sy) = (
                    if w.size.x > 0.0 { w.size.x } else { 1.0 },
                    if w.size.y > 0.0 { w.size.y } else { 1.0 },
                );
                let mut b: Vec<[f64; 2]> = w
                    .clip_boundary_vertices
                    .iter()
                    .map(|p| [p.x, p.y])
                    .collect();
                if b.len() == 2 {
                    b = vec![b[0], [b[1][0], b[0][1]], b[1], [b[0][0], b[1][1]]];
                }
                let pts: Vec<[f64; 2]> = b
                    .iter()
                    .map(|p| {
                        let (a, c) = ((p[0] + 0.5) * sx, (0.5 - p[1]) * sy);
                        m.punto(
                            o.x + u.x * a + v.x * c,
                            o.y + u.y * a + v.y * c,
                            o.z + u.z * a + v.z * c,
                        )
                    })
                    .collect();
                if pts.len() >= 3 {
                    let mut c = Camino::polilinea(&pts);
                    c.cerrar();
                    formas.push((Forma::Relleno(c), ColorCad::Fondo));
                }
            }
            EntityType::Unknown(u) => match u
                .common
                .graphic_data
                .as_deref()
                .and_then(crate::proxy::leer)
            {
                Some(crate::proxy::Reserva::Dibujo(prims)) => {
                    self.reserva(&prims, color, &m, &mut formas)
                }
                Some(crate::proxy::Reserva::SoloCaja(clase)) => {
                    self.no_dibujado(&format!("sin dibujo: {clase}"))
                }
                None => self.no_dibujado(&u.dxf_name),
            },
            EntityType::PolyfaceMesh(p) => {
                let v: Vec<[f64; 2]> = p.vertices.iter().map(|v| m.p3(&v.location)).collect();
                let mut c = Camino::nuevo();
                for f in &p.faces {
                    let idx: Vec<i16> = f.vertex_indices();
                    for k in 0..idx.len() {
                        let (a, b) = (idx[k], idx[(k + 1) % idx.len()]);
                        if a <= 0 || b == 0 {
                            continue;
                        }
                        if let (Some(pa), Some(pb)) =
                            (v.get(a as usize - 1), v.get(b.unsigned_abs() as usize - 1))
                        {
                            c.mover(*pa);
                            c.linea(*pb);
                        }
                    }
                }
                formas.push((Forma::Trazo(c), color));
            }
            EntityType::PolygonMesh(p) => {
                let (fm, cn) = (
                    p.m_vertex_count.max(0) as usize,
                    p.n_vertex_count.max(0) as usize,
                );
                let v: Vec<[f64; 2]> = p.vertices.iter().map(|v| m.p3(&v.location)).collect();
                if fm * cn == v.len() && fm * cn > 0 {
                    let mut c = Camino::nuevo();
                    for i in 0..fm {
                        c.anadir(&Camino::polilinea(&v[i * cn..(i + 1) * cn]));
                    }
                    for j in 0..cn {
                        let col: Vec<[f64; 2]> = (0..fm).map(|i| v[i * cn + j]).collect();
                        c.anadir(&Camino::polilinea(&col));
                    }
                    formas.push((Forma::Trazo(c), color));
                }
            }
            EntityType::Mesh(me) => {
                let v: Vec<[f64; 2]> = me.vertices.iter().map(|q| m.p3(q)).collect();
                let mut c = Camino::nuevo();
                for f in &me.faces {
                    let pts: Vec<[f64; 2]> = f
                        .vertices
                        .iter()
                        .filter_map(|&i| v.get(i).copied())
                        .collect();
                    if pts.len() > 2 {
                        c.anadir(&Camino::polilinea(&pts));
                        c.cerrar();
                    }
                }
                formas.push((Forma::Trazo(c), color));
            }
            otro => self.no_dibujado(&otro.as_entity().entity_type().to_string()),
        }
        let _ = antes;
        for (f, col) in formas {
            self.emitir(ic, col, grosor, ancho, f, patron.as_deref());
        }
    }

    /// Guarda una forma (con las rayas de su tipo de línea si es un trazo).
    fn emitir(
        &mut self,
        capa: u32,
        color: ColorCad,
        grosor: f32,
        ancho: f64,
        forma: Forma,
        patron: Option<&[f64]>,
    ) {
        let forma = match (forma, patron) {
            (Forma::Trazo(c), Some(p)) => {
                let caja = c.caja();
                let tol = caja.map_or(1e-6, |k| {
                    ((k[2] - k[0]).hypot(k[3] - k[1]) * 1e-3).max(self.tol)
                });
                let polis = c.polilineas(tol);
                match geom::rayar(&polis, p, RAYAS_MAX) {
                    Some(r) if !r.vacio() => Forma::Trazo(r),
                    _ => Forma::Trazo(c),
                }
            }
            (f, _) => f,
        };
        let caja = match &forma {
            Forma::Trazo(c) | Forma::Letras(c) | Forma::Relleno(c) => {
                if c.vacio() {
                    return;
                }
                c.caja()
            }
            Forma::Texto(t) => {
                let p = |x: f64, y: f64| geom::plana_punto(&t.m, [x, y]);
                let esquinas = [p(0.0, -0.2), p(t.ancho, -0.2), p(0.0, 0.9), p(t.ancho, 0.9)];
                let mut k = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
                for e in esquinas {
                    k = [
                        k[0].min(e[0]),
                        k[1].min(e[1]),
                        k[2].max(e[0]),
                        k[3].max(e[1]),
                    ];
                }
                k[0].is_finite().then_some(k)
            }
            Forma::Punto(p) => p[0].is_finite().then_some([p[0], p[1], p[0], p[1]]),
        };
        let Some(mut caja) = caja else { return };
        if ancho > 0.0 {
            let h = ancho / 2.0;
            caja = [caja[0] - h, caja[1] - h, caja[2] + h, caja[3] + h];
        }
        if !caja.iter().all(|v| v.is_finite() && v.abs() < 1e15) {
            return;
        }
        self.salida.push(Primitiva {
            capa,
            color,
            grosor,
            ancho,
            forma,
            caja,
        });
    }

    fn ventana(&mut self, v: &acadrust::entities::Viewport) {
        if v.status.is_off || v.width <= 0.0 || v.height <= 0.0 || v.view_height <= 0.0 {
            return;
        }
        let congeladas: Vec<u32> = v
            .frozen_layers
            .iter()
            .filter_map(|h| {
                self.doc
                    .layers
                    .iter()
                    .find(|l| l.handle == *h)
                    .map(|l| l.name.clone())
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|n| self.capa(&n))
            .collect();
        let t = &v.view_target;
        let vent = Ventana {
            centro: [v.center.x, v.center.y],
            ancho: v.width,
            alto: v.height,
            vista_centro: [v.view_center.x + t.x, v.view_center.y + t.y],
            vista_alto: v.view_height,
            giro: v.twist_angle,
            congeladas,
            recorte: None,
        };
        self.ventanas.push((v.id.max(0) as u32, vent));
    }

    /// El dibujo de reserva de un objeto desconocido, visto desde arriba.
    fn reserva(
        &mut self,
        prims: &[crate::proxy::Primitiva],
        color: ColorCad,
        m: &Afin,
        formas: &mut Vec<(Forma, ColorCad)>,
    ) {
        use crate::proxy::Primitiva as P;
        for p in prims {
            match p {
                P::Raya { puntos, color: c } => {
                    let pts: Vec<[f64; 2]> =
                        puntos.iter().map(|q| m.punto(q[0], q[1], q[2])).collect();
                    formas.push((
                        Forma::Trazo(Camino::polilinea(&pts)),
                        c.map(de_rgba).unwrap_or(color),
                    ));
                }
                P::Caras { puntos, color: c } => {
                    let mut cam = Camino::nuevo();
                    for t in puntos.chunks_exact(3) {
                        let q: Vec<[f64; 2]> =
                            t.iter().map(|q| m.punto(q[0], q[1], q[2])).collect();
                        cam.anadir(&Camino::polilinea(&q));
                        cam.cerrar();
                    }
                    formas.push((Forma::Relleno(cam), c.map(de_rgba).unwrap_or(color)));
                }
                P::Texto {
                    pos,
                    dir,
                    alto,
                    ancho,
                    texto,
                    color: c,
                } => {
                    let giro = dir[1].atan2(dir[0]);
                    let ancho = if *ancho > 0.0 { *ancho } else { 1.0 };
                    let clave = self.fuente_de("");
                    self.fuentes.simple(
                        texto,
                        *pos,
                        None,
                        *alto,
                        giro,
                        ancho,
                        0.0,
                        0,
                        0,
                        &clave,
                        c.map(de_rgba).unwrap_or(color),
                        m,
                        formas,
                    );
                }
            }
        }
    }

    fn atributo(
        &mut self,
        a: &acadrust::entities::AttributeEntity,
        color: ColorCad,
        m: &Afin,
        formas: &mut Vec<(Forma, ColorCad)>,
    ) {
        if a.flags.invisible || a.value.is_empty() {
            return;
        }
        if let Some(mt) = &a.embedded_mtext {
            let ins = [
                mt.insertion_point.x,
                mt.insertion_point.y,
                mt.insertion_point.z,
            ];
            self.mtext(
                &mt.value,
                &mt.style,
                ins,
                mt.height,
                mt.rotation,
                mt.dwg_x_direction.as_ref(),
                mt.attachment_point as u8,
                mt.rectangle_width,
                mt.line_spacing_factor,
                &mt.normal,
                color,
                m,
                formas,
            );
            return;
        }
        let ins = [
            a.insertion_point.x,
            a.insertion_point.y,
            a.insertion_point.z,
        ];
        let alt = Some([
            a.alignment_point.x,
            a.alignment_point.y,
            a.alignment_point.z,
        ]);
        let (h, v) = (a.horizontal_alignment as u8, a.vertical_alignment as u8);
        let t = m.por(&ocs(&a.normal)).por(&crate::texto::volteo_de_texto(
            a.text_generation_flags,
            ins,
            alt,
            h,
            v,
            a.rotation,
        ));
        let clave = self.fuente_de(&a.text_style);
        let texto = crate::texto::texto_plano(&a.value);
        self.fuentes.simple(
            &texto,
            ins,
            alt,
            a.height,
            a.rotation,
            a.width_factor,
            a.oblique_angle,
            h,
            v,
            &clave,
            color,
            &t,
            formas,
        );
    }

    fn insertar<'a>(
        &mut self,
        ins: &'a acadrust::entities::Insert,
        capa: &'a str,
        color: ColorCad,
        grosor: f32,
        tipo: &'a str,
        cx: &Contexto<'a>,
    ) where
        'd: 'a,
    {
        // Los atributos van en el sistema de quien contiene al INSERT.
        for a in &ins.attributes {
            if a.common.invisible {
                continue;
            }
            let capa_a = Self::capa_efectiva(a.common.layer.as_str(), cx);
            let col = if matches!(a.common.color, Color::ByBlock) {
                color
            } else {
                self.color_de(&a.common.color, capa_a, color)
            };
            let g = self.grosor_de(&a.common.line_weight, capa_a, grosor);
            let mut formas = Vec::new();
            self.atributo(a, col, &cx.m, &mut formas);
            let ic = self.capa(capa_a);
            for (f, c) in formas {
                self.emitir(ic, c, g, 0.0, f, None);
            }
        }
        if cx.profundidad >= PROFUNDIDAD_MAX || self.abiertos.contains(&ins.block_name) {
            return;
        }
        // Un INSERT en una capa congelada no enseña nada de su bloque.
        if self.doc.layers.get(capa).is_some_and(|l| l.flags.frozen) {
            return;
        }
        if self.doc.block_records.get(&ins.block_name).is_none() {
            return;
        }
        let base = self
            .bloque_base(&ins.block_name)
            .unwrap_or(Vector3::new(0., 0., 0.));
        let (filas, cols) = (
            ins.row_count.max(1) as usize,
            ins.column_count.max(1) as usize,
        );
        let mut copias = filas * cols;
        if copias > 1 {
            self.copias_minsert += copias;
            if self.copias_minsert > MINSERT_MAX {
                copias = 1;
            }
        }
        let comun =
            cx.m.por(&ocs(&ins.normal))
                .por(&Afin::traslacion(
                    ins.insert_point.x,
                    ins.insert_point.y,
                    ins.insert_point.z,
                ))
                .por(&Afin::giro_z(ins.rotation));
        let escala = Afin::escala(ins.x_scale(), ins.y_scale(), ins.z_scale())
            .por(&Afin::traslacion(-base.x, -base.y, -base.z));
        let tipo_bloque = {
            let n = tipo.trim();
            if n.is_empty() || n.eq_ignore_ascii_case("bylayer") {
                self.doc.layers.get(capa).map(|l| l.line_type.as_str())
            } else if n.eq_ignore_ascii_case("byblock") {
                cx.tipo_linea
            } else {
                Some(n)
            }
        };
        for i in 0..copias {
            let (f, c) = (i / cols, i % cols);
            let m = comun
                .por(&Afin::traslacion(
                    c as f64 * ins.column_spacing,
                    f as f64 * ins.row_spacing,
                    0.0,
                ))
                .por(&escala);
            let hijo = Contexto {
                m,
                capa: Some(capa),
                color,
                grosor,
                tipo_linea: tipo_bloque,
                profundidad: cx.profundidad + 1,
            };
            self.bloque(&ins.block_name, &hijo);
        }
    }

    fn bloque_base(&self, nombre: &str) -> Option<Vector3> {
        let br = self.doc.block_records.get(nombre)?;
        match self.doc.get_entity(br.block_entity_handle) {
            Some(EntityType::Block(b)) => Some(b.base_point),
            _ => None,
        }
    }

    fn bloque<'a>(&mut self, nombre: &str, cx: &Contexto<'a>)
    where
        'd: 'a,
    {
        let doc = self.doc;
        self.abiertos.insert(nombre.to_string());
        for e in doc.entities_in_block(nombre) {
            if self.salida.len() >= self.max_primitivas {
                break;
            }
            self.entidad(e, cx);
        }
        self.abiertos.remove(nombre);
    }

    // ----------------------------------------------------------- sombreados

    fn sombreado(
        &mut self,
        h: &acadrust::entities::Hatch,
        color: ColorCad,
        m: &Afin,
        formas: &mut Vec<(Forma, ColorCad)>,
    ) {
        let t = m.por(&ocs(&h.normal));
        let z = h.elevation;
        let mut contorno = Camino::nuevo();
        for camino in &h.paths {
            if camino.flags.bits() & 8 != 0 {
                continue; // el hueco de un texto
            }
            let mut c = Camino::nuevo();
            for borde in &camino.edges {
                match borde {
                    BoundaryEdge::Line(l) => {
                        empezar(&mut c, [l.start.x, l.start.y]);
                        c.linea([l.end.x, l.end.y]);
                    }
                    BoundaryEdge::CircularArc(a) => {
                        let barrido = barrido_positivo(a.end_angle - a.start_angle);
                        let (a0, b) = if a.counter_clockwise {
                            (a.start_angle, barrido)
                        } else {
                            (-a.start_angle, -barrido)
                        };
                        geom::arco_bezier(&mut c, [a.center.x, a.center.y], a.radius, a0, b, false);
                    }
                    BoundaryEdge::EllipticArc(e) => {
                        let barrido = barrido_positivo(e.end_angle - e.start_angle);
                        let (a0, b) = if e.counter_clockwise {
                            (e.start_angle, barrido)
                        } else {
                            (-e.start_angle, -barrido)
                        };
                        geom::elipse_bezier(
                            &mut c,
                            [e.center.x, e.center.y],
                            [e.major_axis_endpoint.x, e.major_axis_endpoint.y],
                            e.minor_axis_ratio,
                            a0,
                            b,
                            false,
                        );
                    }
                    BoundaryEdge::Spline(s) => {
                        let cp: Vec<[f64; 3]> =
                            s.control_points.iter().map(|c| [c.x, c.y, 0.0]).collect();
                        let pesos: Vec<f64> = if s.rational {
                            s.control_points.iter().map(|c| c.z).collect()
                        } else {
                            Vec::new()
                        };
                        let pts: Vec<[f64; 2]> = if cp.len() >= 2 {
                            geom::spline(s.degree.max(1) as usize, &s.knots, &cp, &pesos)
                                .iter()
                                .map(|q| [q[0], q[1]])
                                .collect()
                        } else {
                            s.fit_points.iter().map(|f| [f.x, f.y]).collect()
                        };
                        if let Some(p) = pts.first() {
                            empezar(&mut c, *p);
                            for q in &pts[1..] {
                                c.linea(*q);
                            }
                        }
                    }
                    BoundaryEdge::Polyline(p) => {
                        let v: Vec<([f64; 2], f64)> =
                            p.vertices.iter().map(|v| ([v.x, v.y], v.z)).collect();
                        let pc = geom::polilinea_bulges(&v, true);
                        c.anadir(&pc);
                    }
                }
            }
            if c.o.len() >= 3 {
                if !matches!(c.o.last(), Some(geom::Orden::Cerrar)) {
                    c.cerrar();
                }
                contorno.anadir(&c);
            }
        }
        if contorno.vacio() {
            return;
        }
        // Un MPOLYGON enseña su contorno y, si tiene patrón, sus rayas (sin relleno liso, como
        // lo dibujan AutoCAD con FILLMODE de MPOLYGON apagado y ezdxf).
        if h.is_mpolygon {
            formas.push((Forma::Trazo(contorno.transformar(&t, z)), color));
            if h.is_solid || h.pattern.lines.is_empty() {
                return;
            }
        }
        if h.is_solid || h.pattern.lines.is_empty() || h.gradient_color.enabled {
            let col = if h.gradient_color.enabled {
                h.gradient_color
                    .colors
                    .first()
                    .and_then(|g| de_color(&g.color))
                    .unwrap_or(color)
            } else {
                color
            };
            formas.push((Forma::Relleno(contorno.transformar(&t, z)), col));
            return;
        }
        // Con patrón: sus rayas recortadas al contorno, en el sistema del sombreado.
        let caja = contorno.caja().unwrap_or([0.0; 4]);
        let tol = ((caja[2] - caja[0]).hypot(caja[3] - caja[1]) * 2e-4).max(1e-9);
        let anillos: Vec<Vec<[f64; 2]>> = contorno
            .polilineas(tol)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        match crate::sombreado::rayas(&anillos, &h.pattern.lines, 200_000) {
            Some(c) => {
                if !c.vacio() {
                    formas.push((Forma::Trazo(c.transformar(&t, z)), color));
                }
            }
            // Demasiado fino para verse: un relleno suave.
            None => formas.push((Forma::Relleno(contorno.transformar(&t, z)), color)),
        }
    }

    // ---------------------------------------------------------------- textos

    #[allow(clippy::too_many_arguments)]
    fn mtext(
        &mut self,
        valor: &str,
        estilo: &str,
        ins: [f64; 3],
        alto: f64,
        giro: f64,
        dir_x: Option<&Vector3>,
        ap: u8,
        caja: f64,
        interlineado: f64,
        normal: &Vector3,
        color: ColorCad,
        m: &Afin,
        formas: &mut Vec<(Forma, ColorCad)>,
    ) {
        let mut lineas: Vec<Vec<Trozo>> = crate::texto::parrafos_de_mtext(valor);
        let ancho_estilo = self
            .doc
            .text_styles
            .get(if estilo.is_empty() {
                "Standard"
            } else {
                estilo
            })
            .map_or(1.0, |s| s.width_factor);
        if ancho_estilo > 0.0 && (ancho_estilo - 1.0).abs() > 1e-6 {
            for t in lineas.iter_mut().flatten() {
                t.ancho.get_or_insert(ancho_estilo);
            }
        }
        let (t, giro) = match dir_x {
            Some(d) if d.x.abs() + d.y.abs() > 1e-12 => (*m, d.y.atan2(d.x)),
            _ => (m.por(&ocs(normal)), giro),
        };
        let clave = self.fuente_de(estilo);
        self.fuentes.multilinea(
            &lineas,
            ins,
            alto,
            giro,
            ap,
            caja,
            interlineado,
            &clave,
            color,
            &t,
            formas,
        );
    }

    /// La fuente de un estilo: su SHX, o su TrueType por familia o por fichero.
    fn fuente_de(&self, estilo: &str) -> String {
        let Some(s) = self.doc.text_styles.get(if estilo.is_empty() {
            "Standard"
        } else {
            estilo
        }) else {
            return "txt".into();
        };
        let f = s.font_file.trim().to_lowercase();
        if f.ends_with(".shx") {
            return f;
        }
        if !s.true_type_font.trim().is_empty() {
            return format!("ttf:{}|0|0", s.true_type_font.trim());
        }
        if f.ends_with(".ttf") || f.ends_with(".otf") || f.ends_with(".ttc") {
            return f;
        }
        if f.is_empty() { "txt".into() } else { f }
    }
}

fn empezar(c: &mut Camino, p: [f64; 2]) {
    match c.o.last() {
        None | Some(geom::Orden::Cerrar) => c.mover(p),
        Some(geom::Orden::Mover(q) | geom::Orden::Linea(q) | geom::Orden::Curva(_, _, q)) => {
            if geom::dist(*q, p) > 1e-9 * (1.0 + p[0].abs() + p[1].abs()) {
                c.linea(p);
            }
        }
    }
}

fn barrido_positivo(mut b: f64) -> f64 {
    while b <= 1e-12 {
        b += std::f64::consts::TAU;
    }
    b.min(std::f64::consts::TAU)
}

/// La punta de flecha (un triángulo relleno) de `desde` hacia `punta`.
fn flecha(desde: [f64; 2], punta: [f64; 2], largo: f64) -> Option<Camino> {
    let (dx, dy) = (punta[0] - desde[0], punta[1] - desde[1]);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 1e-12 || !(largo > 0.0) {
        return None;
    }
    let (ux, uy) = (dx / l, dy / l);
    let base = [punta[0] - ux * largo, punta[1] - uy * largo];
    let a = largo / 6.0;
    let mut c = Camino::polilinea(&[
        punta,
        [base[0] - uy * a, base[1] + ux * a],
        [base[0] + uy * a, base[1] - ux * a],
    ]);
    c.cerrar();
    Some(c)
}

/// El OCS de una entidad con su `normal` (eje arbitrario de AutoCAD).
pub fn ocs(normal: &Vector3) -> Afin {
    let n = normal;
    let largo = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
    if !largo.is_finite() || largo < 1e-12 || (n.x.abs() < 1e-12 && n.y.abs() < 1e-12 && n.z > 0.0)
    {
        return Afin::IDENTIDAD;
    }
    let r = Matrix3::arbitrary_axis(*normal);
    let mut a = Afin::IDENTIDAD;
    for i in 0..3 {
        for j in 0..3 {
            a.m[i][j] = r.m[i][j];
        }
    }
    a
}

trait P3 {
    fn p3(&self, v: &Vector3) -> [f64; 2];
}
impl P3 for Afin {
    fn p3(&self, v: &Vector3) -> [f64; 2] {
        self.punto(v.x, v.y, v.z)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_normal_hacia_abajo_da_la_vuelta_a_x() {
        let t = ocs(&Vector3::new(0.0, 0.0, -1.0));
        let p = t.punto(1.0, 0.0, 0.0);
        assert!((p[0] + 1.0).abs() < 1e-9);
        assert_eq!(ocs(&Vector3::new(0.0, 0.0, 1.0)), Afin::IDENTIDAD);
    }

    #[test]
    fn el_color_7_cambia_con_el_papel_y_los_demas_no() {
        assert_eq!(de_color(&Color::Index(7)), Some(ColorCad::Tinta));
        assert_eq!(de_color(&Color::Index(1)), Some(ColorCad::Rgb(255, 0, 0)));
        assert_eq!(de_color(&Color::ByLayer), None);
        assert_eq!(ColorCad::Tinta.rgb(false), (0, 0, 0));
        assert_eq!(ColorCad::Tinta.rgb(true), (255, 255, 255));
    }

    #[test]
    fn la_ventana_lleva_el_centro_de_la_vista_al_centro_del_papel() {
        let v = Ventana {
            centro: [100.0, 50.0],
            ancho: 80.0,
            alto: 40.0,
            vista_centro: [1000.0, 2000.0],
            vista_alto: 400.0,
            giro: 0.0,
            congeladas: vec![],
            recorte: None,
        };
        let m = v.a_papel();
        let p = geom::plana_punto(&m, [1000.0, 2000.0]);
        assert!((p[0] - 100.0).abs() < 1e-9 && (p[1] - 50.0).abs() < 1e-9);
        let q = geom::plana_punto(&m, [1200.0, 2000.0]);
        assert!((q[0] - 120.0).abs() < 1e-9);
    }
}
