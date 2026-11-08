//! **Hojas → PowerPoint (`.pptx`)**: una diapositiva por hoja, del tamaño de la hoja, con todo
//! en su sitio y editable.
//!
//! * **El texto** va en cuadros de texto de verdad: los trozos de un renglón (un PDF los da a
//!   veces letra a letra) se juntan en un solo párrafo con los menos tramos posibles, y los
//!   renglones seguidos de un mismo párrafo en un solo cuadro, con un salto de línea (`a:br`)
//!   donde el original partía. El cuadro no ajusta (`wrap="none"`), no tiene márgenes, y el
//!   interlineado es *exacto* (`a:lnSpc/a:spcPts`): así la primera línea base cae donde estaba
//!   (la cima del cuadro se calcula con el descenso de la letra) y las demás también. Cada tramo
//!   lleva su interletrado (`spc`) para que mida lo que medía en el original aunque la letra se
//!   sustituya, y los huecos grandes (tabulaciones, justificado) van en un espacio aparte con
//!   su propio interletrado: las palabras caen en su x.
//! * **Las formas**: rectángulos (`prstGeom rect`, también girados), líneas (`p:cxnSp`),
//!   trayectos (`a:custGeom` con `moveTo/lnTo/cubicBezTo/close`), con relleno sólido o
//!   degradado, borde y sombras; **las imágenes** (`p:pic`) con su recorte (`a:srcRect`).
//! * **Los grupos** se aplanan aplicando su transformada; lo girado se escribe con `a:xfrm rot`
//!   (y volteos), lo sesgado como trayecto.
//! * El orden de pintado (z) se conserva: cada cuadro de texto va donde su último trozo.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{
    Alineacion, Bloque, Campo, Color, Discontinuo, Documento, Efecto, Elemento, Figura, HojaFlujo, Hojas, Letra, Meta, Pagina, Rect, Recursos,
    Relleno, Sombra, Subrayado, Texto, TramoTrayecto, Trazo, hex,
};

use crate::paquete::{Paquete, R_DOC, R_ENLACE, R_IMAGEN, Relaciones, ext_imagen, propiedades};
use crate::{emu, esc};

const R_DIAPOSITIVA: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const R_MAESTRA: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
const R_DISENO: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const R_TEMA: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const R_PRESPROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
const R_VIEWPROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
const R_TABLESTYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";

const T_PRESENTACION: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const T_DIAPOSITIVA: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const T_MAESTRA: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const T_DISENO: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const T_TEMA: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const T_PRESPROPS: &str = "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";
const T_VIEWPROPS: &str = "application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml";
const T_TABLESTYLES: &str = "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// Los límites del tamaño de diapositiva de PowerPoint: de 1 a 56 pulgadas.
const LADO_MINIMO: f32 = 72.0;
const LADO_MAXIMO: f32 = 56.0 * 72.0;

/// Con interlineado exacto, la primera línea base cae a `paso - descenso` de la cima del cuadro;
/// medido en LibreOffice (Carlito, Caladea, Liberation Sans, de 11 a 44 pt) cae además ~0,069 em
/// más abajo: se sube el cuadro eso.
const AJUSTE_BASE: f32 = 0.069;

/// Escribe las hojas como `.pptx` (una diapositiva por hoja).
pub fn hojas_a_pptx(h: &Hojas, lib: &Libreria) -> Result<Vec<u8>, String> {
    escribir(&h.paginas, &h.recursos, &h.meta, lib)
}

/// Escribe el documento como `.pptx`: cada hoja desde su original si lo guarda (lo más fiel) y
/// si no, rehecha desde sus bloques (párrafos, tablas, imágenes y dibujos en su sitio).
pub fn documento_a_pptx(d: &Documento, lib: &Libreria) -> Result<Vec<u8>, String> {
    let paginas: Vec<Arc<Pagina>> =
        d.hojas.iter().enumerate().map(|(i, h)| h.original.clone().unwrap_or_else(|| Arc::new(pagina_de_hoja(h, i as u32 + 1)))).collect();
    escribir(&paginas, &d.recursos, &d.meta, lib)
}

// ───────────────────────────── documento → hoja ─────────────────────────────

/// Rehace una hoja fija a partir de una hoja en flujo (que ya trae todo con sus medidas).
fn pagina_de_hoja(h: &HojaFlujo, numero: u32) -> Pagina {
    let mut els = Vec::new();
    fn parrafo(p: &ucx_modelo::Parrafo, els: &mut Vec<Elemento>) {
        if let Some(f) = p.fondo {
            els.push(Elemento::Rect { rect: p.caja, relleno: Some(Relleno::Solido(f)), borde: None });
        }
        for r in &p.renglones {
            for t in &r.tramos {
                els.push(Elemento::Texto(Texto {
                    x: t.x,
                    y: r.base - t.sube,
                    letra: t.letra.clone(),
                    color: t.color,
                    texto: t.texto.clone(),
                    subrayado: t.subrayado.then_some(Subrayado::Simple),
                    tachado: t.tachado,
                    espaciado: 0.0,
                    extra_espacio: 0.0,
                    ancho: t.ancho,
                    campo: None,
                    enlace: t.enlace.clone(),
                }));
            }
        }
    }
    fn bloque(b: &Bloque, els: &mut Vec<Elemento>) {
        match b {
            Bloque::Parrafo(p) => parrafo(p, els),
            Bloque::Tabla(t) => {
                for c in &t.celdas {
                    let (Some(&x0), Some(&y0)) = (t.xs.get(c.col), t.ys.get(c.fila)) else { continue };
                    let x1 = t.xs.get(c.col + c.cols).copied().unwrap_or(t.caja.derecha());
                    let y1 = t.ys.get(c.fila + c.filas).copied().unwrap_or(t.caja.abajo());
                    if let Some(f) = c.fondo {
                        els.push(Elemento::Rect { rect: Rect::nuevo(x0, y0, x1 - x0, y1 - y0), relleno: Some(Relleno::Solido(f)), borde: None });
                    }
                    let lados = [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x0, y1), (x1, y1)), ((x0, y0), (x0, y1))];
                    for (b, (desde, hasta)) in c.bordes.iter().zip(lados) {
                        if let Some(b) = b {
                            els.push(Elemento::Linea { desde, hasta, trazo: Trazo::solido(b.color, b.grosor) });
                        }
                    }
                    for p in &c.parrafos {
                        parrafo(p, els);
                    }
                }
            }
            Bloque::Imagen(i) => els.push(Elemento::Imagen { id: i.id.clone(), rect: i.caja, recorte: None, opacidad: 1.0 }),
            Bloque::Dibujo(d) => els.extend(d.elementos.iter().cloned()),
            Bloque::Formula(e) => els.extend(e.elementos.iter().cloned()),
        }
    }
    for b in &h.flotantes {
        bloque(b, &mut els);
    }
    for b in h.bloques() {
        bloque(b, &mut els);
    }
    Pagina { ancho: h.ancho, alto: h.alto, fondo: h.fondo.map(Relleno::Solido), elementos: els, numero }
}

// ───────────────────────────── el paquete ─────────────────────────────

