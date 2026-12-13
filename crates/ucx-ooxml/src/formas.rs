//! **Formas de DrawingML** que comparten PowerPoint y Word: aplanar los elementos de una hoja
//! (grupos con transformada, efectos) en piezas con coordenadas de la hoja y escribirlas como
//! `a:prstGeom` / `a:custGeom` con su relleno, su trazo y sus efectos. Para Word, además, se
//! reconocen las formas sencillas de un dibujo (rectángulos, rectángulos redondeados, elipses,
//! líneas con punta de flecha) para escribirlas como formas de Word (`wps:wsp`) editables en vez
//! de como una imagen.

use std::fmt::Write as _;
use std::sync::Arc;

use ucx_modelo::{Campo, Color, Discontinuo, Efecto, Elemento, Figura, Rect, Relleno, Sombra, Texto, TramoTrayecto, Trazo, hex};

use crate::emu;

// ───────────────────────────── aplanar ─────────────────────────────

pub(crate) type Mat = [f32; 6];

/// `m ∘ n`: primero `n`, luego `m`.
pub(crate) fn mul(m: &Mat, n: &Mat) -> Mat {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

pub(crate) fn ap(m: &Mat, p: (f32, f32)) -> (f32, f32) {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

/// Sin giro ni sesgo (solo escala, quizá negativa, y traslado).
pub(crate) fn alineada(m: &Mat) -> bool {
    m[1].abs() < 1e-4 * (m[0].abs() + m[3].abs()) && m[2].abs() < 1e-4 * (m[0].abs() + m[3].abs())
}

/// Giro, escala uniforme y quizá volteo: `(escala, giro en grados, volteada)`. `None` si sesga
/// o deforma.
pub(crate) fn semejanza(m: &Mat) -> Option<(f32, f32, bool)> {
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

pub(crate) fn escala_media(m: &Mat) -> f32 {
    (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
}

pub(crate) fn cortar(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.derecha().min(b.derecha());
    let y1 = a.abajo().min(b.abajo());
    Rect::nuevo(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

pub(crate) fn rect_transformado(m: &Mat, r: Rect) -> Rect {
    let ps = [ap(m, (r.x, r.y)), ap(m, (r.derecha(), r.y)), ap(m, (r.x, r.abajo())), ap(m, (r.derecha(), r.abajo()))];
    caja_de(ps.iter().copied())
}

pub(crate) fn caja_de(ps: impl Iterator<Item = (f32, f32)>) -> Rect {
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

pub(crate) fn se_tocan(a: Rect, b: Rect) -> bool {
    a.x <= b.derecha() && b.x <= a.derecha() && a.y <= b.abajo() && b.y <= a.abajo()
}

/// Una cosa ya en coordenadas de la diapositiva.
#[derive(Debug, Clone)]
pub(crate) enum Prim {
    /// Un texto (x, línea base, tamaño y ancho ya escalados) y su giro en grados.
    Texto(Texto, f32),
    /// Un rectángulo (sin girar) y su giro alrededor del centro.
    Rect { rect: Rect, giro: f32, relleno: Option<Relleno>, borde: Option<Trazo> },
    Linea { desde: (f32, f32), hasta: (f32, f32), trazo: Trazo },
    Imagen { id: Arc<str>, rect: Rect, giro: f32, volteo: (bool, bool), recorte: Option<[f32; 4]>, opacidad: f32 },
    Trayecto { figuras: Vec<Figura>, relleno: Option<Relleno>, borde: Option<Trazo> },
}

#[derive(Debug, Clone)]
pub(crate) struct Pieza {
    pub p: Prim,
    pub efectos: Vec<Efecto>,
}

pub(crate) fn trazo_escalado(t: &Option<Trazo>, k: f32) -> Option<Trazo> {
    t.map(|t| Trazo { grosor: t.grosor * k, ..t })
}

pub(crate) fn efectos_escalados(e: &[Efecto], k: f32) -> Vec<Efecto> {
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

pub(crate) fn figuras_transformadas(m: &Mat, f: &[Figura]) -> Vec<Figura> {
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

pub(crate) fn caja_figuras(f: &[Figura]) -> Rect {
    caja_de(f.iter().flat_map(|f| {
        std::iter::once(f.inicio).chain(f.tramos.iter().flat_map(|t| match *t {
            TramoTrayecto::Linea(x, y) => vec![(x, y)],
            TramoTrayecto::Bezier(a, b, c) => vec![a, b, c],
        }))
    }))
}

/// Aplana los elementos (grupos y efectos) en piezas con coordenadas de la diapositiva, en orden
/// de pintado.
pub(crate) fn aplanar(els: &[Elemento], m: &Mat, recorte: Option<Rect>, efectos: &[Efecto], total: usize, out: &mut Vec<Pieza>) {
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

// ───────────────────────────── DrawingML ─────────────────────────────

/// Grados (en el sentido de las agujas) a sesenta milésimas, en 0..360.
pub(crate) fn angulo(g: f32) -> i64 {
    ((g.rem_euclid(360.0) * 60000.0).round() as i64) % 21600000
}

pub(crate) fn xfrm(r: Rect, giro: f32, volteo: (bool, bool)) -> String {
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

pub(crate) fn color(c: Color) -> String {
    if c.a < 255 {
        format!(r#"<a:srgbClr val="{}"><a:alpha val="{}"/></a:srgbClr>"#, hex(c), (c.a as i64 * 100000 / 255))
    } else {
        format!(r#"<a:srgbClr val="{}"/>"#, hex(c))
    }
}

pub(crate) fn color_solido(c: Color) -> String {
    format!("<a:solidFill>{}</a:solidFill>", color(c))
}

pub(crate) fn relleno(r: &Relleno) -> String {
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

pub(crate) fn linea(t: Option<&Trazo>) -> String {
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

pub(crate) fn efectos_xml(e: &[Efecto]) -> String {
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
pub(crate) fn geometria(figuras: &[Figura], caja: Rect, con_relleno: bool, con_borde: bool) -> Option<String> {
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


// ───────────────────────────── formas sencillas (Word) ─────────────────────────────

/// La geometría de una forma sencilla.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Geo {
    Rect,
    /// Rectángulo de esquinas redondeadas, con su radio (puntos).
    RectRedondo(f32),
    Elipse,
    /// Una línea recta, con la punta de flecha al principio y al final si las lleva.
    Linea { desde: (f32, f32), hasta: (f32, f32), punta_ini: Option<Punta>, punta_fin: Option<Punta> },
    /// Un trayecto cualquiera (`a:custGeom`).
    Libre(Vec<Figura>),
}

/// Una punta de flecha: su largo y su ancho (puntos) y si es abierta (dos rayas, `arrow`) o un
/// triángulo relleno (`triangle`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Punta {
    pub largo: f32,
    pub ancho: f32,
    pub abierta: bool,
}

/// Una forma de un dibujo tal como se escribe en Word (`wps:wsp`): su caja en la hoja, su giro,
/// su geometría, su relleno y su trazo, y lo que pinta (para la imagen de reserva).
#[derive(Debug, Clone)]
pub(crate) struct Forma {
    pub caja: Rect,
    pub giro: f32,
    pub geo: Geo,
    pub relleno: Option<Relleno>,
    pub borde: Option<Trazo>,
    pub elementos: Vec<Elemento>,
}

/// Más piezas que esto en un dibujo: es una figura compleja (una gráfica, un logotipo) y va
/// mejor como una sola imagen.
const MAX_FORMAS: usize = 40;

/// Si el dibujo tiene recortes (lo recortado no se puede escribir como forma sin perder nada).
fn con_recorte(els: &[Elemento]) -> bool {
    els.iter().any(|e| match e {
        Elemento::Grupo { recorte, elementos, .. } => recorte.is_some() || con_recorte(elementos),
        Elemento::Efecto { elementos, .. } => con_recorte(elementos),
        _ => false,
    })
}

fn cerca(a: (f32, f32), b: (f32, f32), tol: f32) -> bool {
    (a.0 - b.0).abs() <= tol && (a.1 - b.1).abs() <= tol
}

/// Los vértices de una figura hecha solo de rectas (sin repetir el inicio al cerrar).
fn vertices(f: &Figura) -> Option<Vec<(f32, f32)>> {
    let mut v = vec![f.inicio];
    for t in &f.tramos {
        match *t {
            TramoTrayecto::Linea(x, y) => v.push((x, y)),
            TramoTrayecto::Bezier(..) => return None,
        }
    }
    if v.len() > 1 && cerca(v[0], *v.last().unwrap(), 0.05) {
        v.pop();
    }
    // Sin vértices repetidos seguidos (rectas de largo cero).
    v.dedup_by(|a, b| cerca(*a, *b, 0.05));
    Some(v)
}

fn cerrada(f: &Figura) -> bool {
    let fin = match f.tramos.last() {
        Some(TramoTrayecto::Linea(x, y)) => (*x, *y),
        Some(TramoTrayecto::Bezier(_, _, c)) => *c,
        None => return false,
    };
    f.cerrada || cerca(f.inicio, fin, 0.05)
}

/// Qué forma sencilla es un trayecto (o `Libre` si ninguna).
fn clasificar(figuras: &[Figura], relleno: bool, borde: bool) -> Geo {
    let vis: Vec<&Figura> = figuras.iter().filter(|f| !f.tramos.is_empty()).collect();
    if vis.len() == 1 && vis[0].sombra == Sombra::Ninguna {
        let f = vis[0];
        let caja = caja_figuras(&[f.clone()]);
        let tol = 0.03 * caja.ancho.max(caja.alto) + 0.3;
        let lineas = f.tramos.iter().filter(|t| matches!(t, TramoTrayecto::Linea(..))).count();
        let curvas = f.tramos.len() - lineas;
        let horiz_o_vert = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.05 || (a.1 - b.1).abs() < 0.05;
        // Una recta suelta: una línea.
        if !relleno && borde && curvas == 0 && !f.cerrada {
            if let Some(v) = vertices(f)
                && v.len() == 2
            {
                return Geo::Linea { desde: v[0], hasta: v[1], punta_ini: None, punta_fin: None };
            }
        }
        if (cerrada(f) || relleno) && caja.ancho > 0.05 && caja.alto > 0.05 {
            // Cuatro rectas horizontales y verticales: un rectángulo.
            if curvas == 0
                && let Some(v) = vertices(f)
                && v.len() == 4
                && (0..4).all(|i| horiz_o_vert(v[i], v[(i + 1) % 4]))
                && v.iter().all(|p| ((p.0 - caja.x).abs() < 0.05 || (p.0 - caja.derecha()).abs() < 0.05) && ((p.1 - caja.y).abs() < 0.05 || (p.1 - caja.abajo()).abs() < 0.05))
            {
                return Geo::Rect;
            }
            // Cuatro curvas que pasan por el medio de cada lado de su caja: una elipse.
            if curvas == 4 && lineas <= 1 {
                let mut extremos = vec![f.inicio];
                for t in &f.tramos {
                    if let TramoTrayecto::Bezier(_, _, c) = *t {
                        extremos.push(c);
                    }
                }
                let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
                let medios = [(cx, caja.y), (caja.derecha(), cy), (cx, caja.abajo()), (caja.x, cy)];
                if medios.iter().all(|m| extremos.iter().any(|e| cerca(*e, *m, tol))) {
                    return Geo::Elipse;
                }
            }
            // Cuatro esquinas curvas unidas por rectas horizontales y verticales: un rectángulo
            // redondeado.
            if curvas == 4 && (3..=5).contains(&lineas) {
                let mut p = f.inicio;
                let mut radios = Vec::new();
                let mut bien = true;
                for t in &f.tramos {
                    match *t {
                        TramoTrayecto::Linea(x, y) => {
                            if !horiz_o_vert(p, (x, y)) {
                                bien = false;
                            }
                            p = (x, y);
                        }
                        TramoTrayecto::Bezier(_, _, c) => {
                            let (dx, dy) = ((c.0 - p.0).abs(), (c.1 - p.1).abs());
                            if (dx - dy).abs() > 0.15 * dx.max(dy) + 0.3 {
                                bien = false;
                            }
                            radios.push((dx + dy) / 2.0);
                            p = c;
                        }
                    }
                }
                if bien && radios.len() == 4 {
                    let r = radios.iter().sum::<f32>() / 4.0;
                    if radios.iter().all(|x| (x - r).abs() < 0.2 * r + 0.3) {
                        return Geo::RectRedondo(r);
                    }
                }
            }
        }
    }
    Geo::Libre(figuras.to_vec())
}

/// Las formas sencillas de un dibujo, o `None` si va mejor como imagen (textos, imágenes,
/// degradados, recortes, efectos o demasiadas piezas).
pub(crate) fn formas_sencillas(els: &[Elemento]) -> Option<Vec<Forma>> {
    if con_recorte(els) {
        return None;
    }
    let mut piezas = Vec::new();
    aplanar(els, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], None, &[], 1, &mut piezas);
    if piezas.is_empty() || piezas.len() > MAX_FORMAS {
        return None;
    }
    let mut formas = Vec::with_capacity(piezas.len());
    let mut tramos_total = 0;
    for pz in piezas {
        if !pz.efectos.is_empty() {
            return None;
        }
        let solido = |r: &Option<Relleno>| r.as_ref().is_none_or(|r| matches!(r, Relleno::Solido(_)));
        match pz.p {
            Prim::Texto(..) | Prim::Imagen { .. } => return None,
            Prim::Rect { rect, giro, relleno, borde } => {
                if !solido(&relleno) {
                    return None;
                }
                let e = Elemento::Rect { rect, relleno: relleno.clone(), borde };
                formas.push(Forma { caja: rect, giro, geo: Geo::Rect, relleno, borde, elementos: vec![e] });
            }
            Prim::Linea { desde, hasta, trazo } => {
                let e = Elemento::Linea { desde, hasta, trazo };
                let caja = caja_de([desde, hasta].into_iter());
                formas.push(Forma { caja, giro: 0.0, geo: Geo::Linea { desde, hasta, punta_ini: None, punta_fin: None }, relleno: None, borde: Some(trazo), elementos: vec![e] });
            }
            Prim::Trayecto { figuras, relleno, borde } => {
                if !solido(&relleno) {
                    return None;
                }
                tramos_total += figuras.iter().map(|f| f.tramos.len()).sum::<usize>();
                if relleno.is_none() && borde.is_none() {
                    continue;
                }
                let e = Elemento::Trayecto { figuras: figuras.clone(), relleno: relleno.clone(), borde };
                let caja = caja_figuras(&figuras);
                let geo = clasificar(&figuras, relleno.is_some(), borde.is_some());
                let relleno = if matches!(geo, Geo::Linea { .. }) { None } else { relleno };
                formas.push(Forma { caja, giro: 0.0, geo, relleno, borde, elementos: vec![e] });
            }
        }
    }
    // Trayectos de miles de tramos (una silueta, un texto convertido en curvas): imagen.
    if tramos_total > 400 {
        return None;
    }
    juntar_puntas(&mut formas);
    Some(formas)
}

/// Un triángulo relleno pequeño en el extremo de una línea es su punta de flecha: la línea pasa
/// a acabar en la punta del triángulo y lleva `a:tailEnd` (o `a:headEnd`).
pub(crate) fn juntar_puntas(formas: &mut Vec<Forma>) {
    let mut quitar = vec![false; formas.len()];
    // Las líneas más largas primero: las rayas de una punta abierta son líneas también.
    let largo_de = |f: &Forma| match f.geo {
        Geo::Linea { desde, hasta, .. } => (hasta.0 - desde.0).hypot(hasta.1 - desde.1),
        _ => 0.0,
    };
    let mut orden: Vec<usize> = (0..formas.len()).filter(|i| matches!(formas[*i].geo, Geo::Linea { .. })).collect();
    orden.sort_by(|a, b| largo_de(&formas[*b]).total_cmp(&largo_de(&formas[*a])));
    for i in orden {
        if quitar[i] {
            continue;
        }
        let Geo::Linea { desde, hasta, .. } = formas[i].geo else { continue };
        let Some(trazo) = formas[i].borde else { continue };
        let largo = (hasta.0 - desde.0).hypot(hasta.1 - desde.1);
        if largo < 1.0 {
            continue;
        }
        let d = ((hasta.0 - desde.0) / largo, (hasta.1 - desde.1) / largo);
        for (fin, extremo, dir) in [(true, hasta, d), (false, desde, (-d.0, -d.1))] {
            let mut hallado = None;
            for (j, f) in formas.iter().enumerate() {
                if j == i || quitar[j] {
                    continue;
                }
                let Geo::Libre(figs) = &f.geo else { continue };
                let Some(Relleno::Solido(c)) = &f.relleno else { continue };
                // (Relleno: la figura se cierra sola aunque no lo diga.)
                if figs.len() != 1 {
                    continue;
                }
                let Some(v) = vertices(&figs[0]) else { continue };
                if v.len() != 3 {
                    continue;
                }
                let lado = (0..3).map(|k| (v[k].0 - v[(k + 1) % 3].0).hypot(v[k].1 - v[(k + 1) % 3].1)).fold(0.0f32, f32::max);
                if lado > (trazo.grosor * 12.0).max(16.0) || lado < 1.0 {
                    continue;
                }
                let parecido = |a: Color, b: Color| (a.r as i32 - b.r as i32).abs() + (a.g as i32 - b.g as i32).abs() + (a.b as i32 - b.b as i32).abs() < 60;
                if !parecido(*c, trazo.color) {
                    continue;
                }
                // Proyección a lo largo de la línea (desde el extremo, hacia fuera) y distancia
                // a ella de cada vértice.
                let proy: Vec<(f32, f32)> = v.iter().map(|p| ((p.0 - extremo.0) * dir.0 + (p.1 - extremo.1) * dir.1, -(p.0 - extremo.0) * dir.1 + (p.1 - extremo.1) * dir.0)).collect();
                let k = (0..3).max_by(|a, b| proy[*a].0.total_cmp(&proy[*b].0)).unwrap();
                let otros: Vec<(f32, f32)> = (0..3).filter(|x| *x != k).map(|x| proy[x]).collect();
                let base = (otros[0].0 + otros[1].0) / 2.0;
                let alto = proy[k].0 - base;
                let ancho = (otros[0].1 - otros[1].1).abs();
                let holgura = trazo.grosor + 1.0;
                let simetrica = (otros[0].1 + otros[1].1).abs() < 0.3 * ancho + holgura && proy[k].1.abs() < holgura;
                let en_extremo = 0.0 >= base - holgura && 0.0 <= proy[k].0 + holgura;
                if alto > 0.8 && simetrica && en_extremo && otros.iter().all(|o| (o.0 - base).abs() < 0.35 * alto + 0.5) {
                    hallado = Some((j, v[k], Punta { largo: alto, ancho, abierta: false }));
                    break;
                }
            }
            // Si no, dos rayas cortas que salen del extremo hacia atrás, simétricas: punta abierta.
            let mut quitar_tambien = None;
            if hallado.is_none() {
                let rayas: Vec<(usize, (f32, f32), (f32, f32))> = formas
                    .iter()
                    .enumerate()
                    .filter(|(j, f)| *j != i && !quitar[*j] && f.borde.is_some_and(|b| b.color == trazo.color && (b.grosor - trazo.grosor).abs() < 0.3))
                    .filter_map(|(j, f)| match f.geo {
                        Geo::Linea { desde: a, hasta: b, punta_ini: None, punta_fin: None } => {
                            let tol = trazo.grosor + 0.5;
                            if cerca(a, extremo, tol) {
                                Some((j, a, b))
                            } else if cerca(b, extremo, tol) {
                                Some((j, b, a))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    })
                    .filter_map(|(j, _, otro)| {
                        let (pr, pe) = ((otro.0 - extremo.0) * dir.0 + (otro.1 - extremo.1) * dir.1, -(otro.0 - extremo.0) * dir.1 + (otro.1 - extremo.1) * dir.0);
                        (pr < -0.8 && -pr <= (trazo.grosor * 12.0).max(16.0).min(largo * 0.6) && pe.abs() > 0.5).then_some((j, (pr, pe), otro))
                    })
                    .collect();
                'pares: for a in 0..rayas.len() {
                    for b in a + 1..rayas.len() {
                        let (pa, pb) = (rayas[a].1, rayas[b].1);
                        if (pa.0 - pb.0).abs() < 0.2 * pa.0.abs() + 0.5 && (pa.1 + pb.1).abs() < 0.2 * pa.1.abs().max(pb.1.abs()) + 0.5 && pa.1 * pb.1 < 0.0 {
                            hallado = Some((rayas[a].0, extremo, Punta { largo: -(pa.0 + pb.0) / 2.0, ancho: (pa.1 - pb.1).abs(), abierta: true }));
                            quitar_tambien = Some(rayas[b].0);
                            break 'pares;
                        }
                    }
                }
            }
            if let Some((j, punta, p)) = hallado {
                quitar[j] = true;
                let mut els = formas[j].elementos.clone();
                if let Some(k) = quitar_tambien {
                    quitar[k] = true;
                    els.extend(formas[k].elementos.clone());
                }
                let f = &mut formas[i];
                f.elementos.extend(els);
                if let Geo::Linea { desde, hasta, punta_ini, punta_fin } = &mut f.geo {
                    if fin {
                        *hasta = punta;
                        *punta_fin = Some(p);
                    } else {
                        *desde = punta;
                        *punta_ini = Some(p);
                    }
                    f.caja = caja_de([*desde, *hasta].into_iter());
                }
            }
        }
    }
    let mut k = 0;
    formas.retain(|_| {
        k += 1;
        !quitar[k - 1]
    });
}

/// El tamaño de punta de Word (`sm`, `med`, `lg`) que más se parece a una medida respecto al
/// grosor de la línea (Word las dibuja de 2, 3 y 5 grosores).
fn tam_punta(medida: f32, grosor: f32) -> &'static str {
    let k = medida / grosor.max(0.25);
    if k < 2.5 {
        "sm"
    } else if k < 4.0 {
        "med"
    } else {
        "lg"
    }
}

/// El `a:ln` de una forma, con sus puntas de flecha.
fn linea_con_puntas(t: Option<&Trazo>, ini: Option<Punta>, fin: Option<Punta>) -> String {
    let Some(t) = t else { return "<a:ln><a:noFill/></a:ln>".into() };
    let mut s = linea(Some(t));
    let punta = |etiqueta: &str, p: Option<Punta>| match p {
        Some(p) => format!(
            r#"<a:{etiqueta} type="{}" w="{}" len="{}"/>"#,
            if p.abierta { "arrow" } else { "triangle" },
            tam_punta(p.ancho, t.grosor),
            tam_punta(p.largo, t.grosor)
        ),
        None => String::new(),
    };
    let puntas = format!("{}{}", punta("headEnd", ini), punta("tailEnd", fin));
    if !puntas.is_empty() {
        s = s.replace("</a:ln>", &format!("{puntas}</a:ln>"));
    }
    s
}

/// El `spPr` de una forma de Word (sin la etiqueta), con la caja en el origen (Word coloca la
/// forma con el ancla), y si es una línea.
pub(crate) fn sppr_forma(f: &Forma) -> (String, bool) {
    let mut s = String::new();
    let mut es_linea = false;
    let (geo, puntas) = match &f.geo {
        Geo::Rect => (r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#.to_string(), None),
        Geo::Elipse => (r#"<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>"#.to_string(), None),
        Geo::RectRedondo(r) => {
            let adj = ((r / f.caja.ancho.min(f.caja.alto).max(0.01)) * 100000.0).round().clamp(0.0, 50000.0) as i64;
            (format!(r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val {adj}"/></a:avLst></a:prstGeom>"#), None)
        }
        Geo::Linea { punta_ini, punta_fin, .. } => {
            es_linea = true;
            (r#"<a:prstGeom prst="line"><a:avLst/></a:prstGeom>"#.to_string(), Some((*punta_ini, *punta_fin)))
        }
        Geo::Libre(figs) => (geometria(figs, f.caja, f.relleno.is_some(), f.borde.is_some()).unwrap_or_else(|| r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#.to_string()), None),
    };
    let volteo = match &f.geo {
        Geo::Linea { desde, hasta, .. } if f.giro != 0.0 => (hasta.1 < desde.1, false),
        Geo::Linea { desde, hasta, .. } => (hasta.0 < desde.0, hasta.1 < desde.1),
        _ => (false, false),
    };
    s.push_str(&xfrm(Rect::nuevo(0.0, 0.0, f.caja.ancho, f.caja.alto), f.giro, volteo));
    s.push_str(&geo);
    if es_linea {
        s.push_str("<a:noFill/>");
    } else {
        s.push_str(&f.relleno.as_ref().map(relleno).unwrap_or_else(|| "<a:noFill/>".into()));
    }
    match puntas {
        Some((a, b)) => s.push_str(&linea_con_puntas(f.borde.as_ref(), a, b)),
        None => s.push_str(&linea(f.borde.as_ref())),
    }
    (s, es_linea)
}

/// Lo que sobresale de la caja de una forma al pintarla (medio trazo y las puntas).
pub(crate) fn holgura_forma(f: &Forma) -> f32 {
    let mut h = f.borde.map(|t| t.grosor / 2.0).unwrap_or(0.0);
    if let Geo::Linea { punta_ini, punta_fin, .. } = f.geo {
        for p in [punta_ini, punta_fin].into_iter().flatten() {
            h = h.max(p.ancho / 2.0);
        }
    }
    h + 1.0
}

/// LibreOffice pinta tumbada (horizontal) una línea vertical de ancho cero: las líneas verticales
/// van como una horizontal girada 90° alrededor de su centro (Word las ve igual).
pub(crate) fn vertical_girada(f: &Forma) -> Forma {
    let Geo::Linea { desde, hasta, .. } = f.geo else { return f.clone() };
    if f.giro != 0.0 || f.caja.ancho > 0.02 * f.caja.alto || f.caja.alto < 0.5 {
        return f.clone();
    }
    let (cx, cy) = ((desde.0 + hasta.0) / 2.0, (desde.1 + hasta.1) / 2.0);
    let largo = f.caja.alto;
    Forma { caja: Rect::nuevo(cx - largo / 2.0, cy, largo, 0.0), giro: 90.0, ..f.clone() }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn trayecto(inicio: (f32, f32), tramos: Vec<TramoTrayecto>, relleno: Option<Color>, borde: Option<Trazo>) -> Elemento {
        Elemento::Trayecto {
            figuras: vec![Figura { inicio, tramos, cerrada: false, rellenar: relleno.is_some(), trazar: borde.is_some(), sombra: Sombra::Ninguna }],
            relleno: relleno.map(Relleno::Solido),
            borde,
        }
    }

    fn circulo(cx: f32, cy: f32, r: f32) -> Elemento {
        let k = 0.5523 * r;
        use TramoTrayecto::Bezier as B;
        trayecto(
            (cx + r, cy),
            vec![
                B((cx + r, cy - k), (cx + k, cy - r), (cx, cy - r)),
                B((cx - k, cy - r), (cx - r, cy - k), (cx - r, cy)),
                B((cx - r, cy + k), (cx - k, cy + r), (cx, cy + r)),
                B((cx + k, cy + r), (cx + r, cy + k), (cx + r, cy)),
            ],
            Some(Color::rgb(232, 137, 12)),
            None,
        )
    }

    fn redondeado(x: f32, y: f32, w: f32, h: f32, r: f32) -> Elemento {
        use TramoTrayecto::{Bezier as B, Linea as L};
        let k = 0.5523 * r;
        let (x1, y1) = (x + w, y + h);
        trayecto(
            (x + r, y1),
            vec![
                L(x1 - r, y1),
                B((x1 - r + k, y1), (x1, y1 - r + k), (x1, y1 - r)),
                L(x1, y + r),
                B((x1, y + r - k), (x1 - r + k, y), (x1 - r, y)),
                L(x + r, y),
                B((x + r - k, y), (x, y + r - k), (x, y + r)),
                L(x, y1 - r),
                B((x, y1 - r + k), (x + r - k, y1), (x + r, y1)),
            ],
            None,
            Some(Trazo::solido(Color::rgb(10, 132, 255), 2.0)),
        )
    }

    fn raya(a: (f32, f32), b: (f32, f32)) -> Elemento {
        Elemento::Linea { desde: a, hasta: b, trazo: Trazo::solido(Color::rgb(10, 132, 255), 2.0) }
    }

    #[test]
    fn reconoce_elipses_rectangulos_redondeados_y_rectangulos() {
        let fs = formas_sencillas(&[circulo(58.0, 166.0, 4.0), redondeado(60.0, 340.0, 130.0, 60.0, 10.0), Elemento::Rect { rect: Rect::nuevo(0.0, 0.0, 595.0, 120.0), relleno: Some(Relleno::Solido(Color::rgb(10, 132, 255))), borde: None }]).unwrap();
        assert_eq!(fs.len(), 3);
        assert_eq!(fs[0].geo, Geo::Elipse);
        assert!(matches!(fs[1].geo, Geo::RectRedondo(r) if (r - 10.0).abs() < 0.5), "{:?}", fs[1].geo);
        assert_eq!(fs[2].geo, Geo::Rect);
        let (xml, _) = sppr_forma(&fs[1]);
        assert!(xml.contains(r#"prst="roundRect""#) && xml.contains(r#"fmla="val 16667""#), "{xml}");
    }

    #[test]
    fn una_punta_abierta_o_rellena_se_junta_a_su_linea() {
        // Punta abierta: dos rayas cortas desde el extremo.
        let fs = formas_sencillas(&[raya((195.0, 370.0), (225.0, 370.0)), raya((225.0, 370.0), (217.0, 365.0)), raya((225.0, 370.0), (217.0, 375.0))]).unwrap();
        assert_eq!(fs.len(), 1, "{fs:?}");
        let Geo::Linea { hasta, punta_fin: Some(p), punta_ini: None, .. } = fs[0].geo else { panic!("{:?}", fs[0].geo) };
        assert!(p.abierta && (hasta.0 - 225.0).abs() < 0.01);
        assert!(sppr_forma(&fs[0]).0.contains(r#"<a:tailEnd type="arrow""#));
        // Punta rellena: un triángulo; la línea pasa a acabar en su vértice.
        let tri = trayecto((235.0, 370.0), vec![TramoTrayecto::Linea(227.0, 366.0), TramoTrayecto::Linea(227.0, 374.0)], Some(Color::rgb(10, 132, 255)), None);
        let fs = formas_sencillas(&[raya((195.0, 370.0), (228.0, 370.0)), tri]).unwrap();
        assert_eq!(fs.len(), 1, "{fs:?}");
        let Geo::Linea { hasta, punta_fin: Some(p), .. } = fs[0].geo else { panic!("{:?}", fs[0].geo) };
        assert!(!p.abierta && (hasta.0 - 235.0).abs() < 0.01, "{hasta:?}");
    }

    #[test]
    fn lo_complejo_va_como_imagen() {
        let muchas: Vec<Elemento> = (0..60).map(|i| raya((i as f32, 0.0), (i as f32 + 5.0, 10.0))).collect();
        assert!(formas_sencillas(&muchas).is_none());
        let degradado = Elemento::Rect { rect: Rect::nuevo(0.0, 0.0, 10.0, 10.0), relleno: Some(Relleno::Lineal { paradas: vec![(0.0, Color::NEGRO), (1.0, Color::BLANCO)], angulo: 0.0 }), borde: None };
        assert!(formas_sencillas(&[degradado]).is_none());
        let recortado = Elemento::Grupo { transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], recorte: Some(Rect::nuevo(0.0, 0.0, 5.0, 5.0)), elementos: vec![raya((0.0, 0.0), (10.0, 10.0))] };
        assert!(formas_sencillas(&[recortado]).is_none());
    }

    #[test]
    fn una_linea_vertical_va_girada() {
        let fs = formas_sencillas(&[raya((100.0, 50.0), (100.0, 130.0))]).unwrap();
        let g = vertical_girada(&fs[0]);
        assert_eq!(g.giro, 90.0);
        assert!((g.caja.x - 60.0).abs() < 0.01 && (g.caja.y - 90.0).abs() < 0.01 && (g.caja.ancho - 80.0).abs() < 0.01 && g.caja.alto == 0.0, "{:?}", g.caja);
        assert!(sppr_forma(&g).0.starts_with(r#"<a:xfrm rot="5400000">"#));
    }
}