fn escribir(paginas: &[Arc<Pagina>], recursos: &Recursos, meta: &Meta, lib: &Libreria) -> Result<Vec<u8>, String> {
    let mut paquete = Paquete::nuevo();
    let mut raiz = Relaciones::default();
    raiz.nueva(R_DOC, "ppt/presentation.xml", false);
    propiedades(&mut paquete, &mut raiz, meta.titulo.as_deref(), meta.autor.as_deref());

    // Un solo tamaño de diapositiva para todas: el de la primera hoja, dentro de los límites.
    let (w0, h0) = paginas.first().map(|p| (p.ancho.max(1.0), p.alto.max(1.0))).unwrap_or((720.0, 540.0));
    let (ancho, alto) = tamano_admitido(w0, h0);

    let mut rels_pres = Relaciones::default();
    rels_pres.nueva(R_MAESTRA, "slideMasters/slideMaster1.xml", false);
    let mut medios = Medios::default();
    let mut ids = String::new();
    let total = paginas.len();
    for (i, p) in paginas.iter().enumerate() {
        let n = i + 1;
        let mut rels = Relaciones::default();
        rels.nueva(R_DISENO, "../slideLayouts/slideLayout1.xml", false);
        // La hoja se escala (sin deformar) y se centra en la diapositiva.
        let (pw, ph) = (p.ancho.max(1.0), p.alto.max(1.0));
        let k = (ancho / pw).min(alto / ph);
        let m = [k, 0.0, 0.0, k, (ancho - pw * k) / 2.0, (alto - ph * k) / 2.0];
        let xml = Diapositiva::nueva(lib, recursos, &mut medios, &mut rels, total).escribir(p, m, (ancho, alto));
        paquete.parte(&format!("ppt/slides/slide{n}.xml"), Some(T_DIAPOSITIVA), xml);
        paquete.parte(&format!("ppt/slides/_rels/slide{n}.xml.rels"), None, rels.xml());
        let rid = rels_pres.nueva(R_DIAPOSITIVA, &format!("slides/slide{n}.xml"), false);
        let _ = write!(ids, r#"<p:sldId id="{}" r:id="{rid}"/>"#, 255 + n);
    }
    rels_pres.nueva(R_TEMA, "theme/theme1.xml", false);
    rels_pres.nueva(R_PRESPROPS, "presProps.xml", false);
    rels_pres.nueva(R_VIEWPROPS, "viewProps.xml", false);
    rels_pres.nueva(R_TABLESTYLES, "tableStyles.xml", false);

    let sld_ids = if ids.is_empty() { String::new() } else { format!("<p:sldIdLst>{ids}</p:sldIdLst>") };
    let pres = format!(
        r#"{XML}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>{sld_ids}<p:sldSz cx="{}" cy="{}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="es-ES"/></a:defPPr><a:lvl1pPr marL="0" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1800" kern="0"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#,
        emu(ancho),
        emu(alto)
    );
    paquete.parte("ppt/presentation.xml", Some(T_PRESENTACION), pres);
    paquete.parte("ppt/_rels/presentation.xml.rels", None, rels_pres.xml());

    let vacio = r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr></p:spTree>"#;
    let maestra = format!(
        r#"{XML}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg>{vacio}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn="l"><a:defRPr sz="4400" kern="0"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr marL="0" indent="0" algn="l"><a:buNone/><a:defRPr sz="1800" kern="0"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:defPPr><a:defRPr lang="es-ES"/></a:defPPr><a:lvl1pPr marL="0" algn="l"><a:defRPr sz="1800" kern="0"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#
    );
    paquete.parte("ppt/slideMasters/slideMaster1.xml", Some(T_MAESTRA), maestra);
    let mut rm = Relaciones::default();
    rm.nueva(R_DISENO, "../slideLayouts/slideLayout1.xml", false);
    rm.nueva(R_TEMA, "../theme/theme1.xml", false);
    paquete.parte("ppt/slideMasters/_rels/slideMaster1.xml.rels", None, rm.xml());

    let diseno = format!(r#"{XML}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="En blanco">{vacio}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#);
    paquete.parte("ppt/slideLayouts/slideLayout1.xml", Some(T_DISENO), diseno);
    let mut rd = Relaciones::default();
    rd.nueva(R_MAESTRA, "../slideMasters/slideMaster1.xml", false);
    paquete.parte("ppt/slideLayouts/_rels/slideLayout1.xml.rels", None, rd.xml());

    paquete.parte("ppt/theme/theme1.xml", Some(T_TEMA), tema());
    paquete.parte("ppt/presProps.xml", Some(T_PRESPROPS), format!(r#"{XML}<p:presentationPr {NS}/>"#));
    paquete.parte(
        "ppt/viewProps.xml",
        Some(T_VIEWPROPS),
        format!(r#"{XML}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz="15620"/><p:restoredTop sz="94660"/></p:normalViewPr><p:gridSpacing cx="76200" cy="76200"/></p:viewPr>"#),
    );
    paquete.parte(
        "ppt/tableStyles.xml",
        Some(T_TABLESTYLES),
        format!(r#"{XML}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#),
    );
    for (ruta, b) in medios.partes {
        paquete.parte(&ruta, None, b);
    }
    paquete.parte("_rels/.rels", None, raiz.xml());
    paquete.terminar()
}

/// El tamaño de diapositiva más parecido a la hoja que PowerPoint admite (de 1 a 56 pulgadas
/// por lado), sin deformarla si se puede.
fn tamano_admitido(w: f32, h: f32) -> (f32, f32) {
    let mut k = 1.0f32;
    if w.max(h) > LADO_MAXIMO {
        k = LADO_MAXIMO / w.max(h);
    }
    if w.min(h) * k < LADO_MINIMO {
        k = LADO_MINIMO / w.min(h);
    }
    ((w * k).clamp(LADO_MINIMO, LADO_MAXIMO), (h * k).clamp(LADO_MINIMO, LADO_MAXIMO))
}

/// Las imágenes del paquete (una vez cada una aunque salgan en varias diapositivas).
#[derive(Default)]
struct Medios {
    nombres: HashMap<Arc<str>, String>,
    partes: Vec<(String, Vec<u8>)>,
}

impl Medios {
    fn nombre(&mut self, id: &Arc<str>, recursos: &Recursos) -> Option<String> {
        if let Some(n) = self.nombres.get(id) {
            return Some(n.clone());
        }
        let b = recursos.bytes(id)?;
        let nombre = format!("imagen{}.{}", self.partes.len() + 1, ext_imagen(&b));
        self.partes.push((format!("ppt/media/{nombre}"), b.to_vec()));
        self.nombres.insert(id.clone(), nombre.clone());
        Some(nombre)
    }
}

// ───────────────────────────── aplanar ─────────────────────────────

type Mat = [f32; 6];

/// `m ∘ n`: primero `n`, luego `m`.
fn mul(m: &Mat, n: &Mat) -> Mat {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

fn ap(m: &Mat, p: (f32, f32)) -> (f32, f32) {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

/// Sin giro ni sesgo (solo escala, quizá negativa, y traslado).
fn alineada(m: &Mat) -> bool {
    m[1].abs() < 1e-4 * (m[0].abs() + m[3].abs()) && m[2].abs() < 1e-4 * (m[0].abs() + m[3].abs())
}

/// Giro, escala uniforme y quizá volteo: `(escala, giro en grados, volteada)`. `None` si sesga
/// o deforma.
fn semejanza(m: &Mat) -> Option<(f32, f32, bool)> {
    let s = m[0].hypot(m[1]);
    let s2 = m[2].hypot(m[3]);
    if s < 1e-6 || (s - s2).abs() > 1e-3 * s {
        return None;
    }
    let det = m[0] * m[3] - m[1] * m[2];
    // Las columnas deben ser perpendiculares.
    if (m[0] * m[2] + m[1] * m[3]).abs() > 1e-3 * s * s {
        return None;
    }
    let volteada = det < 0.0;
    // Con volteo (horizontal), la matriz es giro ∘ volteo-x: la primera columna es (-cos, -sin)·s.
    let giro = if volteada { (-m[1]).atan2(-m[0]) } else { m[1].atan2(m[0]) };
    Some((s, giro.to_degrees(), volteada))
}

fn escala_media(m: &Mat) -> f32 {
    (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
}

fn cortar(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.derecha().min(b.derecha());
    let y1 = a.abajo().min(b.abajo());
    Rect::nuevo(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn rect_transformado(m: &Mat, r: Rect) -> Rect {
    let ps = [ap(m, (r.x, r.y)), ap(m, (r.derecha(), r.y)), ap(m, (r.x, r.abajo())), ap(m, (r.derecha(), r.abajo()))];
    caja_de(ps.iter().copied())
}

fn caja_de(ps: impl Iterator<Item = (f32, f32)>) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in ps {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 > x1 {
        return Rect::default();
    }
    Rect::nuevo(x0, y0, x1 - x0, y1 - y0)
}

fn se_tocan(a: Rect, b: Rect) -> bool {
    a.x <= b.derecha() && b.x <= a.derecha() && a.y <= b.abajo() && b.y <= a.abajo()
}

/// Una cosa ya en coordenadas de la diapositiva.
#[derive(Debug, Clone)]
enum Prim {
    /// Un texto (x, línea base, tamaño y ancho ya escalados) y su giro en grados.
    Texto(Texto, f32),
    /// Un rectángulo (sin girar) y su giro alrededor del centro.
    Rect { rect: Rect, giro: f32, relleno: Option<Relleno>, borde: Option<Trazo> },
    Linea { desde: (f32, f32), hasta: (f32, f32), trazo: Trazo },
    Imagen { id: Arc<str>, rect: Rect, giro: f32, volteo: (bool, bool), recorte: Option<[f32; 4]>, opacidad: f32 },
    Trayecto { figuras: Vec<Figura>, relleno: Option<Relleno>, borde: Option<Trazo> },
}

#[derive(Debug, Clone)]
struct Pieza {
    p: Prim,
    efectos: Vec<Efecto>,
}

fn trazo_escalado(t: &Option<Trazo>, k: f32) -> Option<Trazo> {
    t.map(|t| Trazo { grosor: t.grosor * k, ..t })
}

fn efectos_escalados(e: &[Efecto], k: f32) -> Vec<Efecto> {
    e.iter()
        .map(|e| match *e {
            Efecto::SombraExterior { color, desenfoque, dx, dy, escala, sesgo, ancla } => {
                Efecto::SombraExterior { color, desenfoque: desenfoque * k, dx: dx * k, dy: dy * k, escala, sesgo, ancla }
            }
            Efecto::SombraInterior { color, desenfoque, dx, dy } => Efecto::SombraInterior { color, desenfoque: desenfoque * k, dx: dx * k, dy: dy * k },
            Efecto::Brillo { color, radio } => Efecto::Brillo { color, radio: radio * k },
            Efecto::BordeSuave { radio } => Efecto::BordeSuave { radio: radio * k },
        })
        .collect()
}

fn figuras_transformadas(m: &Mat, f: &[Figura]) -> Vec<Figura> {
    f.iter()
        .map(|f| Figura {
            inicio: ap(m, f.inicio),
            tramos: f
                .tramos
                .iter()
                .map(|t| match *t {
                    TramoTrayecto::Linea(x, y) => {
                        let (x, y) = ap(m, (x, y));
                        TramoTrayecto::Linea(x, y)
                    }
                    TramoTrayecto::Bezier(a, b, c) => TramoTrayecto::Bezier(ap(m, a), ap(m, b), ap(m, c)),
                })
                .collect(),
            ..f.clone()
        })
        .collect()
}

fn caja_figuras(f: &[Figura]) -> Rect {
    caja_de(f.iter().flat_map(|f| {
        std::iter::once(f.inicio).chain(f.tramos.iter().flat_map(|t| match *t {
            TramoTrayecto::Linea(x, y) => vec![(x, y)],
            TramoTrayecto::Bezier(a, b, c) => vec![a, b, c],
        }))
    }))
}

/// Aplana los elementos (grupos y efectos) en piezas con coordenadas de la diapositiva, en orden
/// de pintado.
fn aplanar(els: &[Elemento], m: &Mat, recorte: Option<Rect>, efectos: &[Efecto], total: usize, out: &mut Vec<Pieza>) {
    let k = escala_media(m);
    for e in els {
        let mut poner = |p: Prim, caja: Rect| {
            if let Some(r) = recorte
                && !se_tocan(r, caja)
            {
                return;
            }
            out.push(Pieza { p, efectos: efectos_escalados(efectos, k) });
        };
        match e {
            Elemento::Texto(t) => {
                if t.texto.trim().is_empty() {
                    continue;
                }
                let mut t = t.clone();
                if t.campo == Some(Campo::TotalPaginas) {
                    t.texto = total.to_string();
                }
                let (x, y) = ap(m, (t.x, t.y));
                let (s, giro) = match semejanza(m) {
                    Some((s, g, false)) => (s, g),
                    _ => (k, m[1].atan2(m[0]).to_degrees()),
                };
                let caja = Rect::nuevo(x.min(x + t.ancho * s), y - t.letra.tam * s, t.ancho * s, t.letra.tam * s * 1.2);
                t.x = x;
                t.y = y;
                t.letra.tam *= s;
                t.ancho *= s;
                t.espaciado *= s;
                t.extra_espacio *= s;
                poner(Prim::Texto(t, if giro.abs() < 0.05 { 0.0 } else { giro }), caja);
            }
            Elemento::Rect { rect, relleno, borde } => {
                let borde = trazo_escalado(borde, k);
                if alineada(m) {
                    let mut r = rect_transformado(m, *rect);
                    let caja = r;
                    if let Some(c) = recorte {
                        r = cortar(r, c);
                        if r.ancho <= 0.0 || r.alto <= 0.0 {
                            continue;
                        }
                    }
                    poner(Prim::Rect { rect: r, giro: 0.0, relleno: relleno.clone(), borde }, caja);
                } else if let Some((s, giro, _)) = semejanza(m) {
                    let c = ap(m, (rect.x + rect.ancho / 2.0, rect.y + rect.alto / 2.0));
                    let (w, h) = (rect.ancho * s, rect.alto * s);
                    let r = Rect::nuevo(c.0 - w / 2.0, c.1 - h / 2.0, w, h);
                    poner(Prim::Rect { rect: r, giro, relleno: relleno.clone(), borde }, rect_transformado(m, *rect));
                } else {
                    let f = Figura {
                        inicio: (rect.x, rect.y),
                        tramos: vec![
                            TramoTrayecto::Linea(rect.derecha(), rect.y),
                            TramoTrayecto::Linea(rect.derecha(), rect.abajo()),
                            TramoTrayecto::Linea(rect.x, rect.abajo()),
                        ],
                        cerrada: true,
                        rellenar: true,
                        trazar: true,
                        sombra: Sombra::Ninguna,
                    };
                    let figuras = figuras_transformadas(m, &[f]);
                    let caja = caja_figuras(&figuras);
                    poner(Prim::Trayecto { figuras, relleno: relleno.clone(), borde }, caja);
                }
            }
            Elemento::Linea { desde, hasta, trazo } => {
                let (a, b) = (ap(m, *desde), ap(m, *hasta));
                let caja = caja_de([a, b].into_iter());
                poner(Prim::Linea { desde: a, hasta: b, trazo: Trazo { grosor: trazo.grosor * k, ..*trazo } }, caja);
            }
            Elemento::Imagen { id, rect, recorte: rc, opacidad } => {
                if alineada(m) {
                    let volteo = (m[0] < 0.0, m[3] < 0.0);
                    let mut r = rect_transformado(m, *rect);
                    let caja = r;
                    let mut q = rc.unwrap_or([0.0; 4]);
                    if let Some(c) = recorte
                        && !volteo.0
                        && !volteo.1
                    {
                        let n = cortar(r, c);
                        if n.ancho <= 0.0 || n.alto <= 0.0 {
                            continue;
                        }
                        if n != r && r.ancho > 0.0 && r.alto > 0.0 {
                            // Lo que se quita de la caja, en fracciones de la imagen visible.
                            let (fw, fh) = (1.0 - q[0] - q[2], 1.0 - q[1] - q[3]);
                            q[0] += (n.x - r.x) / r.ancho * fw;
                            q[2] += (r.derecha() - n.derecha()) / r.ancho * fw;
                            q[1] += (n.y - r.y) / r.alto * fh;
                            q[3] += (r.abajo() - n.abajo()) / r.alto * fh;
                            r = n;
                        }
                    }
                    let recorte = (q != [0.0; 4]).then_some(q);
                    poner(Prim::Imagen { id: id.clone(), rect: r, giro: 0.0, volteo, recorte, opacidad: *opacidad }, caja);
                } else {
                    let (s, giro, volteada) = semejanza(m).unwrap_or((k, m[1].atan2(m[0]).to_degrees(), false));
                    let c = ap(m, (rect.x + rect.ancho / 2.0, rect.y + rect.alto / 2.0));
                    let (w, h) = (rect.ancho * s, rect.alto * s);
                    let r = Rect::nuevo(c.0 - w / 2.0, c.1 - h / 2.0, w, h);
                    poner(Prim::Imagen { id: id.clone(), rect: r, giro, volteo: (volteada, false), recorte: *rc, opacidad: *opacidad }, rect_transformado(m, *rect));
                }
            }
            Elemento::Trayecto { figuras, relleno, borde } => {
                let figuras = figuras_transformadas(m, figuras);
                let caja = caja_figuras(&figuras);
                poner(Prim::Trayecto { figuras, relleno: relleno.clone(), borde: trazo_escalado(borde, k) }, caja);
            }
            Elemento::Grupo { transformada, recorte: rg, elementos } => {
                let n = mul(m, transformada);
                let mut r = recorte;
                if let Some(rg) = rg
                    && alineada(&n)
                {
                    let c = rect_transformado(&n, *rg);
                    r = Some(match r {
                        Some(a) => cortar(a, c),
                        None => c,
                    });
                }
                aplanar(elementos, &n, r, efectos, total, out);
            }
            Elemento::Efecto { efectos: ef, elementos } => {
                let mut v = efectos.to_vec();
                v.extend(ef.iter().cloned());
                aplanar(elementos, m, recorte, &v, total, out);
            }
        }
    }
}

// ───────────────────────────── el texto ─────────────────────────────

/// Un trozo de texto horizontal, en la diapositiva.
struct Frag {
    z: usize,
    t: Texto,
}

/// Un renglón: trozos sobre una misma línea base, de izquierda a derecha.
struct Linea {
    frags: Vec<usize>,
    base: f32,
    x0: f32,
    x1: f32,
    tam: f32,
    /// Caracteres del trozo que da la línea base (el más largo: una viñeta puede ir más alta).
    peso: usize,
}

/// Un cuadro de texto: renglones seguidos.
struct Caja {
    lineas: Vec<usize>,
}

/// El formato de un tramo de PowerPoint.
#[derive(Clone, PartialEq)]
struct Formato {
    familia: String,
    tam: f32,
    negrita: bool,
    cursiva: bool,
    color: Color,
    subrayado: Option<Subrayado>,
    tachado: bool,
    enlace: Option<Arc<str>>,
    /// Desplazamiento de la línea base (`baseline`, en milésimas de porcentaje del tamaño).
    sube: i32,
}

/// El nombre de familia que se escribe: el de Office, o el que de verdad está instalado si solo
/// difiere en los espacios («Open Symbol» → «OpenSymbol»).
fn familia_office(f: &str, lib: &Libreria) -> String {
    let n = ucx_fuentes::nombre_office(f);
    if !lib.existe(&n) {
        let junta: String = n.chars().filter(|c| !c.is_whitespace()).collect();
        if junta != n && lib.existe(&junta) {
            return junta;
        }
    }
    n
}

impl Formato {
    fn de(t: &Texto, base: f32, lib: &Libreria) -> Formato {
        let d = base - t.y;
        // Solo los de verdad (índices): una viñeta un poco más alta va en la base del renglón.
        let sube = if d.abs() > 0.1 * t.letra.tam && t.letra.tam > 0.0 { (d / t.letra.tam * 100000.0).round() as i32 } else { 0 };
        Formato {
            sube,
            familia: familia_office(&t.letra.familia, lib),
            tam: (t.letra.tam * 100.0).round() / 100.0,
            negrita: t.letra.negrita,
            cursiva: t.letra.cursiva,
            color: t.color,
            subrayado: t.subrayado,
            tachado: t.tachado,
            enlace: t.enlace.clone(),
        }
    }

    fn letra(&self) -> Letra {
        Letra { familia: Arc::from(self.familia.as_str()), tam: self.tam, negrita: self.negrita, cursiva: self.cursiva }
    }
}

/// Un tramo ya juntado: su texto y la x donde empieza y acaba en el original.
struct Run {
    f: Formato,
    texto: String,
    x0: f32,
    x1: f32,
}

/// ¿Parece una viñeta o un número de lista («•», «1.», «a)»)?
fn es_vineta(s: &str) -> bool {
    let s = s.trim();
    let n = s.chars().count();
    n > 0 && n <= 3 && (s.ends_with('.') || s.ends_with(')') || !s.chars().any(|c| c.is_alphanumeric()))
}

/// Si el texto es de una letra de símbolos con sus códigos privados (U+F020..U+F0FF, las viñetas
/// de Word: «Symbol», «OpenSymbol», «Wingdings»), la familia y el texto con que se escribe: así
/// la viñeta sale igual en PowerPoint (Symbol) y en LibreOffice (que la cambia por OpenSymbol).
fn simbolo_pua(t: &Texto) -> Option<(String, String)> {
    let f: String = t.letra.familia.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    // La viñeta de Word que el lector ya pasó a «•»: vuelve a ser la de Symbol.
    if f.contains("symbol") && t.texto.trim() == "•" {
        return Some(("Symbol".into(), "\u{F0B7}".into()));
    }
    let pua = |c: char| ('\u{F020}'..='\u{F0FF}').contains(&c);
    if !t.texto.chars().any(pua) || !t.texto.chars().all(|c| pua(c) || c.is_whitespace()) {
        return None;
    }
    if f.contains("symbol") {
        Some(("Symbol".into(), t.texto.clone()))
    } else if f.contains("wingdings") || f.contains("webdings") {
        Some((t.letra.familia.trim().to_string(), t.texto.clone()))
    } else {
        None
    }
}

/// Un borde dibujado (de celda, una raya) que impide juntar texto a un lado y al otro:
/// horizontal (`h`) en la y `pos` de `a` a `b`, o vertical en la x `pos`.
#[derive(Debug, Clone, Copy)]
struct Separador {
    h: bool,
    pos: f32,
    a: f32,
    b: f32,
}

fn separadores(piezas: &[Pieza]) -> Vec<Separador> {
    let mut v = Vec::new();
    let mut seg = |p: (f32, f32), q: (f32, f32)| {
        if (p.0 - q.0).abs() < 0.5 && (p.1 - q.1).abs() > 2.0 {
            v.push(Separador { h: false, pos: (p.0 + q.0) / 2.0, a: p.1.min(q.1), b: p.1.max(q.1) });
        } else if (p.1 - q.1).abs() < 0.5 && (p.0 - q.0).abs() > 2.0 {
            v.push(Separador { h: true, pos: (p.1 + q.1) / 2.0, a: p.0.min(q.0), b: p.0.max(q.0) });
        }
    };
    for p in piezas {
        match &p.p {
            Prim::Linea { desde, hasta, .. } => seg(*desde, *hasta),
            Prim::Rect { rect: r, giro, relleno, borde } if *giro == 0.0 => {
                if borde.is_some() {
                    seg((r.x, r.y), (r.derecha(), r.y));
                    seg((r.x, r.abajo()), (r.derecha(), r.abajo()));
                    seg((r.x, r.y), (r.x, r.abajo()));
                    seg((r.derecha(), r.y), (r.derecha(), r.abajo()));
                } else if relleno.is_some() && r.ancho <= 2.0 && r.alto > 2.0 {
                    seg((r.x + r.ancho / 2.0, r.y), (r.x + r.ancho / 2.0, r.abajo()));
                } else if relleno.is_some() && r.alto <= 2.0 && r.ancho > 2.0 {
                    seg((r.x, r.y + r.alto / 2.0), (r.derecha(), r.y + r.alto / 2.0));
                }
            }
            Prim::Trayecto { figuras, borde: Some(_), .. } => {
                for f in figuras {
                    let mut a = f.inicio;
                    for t in &f.tramos {
                        let b = match *t {
                            TramoTrayecto::Linea(x, y) => (x, y),
                            TramoTrayecto::Bezier(_, _, c) => c,
                        };
                        seg(a, b);
                        a = b;
                    }
                }
            }
            _ => {}
        }
    }
    v
}

/// Reparte los trozos en renglones y los renglones en cuadros.
fn agrupar(frags: &[Frag], seps: &[Separador]) -> (Vec<Linea>, Vec<Caja>) {
    let mut lineas: Vec<Linea> = Vec::new();
    for (i, f) in frags.iter().enumerate() {
        let tam = f.t.letra.tam.max(0.1);
        let mut elegida = None;
        for (li, l) in lineas.iter().enumerate().rev().take(12) {
            if (l.base - f.t.y).abs() > 0.2 * tam.min(l.tam) {
                continue;
            }
            let hueco = f.t.x - l.x1;
            let primero = &frags[l.frags[0]].t;
            let limite = if l.frags.len() == 1 && es_vineta(&primero.texto) { 5.0 * tam } else { 1.5 * tam };
            if hueco < -0.3 * tam || hueco > limite {
                continue;
            }
            // Un borde de celda entre los dos: son celdas distintas.
            let corta = seps.iter().any(|s| !s.h && s.pos > l.x1 - 0.5 && s.pos < f.t.x + 0.5 && s.a < f.t.y && s.b > f.t.y - tam * 0.7);
            if corta {
                continue;
            }
            elegida = Some(li);
            break;
        }
        match elegida {
            Some(li) => {
                let l = &mut lineas[li];
                l.frags.push(i);
                l.x1 = l.x1.max(f.t.x + f.t.ancho);
                l.x0 = l.x0.min(f.t.x);
                l.tam = l.tam.max(tam);
                let n = f.t.texto.chars().count();
                if n > l.peso {
                    l.peso = n;
                    l.base = f.t.y;
                }
            }
            None => lineas.push(Linea { frags: vec![i], base: f.t.y, x0: f.t.x, x1: f.t.x + f.t.ancho, tam, peso: f.t.texto.chars().count() }),
        }
    }
    for l in &mut lineas {
        l.frags.sort_by(|a, b| frags[*a].t.x.total_cmp(&frags[*b].t.x));
    }

    // Renglones a cuadros: el siguiente renglón de un cuadro está justo debajo, con letra del
    // mismo tamaño, y alineado a la izquierda, al centro o a la derecha con alguno de los suyos.
    let mut cajas: Vec<Caja> = Vec::new();
    for (li, l) in lineas.iter().enumerate() {
        let mut elegida = None;
        for (ci, c) in cajas.iter().enumerate().rev().take(8) {
            let u = &lineas[*c.lineas.last().unwrap()];
            let dy = l.base - u.base;
            let tam = l.tam.max(u.tam);
            if (l.tam / u.tam - 1.0).abs() > 0.2 || dy < 0.95 * tam.min(l.tam * 1.05) || dy > 2.0 * tam {
                continue;
            }
            // Si el cuadro ya tiene interlineado, el renglón debe seguirlo (o dejar un hueco de
            // párrafo, más grande).
            if c.lineas.len() >= 2 {
                let p = &lineas[c.lineas[c.lineas.len() - 2]];
                let paso = u.base - p.base;
                if dy < paso - 0.5 {
                    continue;
                }
            }
            let solapa = l.x1.min(c_x1(c, &lineas)) - l.x0.max(c_x0(c, &lineas));
            if solapa < 0.3 * (l.x1 - l.x0).min(c_x1(c, &lineas) - c_x0(c, &lineas)) {
                continue;
            }
            let izq = c.lineas.iter().any(|&o| (lineas[o].x0 - l.x0).abs() < 2.0) || (l.x0 > c_x0(c, &lineas) - 2.0 && l.x0 < c_x0(c, &lineas) + 4.0 * tam);
            let cen = c.lineas.iter().any(|&o| ((lineas[o].x0 + lineas[o].x1) - (l.x0 + l.x1)).abs() < 4.0);
            let der = c.lineas.iter().any(|&o| (lineas[o].x1 - l.x1).abs() < 2.0);
            if !(izq || cen || der) {
                continue;
            }
            // Una raya horizontal entre los dos renglones (otra fila de tabla): no.
            let (xa, xb) = (l.x0.max(c_x0(c, &lineas)), l.x1.min(c_x1(c, &lineas)));
            if seps.iter().any(|s| s.h && s.pos > u.base + 0.5 && s.pos < l.base - l.tam * 0.6 && s.a < xb && s.b > xa) {
                continue;
            }
            elegida = Some(ci);
            break;
        }
        match elegida {
            Some(ci) => cajas[ci].lineas.push(li),
            None => cajas.push(Caja { lineas: vec![li] }),
        }
    }
    (lineas, cajas)
}

fn c_x0(c: &Caja, l: &[Linea]) -> f32 {
    c.lineas.iter().map(|&i| l[i].x0).fold(f32::MAX, f32::min)
}
fn c_x1(c: &Caja, l: &[Linea]) -> f32 {
    c.lineas.iter().map(|&i| l[i].x1).fold(f32::MIN, f32::max)
}

/// Junta los trozos de un renglón en tramos de PowerPoint: los del mismo formato seguidos van en
/// uno (con un espacio si lo había entre ellos), y los huecos grandes en un espacio aparte.
fn tramos_de(l: &Linea, frags: &[Frag], lib: &Libreria) -> Vec<Run> {
    let mut v: Vec<Run> = Vec::new();
    for &i in &l.frags {
        let t = &frags[i].t;
        let mut f = Formato::de(t, l.base, lib);
        let texto = match simbolo_pua(t) {
            Some((fam, texto)) => {
                f.familia = fam;
                texto
            }
            None => ucx_fuentes::sin_pua(&t.texto).chars().map(|c| if c.is_control() { ' ' } else { c }).collect(),
        };
        let (x0, x1) = (t.x, t.x + t.ancho);
        if let Some(u) = v.last_mut() {
            let hueco = x0 - u.x1;
            let tam = f.tam.max(u.f.tam);
            let blanco = u.texto.ends_with(char::is_whitespace) || texto.starts_with(char::is_whitespace);
            let espacio = lib.ancho(" ", &u.f.letra()).max(tam * 0.2);
            if hueco < 0.12 * tam || blanco && hueco < espacio {
                // Pegados (o el espacio ya va en el texto).
                if u.f == f {
                    u.texto.push_str(&texto);
                    u.x1 = x1;
                    continue;
                }
            } else if hueco <= espacio * 2.2 + 0.1 * tam {
                // Un espacio (quizá más ancho, como en el justificado).
                if !blanco {
                    u.texto.push(' ');
                }
                u.x1 = x0;
                if u.f == f {
                    u.texto.push_str(&texto);
                    u.x1 = x1;
                    continue;
                }
            } else {
                // Un hueco grande (tabulación, columna): un espacio aparte que lo mide exacto
                // (con la letra de lo que sigue: la de una viñeta puede no estar).
                let mut fe = f.clone();
                fe.sube = 0;
                fe.subrayado = None;
                fe.tachado = false;
                fe.enlace = None;
                let ux1 = u.x1;
                v.push(Run { f: fe, texto: " ".into(), x0: ux1, x1: x0 });
            }
        }
        v.push(Run { f, texto, x0, x1 });
    }
    v
}

/// Los trozos de un tramo con su interletrado. Si el tramo es más ancho de lo natural porque
/// estaba justificado (sobra más de un punto, más de 0,05 pt por letra y más de 0,05 em por
/// espacio), lo que sobra va solo a los
/// espacios (cada racha de espacios en un tramo aparte), como hace el justificado: las palabras
/// no se separan letra a letra y caen en su sitio. (Más tramos, pero el párrafo sigue siendo uno
/// y se edita igual.)
fn repartir(r: &Run, lib: &Libreria) -> Vec<(String, i32)> {
    let n = r.texto.chars().count();
    let espacios = r.texto.trim_end().chars().filter(|c| *c == ' ').count();
    let natural = lib.ancho(&r.texto, &r.f.letra());
    let sobra = (r.x1 - r.x0) - natural;
    if n == 0 || espacios == 0 || sobra < 1.0 || sobra / (n as f32) < 0.05 || sobra / (espacios as f32) < 0.05 * r.f.tam {
        return vec![(r.texto.clone(), interletrado(r, lib))];
    }
    let por = ((sobra / espacios as f32) * 100.0).round() as i32;
    let mut v: Vec<(String, i32)> = Vec::new();
    let fin = r.texto.trim_end().len();
    for (i, c) in r.texto.char_indices() {
        let es = c == ' ' && i < fin;
        match v.last_mut() {
            Some((t, spc)) if (*spc != 0) == es => t.push(c),
            _ => v.push((c.to_string(), if es { por } else { 0 })),
        }
    }
    v
}

/// El interletrado (en centésimas de punto) que hace que el tramo mida lo que medía.
fn interletrado(r: &Run, lib: &Libreria) -> i32 {
    let n = r.texto.chars().count();
    if n == 0 {
        return 0;
    }
    let natural = lib.ancho(&r.texto, &r.f.letra());
    let falta = (r.x1 - r.x0) - natural;
    if falta.abs() < 0.2 {
        return 0;
    }
    let por = (falta / n as f32).clamp(-0.5 * r.f.tam, 4000.0);
    (por * 100.0).round() as i32
}

/// El descenso de un renglón (lo que baja su letra más grande), con las letras que pondrá
/// PowerPoint.
fn descenso(l: &Linea, frags: &[Frag], lib: &Libreria) -> f32 {
    l.frags.iter().map(|&i| lib.metricas(&Formato::de(&frags[i].t, l.base, lib).letra()).descenso).fold(0.0, f32::max)
}

// ───────────────────────────── una diapositiva ─────────────────────────────

struct Diapositiva<'a> {
    lib: &'a Libreria,
    recursos: &'a Recursos,
    medios: &'a mut Medios,
    rels: &'a mut Relaciones,
    n: usize,
    total: usize,
}

impl<'a> Diapositiva<'a> {
    fn nueva(lib: &'a Libreria, recursos: &'a Recursos, medios: &'a mut Medios, rels: &'a mut Relaciones, total: usize) -> Self {
        Diapositiva { lib, recursos, medios, rels, n: 1, total }
    }

    fn id(&mut self) -> usize {
        self.n += 1;
        self.n
    }

    fn escribir(mut self, p: &Pagina, m: Mat, (ancho, alto): (f32, f32)) -> String {
        let mut piezas = Vec::new();
        aplanar(&p.elementos, &m, None, &[], self.total, &mut piezas);
        let mut fondo = p.fondo.clone();
        // Los rectángulos de toda la hoja del principio (un PDF pinta así el fondo) son el fondo
        // de la diapositiva: si fueran formas, se seleccionarían al pinchar en cualquier sitio.
        while let Some(Pieza { p: Prim::Rect { rect, giro, relleno: Some(r), borde: None }, efectos }) = piezas.first()
            && *giro == 0.0
            && efectos.is_empty()
            && rect.x <= 1.0
            && rect.y <= 1.0
            && rect.derecha() >= ancho - 1.0
            && rect.abajo() >= alto - 1.0
            && matches!(r, Relleno::Solido(c) if c.a == 255)
        {
            fondo = Some(r.clone());
            piezas.remove(0);
        }
        let seps = separadores(&piezas);

        // (z, xml) de todo lo que se pinta.
        let mut salida: Vec<(usize, String)> = Vec::new();
        let mut frags: Vec<Frag> = Vec::new();
        for (z, pz) in piezas.iter().enumerate() {
            match &pz.p {
                Prim::Texto(t, giro) if *giro == 0.0 => frags.push(Frag { z, t: t.clone() }),
                Prim::Texto(t, giro) => {
                    let x = self.texto_girado(t, *giro);
                    salida.push((z, x));
                }
                _ => {
                    if let Some(x) = self.forma(pz) {
                        salida.push((z, x));
                    }
                }
            }
        }
        let (lineas, cajas) = agrupar(&frags, &seps);
        for c in &cajas {
            let z = c.lineas.iter().flat_map(|&l| lineas[l].frags.iter().map(|&f| frags[f].z)).max().unwrap_or(0);
            let x = self.cuadro(c, &lineas, &frags);
            salida.push((z, x));
        }
        salida.sort_by_key(|(z, _)| *z);

        let mut s = format!(r#"{XML}<p:sld {NS}><p:cSld>"#);
        if let Some(f) = &fondo {
            let _ = write!(s, "<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>", relleno(f));
        }
        s.push_str(r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#);
        for (_, x) in salida {
            s.push_str(&x);
        }
        s.push_str(r#"</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#);
        s
    }

    /// Las propiedades de un tramo.
    fn rpr(&mut self, f: &Formato, spc: i32, etiqueta: &str) -> String {
        let mut s = format!(r#"<{etiqueta} lang="es-ES" sz="{}""#, ((f.tam * 100.0).round() as i64).clamp(100, 400000));
        s.push_str(if f.negrita { r#" b="1""# } else { r#" b="0""# });
        s.push_str(if f.cursiva { r#" i="1""# } else { r#" i="0""# });
        if let Some(u) = f.subrayado {
            let v = match u {
                Subrayado::Simple => "sng",
                Subrayado::Doble => "dbl",
                Subrayado::Grueso => "heavy",
                Subrayado::Puntos => "dotted",
                Subrayado::Rayas => "dash",
                Subrayado::Ondulado => "wavy",
            };
            let _ = write!(s, r#" u="{v}""#);
        }
        if f.tachado {
            s.push_str(r#" strike="sngStrike""#);
        }
        if spc != 0 {
            let _ = write!(s, r#" spc="{}""#, spc.clamp(-400000, 400000));
        }
        if f.sube != 0 {
            let _ = write!(s, r#" baseline="{}""#, f.sube.clamp(-100000, 100000));
        }
        s.push_str(r#" kern="0" dirty="0">"#);
        s.push_str(&color_solido(f.color));
        let fam = esc(&f.familia);
        let _ = write!(s, r#"<a:latin typeface="{fam}"/><a:ea typeface="{fam}"/><a:cs typeface="{fam}"/>"#);
        if let Some(e) = &f.enlace {
            let rid = self.rels.nueva(R_ENLACE, e, true);
            let _ = write!(s, r#"<a:hlinkClick r:id="{rid}"/>"#);
        }
        let _ = write!(s, "</{etiqueta}>");
        s
    }

    fn cuadro(&mut self, c: &Caja, lineas: &[Linea], frags: &[Frag]) -> String {
        let ls: Vec<&Linea> = c.lineas.iter().map(|&i| &lineas[i]).collect();
        let x0 = ls.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
        let x1 = ls.iter().map(|l| l.x1).fold(f32::MIN, f32::max);
        let descs: Vec<f32> = ls.iter().map(|l| descenso(l, frags, self.lib)).collect();
        let n = ls.len();

        // Alineación: todas las izquierdas iguales → izquierda; si no, centros iguales → centro;
        // derechas iguales → derecha; si no, izquierda con sangrías.
        let igual = |f: &dyn Fn(&Linea) -> f32, tol: f32| ls.iter().all(|l| (f(l) - f(ls[0])).abs() < tol);
        let alin = if n == 1 || igual(&|l| l.x0, 1.5) {
            Alineacion::Izquierda
        } else if igual(&|l| (l.x0 + l.x1) / 2.0, 2.0) {
            Alineacion::Centro
        } else if igual(&|l| l.x1, 1.5) && !igual(&|l| l.x0, 1.5) && ls.iter().skip(1).all(|l| (l.x0 - ls[1].x0).abs() >= 1.5 || n == 2) {
            Alineacion::Derecha
        } else {
            Alineacion::Izquierda
        };
        let algn = match alin {
            Alineacion::Centro => "ctr",
            Alineacion::Derecha => "r",
            _ => "l",
        };
        // ¿Justificado? (la mayoría de los renglones acaban en la derecha del cuadro)
        let llenos = ls.iter().filter(|l| (l.x1 - x1).abs() < 2.0).count();
        let justificado = n >= 3 && llenos * 2 >= n;

        // Los párrafos: (renglón inicial, renglón final, desplazamiento de la primera, de las
        // demás, paso entre renglones).
        struct P {
            desde: usize,
            hasta: usize,
            primera: f32,
            resto: Option<f32>,
            paso: Option<f32>,
        }
        let mut ps: Vec<P> = Vec::new();
        for (i, l) in ls.iter().enumerate() {
            let off = if alin == Alineacion::Izquierda { l.x0 - x0 } else { 0.0 };
            if let Some(p) = ps.last_mut() {
                let dy = l.base - ls[i - 1].base;
                let mut sigue = true;
                if let Some(r) = p.resto
                    && (r - off).abs() >= 1.0
                {
                    sigue = false;
                }
                if p.resto.is_none() && alin == Alineacion::Izquierda && off > p.primera + 1.0 {
                    // Más metido que la primera: es otro párrafo (la sangría francesa de una
                    // lista empieza con viñeta y ya va aparte).
                    sigue = false;
                }
                if let Some(paso) = p.paso
                    && (paso - dy).abs() > 0.5
                {
                    sigue = false;
                }
                if justificado && (ls[i - 1].x1 - x1).abs() >= 2.0 {
                    sigue = false;
                }
                let primero = &frags[l.frags[0]].t.texto;
                if es_vineta(primero) && l.frags.len() > 1 {
                    sigue = false;
                }
                if sigue {
                    p.hasta = i;
                    p.resto.get_or_insert(off);
                    p.paso.get_or_insert(dy);
                    continue;
                }
            }
            ps.push(P { desde: i, hasta: i, primera: off, resto: None, paso: None });
        }

        // El paso (interlineado exacto) de cada párrafo; uno de un renglón usa el de los otros o
        // 1,2 veces su letra (sin pasar del hueco que tiene encima).
        let paso_general = ps.iter().find_map(|p| p.paso);
        let pasos: Vec<f32> = ps
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let mut x = p.paso.or(paso_general).unwrap_or(ls[p.desde].tam * 1.2);
                if k > 0 {
                    let dy = ls[p.desde].base - ls[p.desde - 1].base;
                    x = x.min(dy);
                }
                x.max(1.0)
            })
            .collect();

        // La cima: la primera línea base cae a `paso - descenso` de ella.
        let tope = ls[0].base - pasos[0] + descs[0] - AJUSTE_BASE * ls[0].tam;
        let alto = (ls[n - 1].base + descs[n - 1] - tope).max(1.0);
        let ancho = (x1 - x0).max(1.0);

        let mut cuerpo = String::new();
        for (k, p) in ps.iter().enumerate() {
            cuerpo.push_str("<a:p><a:pPr");
            if alin == Alineacion::Izquierda {
                let resto = p.resto.unwrap_or(p.primera).max(0.0);
                let sangria = p.primera - resto;
                if resto > 0.0 {
                    let _ = write!(cuerpo, r#" marL="{}""#, emu(resto));
                } else {
                    cuerpo.push_str(r#" marL="0""#);
                }
                let _ = write!(cuerpo, r#" indent="{}""#, emu(sangria));
            } else {
                cuerpo.push_str(r#" marL="0" indent="0""#);
            }
            let _ = write!(cuerpo, r#" algn="{algn}"><a:lnSpc><a:spcPts val="{}"/></a:lnSpc>"#, spc_pts(pasos[k]));
            let antes = if k > 0 {
                let dy = ls[p.desde].base - ls[p.desde - 1].base;
                // El renglón anterior acaba `descenso` bajo su base; este empieza `paso - descenso` sobre la suya.
                (dy - pasos[k] - (descs[p.desde - 1] - descs[p.desde])).max(0.0)
            } else {
                0.0
            };
            let _ = write!(cuerpo, r#"<a:spcBef><a:spcPts val="{}"/></a:spcBef><a:spcAft><a:spcPts val="0"/></a:spcAft><a:buNone/></a:pPr>"#, spc_pts(antes));
            let mut ultimo: Option<Formato> = None;
            for i in p.desde..=p.hasta {
                if i > p.desde {
                    let f = ultimo.clone().unwrap_or_else(|| Formato::de(&frags[ls[i].frags[0]].t, ls[i].base, self.lib));
                    let rpr = self.rpr(&Formato { enlace: None, ..f }, 0, "a:rPr");
                    let _ = write!(cuerpo, "<a:br>{rpr}</a:br>");
                }
                for r in tramos_de(ls[i], frags, self.lib) {
                    for (texto, spc) in repartir(&r, self.lib) {
                        let rpr = self.rpr(&r.f, spc, "a:rPr");
                        let _ = write!(cuerpo, "<a:r>{rpr}<a:t>{}</a:t></a:r>", esc(&texto));
                    }
                    ultimo = Some(r.f);
                }
            }
            let f = ultimo.unwrap_or_else(|| Formato::de(&frags[ls[p.desde].frags[0]].t, ls[p.desde].base, self.lib));
            let fin = self.rpr(&Formato { enlace: None, ..f }, 0, "a:endParaRPr");
            cuerpo.push_str(&fin);
            cuerpo.push_str("</a:p>");
        }
        let id = self.id();
        let texto: String = ls.iter().flat_map(|l| l.frags.iter().map(|&f| frags[f].t.texto.as_str())).collect::<String>();
        let nombre: String = texto.chars().take(30).collect();
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Texto {id}" descr="{}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr vert="horz" wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" rtlCol="0" anchor="t" anchorCtr="0"><a:noAutofit/></a:bodyPr><a:lstStyle/>{cuerpo}</p:txBody></p:sp>"#,
            esc(&nombre),
            emu(x0),
            emu(tope),
            emu(ancho),
            emu(alto)
        )
    }

    /// Un texto girado: un cuadro de un renglón, girado alrededor de su centro.
    fn texto_girado(&mut self, t: &Texto, giro: f32) -> String {
        let f = Formato::de(t, t.y, self.lib);
        let desc = self.lib.metricas(&f.letra()).descenso;
        let paso = f.tam * 1.2;
        let (w, h) = (t.ancho.max(1.0), paso);
        // Centro del cuadro sin girar, respecto al origen (x, base): (w/2, desc - h/2).
        let (cx, cy) = (w / 2.0, desc - h / 2.0 - AJUSTE_BASE * f.tam);
        let (s, c) = giro.to_radians().sin_cos();
        let centro = (t.x + cx * c - cy * s, t.y + cx * s + cy * c);
        let run = Run { f: f.clone(), texto: ucx_fuentes::sin_pua(&t.texto).into_owned(), x0: 0.0, x1: t.ancho };
        let spc = interletrado(&run, self.lib);
        let rpr = self.rpr(&f, spc, "a:rPr");
        let fin = self.rpr(&Formato { enlace: None, ..f }, 0, "a:endParaRPr");
        let id = self.id();
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Texto {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm rot="{}"><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr vert="horz" wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" rtlCol="0" anchor="t" anchorCtr="0"><a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:pPr marL="0" indent="0" algn="l"><a:lnSpc><a:spcPts val="{}"/></a:lnSpc><a:spcBef><a:spcPts val="0"/></a:spcBef><a:buNone/></a:pPr><a:r>{rpr}<a:t>{}</a:t></a:r>{fin}</a:p></p:txBody></p:sp>"#,
            angulo(giro),
            emu(centro.0 - w / 2.0),
            emu(centro.1 - h / 2.0),
            emu(w),
            emu(h),
            spc_pts(paso),
            esc(&run.texto)
        )
    }

    fn forma(&mut self, pz: &Pieza) -> Option<String> {
        let efectos = efectos_xml(&pz.efectos);
        match &pz.p {
            Prim::Texto(..) => None,
            Prim::Rect { rect, giro, relleno: rl, borde } => {
                let id = self.id();
                Some(format!(
                    r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Rectángulo {id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{}{}{efectos}</p:spPr></p:sp>"#,
                    xfrm(*rect, *giro, (false, false)),
                    rl.as_ref().map(relleno).unwrap_or_else(|| "<a:noFill/>".into()),
                    linea(borde.as_ref()),
                ))
            }
            Prim::Linea { desde, hasta, trazo } => {
                let r = Rect::nuevo(desde.0.min(hasta.0), desde.1.min(hasta.1), (desde.0 - hasta.0).abs(), (desde.1 - hasta.1).abs());
                let volteo = (hasta.0 < desde.0, hasta.1 < desde.1);
                let id = self.id();
                Some(format!(
                    r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{id}" name="Línea {id}"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{}<a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:noFill/>{}{efectos}</p:spPr></p:cxnSp>"#,
                    xfrm(r, 0.0, volteo),
                    linea(Some(trazo)),
                ))
            }
            Prim::Imagen { id: img, rect, giro, volteo, recorte, opacidad } => {
                let nombre = self.medios.nombre(img, self.recursos)?;
                let rid = self.rels.nueva(R_IMAGEN, &format!("../media/{nombre}"), false);
                let mut blip = format!(r#"<a:blip r:embed="{rid}">"#);
                if *opacidad < 0.999 {
                    let _ = write!(blip, r#"<a:alphaModFix amt="{}"/>"#, (opacidad.clamp(0.0, 1.0) * 100000.0).round() as i64);
                }
                blip.push_str("</a:blip>");
                if let Some(q) = recorte {
                    let v = |f: f32| (f * 100000.0).round() as i64;
                    let _ = write!(blip, r#"<a:srcRect l="{}" t="{}" r="{}" b="{}"/>"#, v(q[0]), v(q[1]), v(q[2]), v(q[3]));
                }
                let id = self.id();
                Some(format!(
                    r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Imagen {id}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{efectos}</p:spPr></p:pic>"#,
                    xfrm(*rect, *giro, *volteo)
                ))
            }
            Prim::Trayecto { figuras, relleno: rl, borde } => {
                let caja = caja_figuras(figuras);
                let geo = geometria(figuras, caja, rl.is_some(), borde.is_some())?;
                let id = self.id();
                Some(format!(
                    r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Forma libre {id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}{geo}{}{}{efectos}</p:spPr></p:sp>"#,
                    xfrm(caja, 0.0, (false, false)),
                    rl.as_ref().map(relleno).unwrap_or_else(|| "<a:noFill/>".into()),
                    linea(borde.as_ref()),
                ))
            }
        }
    }
}

// ───────────────────────────── DrawingML ─────────────────────────────

fn spc_pts(pt: f32) -> i64 {
    ((pt * 100.0).round() as i64).clamp(0, 158400)
}

/// Grados (en el sentido de las agujas) a sesenta milésimas, en 0..360.
fn angulo(g: f32) -> i64 {
    ((g.rem_euclid(360.0) * 60000.0).round() as i64) % 21600000
}

fn xfrm(r: Rect, giro: f32, volteo: (bool, bool)) -> String {
    let mut s = String::from("<a:xfrm");
    if giro != 0.0 {
        let _ = write!(s, r#" rot="{}""#, angulo(giro));
    }
    if volteo.0 {
        s.push_str(r#" flipH="1""#);
    }
    if volteo.1 {
        s.push_str(r#" flipV="1""#);
    }
    let _ = write!(s, r#"><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#, emu(r.x), emu(r.y), emu(r.ancho).max(0), emu(r.alto).max(0));
    s
}

fn color(c: Color) -> String {
    if c.a < 255 {
        format!(r#"<a:srgbClr val="{}"><a:alpha val="{}"/></a:srgbClr>"#, hex(c), (c.a as i64 * 100000 / 255))
    } else {
        format!(r#"<a:srgbClr val="{}"/>"#, hex(c))
    }
}

fn color_solido(c: Color) -> String {
    format!("<a:solidFill>{}</a:solidFill>", color(c))
}

fn relleno(r: &Relleno) -> String {
    let paradas = |p: &[(f32, Color)]| {
        let mut s = String::from("<a:gsLst>");
        for (pos, c) in p {
            let _ = write!(s, r#"<a:gs pos="{}">{}</a:gs>"#, (pos.clamp(0.0, 1.0) * 100000.0).round() as i64, color(*c));
        }
        s.push_str("</a:gsLst>");
        s
    };
    match r {
        Relleno::Solido(c) => color_solido(*c),
        Relleno::Lineal { paradas: p, .. } | Relleno::Radial { paradas: p } if p.len() < 2 => {
            color_solido(p.first().map(|x| x.1).unwrap_or(Color::BLANCO))
        }
        Relleno::Lineal { paradas: p, angulo: a } => {
            format!(r#"<a:gradFill flip="none" rotWithShape="1">{}<a:lin ang="{}" scaled="0"/></a:gradFill>"#, paradas(p), angulo(*a))
        }
        Relleno::Radial { paradas: p } => format!(
            r#"<a:gradFill flip="none" rotWithShape="1">{}<a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path></a:gradFill>"#,
            paradas(p)
        ),
    }
}

fn linea(t: Option<&Trazo>) -> String {
    let Some(t) = t else { return "<a:ln><a:noFill/></a:ln>".into() };
    let w = emu(t.grosor).max(3175);
    let guion = match t.discontinuo {
        Discontinuo::Solida => "",
        Discontinuo::Rayas => r#"<a:prstDash val="dash"/>"#,
        Discontinuo::Puntos => r#"<a:prstDash val="sysDot"/>"#,
        Discontinuo::RayaPunto => r#"<a:prstDash val="dashDot"/>"#,
    };
    format!(r#"<a:ln w="{w}" cap="flat">{}{guion}<a:miter lim="800000"/></a:ln>"#, color_solido(t.color))
}

fn efectos_xml(e: &[Efecto]) -> String {
    if e.is_empty() {
        return String::new();
    }
    let (mut glow, mut dentro, mut fuera, mut suave) = (String::new(), String::new(), String::new(), String::new());
    let dist_dir = |dx: f32, dy: f32| (emu(dx.hypot(dy)), angulo(dy.atan2(dx).to_degrees()));
    for e in e {
        match *e {
            Efecto::SombraExterior { color: c, desenfoque, dx, dy, escala, sesgo, ancla } if fuera.is_empty() => {
                let (d, dir) = dist_dir(dx, dy);
                let algn = match ((ancla.0 * 2.0).round() as i32, (ancla.1 * 2.0).round() as i32) {
                    (0, 0) => "tl",
                    (1, 0) => "t",
                    (2, 0) => "tr",
                    (0, 1) => "l",
                    (2, 1) => "r",
                    (0, 2) => "bl",
                    (1, 2) => "b",
                    (2, 2) => "br",
                    _ => "ctr",
                };
                fuera = format!(
                    r#"<a:outerShdw blurRad="{}" dist="{d}" dir="{dir}" sx="{}" sy="{}" kx="{}" ky="{}" algn="{algn}" rotWithShape="0">{}</a:outerShdw>"#,
                    emu(desenfoque).max(0),
                    (escala.0 * 100000.0).round() as i64,
                    (escala.1 * 100000.0).round() as i64,
                    (sesgo.0 * 60000.0).round() as i64,
                    (sesgo.1 * 60000.0).round() as i64,
                    color(c)
                );
            }
            Efecto::SombraInterior { color: c, desenfoque, dx, dy } if dentro.is_empty() => {
                let (d, dir) = dist_dir(dx, dy);
                dentro = format!(r#"<a:innerShdw blurRad="{}" dist="{d}" dir="{dir}">{}</a:innerShdw>"#, emu(desenfoque).max(0), color(c));
            }
            Efecto::Brillo { color: c, radio } if glow.is_empty() => glow = format!(r#"<a:glow rad="{}">{}</a:glow>"#, emu(radio).max(0), color(c)),
            Efecto::BordeSuave { radio } if suave.is_empty() => suave = format!(r#"<a:softEdge rad="{}"/>"#, emu(radio).max(0)),
            _ => {}
        }
    }
    format!("<a:effectLst>{glow}{dentro}{fuera}{suave}</a:effectLst>")
}

/// La geometría libre de un trayecto, relativa a su caja. Las figuras seguidas con las mismas
/// banderas (rellenar, trazar, tinte) van en un mismo `a:path` (así los agujeros se respetan).
fn geometria(figuras: &[Figura], caja: Rect, con_relleno: bool, con_borde: bool) -> Option<String> {
    let (w, h) = (emu(caja.ancho).max(1), emu(caja.alto).max(1));
    let pt = |p: (f32, f32)| format!(r#"<a:pt x="{}" y="{}"/>"#, (emu(p.0 - caja.x)).clamp(0, w), (emu(p.1 - caja.y)).clamp(0, h));
    let mut caminos = String::new();
    let mut actual: Option<((bool, bool, Sombra), String)> = None;
    let cerrar = |a: Option<((bool, bool, Sombra), String)>, caminos: &mut String| {
        if let Some(((rellenar, trazar, sombra), cuerpo)) = a {
            let fill = if !rellenar || !con_relleno {
                r#" fill="none""#
            } else {
                match sombra {
                    Sombra::Oscura => r#" fill="darken""#,
                    Sombra::OscuraSuave => r#" fill="darkenLess""#,
                    Sombra::Clara => r#" fill="lighten""#,
                    Sombra::ClaraSuave => r#" fill="lightenLess""#,
                    _ => "",
                }
            };
            let stroke = if trazar && con_borde { "" } else { r#" stroke="0""# };
            let _ = write!(caminos, r#"<a:path w="{w}" h="{h}"{fill}{stroke}>{cuerpo}</a:path>"#);
        }
    };
    for f in figuras {
        if f.tramos.is_empty() {
            continue;
        }
        let clave = (f.rellenar, f.trazar, if f.sombra == Sombra::Aparte { Sombra::Ninguna } else { f.sombra });
        let aparte = f.sombra == Sombra::Aparte;
        if actual.as_ref().is_none_or(|(k, _)| *k != clave) || aparte {
            cerrar(actual.take(), &mut caminos);
            actual = Some((clave, String::new()));
        }
        let cuerpo = &mut actual.as_mut().unwrap().1;
        let _ = write!(cuerpo, "<a:moveTo>{}</a:moveTo>", pt(f.inicio));
        for t in &f.tramos {
            match *t {
                TramoTrayecto::Linea(x, y) => {
                    let _ = write!(cuerpo, "<a:lnTo>{}</a:lnTo>", pt((x, y)));
                }
                TramoTrayecto::Bezier(a, b, c) => {
                    let _ = write!(cuerpo, "<a:cubicBezTo>{}{}{}</a:cubicBezTo>", pt(a), pt(b), pt(c));
                }
            }
        }
        if f.cerrada {
            cuerpo.push_str("<a:close/>");
        }
    }
    cerrar(actual.take(), &mut caminos);
    if caminos.is_empty() {
        return None;
    }
    Some(format!(r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst>{caminos}</a:pathLst></a:custGeom>"#))
}

fn tema() -> String {
    format!(
        r#"{XML}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Universal Converter PROMAX"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="12700" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="19050" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Read;

    fn texto(x: f32, y: f32, s: &str, ancho: f32) -> Elemento {
        Elemento::Texto(Texto {
            x,
            y,
            letra: Letra::nueva("Calibri", 12.0),
            color: Color::NEGRO,
            texto: s.into(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho,
            campo: None,
            enlace: None,
        })
    }

    fn hojas(elementos: Vec<Elemento>) -> Hojas {
        let p = Pagina { ancho: 720.0, alto: 540.0, fondo: None, elementos, numero: 1 };
        Hojas { paginas: vec![Arc::new(p)], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Default::default() }
    }

    fn leer_zip(b: &[u8]) -> HashMap<String, String> {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).expect("zip válido");
        let mut m = HashMap::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut s = Vec::new();
            f.read_to_end(&mut s).unwrap();
            m.insert(f.name().to_string(), String::from_utf8_lossy(&s).into_owned());
        }
        m
    }

    /// Comprobación mínima de que un XML está bien formado (etiquetas equilibradas).
    fn bien_formado(x: &str) -> bool {
        let mut pila: Vec<&str> = Vec::new();
        let mut resto = x;
        while let Some(i) = resto.find('<') {
            resto = &resto[i + 1..];
            let fin = resto.find('>').unwrap();
            let etiqueta = &resto[..fin];
            resto = &resto[fin + 1..];
            if etiqueta.starts_with('?') || etiqueta.starts_with('!') || etiqueta.ends_with('/') {
                continue;
            }
            let nombre = etiqueta.trim_start_matches('/').split_whitespace().next().unwrap();
            if etiqueta.starts_with('/') {
                if pila.pop() != Some(nombre) {
                    return false;
                }
            } else {
                pila.push(nombre);
            }
        }
        pila.is_empty()
    }

    #[test]
    fn el_paquete_tiene_todas_sus_partes_y_esta_bien_formado() {
        let mut els = vec![
            Elemento::Rect { rect: Rect::nuevo(10.0, 10.0, 100.0, 50.0), relleno: Some(Relleno::Solido(Color::rgb(200, 0, 0))), borde: Some(Trazo::solido(Color::NEGRO, 1.0)) },
            Elemento::Linea { desde: (100.0, 200.0), hasta: (10.0, 150.0), trazo: Trazo::solido(Color::NEGRO, 0.5) },
            Elemento::Trayecto {
                figuras: vec![Figura {
                    inicio: (0.0, 0.0),
                    tramos: vec![TramoTrayecto::Linea(50.0, 0.0), TramoTrayecto::Bezier((60.0, 10.0), (60.0, 40.0), (50.0, 50.0))],
                    cerrada: true,
                    rellenar: true,
                    trazar: true,
                    sombra: Sombra::Ninguna,
                }],
                relleno: Some(Relleno::Lineal { paradas: vec![(0.0, Color::BLANCO), (1.0, Color::NEGRO)], angulo: 90.0 }),
                borde: None,
            },
            Elemento::Grupo { transformada: [0.0, 1.0, -1.0, 0.0, 300.0, 300.0], recorte: None, elementos: vec![texto(0.0, 0.0, "girado & <raro>", 60.0)] },
        ];
        els.push(texto(100.0, 300.0, "Hola", 24.0));
        els.push(texto(127.0, 300.0, "mundo", 33.0));
        if let Some(Elemento::Texto(t)) = els.last_mut() {
            t.enlace = Some(Arc::from("https://ejemplo.com/?a=1&b=2"));
        }
        els.push(texto(300.0, 300.0, "línea\ncon control", 60.0));
        els.push(texto(100.0, 314.4, "segunda línea", 70.0));
        let b = hojas_a_pptx(&hojas(els), Libreria::global()).unwrap();
        let z = leer_zip(&b);
        for p in [
            "[Content_Types].xml",
            "_rels/.rels",
            "ppt/presentation.xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/slides/slide1.xml",
            "ppt/slides/_rels/slide1.xml.rels",
            "ppt/slideMasters/slideMaster1.xml",
            "ppt/slideLayouts/slideLayout1.xml",
            "ppt/theme/theme1.xml",
            "ppt/presProps.xml",
            "ppt/viewProps.xml",
            "ppt/tableStyles.xml",
        ] {
            assert!(z.contains_key(p), "falta {p}");
        }
        for (n, x) in &z {
            if n.ends_with(".xml") || n.ends_with(".rels") {
                assert!(bien_formado(x), "mal formado: {n}");
            }
        }
        let s = &z["ppt/slides/slide1.xml"];
        // Los dos trozos del renglón van en un tramo y los dos renglones en un cuadro.
        assert!(s.contains("<a:t>Hola </a:t>"), "{s}");
        assert!(s.contains("<a:hlinkClick r:id=\"rId2\"/>"), "{s}");
        assert!(z["ppt/slides/_rels/slide1.xml.rels"].contains(r#"Target="https://ejemplo.com/?a=1&amp;b=2" TargetMode="External""#));
        assert!(s.contains("<a:t>línea con control</a:t>"), "{s}");
        assert!(s.contains("<a:br>"), "{s}");
        assert!(s.contains("girado &amp; &lt;raro&gt;"));
        assert!(s.contains(r#"rot="5400000""#), "{s}");
        assert!(s.contains("<a:cubicBezTo>"));
        assert!(s.contains("prst=\"line\""));
        assert!(z["ppt/presentation.xml"].contains(r#"<p:sldSz cx="9144000" cy="6858000"/>"#));
    }

    #[test]
    fn el_tamano_de_diapositiva_respeta_los_limites() {
        let (w, h) = tamano_admitido(10000.0, 500.0);
        assert!(w <= LADO_MAXIMO + 0.01 && h >= LADO_MINIMO - 0.01);
        assert!((w / h - 20.0).abs() < 0.1);
        let (w, h) = tamano_admitido(30.0, 600.0);
        assert!(w >= LADO_MINIMO - 0.01 && h <= LADO_MAXIMO + 0.01);
    }

    #[test]
    fn sin_hojas_tambien_es_un_paquete_valido() {
        let h = Hojas { paginas: vec![], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Default::default() };
        let z = leer_zip(&hojas_a_pptx(&h, Libreria::global()).unwrap());
        assert!(bien_formado(&z["ppt/presentation.xml"]));
    }

    /// Una hoja sintética con texto girado, formas giradas y sesgadas, degradados y efectos: su
    /// `.pptx` y su PDF (el escritor de PDF del conversor) para compararlos a ojo.
    #[test]
    #[ignore]
    fn giros_a_pptx() {
        let d = std::env::var("UCX_PRUEBAS").unwrap_or_else(|_| "/tmp/claude-0/-home-user-universal-converter-PROMAX/c71289d1-635b-5d11-99ff-47559d740c82/scratchpad".into());
        let mut els = Vec::new();
        for (i, g) in [0.0f32, 90.0, -90.0, 45.0, 180.0].iter().enumerate() {
            let (s, c) = g.to_radians().sin_cos();
            let mut t = texto(0.0, 0.0, "Girado", 50.0);
            if let Elemento::Texto(t) = &mut t {
                t.letra = Letra::nueva("Arial", 14.0);
                t.ancho = Libreria::global().ancho("Girado", &t.letra);
            }
            let caja = Elemento::Rect { rect: Rect::nuevo(0.0, -12.0, 60.0, 16.0), relleno: None, borde: Some(Trazo::solido(Color::rgb(200, 0, 0), 0.5)) };
            els.push(Elemento::Grupo { transformada: [c, s, -s, c, 80.0 + i as f32 * 120.0, 120.0], recorte: None, elementos: vec![caja, t] });
        }
        let estrella = Figura {
            inicio: (50.0, 0.0),
            tramos: vec![TramoTrayecto::Linea(61.0, 35.0), TramoTrayecto::Linea(98.0, 35.0), TramoTrayecto::Linea(68.0, 57.0), TramoTrayecto::Linea(79.0, 91.0), TramoTrayecto::Linea(50.0, 70.0), TramoTrayecto::Linea(21.0, 91.0), TramoTrayecto::Linea(32.0, 57.0), TramoTrayecto::Linea(2.0, 35.0), TramoTrayecto::Linea(39.0, 35.0)],
            cerrada: true,
            rellenar: true,
            trazar: true,
            sombra: Sombra::Ninguna,
        };
        els.push(Elemento::Grupo {
            transformada: [1.0, 0.0, 0.4, 1.0, 60.0, 250.0],
            recorte: None,
            elementos: vec![Elemento::Rect { rect: Rect::nuevo(0.0, 0.0, 120.0, 80.0), relleno: Some(Relleno::Lineal { paradas: vec![(0.0, Color::rgb(0, 80, 200)), (1.0, Color::rgb(255, 200, 0))], angulo: 0.0 }), borde: None }],
        });
        els.push(Elemento::Efecto {
            efectos: vec![Efecto::SombraExterior { color: Color::rgb(0, 0, 0).con_alfa(0.5), desenfoque: 4.0, dx: 4.0, dy: 4.0, escala: (1.0, 1.0), sesgo: (0.0, 0.0), ancla: (0.0, 0.0) }],
            elementos: vec![Elemento::Trayecto { figuras: vec![estrella], relleno: Some(Relleno::Radial { paradas: vec![(0.0, Color::rgb(255, 255, 0)), (1.0, Color::rgb(255, 0, 0))] }), borde: Some(Trazo::solido(Color::NEGRO, 1.5)) }],
        });
        if let Some(Elemento::Efecto { elementos, .. }) = els.last_mut() {
            elementos[0].trasladar(300.0, 250.0);
        }
        els.push(Elemento::Grupo {
            transformada: [0.866, 0.5, -0.5, 0.866, 520.0, 260.0],
            recorte: None,
            elementos: vec![Elemento::Rect { rect: Rect::nuevo(0.0, 0.0, 100.0, 50.0), relleno: Some(Relleno::Solido(Color::rgb(0, 150, 80))), borde: Some(Trazo { color: Color::NEGRO, grosor: 2.0, discontinuo: Discontinuo::Rayas }) }],
        });
        let h = hojas(els);
        std::fs::create_dir_all(format!("{d}/pptx")).unwrap();
        std::fs::write(format!("{d}/pptx/giros.pptx"), hojas_a_pptx(&h, Libreria::global()).unwrap()).unwrap();
        std::fs::write(format!("{d}/pptx/giros.pdf"), ucx_pdf::hojas_a_pdf(&h, Libreria::global()).unwrap()).unwrap();
    }

    /// De los PDF de prueba a `.pptx` (en `pptx/` del directorio de trabajo); para mirarlos a ojo
    /// tras pasarlos a PDF con LibreOffice.
    #[test]
    #[ignore]
    fn pdf_de_prueba_a_pptx() {
        let d = std::env::var("UCX_PRUEBAS").unwrap_or_else(|_| "/tmp/claude-0/-home-user-universal-converter-PROMAX/c71289d1-635b-5d11-99ff-47559d740c82/scratchpad".into());
        std::fs::create_dir_all(format!("{d}/pptx")).unwrap();
        for n in ["lo_informe", "lo_avance"] {
            let Ok(b) = std::fs::read(format!("{d}/{n}.pdf")) else { continue };
            let h = ucx_pdf::pdf_a_hojas(&b, &Default::default()).unwrap();
            let x = hojas_a_pptx(&h, Libreria::global()).unwrap();
            std::fs::write(format!("{d}/pptx/{n}.pptx"), &x).unwrap();
            let doc = ucx_pdf::analizar(&h);
            let x = documento_a_pptx(&doc, Libreria::global()).unwrap();
            std::fs::write(format!("{d}/pptx/{n}_doc.pptx"), &x).unwrap();
            // Sin la hoja original: rehecha desde los bloques.
            let mut doc = doc;
            for h in &mut doc.hojas {
                h.original = None;
            }
            let x = documento_a_pptx(&doc, Libreria::global()).unwrap();
            std::fs::write(format!("{d}/pptx/{n}_flujo.pptx"), &x).unwrap();
        }
    }
}
