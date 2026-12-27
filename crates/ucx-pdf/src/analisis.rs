//! **Análisis de maquetación**: de hojas fijas (lo que pinta un PDF) a un documento que se edita
//! (párrafos, tablas, columnas, listas, títulos), conservando las medidas que hacen que el
//! resultado se vea como el original.
//!
//! Lo que se aprendió de los proyectos libres que mejor lo hacen, aplicado aquí:
//!
//! * **pdf2docx** (ArtifexSoftware): la hoja se parte en *franjas* horizontales con su número de
//!   columnas; dentro de cada columna, bloques → renglones → tramos; el espacio vertical se
//!   escribe *exacto* (espacio antes + interlineado exacto) y la sangría se mide desde la x del
//!   bloque. Las líneas finas bajo un texto son subrayado, no figuras.
//! * **pdfplumber / Camelot «lattice»**: las tablas con líneas salen de los bordes dibujados:
//!   segmentos (y rectángulos finos) que se *imantan* (3 pt), se *unen* si son colineales (3 pt),
//!   se descartan si son cortos (< 3 pt), se cruzan (tolerancia 3 pt) y las celdas son los
//!   rectángulos mínimos con las cuatro esquinas en cruces. Las celdas sin la línea interior son
//!   combinadas (gridSpan / vMerge).
//! * **Camelot «stream» / Nurminen**: las tablas sin líneas salen de renglones que comparten línea
//!   base en varias columnas separadas por huecos comunes (≥ 3 filas).
//! * **Docling / Marker**: el orden de lectura sale de las columnas (de arriba abajo en cada una,
//!   y las columnas de izquierda a derecha), y los títulos de los tamaños de letra mayores que el
//!   del cuerpo.

use std::collections::HashMap;
use std::sync::Arc;

use ucx_modelo::{
    Alineacion, Bloque, Borde, Celda, Color, Dibujo, Documento, Elemento, Franja, HojaFlujo, Hojas, ImagenBloque, Lista, Pagina, Parrafo, Rect,
    Relleno, Renglon, Tabla, Texto, Tramo,
};

/// Tolerancias (en puntos), las de pdfplumber.
const IMAN: f32 = 3.0;
const UNION: f32 = 3.0;
const CRUCE: f32 = 3.0;
const BORDE_MINIMO: f32 = 3.0;

/// Analiza todas las hojas.
pub fn analizar(h: &Hojas) -> Documento {
    let cuerpo = tam_del_cuerpo(&h.paginas);
    let mut hojas: Vec<HojaFlujo> = h.paginas.iter().map(|p| analizar_hoja(p, cuerpo)).collect();
    titulos(&mut hojas, cuerpo);
    // El texto de derecha a izquierda, que se lee del PDF en orden visual, al orden lógico.
    for h in &mut hojas {
        ucx_modelo::bidi::hoja_a_logico(h);
    }
    Documento { hojas, recursos: h.recursos.clone(), meta: h.meta.clone(), origen: h.origen }
}

/// El tamaño de letra del cuerpo: el que más caracteres tiene en todo el documento.
fn tam_del_cuerpo(p: &[Arc<Pagina>]) -> f32 {
    let mut cuenta: HashMap<i32, usize> = HashMap::new();
    for pg in p {
        for (t, _) in pg.textos() {
            *cuenta.entry((t.letra.tam * 2.0).round() as i32).or_default() += t.texto.chars().count();
        }
    }
    cuenta.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k as f32 / 2.0).unwrap_or(11.0)
}

// ───────────────────────────── recoger ─────────────────────────────

/// Un segmento recto horizontal o vertical (para las tablas y los subrayados).
#[derive(Debug, Clone, Copy)]
struct Seg {
    /// Horizontal: y fija, x de a hasta b. Vertical: x fija, y de a hasta b.
    h: bool,
    pos: f32,
    a: f32,
    b: f32,
    color: Color,
    grosor: f32,
}

#[derive(Default)]
struct Recogido {
    tramos: Vec<(Tramo, f32)>, // (tramo, línea base)
    /// El texto original de cada tramo (mismo orden), ya trasladado a la hoja: lo que se pinta
    /// si el tramo acaba siendo el rótulo de una figura.
    textos: Vec<Texto>,
    segs: Vec<Seg>,
    fondos: Vec<(Rect, Color)>,
    /// Todos los rellenos lisos, también los blancos, en el orden en que se pintan: de aquí sale
    /// el color que se ve en cada celda.
    pintado: Vec<(Rect, Color)>,
    imagenes: Vec<ImagenBloque>,
    dibujos: Vec<Elemento>,
}

fn tramo_de(t: &Texto, dx: f32, dy: f32) -> (Tramo, f32) {
    (
        Tramo {
            texto: ucx_fuentes::sin_pua(&t.texto).into_owned(),
            letra: t.letra.clone(),
            color: t.color,
            x: t.x + dx,
            ancho: if t.ancho > 0.0 { t.ancho } else { t.texto.chars().count() as f32 * t.letra.tam * 0.5 },
            subrayado: t.subrayado.is_some(),
            tachado: t.tachado,
            sube: 0.0,
            enlace: t.enlace.clone(),
            resaltado: None,
            formula: None,
        },
        t.y + dy,
    )
}

fn recoger(els: &[Elemento], dx: f32, dy: f32, ancho: f32, alto: f32, r: &mut Recogido) {
    for e in els {
        match e {
            Elemento::Texto(t) => {
                if !t.texto.trim().is_empty() {
                    r.tramos.push(tramo_de(t, dx, dy));
                    let mut o = t.clone();
                    o.x += dx;
                    o.y += dy;
                    r.textos.push(o);
                }
            }
            Elemento::Linea { desde, hasta, trazo } => {
                let (x0, y0, x1, y1) = (desde.0 + dx, desde.1 + dy, hasta.0 + dx, hasta.1 + dy);
                // Una raya discontinua no es el borde de una tabla: va tal cual (con sus rayas).
                if trazo.discontinuo != ucx_modelo::Discontinuo::Solida {
                    r.dibujos.push(trasladado(e, dx, dy));
                // (Una raya larga apenas inclinada, como la de 0,6 pt en 820 de un formulario
                // escaneado y redibujado, sigue siendo recta: es la línea de una columna.)
                } else if (y0 - y1).abs() < (0.003 * (x1 - x0).abs()).clamp(0.5, 2.0) {
                    r.segs.push(Seg { h: true, pos: (y0 + y1) / 2.0, a: x0.min(x1), b: x0.max(x1), color: trazo.color, grosor: trazo.grosor });
                } else if (x0 - x1).abs() < (0.003 * (y1 - y0).abs()).clamp(0.5, 2.0) {
                    r.segs.push(Seg { h: false, pos: (x0 + x1) / 2.0, a: y0.min(y1), b: y0.max(y1), color: trazo.color, grosor: trazo.grosor });
                } else {
                    r.dibujos.push(trasladado(e, dx, dy));
                }
            }
            Elemento::Rect { rect, relleno, borde } => {
                let rc = Rect::nuevo(rect.x + dx, rect.y + dy, rect.ancho, rect.alto);
                let color = relleno.as_ref().map(|f| f.color_medio());
                let blanco = color.is_some_and(|c| c.r > 250 && c.g > 250 && c.b > 250 || c.a < 10);
                // Fondo de toda la hoja: no es contenido.
                if rc.ancho > ancho * 0.9 && rc.alto > alto * 0.9 {
                    continue;
                }
                if let Some(c) = color.filter(|c| c.a >= 10) {
                    r.pintado.push((rc, c));
                }
                if let Some(c) = color.filter(|_| !blanco) {
                    if rc.alto <= 2.0 && rc.ancho > 2.0 {
                        r.segs.push(Seg { h: true, pos: rc.y + rc.alto / 2.0, a: rc.x, b: rc.derecha(), color: c, grosor: rc.alto.max(0.25) });
                        continue;
                    }
                    if rc.ancho <= 2.0 && rc.alto > 2.0 {
                        r.segs.push(Seg { h: false, pos: rc.x + rc.ancho / 2.0, a: rc.y, b: rc.abajo(), color: c, grosor: rc.ancho.max(0.25) });
                        continue;
                    }
                    r.fondos.push((rc, c));
                }
                if let Some(b) = borde {
                    let (c, g) = (b.color, b.grosor);
                    r.segs.push(Seg { h: true, pos: rc.y, a: rc.x, b: rc.derecha(), color: c, grosor: g });
                    r.segs.push(Seg { h: true, pos: rc.abajo(), a: rc.x, b: rc.derecha(), color: c, grosor: g });
                    r.segs.push(Seg { h: false, pos: rc.x, a: rc.y, b: rc.abajo(), color: c, grosor: g });
                    r.segs.push(Seg { h: false, pos: rc.derecha(), a: rc.y, b: rc.abajo(), color: c, grosor: g });
                }
            }
            Elemento::Imagen { id, rect, .. } => {
                r.imagenes.push(ImagenBloque { id: id.clone(), caja: Rect::nuevo(rect.x + dx, rect.y + dy, rect.ancho, rect.alto), flotante: false });
            }
            Elemento::Trayecto { figuras, relleno, borde } => {
                // Trayectos que son solo segmentos rectos horizontales/verticales (tablas
                // dibujadas como un solo camino): a segmentos.
                let mut todo_recto = borde.is_some_and(|b| b.discontinuo == ucx_modelo::Discontinuo::Solida) && relleno.is_none();
                let mut segs = Vec::new();
                for f in figuras {
                    let mut p = f.inicio;
                    for t in &f.tramos {
                        match t {
                            ucx_modelo::TramoTrayecto::Linea(x, y) => {
                                if (p.1 - y).abs() < 0.5 {
                                    segs.push((true, p.1, p.0.min(*x), p.0.max(*x)));
                                } else if (p.0 - x).abs() < 0.5 {
                                    segs.push((false, p.0, p.1.min(*y), p.1.max(*y)));
                                } else {
                                    todo_recto = false;
                                }
                                p = (*x, *y);
                            }
                            _ => todo_recto = false,
                        }
                    }
                }
                if todo_recto && !segs.is_empty() {
                    let b = borde.unwrap();
                    for (h, pos, a, bb) in segs {
                        if h {
                            r.segs.push(Seg { h, pos: pos + dy, a: a + dx, b: bb + dx, color: b.color, grosor: b.grosor });
                        } else {
                            r.segs.push(Seg { h, pos: pos + dx, a: a + dy, b: bb + dy, color: b.color, grosor: b.grosor });
                        }
                    }
                } else {
                    r.dibujos.push(trasladado(e, dx, dy));
                }
            }
            Elemento::Grupo { transformada: m, elementos, .. } => {
                let solo_traslado = (m[0] - 1.0).abs() < 1e-3 && m[1].abs() < 1e-3 && m[2].abs() < 1e-3 && (m[3] - 1.0).abs() < 1e-3;
                if solo_traslado {
                    recoger(elementos, dx + m[4], dy + m[5], ancho, alto, r);
                } else {
                    r.dibujos.push(trasladado(e, dx, dy));
                }
            }
            Elemento::Efecto { elementos, .. } => recoger(elementos, dx, dy, ancho, alto, r),
        }
    }
}

/// Quita los textos pintados dos veces en el mismo sitio (el pie de la plantilla y el de la
/// diapositiva, una negrita hecha repitiendo el texto): se ven una vez, y seguidos en un renglón
/// saldrían «Abril de 2017Abril de 2017». Se queda el de encima, el último.
fn quitar_repetidos(r: &mut Recogido) {
    let mut por_texto: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut fuera = vec![false; r.tramos.len()];
    for (i, (t, base)) in r.tramos.iter().enumerate() {
        let v = por_texto.entry(t.texto.as_str()).or_default();
        for &j in v.iter() {
            let (o, b) = &r.tramos[j];
            let cerca = 0.08 * t.letra.tam.min(o.letra.tam);
            if (o.x - t.x).abs() <= cerca && (b - base).abs() <= cerca && (o.letra.tam - t.letra.tam).abs() <= cerca {
                fuera[j] = true;
            }
        }
        v.push(i);
    }
    if fuera.contains(&true) {
        let mut k = 0;
        r.tramos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
        let mut k = 0;
        r.textos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
    }
}

/// Qué viñeta es una figura rellena pequeña: `●` un círculo (o elipse casi redonda), `■` un
/// cuadrado, `◆` un rombo. `None` si no es ninguna de ellas.
fn forma_de_vineta(figuras: &[ucx_modelo::Figura]) -> Option<char> {
    use ucx_modelo::TramoTrayecto as T;
    let vis: Vec<_> = figuras.iter().filter(|f| !f.tramos.is_empty()).collect();
    if vis.len() != 1 {
        return None;
    }
    let f = vis[0];
    let curvas = f.tramos.iter().filter(|t| matches!(t, T::Bezier(..))).count();
    if curvas >= 4 && f.tramos.len() <= 5 {
        return Some('●');
    }
    if curvas > 0 {
        return None;
    }
    let mut v: Vec<(f32, f32)> = std::iter::once(f.inicio).chain(f.tramos.iter().map(|t| if let T::Linea(x, y) = *t { (x, y) } else { (0.0, 0.0) })).collect();
    if v.len() > 1 && (v[0].0 - v[v.len() - 1].0).abs() < 0.05 && (v[0].1 - v[v.len() - 1].1).abs() < 0.05 {
        v.pop();
    }
    if v.len() != 4 {
        return None;
    }
    let (x0, x1) = v.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
    let (y0, y1) = v.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    let tol = 0.08 * (x1 - x0).max(y1 - y0) + 0.05;
    let en = |a: f32, b: f32| (a - b).abs() <= tol;
    if v.iter().all(|p| (en(p.0, x0) || en(p.0, x1)) && (en(p.1, y0) || en(p.1, y1))) {
        return Some('■');
    }
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    if v.iter().all(|p| (en(p.0, cx) && (en(p.1, y0) || en(p.1, y1))) || (en(p.1, cy) && (en(p.0, x0) || en(p.0, x1)))) {
        return Some('◆');
    }
    None
}

/// Las viñetas dibujadas: una figura rellena pequeña (círculo, cuadrado o rombo de hasta ~9 pt,
/// casi cuadrada) justo a la izquierda de un renglón y centrada en la altura de sus minúsculas
/// es su viñeta. Pasa a ser un tramo de texto (`●`, `■`, `◆`) del color de la figura, así el
/// párrafo se reconoce como lista (y sale como lista de Word) y la figura deja de ser un dibujo.
fn vinetas_dibujadas(r: &mut Recogido) -> Vec<VinetaDibujada> {
    let mut hechas = Vec::new();
    if r.tramos.is_empty() {
        return hechas;
    }
    // (caja, color, carácter, de dónde sale: true = dibujo, false = fondo; índice)
    let mut candidatas: Vec<(Rect, Color, char, bool, usize)> = Vec::new();
    for (i, e) in r.dibujos.iter().enumerate() {
        if let Elemento::Trayecto { figuras, relleno: Some(Relleno::Solido(c)), borde } = e
            && borde.is_none_or(|b| b.color == *c)
            && let Some(ch) = forma_de_vineta(figuras)
        {
            candidatas.push((caja_elemento(e), *c, ch, true, i));
        }
    }
    for (i, (rc, c)) in r.fondos.iter().enumerate() {
        candidatas.push((*rc, *c, '■', false, i));
    }
    let mut quitar_dibujos = vec![false; r.dibujos.len()];
    let mut quitar_fondos = vec![false; r.fondos.len()];
    let mut nuevos: Vec<(Tramo, f32, Texto)> = Vec::new();
    for (caja, color, ch, de_dibujo, i) in candidatas {
        let (w, h) = (caja.ancho, caja.alto);
        if w < 1.5 || h < 1.5 || w > 9.5 || h > 9.5 || w / h > 1.4 || h / w > 1.4 || color.a < 128 {
            continue;
        }
        let cy = caja.y + h / 2.0;
        // El renglón cuyo texto empieza justo a su derecha, con la figura a la altura de las
        // minúsculas (el centro, a ~0,3 de la letra sobre la base).
        let mut mejor: Option<(usize, f32)> = None;
        for (j, (t, base)) in r.tramos.iter().enumerate() {
            let tam = t.letra.tam;
            let hueco = t.x - caja.derecha();
            if hueco < -0.5 || hueco > 25.0 || (cy - (base - 0.3 * tam)).abs() > 0.2 * tam || w > 0.9 * tam {
                continue;
            }
            if mejor.is_none_or(|(_, hm)| hueco < hm) {
                mejor = Some((j, hueco));
            }
        }
        let Some((j, _)) = mejor else { continue };
        let (t, base) = (&r.tramos[j].0, r.tramos[j].1);
        let tam = t.letra.tam;
        // Nada escrito pegado a su izquierda en el mismo renglón (no es una viñeta, sino un
        // adorno en medio del texto).
        let pegado = r.tramos.iter().any(|(u, b)| (b - base).abs() < 0.3 * tam && u.x < caja.x && u.x + u.ancho > caja.x - 0.6 * tam);
        if pegado {
            continue;
        }
        // El `●`, `■` o `◆` de Arial (la letra de las viñetas de Word) del tamaño de la figura:
        // lo que mide su tinta, dónde empieza y a qué altura va su centro, en fracciones de la
        // letra.
        let (tinta, izquierda, centro) = match ch {
            '●' => (0.432, 0.086, 0.282),
            '■' => (0.484, 0.060, 0.299),
            _ => (0.550, 0.100, 0.344),
        };
        let tam_vineta = (w.max(h) / tinta).clamp(4.0, 72.0);
        let sube = (base - cy) - centro * tam_vineta;
        let x = caja.x - izquierda * tam_vineta;
        hechas.push(VinetaDibujada { x, base, tam: tam_vineta, sube });
        let tramo = Tramo {
            texto: ch.to_string(),
            letra: t.letra.clone(),
            color: Color { a: 255, ..color },
            x,
            ancho: caja.derecha() - x,
            subrayado: false,
            tachado: false,
            sube: 0.0,
            enlace: None,
            resaltado: None,
            formula: None,
        };
        let texto = Texto {
            x,
            y: base,
            letra: t.letra.clone(),
            color: tramo.color,
            texto: tramo.texto.clone(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho: caja.derecha() - x,
            campo: None,
            enlace: None,
        };
        nuevos.push((tramo, base, texto));
        if de_dibujo {
            quitar_dibujos[i] = true;
        } else {
            quitar_fondos[i] = true;
        }
    }
    if nuevos.is_empty() {
        return hechas;
    }
    let mut k = 0;
    r.dibujos.retain(|_| {
        k += 1;
        !quitar_dibujos[k - 1]
    });
    let mut k = 0;
    r.fondos.retain(|_| {
        k += 1;
        !quitar_fondos[k - 1]
    });
    for (t, b, x) in nuevos {
        r.tramos.push((t, b));
        r.textos.push(x);
    }
    hechas
}

/// Una viñeta dibujada que pasó a ser texto: dónde empieza, su línea base, el tamaño de letra
/// con que su carácter mide lo que la figura y cuánto sube sobre la base.
struct VinetaDibujada {
    x: f32,
    base: f32,
    tam: f32,
    sube: f32,
}

fn trasladado(e: &Elemento, dx: f32, dy: f32) -> Elemento {
    let mut e = e.clone();
    e.trasladar(dx, dy);
    e
}

// ───────────────────────────── tablas con líneas ─────────────────────────────

/// Imanta los segmentos paralelos cercanos a su posición media y une los colineales que se tocan.
fn limpiar_segmentos(mut segs: Vec<Seg>) -> Vec<Seg> {
    let mut out = Vec::new();
    for h in [true, false] {
        let mut v: Vec<Seg> = segs.iter().copied().filter(|s| s.h == h).collect();
        v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        // Imantar: grupos de posición a menos de IMAN.
        let mut i = 0;
        while i < v.len() {
            let mut j = i + 1;
            while j < v.len() && v[j].pos - v[i].pos <= IMAN {
                j += 1;
            }
            let media = v[i..j].iter().map(|s| s.pos).sum::<f32>() / (j - i) as f32;
            for s in &mut v[i..j] {
                s.pos = media;
            }
            i = j;
        }
        // Unir colineales.
        v.sort_by(|a, b| a.pos.total_cmp(&b.pos).then(a.a.total_cmp(&b.a)));
        let mut unidos: Vec<Seg> = Vec::new();
        for s in v {
            if let Some(u) = unidos.last_mut()
                && (u.pos - s.pos).abs() < 0.01
                && s.a <= u.b + UNION
            {
                u.b = u.b.max(s.b);
                continue;
            }
            unidos.push(s);
        }
        out.extend(unidos.into_iter().filter(|s| s.b - s.a >= BORDE_MINIMO));
    }
    segs.clear();
    out
}

/// Una tabla encontrada por sus líneas: su rejilla y sus celdas en índices de rejilla.
struct TablaCruda {
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// (fila, col, filas, cols)
    celdas: Vec<(usize, usize, usize, usize)>,
    color: Color,
    grosor: f32,
}

fn hay_h(segs: &[Seg], y: f32, x0: f32, x1: f32) -> bool {
    segs.iter().any(|s| s.h && (s.pos - y).abs() <= CRUCE && s.a <= x0 + CRUCE && s.b >= x1 - CRUCE)
}

fn hay_v(segs: &[Seg], x: f32, y0: f32, y1: f32) -> bool {
    segs.iter().any(|s| !s.h && (s.pos - x).abs() <= CRUCE && s.a <= y0 + CRUCE && s.b >= y1 - CRUCE)
}

fn tablas_con_lineas(segs: &[Seg]) -> Vec<TablaCruda> {
    // Grupos de segmentos que se cruzan (componentes conexas): cada uno, una tabla candidata.
    let n = segs.len();
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let toca = |a: &Seg, b: &Seg| -> bool {
        if a.h == b.h {
            return false;
        }
        let (h, v) = if a.h { (a, b) } else { (b, a) };
        v.pos >= h.a - CRUCE && v.pos <= h.b + CRUCE && h.pos >= v.a - CRUCE && h.pos <= v.b + CRUCE
    };
    for i in 0..n {
        for j in i + 1..n {
            if toca(&segs[i], &segs[j]) {
                let (a, b) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if a != b {
                    padre[a] = b;
                }
            }
        }
    }
    let mut grupos: HashMap<usize, Vec<Seg>> = HashMap::new();
    for i in 0..n {
        let r = raiz(&mut padre, i);
        grupos.entry(r).or_default().push(segs[i]);
    }
    let mut out = Vec::new();
    for (_, mut g) in grupos {
        // Tabla abierta por los lados (solo rayas verticales por dentro, como las de LaTeX con
        // `c|c|c`): las rayas horizontales que pasan de la última vertical marcan el borde.
        let (mut vmin, mut vmax) = (f32::MAX, f32::MIN);
        let (mut ymin, mut ymax) = (f32::MAX, f32::MIN);
        for s in g.iter() {
            if s.h {
                ymin = ymin.min(s.pos);
                ymax = ymax.max(s.pos);
            } else {
                vmin = vmin.min(s.pos);
                vmax = vmax.max(s.pos);
            }
        }
        if vmin <= vmax {
            let largas: Vec<Seg> = g.iter().filter(|s| s.h).copied().collect();
            let izq = largas.iter().map(|s| s.a).fold(f32::MAX, f32::min);
            let der = largas.iter().map(|s| s.b).fold(f32::MIN, f32::max);
            let color = largas.first().map(|s| s.color).unwrap_or(Color::NEGRO);
            if izq < vmin - 8.0 && largas.iter().filter(|s| (s.a - izq).abs() <= CRUCE).count() >= 2 {
                g.push(Seg { h: false, pos: izq, a: ymin, b: ymax, color, grosor: 0.0 });
            }
            if der > vmax + 8.0 && largas.iter().filter(|s| (s.b - der).abs() <= CRUCE).count() >= 2 {
                g.push(Seg { h: false, pos: der, a: ymin, b: ymax, color, grosor: 0.0 });
            }
        }
        let hs = g.iter().filter(|s| s.h).count();
        let vs = g.len() - hs;
        if hs < 2 || vs < 2 {
            continue;
        }
        let mut xs: Vec<f32> = g.iter().filter(|s| !s.h).map(|s| s.pos).collect();
        let mut ys: Vec<f32> = g.iter().filter(|s| s.h).map(|s| s.pos).collect();
        dedup_cerca(&mut xs);
        dedup_cerca(&mut ys);
        if xs.len() < 2 || ys.len() < 2 {
            continue;
        }
        // Celdas: desde cada esquina, la menor celda cerrada por sus cuatro lados; lo que no
        // tiene línea interior queda combinado.
        let (nx, ny) = (xs.len(), ys.len());
        let mut usada = vec![vec![false; nx - 1]; ny - 1];
        let mut celdas = Vec::new();
        for fi in 0..ny - 1 {
            for ci in 0..nx - 1 {
                if usada[fi][ci] {
                    continue;
                }
                // ¿Hay esquina arriba-izquierda?
                if !hay_h(&g, ys[fi], xs[ci], xs[ci + 1]) || !hay_v(&g, xs[ci], ys[fi], ys[fi + 1]) {
                    continue;
                }
                // Hacia la derecha hasta encontrar una vertical que cierre.
                let mut c1 = ci + 1;
                while c1 < nx - 1 && !hay_v(&g, xs[c1], ys[fi], ys[fi + 1]) {
                    c1 += 1;
                }
                // Hacia abajo hasta encontrar una horizontal que cierre.
                let mut f1 = fi + 1;
                while f1 < ny - 1 && !hay_h(&g, ys[f1], xs[ci], xs[c1]) {
                    f1 += 1;
                }
                if !hay_h(&g, ys[f1], xs[ci], xs[c1]) || !hay_v(&g, xs[c1], ys[fi], ys[f1]) {
                    continue;
                }
                for fila in usada.iter_mut().take(f1).skip(fi) {
                    for u in fila.iter_mut().take(c1).skip(ci) {
                        *u = true;
                    }
                }
                celdas.push((fi, ci, f1 - fi, c1 - ci));
            }
        }
        if celdas.len() < 2 {
            continue;
        }
        let cubierto = celdas.iter().map(|c| c.2 * c.3).sum::<usize>() as f32 / ((nx - 1) * (ny - 1)) as f32;
        if cubierto < 0.6 {
            continue;
        }
        let color = g.iter().map(|s| s.color).next().unwrap_or(Color::NEGRO);
        let grosor = g.iter().map(|s| s.grosor).fold(0.0, f32::max).clamp(0.25, 3.0);
        out.push(TablaCruda { xs, ys, celdas, color, grosor });
    }
    out.sort_by(|a, b| a.ys[0].total_cmp(&b.ys[0]));
    out
}

/// El color que se ve en casi toda una celda (tres cuartos o más), o `None` si es blanca o tiene
/// varios. Un procesador de textos no pinta el fondo de una celda de una vez, sino a trozos (el
/// margen de cada lado, cada renglón y el sobrante de abajo), y encima puede haber celdas blancas
/// sobre una banda de color: por eso se mira punto a punto el último relleno que lo cubre.
fn color_de_celda(pintado: &[(Rect, Color)], celda: &Rect) -> Option<Color> {
    let cerca: Vec<&(Rect, Color)> = pintado.iter().filter(|(r, _)| solapa(r, celda) > 0.0).collect();
    if cerca.is_empty() {
        return None;
    }
    const NX: usize = 11;
    const NY: usize = 7;
    let mut cuenta: Vec<(Color, usize)> = Vec::new();
    for i in 0..NX {
        for j in 0..NY {
            let x = celda.x + celda.ancho * (0.05 + 0.9 * i as f32 / (NX - 1) as f32);
            let y = celda.y + celda.alto * (0.1 + 0.8 * j as f32 / (NY - 1) as f32);
            if let Some((_, c)) = cerca.iter().rev().find(|(r, _)| x >= r.x - 0.05 && x <= r.derecha() + 0.05 && y >= r.y - 0.05 && y <= r.abajo() + 0.05) {
                match cuenta.iter_mut().find(|(k, _)| k == c) {
                    Some((_, n)) => *n += 1,
                    None => cuenta.push((*c, 1)),
                }
            }
        }
    }
    let (c, n) = cuenta.into_iter().max_by_key(|(_, n)| *n)?;
    (n * 4 >= NX * NY * 3 && !(c.r > 250 && c.g > 250 && c.b > 250)).then_some(c)
}

/// Los rellenos del mismo color pegados uno a otro (las celdas de una fila sombreada, los trozos
/// de una celda), juntos en uno: primero los de lado a lado, luego los de arriba abajo.
fn fondos_juntos(fondos: &[(Rect, Color)]) -> Vec<(Rect, Color)> {
    let mut v = fondos.to_vec();
    for h in [true, false] {
        // (posición que comparten, dónde empiezan, dónde acaban), a lo largo de h.
        let eje = |r: &Rect| if h { (r.y, r.alto, r.x, r.derecha()) } else { (r.x, r.ancho, r.y, r.abajo()) };
        v.sort_by(|a, b| {
            let (p, q) = (eje(&a.0), eje(&b.0));
            ((p.0 * 2.0).round() as i64, (p.1 * 2.0).round() as i64).cmp(&((q.0 * 2.0).round() as i64, (q.1 * 2.0).round() as i64)).then(p.2.total_cmp(&q.2))
        });
        let mut out: Vec<(Rect, Color)> = Vec::with_capacity(v.len());
        for (r, c) in v {
            if let Some((u, k)) = out.last_mut() {
                let (p, q) = (eje(u), eje(&r));
                if *k == c && (p.0 - q.0).abs() < 0.6 && (p.1 - q.1).abs() < 0.6 && q.2 - p.3 < 1.2 && q.2 >= p.2 {
                    *u = union(*u, r);
                    continue;
                }
            }
            out.push((r, c));
        }
        v = out;
    }
    v
}

fn dedup_cerca(v: &mut Vec<f32>) {
    v.sort_by(f32::total_cmp);
    let mut out: Vec<f32> = Vec::new();
    for x in v.drain(..) {
        if out.last().is_none_or(|l| x - l > CRUCE) {
            out.push(x);
        }
    }
    *v = out;
}

// ───────────────────────────── tablas sin rejilla ─────────────────────────────

/// Las tablas que no tienen la rejilla entera dibujada: solo rayas horizontales (las de los
/// artículos, *booktabs*: una arriba, otra bajo la cabecera y otra abajo, sin verticales), solo
/// rayas verticales, o solo filas sombreadas a rayas (cebra). Las rayas o las bandas delimitan
/// la tabla; las filas salen de las líneas base y las columnas de la alineación del texto.
/// `ocupado`: lo que ya es tabla con rejilla o figura.
fn tablas_sin_rejilla(tramos: &[(Tramo, f32)], segs: &[Seg], fondos: &[(Rect, Color)], ocupado: &[Rect], obstaculos: &[Rect]) -> Vec<TablaCruda> {
    let mut out: Vec<TablaCruda> = Vec::new();
    let libre = |c: &Rect, out: &[TablaCruda]| !ocupado.iter().any(|o| solapa(o, c) > 1.0) && !out.iter().any(|t| solapa(&t.caja(), c) > 1.0);

    // Rayas horizontales (booktabs): la de arriba y la de abajo miden lo mismo; las de en medio
    // (bajo la cabecera, entre grupos) cortan filas.
    let mut hs: Vec<&Seg> = segs.iter().filter(|s| s.h && s.b - s.a >= 40.0).collect();
    hs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    let mut i = 0;
    while i < hs.len() {
        let arriba = hs[i];
        let mut hecha = None;
        // De la más lejana a la más cercana: la primera que delimite una tabla válida.
        for j in (i + 1..hs.len()).rev() {
            let abajo = hs[j];
            if (abajo.a - arriba.a).abs() > 4.0 || (abajo.b - arriba.b).abs() > 4.0 || abajo.pos - arriba.pos < 10.0 {
                continue;
            }
            let mut caja = Rect::nuevo(arriba.a, arriba.pos, arriba.b - arriba.a, abajo.pos - arriba.pos);
            if !libre(&caja, &out) {
                continue;
            }
            // Lo que no cabe en una tabla de rayas: una imagen, o una caja dibujada dentro (sus
            // verticales cortas), como en una factura entre la raya de la cabecera y la del pie.
            // (Una vertical en el borde que no llega de arriba abajo es el lado de una caja.)
            let con_caja = segs.iter().any(|v| {
                let largo = v.b - v.a;
                let borde = (v.pos - caja.x).abs() <= 3.0 || (v.pos - caja.derecha()).abs() <= 3.0;
                !v.h && largo > 10.0 && v.a >= caja.y - 1.0 && v.b <= caja.abajo() + 1.0 && v.pos >= caja.x - 3.0 && v.pos <= caja.derecha() + 3.0 && largo < if borde { 0.9 } else { 0.3 } * caja.alto
            });
            if con_caja || obstaculos.iter().any(|o| solapa(o, &caja) > 2.0) {
                continue;
            }
            // Las rayas de en medio (también las parciales, `\cmidrule`).
            let mut medio: Vec<f32> = hs[i + 1..j].iter().filter(|s| s.a >= arriba.a - 4.0 && s.b <= arriba.b + 4.0).map(|s| s.pos).collect();
            // Una raya bajo cada fila (sin raya encima de la primera): la fila de encima de la
            // primera raya, a la misma distancia, también es de la tabla, y la banda rellena de la
            // cabecera que haya justo encima, del mismo ancho.
            if medio.len() >= 2 {
                let mut ps: Vec<f32> = std::iter::once(arriba.pos).chain(medio.iter().copied()).chain(std::iter::once(abajo.pos)).collect::<Vec<f32>>().windows(2).map(|w| w[1] - w[0]).collect();
                ps.sort_by(f32::total_cmp);
                let paso = ps[ps.len() / 2];
                let regular = ps[0] > 0.8 * paso && ps[ps.len() - 1] < 1.25 * paso;
                let hay_texto = |y0: f32, y1: f32| tramos.iter().any(|(t, b)| t.x >= caja.x - 1.0 && t.x + t.ancho <= caja.derecha() + 1.0 && b - t.letra.tam * 0.3 > y0 && b - t.letra.tam * 0.3 < y1);
                let libre_arriba = |y0: f32| !segs.iter().any(|s| s.h && s.pos > y0 + 0.5 && s.pos < arriba.pos - 0.5 && s.b > caja.x && s.a < caja.derecha());
                if regular && hay_texto(arriba.pos - paso, arriba.pos) && libre_arriba(arriba.pos - paso) {
                    let mut y0 = arriba.pos - paso;
                    medio.insert(0, arriba.pos);
                    if let Some((f, _)) = fondos.iter().find(|(f, _)| (f.x - caja.x).abs() <= 4.0 && (f.derecha() - caja.derecha()).abs() <= 4.0 && f.abajo() >= y0 - 3.0 && f.abajo() <= y0 + paso * 0.6 && f.alto < 3.0 * paso)
                        && hay_texto(f.y, f.abajo())
                    {
                        medio.insert(0, f.abajo());
                        y0 = f.y.min(y0);
                    }
                    caja = Rect::nuevo(caja.x, y0, caja.ancho, abajo.pos - y0);
                    if !libre(&caja, &out) {
                        continue;
                    }
                }
            }
            let cabecera = hs[i + 1..j].iter().find(|s| (s.a - arriba.a).abs() <= 4.0 && (s.b - arriba.b).abs() <= 4.0).map(|s| s.pos);
            // Las rayas verticales de dentro (las que separan grupos de columnas).
            let verticales: Vec<f32> = segs.iter().filter(|v| !v.h && v.pos > caja.x + 2.0 && v.pos < caja.derecha() - 2.0 && v.a >= caja.y - 3.0 && v.b <= caja.abajo() + 3.0 && v.b - v.a > 0.3 * caja.alto).map(|v| v.pos).collect();
            if let Some(t) = rejilla_de_texto(tramos, caja, &medio, &verticales, cabecera, arriba.color, arriba.grosor) {
                hecha = Some((j, t));
                break;
            }
        }
        match hecha {
            Some((j, t)) => {
                out.push(t);
                i = j + 1;
            }
            None => i += 1,
        }
    }

    // Solo rayas verticales de la misma altura: separan columnas.
    let mut vs: Vec<&Seg> = segs.iter().filter(|s| !s.h && s.b - s.a >= 20.0).collect();
    vs.sort_by(|a, b| a.a.total_cmp(&b.a).then(a.pos.total_cmp(&b.pos)));
    let mut usadas = vec![false; vs.len()];
    for k in 0..vs.len() {
        if usadas[k] {
            continue;
        }
        let g: Vec<usize> = (k..vs.len()).filter(|&m| !usadas[m] && (vs[m].a - vs[k].a).abs() <= 4.0 && (vs[m].b - vs[k].b).abs() <= 4.0).collect();
        if g.len() < 2 {
            continue;
        }
        for &m in &g {
            usadas[m] = true;
        }
        let mut xs: Vec<f32> = g.iter().map(|&m| vs[m].pos).collect();
        xs.sort_by(f32::total_cmp);
        let (y0, y1) = (vs[k].a, vs[k].b);
        // Lo que hay a los lados, si va pegado (la primera y la última columna sin raya fuera).
        let en_alto: Vec<&(Tramo, f32)> = tramos.iter().filter(|(t, b)| b - t.letra.tam * 0.3 > y0 && *b - t.letra.tam * 0.3 < y1).collect();
        // (Hasta lo que mide una columna de dentro: la primera y la última suelen ser así.)
        let alcance = 1.5 * xs.windows(2).map(|w| w[1] - w[0]).fold(20.0f32, f32::max);
        let mut x0 = xs[0];
        let mut x1 = *xs.last().unwrap();
        for (t, _) in &en_alto {
            if t.x + t.ancho <= xs[0] && xs[0] - t.x < alcance {
                x0 = x0.min(t.x - 2.0);
            }
            if t.x >= *xs.last().unwrap() && t.x + t.ancho - xs.last().unwrap() < alcance {
                x1 = x1.max(t.x + t.ancho + 2.0);
            }
        }
        let caja = Rect::nuevo(x0, y0, x1 - x0, y1 - y0);
        if !libre(&caja, &out) {
            continue;
        }
        let dentro: Vec<f32> = xs.iter().copied().filter(|x| *x > x0 + 2.0 && *x < x1 - 2.0).collect();
        let s = vs[k];
        if let Some(t) = rejilla_de_texto(tramos, caja, &[], &dentro, None, s.color, s.grosor) {
            out.push(t);
        }
    }

    // Cebra: bandas rellenas iguales (mismo ancho y alto) apiladas a intervalos regulares.
    let juntos = fondos_juntos(fondos);
    let mut bandas: Vec<&(Rect, Color)> = juntos.iter().filter(|(r, _)| r.alto >= 6.0 && r.alto <= 40.0 && r.ancho >= 60.0).collect();
    bandas.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut usadas = vec![false; bandas.len()];
    for k in 0..bandas.len() {
        if usadas[k] {
            continue;
        }
        let r0 = bandas[k].0;
        let mut g = vec![k];
        for m in k + 1..bandas.len() {
            let (u, r) = (bandas[*g.last().unwrap()].0, bandas[m].0);
            if usadas[m] || (r.x - r0.x).abs() > 3.0 || (r.ancho - r0.ancho).abs() > 3.0 || (r.alto - r0.alto).abs() > 2.0 {
                continue;
            }
            let hueco = r.y - u.abajo();
            if hueco < -1.0 {
                continue;
            }
            if hueco > 2.5 * r0.alto {
                break;
            }
            g.push(m);
        }
        if g.len() < 3 {
            continue;
        }
        for &m in &g {
            usadas[m] = true;
        }
        let ultimo = bandas[*g.last().unwrap()].0;
        let paso = (ultimo.y - r0.y) / (g.len() - 1) as f32;
        // La fila sin sombra de arriba (cabecera) y de abajo, si llevan texto.
        let hay_texto = |y0: f32, y1: f32| tramos.iter().any(|(t, b)| t.x >= r0.x - 1.0 && t.x + t.ancho <= r0.derecha() + 1.0 && b - t.letra.tam * 0.3 > y0 && b - t.letra.tam * 0.3 < y1);
        let mut y0 = r0.y;
        let mut y1 = ultimo.abajo();
        let alto_fila = (paso - r0.alto).max(r0.alto);
        if hay_texto(y0 - alto_fila, y0) {
            y0 -= alto_fila;
        }
        if hay_texto(y1, y1 + alto_fila) {
            y1 += alto_fila;
        }
        let caja = Rect::nuevo(r0.x, y0, r0.ancho, y1 - y0);
        if !libre(&caja, &out) {
            continue;
        }
        let mut cortes: Vec<f32> = Vec::new();
        for &m in &g {
            cortes.push(bandas[m].0.y);
            cortes.push(bandas[m].0.abajo());
        }
        if let Some(t) = rejilla_de_texto(tramos, caja, &cortes, &[], None, Color::NEGRO, 0.5) {
            out.push(t);
        }
    }
    out
}

/// Parte un tramo que cruza las líneas `cortes` (una fila de cabecera escrita de una vez,
/// «Sampling prop. Epochs Disk size») por los espacios más cercanos a cada una, repartiendo el
/// ancho por caracteres. `None` si no cruza ninguna o si alguna cae lejos de un espacio.
fn partir_en(t: &Tramo, cortes: &[f32]) -> Option<Vec<Tramo>> {
    let letras: Vec<char> = t.texto.chars().collect();
    let n = letras.len();
    if n < 2 || t.ancho <= 0.0 || t.formula.is_some() {
        return None;
    }
    let w = t.ancho / n as f32;
    let mut puntos: Vec<usize> = Vec::new();
    for &c in cortes {
        if c <= t.x + 1.0 || c >= t.x + t.ancho - 1.0 {
            continue;
        }
        let idx = (c - t.x) / w;
        let esp = (0..n).filter(|&i| letras[i] == ' ').min_by(|a, b| (*a as f32 + 0.5 - idx).abs().total_cmp(&(*b as f32 + 0.5 - idx).abs()))?;
        if (esp as f32 + 0.5 - idx).abs() > 3.0 {
            return None;
        }
        puntos.push(esp);
    }
    if puntos.is_empty() {
        return None;
    }
    puntos.sort();
    puntos.dedup();
    let mut out = Vec::new();
    let mut desde = 0;
    for p in puntos.into_iter().chain([n]) {
        let trozo: String = letras[desde..p].iter().collect();
        let lead = trozo.len() - trozo.trim_start().len();
        let texto = trozo.trim().to_string();
        if !texto.is_empty() {
            let i0 = desde + trozo[..lead].chars().count();
            let mut u = t.clone();
            u.x = t.x + i0 as f32 * w;
            u.ancho = texto.chars().count() as f32 * w;
            u.texto = texto;
            out.push(u);
        }
        desde = (p + 1).min(n);
    }
    Some(out)
}

impl TablaCruda {
    fn caja(&self) -> Rect {
        Rect::nuevo(self.xs[0], self.ys[0], self.xs.last().unwrap() - self.xs[0], self.ys.last().unwrap() - self.ys[0])
    }
}

/// La rejilla de una tabla sin líneas dentro de `caja`: filas por líneas base (cortadas en
/// `cortes_y` si caen entre dos filas), columnas por los huecos verticales comunes del texto
/// (más los `cortes_x` dados, las rayas verticales). Las filas de antes de `cabecera` no cuentan
/// para buscar las columnas (sus rótulos suelen abarcar varias); lo que cruza una columna en su
/// fila queda en una celda combinada. `None` si lo de dentro no parece una tabla.
fn rejilla_de_texto(tramos: &[(Tramo, f32)], caja: Rect, cortes_y: &[f32], cortes_x: &[f32], cabecera: Option<f32>, color: Color, grosor: f32) -> Option<TablaCruda> {
    let centro_y = |t: &Tramo, b: f32| b - t.letra.tam * 0.3;
    let mut sel: Vec<&(Tramo, f32)> = tramos
        .iter()
        .filter(|(t, b)| {
            let cx = t.x + t.ancho / 2.0;
            let cy = centro_y(t, *b);
            cx > caja.x && cx < caja.derecha() && cy > caja.y && cy < caja.abajo()
        })
        .collect();
    if sel.len() < 4 {
        return None;
    }
    sel.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut tams: Vec<f32> = sel.iter().map(|x| x.0.letra.tam).collect();
    tams.sort_by(f32::total_cmp);
    let tam = tams[tams.len() / 2].max(1.0);
    // Filas: líneas base cercanas (los índices suben o bajan menos de media letra).
    let mut filas: Vec<Vec<&(Tramo, f32)>> = Vec::new();
    for x in sel {
        match filas.last_mut() {
            Some(f) if x.1 - f.iter().map(|y| y.1).fold(f32::MIN, f32::max) <= 0.45 * tam => f.push(x),
            _ => filas.push(vec![x]),
        }
    }
    if filas.len() < 2 {
        return None;
    }
    let arriba = |f: &[&(Tramo, f32)]| f.iter().map(|(t, b)| b - t.letra.tam * 0.8).fold(f32::MAX, f32::min);
    let abajo = |f: &[&(Tramo, f32)]| f.iter().map(|(t, b)| b + t.letra.tam * 0.2).fold(f32::MIN, f32::max);
    // Columnas: los huecos que (casi) ninguna fila del cuerpo cruza.
    let paso = 0.5f32;
    let n = ((caja.ancho / paso).ceil() as usize).clamp(1, 20_000);
    let mut cubre = vec![0u32; n];
    let cuerpo: Vec<&Vec<&(Tramo, f32)>> = filas.iter().filter(|f| cabecera.is_none_or(|c| arriba(f) > c - 1.0)).collect();
    let cuerpo = if cuerpo.len() >= 2 { cuerpo } else { filas.iter().collect() };
    for f in &cuerpo {
        let mut marca = vec![false; n];
        for (t, _) in f.iter() {
            let a = (((t.x - caja.x) / paso).floor().max(0.0) as usize).min(n - 1);
            let b = (((t.x + t.ancho - caja.x) / paso).ceil().max(0.0) as usize).min(n - 1);
            for m in marca.iter_mut().take(b + 1).skip(a) {
                *m = true;
            }
        }
        for (c, m) in cubre.iter_mut().zip(&marca) {
            *c += u32::from(*m);
        }
    }
    let tolera = (cuerpo.len() / 8) as u32;
    let minimo = (0.6 * tam).max(4.0) / paso;
    let primero = cubre.iter().position(|c| *c > 0)?;
    let ultimo = cubre.iter().rposition(|c| *c > 0)?;
    let mut seps: Vec<f32> = Vec::new();
    let mut huecos: Vec<(f32, f32)> = Vec::new();
    let mut k = primero;
    while k < ultimo {
        if cubre[k] > tolera {
            k += 1;
            continue;
        }
        let a = k;
        while k < ultimo && cubre[k] <= tolera {
            k += 1;
        }
        if (k - a) as f32 >= minimo {
            // Dentro del hueco, donde no lo cruce ningún texto de la cabecera (un rótulo más
            // ancho que su columna, centrado sobre ella, se mete en el hueco).
            let (ga, gb) = (caja.x + a as f32 * paso, caja.x + k as f32 * paso);
            let mut libres = vec![(ga, gb)];
            for f in &filas {
                for (t, _) in f.iter() {
                    let (ta, tb) = (t.x, t.x + t.ancho);
                    libres = libres.into_iter().flat_map(|(p, q)| if tb <= p || ta >= q { vec![(p, q)] } else { [(p, ta), (tb, q)].into_iter().filter(|(u, v)| v - u > 0.5).collect() }).collect();
                }
            }
            // Si no queda nada libre, el borde de un texto (donde no parte ninguno).
            let medio = (ga + gb) / 2.0;
            let borde = || {
                let mut cand = vec![ga, gb];
                for f in &filas {
                    for (t, _) in f.iter() {
                        cand.extend([t.x, t.x + t.ancho].into_iter().filter(|x| *x > ga - 1.5 && *x < gb + 1.5));
                    }
                }
                cand.into_iter().filter(|&x| !filas.iter().flatten().any(|(t, _)| t.x < x - 0.3 && t.x + t.ancho > x + 0.3)).min_by(|u, v| (u - medio).abs().total_cmp(&(v - medio).abs()))
            };
            let x = libres.iter().max_by(|u, v| (u.1 - u.0).total_cmp(&(v.1 - v.0))).map(|(u, v)| (u + v) / 2.0).or_else(borde).unwrap_or(medio);
            seps.push(x);
            huecos.push((ga, gb));
        }
    }
    // Una raya vertical manda sobre el hueco en que cae.
    for &x in cortes_x {
        let mut i = 0;
        while i < seps.len() {
            if (seps[i] - x).abs() <= 4.0 || x >= huecos[i].0 - 4.0 && x <= huecos[i].1 + 4.0 {
                seps.remove(i);
                huecos.remove(i);
            } else {
                i += 1;
            }
        }
        seps.push(x);
        huecos.push((x, x));
    }
    seps.sort_by(f32::total_cmp);
    if seps.is_empty() {
        return None;
    }
    let mut xs = vec![caja.x];
    xs.extend(seps.iter().copied());
    xs.push(caja.derecha());
    let ncol = xs.len() - 1;
    // Una fila con texto largo que cruza columnas es prosa (un pie, un párrafo), no una tabla.
    let col_de = |x: f32| xs.windows(2).position(|w| x >= w[0] && x < w[1]).unwrap_or(ncol - 1);
    let mut con_varias = 0;
    for f in &filas {
        let mut cols: Vec<usize> = f.iter().map(|(t, _)| col_de(t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0)).collect();
        cols.sort();
        cols.dedup();
        if cols.len() >= 2 {
            con_varias += 1;
        }
        let cruza_largo = f.iter().any(|(t, _)| t.texto.chars().count() > 40 && t.ancho > 0.6 * caja.ancho && seps.iter().any(|s| t.x < s - 1.0 && t.x + t.ancho > s + 1.0));
        if cruza_largo {
            return None;
        }
    }
    if con_varias * 10 < filas.len() * 6 {
        return None;
    }
    // Cada columna con algo en al menos dos filas (si no, eran huecos de casualidad).
    for c in 0..ncol {
        let llenas = filas.iter().filter(|f| f.iter().any(|(t, _)| col_de(t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0) == c)).count();
        if llenas < 2.min(filas.len()) {
            return None;
        }
    }
    // Límites de fila: la raya o el borde de banda que haya entre dos filas, o el punto medio.
    let mut ys = vec![caja.y];
    for w in filas.windows(2) {
        let (a, b) = (abajo(&w[0]), arriba(&w[1]));
        let base_a = w[0].iter().map(|x| x.1).fold(f32::MIN, f32::max);
        let base_b = w[1].iter().map(|x| x.1).fold(f32::MAX, f32::min);
        let corte = cortes_y.iter().copied().filter(|y| *y > base_a - 0.2 * tam && *y < base_b - 0.6 * tam).min_by(|p, q| (p - (a + b) / 2.0).abs().total_cmp(&(q - (a + b) / 2.0).abs()));
        let y = corte.unwrap_or((a + b) / 2.0).max(ys.last().unwrap() + 0.5);
        ys.push(y);
    }
    ys.push(caja.abajo().max(ys.last().unwrap() + 0.5));
    // Celdas: una por columna, combinadas donde un texto de la fila cruza la línea.
    let mut celdas = Vec::new();
    for (fi, f) in filas.iter().enumerate() {
        let mut c = 0;
        while c < ncol {
            let mut fin = c + 1;
            // (Un rótulo solo en su fila, «GPT-2 Medium» centrado sobre la tabla, abarca las
            // columnas; uno entre otros de la cabecera se parte.)
            while fin < ncol && f.iter().any(|(t, _)| t.x < xs[fin] - 1.0 && t.x + t.ancho > xs[fin] + 1.0 && t.x < xs[c + 1] && (f.len() == 1 || partir_en(t, &[xs[fin]]).is_none())) {
                fin += 1;
            }
            celdas.push((fi, c, 1, fin - c));
            c = fin;
        }
    }
    Some(TablaCruda { xs, ys, celdas, color, grosor: grosor.clamp(0.25, 3.0) })
}

/// Afina la rejilla de una tabla con líneas cuyas rayas no separan todas las filas ni todas las
/// columnas (las tablas de datos densas, como las de retenciones de Hacienda: una raya cada
/// cinco filas y una vertical por cada grupo de dos columnas, con las columnas sombreadas). Sin
/// esto cada celda de la rejilla lleva cinco filas y dos columnas de números apilados, y en Word
/// esas celdas crecen hasta desbordar la hoja.
///
/// Una franja entre dos rayas se parte en filas si su texto forma filas completas (renglones
/// cortos con texto en casi todas las columnas, a intervalos regulares); y dentro de cada columna
/// se buscan los huecos verticales que ninguna fila de esas franjas cruza. Las líneas nuevas
/// prefieren el borde de un sombreado o de una raya parcial (la cabecera) que caiga en el hueco.
/// Lo que cruza una línea nueva (los rótulos de la cabecera) queda en una celda combinada.
fn afinar_rejilla(tc: &mut TablaCruda, tramos: &[(Tramo, f32)], segs: &[Seg], fondos: &[(Rect, Color)]) {
    let caja = tc.caja();
    let centro_y = |t: &Tramo, b: f32| b - t.letra.tam * 0.3;
    let sel: Vec<&(Tramo, f32)> = tramos
        .iter()
        .filter(|(t, b)| {
            let cx = t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0;
            let cy = centro_y(t, *b);
            cx > caja.x && cx < caja.derecha() && cy > caja.y && cy < caja.abajo()
        })
        .collect();
    if sel.len() < 8 {
        return;
    }
    let ncol0 = tc.xs.len() - 1;
    let col_de = |x: f32, xs: &[f32]| xs.windows(2).position(|w| x >= w[0] && x < w[1]).unwrap_or(xs.len() - 2);
    let cx_de = |t: &Tramo| t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0;
    // Los bordes de sombreado y las rayas que caen en un hueco: ahí va la línea nueva.
    let preferida = |a: f32, b: f32, h: bool| -> Option<f32> {
        let medio = (a + b) / 2.0;
        let mut cand: Vec<f32> = Vec::new();
        for (r, _) in fondos {
            let (p, q) = if h { (r.y, r.abajo()) } else { (r.x, r.derecha()) };
            cand.extend([p, q]);
        }
        cand.extend(segs.iter().filter(|s| s.h == h).map(|s| s.pos));
        cand.into_iter().filter(|v| *v > a + 0.2 && *v < b - 0.2).min_by(|u, v| (u - medio).abs().total_cmp(&(v - medio).abs()))
    };

    // 1. Filas: las franjas entre rayas con varias filas de datos.
    let mut nuevas_y: Vec<f32> = Vec::new();
    let mut cuerpo: Vec<Vec<&(Tramo, f32)>> = Vec::new();
    for w in tc.ys.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        let mut en: Vec<&(Tramo, f32)> = sel.iter().copied().filter(|(t, b)| centro_y(t, *b) > y0 && centro_y(t, *b) < y1).collect();
        if en.len() < 4 {
            continue;
        }
        en.sort_by(|a, b| a.1.total_cmp(&b.1));
        let tam = {
            let mut v: Vec<f32> = en.iter().map(|x| x.0.letra.tam).collect();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2].max(1.0)
        };
        let mut filas: Vec<Vec<&(Tramo, f32)>> = Vec::new();
        for x in en {
            match filas.last_mut() {
                Some(f) if x.1 - f.iter().map(|y| y.1).fold(f32::MIN, f32::max) <= 0.45 * tam => f.push(x),
                _ => filas.push(vec![x]),
            }
        }
        // Renglones cortos (números, códigos), no prosa partida en renglones.
        let n_tramos: usize = filas.iter().map(|f| f.len()).sum();
        let cortos = filas.iter().flatten().filter(|(t, _)| t.texto.chars().count() <= 14).count();
        if cortos * 10 < n_tramos * 8 {
            continue;
        }
        // Una sola fila entre dos rayas: no hay filas que partir, pero sus piezas cuentan para
        // buscar las columnas.
        if filas.len() < 2 {
            if filas[0].len() >= 2 {
                cuerpo.extend(filas);
            }
            continue;
        }
        // Cada fila con texto en casi todas las columnas de la rejilla que tienen texto aquí.
        let cols_fila = |f: &Vec<&(Tramo, f32)>| {
            let mut c: Vec<usize> = f.iter().map(|(t, _)| col_de(cx_de(t), &tc.xs)).collect();
            c.sort();
            c.dedup();
            c
        };
        let mut todas: Vec<usize> = filas.iter().flat_map(&cols_fila).collect();
        todas.sort();
        todas.dedup();
        if todas.len() < 2 && ncol0 >= 2 {
            continue;
        }
        if !filas.iter().all(|f| cols_fila(f).len() * 4 >= todas.len() * 3) {
            continue;
        }
        // Todas con (casi) las mismas piezas: una cabecera de rótulos partidos en renglones
        // («Form W-4, Step 2, / Checkbox / withholding») tiene renglones con más y menos piezas.
        let (pmin_n, pmax_n) = (filas.iter().map(|f| f.len()).min().unwrap_or(0), filas.iter().map(|f| f.len()).max().unwrap_or(0));
        if pmin_n * 5 < pmax_n * 4 {
            continue;
        }
        // A intervalos regulares.
        let bases: Vec<f32> = filas.iter().map(|f| f.iter().map(|x| x.1).sum::<f32>() / f.len() as f32).collect();
        let pasos: Vec<f32> = bases.windows(2).map(|w| w[1] - w[0]).collect();
        let (pmin, pmax) = (pasos.iter().copied().fold(f32::MAX, f32::min), pasos.iter().copied().fold(f32::MIN, f32::max));
        if pmax > 1.6 * pmin || pmin < 0.8 * tam {
            continue;
        }
        let arriba = |f: &[&(Tramo, f32)]| f.iter().map(|(t, b)| b - t.letra.tam * 0.8).fold(f32::MAX, f32::min);
        let abajo = |f: &[&(Tramo, f32)]| f.iter().map(|(t, b)| b + t.letra.tam * 0.2).fold(f32::MIN, f32::max);
        for p in filas.windows(2) {
            let (a, b) = (abajo(&p[0]), arriba(&p[1]));
            let (a, b) = if b > a { (a, b) } else { ((a + b) / 2.0 - 0.01, (a + b) / 2.0 + 0.01) };
            let y = preferida(a - 1.0, b + 1.0, true).unwrap_or((a + b) / 2.0);
            if y > y0 + 0.5 && y < y1 - 0.5 {
                nuevas_y.push(y);
            }
        }
        cuerpo.extend(filas);
    }
    if cuerpo.len() < 3 {
        return;
    }

    // 2. Columnas: en cada columna de la rejilla, los huecos que ninguna fila del cuerpo cruza.
    let mut nuevas_x: Vec<f32> = Vec::new();
    let paso = 0.5f32;
    for c in 0..ncol0 {
        let (x0, x1) = (tc.xs[c], tc.xs[c + 1]);
        let n = (((x1 - x0) / paso).ceil() as usize).clamp(1, 20_000);
        let mut cubre = vec![0u32; n];
        let mut filas_aqui = 0u32;
        let mut tam = 0.0f32;
        for f in &cuerpo {
            let en: Vec<&&(Tramo, f32)> = f.iter().filter(|(t, _)| col_de(cx_de(t), &tc.xs) == c).collect();
            if en.is_empty() {
                continue;
            }
            filas_aqui += 1;
            let mut marca = vec![false; n];
            for (t, _) in en {
                tam = tam.max(t.letra.tam);
                let a = (((t.x - x0) / paso).floor().max(0.0) as usize).min(n - 1);
                let b = (((t.x + t.ancho - x0) / paso).ceil().max(0.0) as usize).min(n - 1);
                for m in marca.iter_mut().take(b + 1).skip(a) {
                    *m = true;
                }
            }
            for (k, m) in cubre.iter_mut().zip(&marca) {
                *k += u32::from(*m);
            }
        }
        if filas_aqui < 3 {
            continue;
        }
        let minimo = (0.6 * tam).max(4.0) / paso;
        // (Lo que cruza un hueco en pocas filas, un rótulo que abarca dos columnas, queda en
        // una celda combinada.)
        let tolera = filas_aqui / 8;
        let (Some(primero), Some(ultimo)) = (cubre.iter().position(|k| *k > tolera), cubre.iter().rposition(|k| *k > tolera)) else { continue };
        let mut k = primero;
        let mut cortes: Vec<f32> = Vec::new();
        while k < ultimo {
            if cubre[k] > tolera {
                k += 1;
                continue;
            }
            let a = k;
            while k < ultimo && cubre[k] <= tolera {
                k += 1;
            }
            if (k - a) as f32 >= minimo {
                let (ga, gb) = (x0 + a as f32 * paso, x0 + k as f32 * paso);
                cortes.push(preferida(ga, gb, false).unwrap_or((ga + gb) / 2.0));
            }
        }
        // El número de la línea de un formulario («2  Devoluciones») va con su rótulo, tras una
        // tabulación: no es una columna.
        if let Some(&x) = cortes.first()
            && x - x0 < 3.5 * tam
            && cuerpo.iter().flatten().filter(|(t, _)| t.x >= x0 && t.x + t.ancho <= x + 2.0).all(|(t, _)| t.texto.trim().chars().count() <= 5)
        {
            cortes.remove(0);
        }
        // Cada columna nueva con texto en al menos un cuarto de las filas del cuerpo (si no,
        // era un hueco de casualidad).
        let mut lim = vec![x0];
        lim.extend(cortes.iter().copied());
        lim.push(x1);
        let llenas = |a: f32, b: f32| cuerpo.iter().filter(|f| f.iter().any(|(t, _)| cx_de(t) >= a && cx_de(t) < b)).count() as u32;
        if lim.windows(2).all(|w| llenas(w[0], w[1]) * 4 >= filas_aqui) {
            nuevas_x.extend(cortes);
        }
    }
    if nuevas_x.is_empty() && nuevas_y.is_empty() {
        return;
    }
    // Las rayas sueltas de la cabecera (la que separa «Ingresos» de sus dos columnas, que no
    // toca ninguna vertical): parten las celdas que cruzan de lado a lado.
    // (Solo por encima de los datos: entre ellos, son las rayas de rellenar de un formulario.)
    let datos = cuerpo.iter().flatten().map(|(t, b)| b - t.letra.tam * 0.8).fold(f32::MAX, f32::min);
    let parciales: Vec<&Seg> = segs
        .iter()
        .filter(|s| !nuevas_x.is_empty() && s.h && s.b - s.a >= 20.0 && s.a >= caja.x - 3.0 && s.b <= caja.derecha() + 3.0 && s.pos > caja.y && s.pos < datos)
        .filter(|s| tc.ys.iter().chain(&nuevas_y).all(|y| (y - s.pos).abs() > 4.0))
        .collect();
    for s in &parciales {
        if nuevas_y.iter().all(|y| (y - s.pos).abs() > 4.0) {
            nuevas_y.push(s.pos);
        }
    }

    // 3. La rejilla nueva y las celdas: cada celda vieja se parte por las líneas nuevas que su
    //    texto no cruza.
    let mut xs = tc.xs.clone();
    xs.extend(nuevas_x.iter().copied().filter(|x| tc.xs.iter().all(|v| (v - x).abs() > 1.0)));
    xs.sort_by(f32::total_cmp);
    let mut ys = tc.ys.clone();
    ys.extend(nuevas_y.iter().copied().filter(|y| tc.ys.iter().all(|v| (v - y).abs() > 1.0)));
    ys.sort_by(f32::total_cmp);
    let indice = |v: f32, en: &[f32]| en.iter().position(|w| (w - v).abs() < 0.01).unwrap_or(0);
    let mut celdas = Vec::new();
    for &(f, c, nf, nc) in &tc.celdas {
        let (r0, r1) = (indice(tc.ys[f], &ys), indice(tc.ys[f + nf], &ys));
        let (c0, c1) = (indice(tc.xs[c], &xs), indice(tc.xs[c + nc], &xs));
        let dentro: Vec<&&(Tramo, f32)> = sel
            .iter()
            .filter(|(t, b)| {
                let (cx, cy) = (cx_de(t), centro_y(t, *b));
                cx >= xs[c0] && cx <= xs[c1] && cy >= ys[r0] && cy <= ys[r1]
            })
            .collect();
        // Primero las columnas; luego, en cada trozo, las filas; y otra vez si las separa una raya
        // suelta de la cabecera, porque un rótulo que abarca dos columnas («Ingresos») solo
        // impide partir su fila, no las de debajo.
        let mut pendientes = vec![(r0, r1, c0, c1, true)];
        while let Some((r0, r1, c0, c1, por_columnas)) = pendientes.pop() {
            let aqui: Vec<&(Tramo, f32)> = dentro
                .iter()
                .filter(|(t, b)| {
                    let (cx, cy) = (cx_de(t), centro_y(t, *b));
                    cx >= xs[c0] && cx <= xs[c1] && cy >= ys[r0] && cy <= ys[r1]
                })
                .map(|x| **x)
                .collect();
            let mut cortes = vec![if por_columnas { c0 } else { r0 }];
            if por_columnas {
                cortes.extend((c0 + 1..c1).filter(|&k| !aqui.iter().any(|(t, _)| t.x < xs[k] - 0.5 && t.x + t.ancho > xs[k] + 0.5 && (aqui.len() < 2 || t.texto.chars().any(char::is_alphabetic) || partir_en(t, &[xs[k]]).is_none()))));
            } else {
                cortes.extend((r0 + 1..r1).filter(|&k| {
                    let raya = parciales.iter().any(|s| (s.pos - ys[k]).abs() <= 4.0);
                    let cubre = parciales.iter().any(|s| (s.pos - ys[k]).abs() <= 4.0 && s.a <= xs[c0] + 6.0 && s.b >= xs[c1] - 6.0);
                    (!raya || cubre) && !aqui.iter().any(|(t, b)| b - t.letra.tam * 0.8 < ys[k] - 0.3 && b + t.letra.tam * 0.2 > ys[k] + 0.3)
                }));
            }
            cortes.push(if por_columnas { c1 } else { r1 });
            if cortes.len() == 2 && !por_columnas {
                celdas.push((r0, c0, r1 - r0, c1 - c0));
                continue;
            }
            for w in cortes.windows(2) {
                if por_columnas {
                    pendientes.push((r0, r1, w[0], w[1], false));
                } else if [w[0], w[1]].iter().any(|&k| parciales.iter().any(|s| (s.pos - ys[k]).abs() <= 4.0)) {
                    pendientes.push((w[0], w[1], c0, c1, true));
                } else {
                    celdas.push((w[0], c0, w[1] - w[0], c1 - c0));
                }
            }
        }
    }
    celdas.sort();
    if std::env::var_os("UCX_DEPURAR").is_some() {
        eprintln!("tabla afinada: {}×{} → {}×{}", tc.ys.len() - 1, tc.xs.len() - 1, ys.len() - 1, xs.len() - 1);
    }
    tc.xs = xs;
    tc.ys = ys;
    tc.celdas = celdas;
}

// ───────────────────────────── figuras ─────────────────────────────

/// De dónde sale una pieza gráfica de la hoja.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Origen {
    Dibujo(usize),
    Seg(usize),
    Fondo(usize),
    Imagen(usize),
}

/// Una figura reconocida: sus piezas gráficas, sus rótulos (índices en los tramos) y su caja.
#[derive(Debug)]
struct Figura {
    caja: Rect,
    piezas: Vec<Origen>,
    rotulos: Vec<usize>,
    /// Las tablas con líneas (vacías de texto) que eran su rejilla.
    tablas: Vec<usize>,
}

/// Cuántos trozos no rectos (curvas, diagonales) pinta un elemento: lo que distingue la gráfica
/// de una figura (curvas de datos, flechas, arcos) de las cajas y rayas de un formulario.
fn trozos_curvos(e: &Elemento) -> usize {
    match e {
        Elemento::Linea { desde, hasta, .. } => usize::from((desde.0 - hasta.0).abs() >= 0.5 && (desde.1 - hasta.1).abs() >= 0.5),
        Elemento::Trayecto { figuras, .. } => {
            let mut n = 0;
            for f in figuras {
                let mut p = f.inicio;
                for t in &f.tramos {
                    match t {
                        ucx_modelo::TramoTrayecto::Linea(x, y) => {
                            if (p.0 - x).abs() >= 0.5 && (p.1 - y).abs() >= 0.5 {
                                n += 1;
                            }
                            p = (*x, *y);
                        }
                        ucx_modelo::TramoTrayecto::Bezier(_, _, d) => {
                            n += 1;
                            p = *d;
                        }
                    }
                }
            }
            n
        }
        Elemento::Grupo { elementos, .. } | Elemento::Efecto { elementos, .. } => elementos.iter().map(trozos_curvos).sum(),
        _ => 0,
    }
}

/// Las figuras de la hoja: grupos de piezas gráficas cercanas (trazos, rellenos, imágenes) con
/// curvas o diagonales (una gráfica, un diagrama con flechas) y sus rótulos pequeños (marcas de
/// los ejes, leyendas, nombres de las cajas). Una figura va entera como un dibujo, rótulos
/// incluidos: así sus rótulos no se toman por texto del flujo (ni por los rótulos sueltos de un
/// formulario) y su rejilla no se toma por una tabla.
fn figuras(r: &Recogido, segs: &[Seg], crudas: &[TablaCruda], hoja: (f32, f32), cuerpo: f32) -> Vec<Figura> {
    // Las piezas con su caja.
    let mut piezas: Vec<(Rect, Origen, usize)> = Vec::new();
    for (i, e) in r.dibujos.iter().enumerate() {
        piezas.push((caja_elemento(e), Origen::Dibujo(i), trozos_curvos(e)));
    }
    for (i, s) in segs.iter().enumerate() {
        let c = if s.h { Rect::nuevo(s.a, s.pos - 0.5, s.b - s.a, 1.0) } else { Rect::nuevo(s.pos - 0.5, s.a, 1.0, s.b - s.a) };
        piezas.push((c, Origen::Seg(i), 0));
    }
    for (i, (c, _)) in r.fondos.iter().enumerate() {
        piezas.push((*c, Origen::Fondo(i), 0));
    }
    for (i, im) in r.imagenes.iter().enumerate() {
        piezas.push((im.caja, Origen::Imagen(i), 0));
    }
    // Lo que abarca casi toda la hoja (marcos, fondos) no es de ninguna figura.
    piezas.retain(|(c, _, _)| !(c.ancho > hoja.0 * 0.85 && c.alto > hoja.1 * 0.5) && c.ancho.is_finite() && c.alto.is_finite());
    if piezas.iter().all(|p| p.2 == 0) {
        return Vec::new();
    }
    // Grupos de piezas a menos de 3 pt (unión por cercanía, barriendo en y).
    const CERCA: f32 = 3.0;
    let n = piezas.len();
    let mut orden: Vec<usize> = (0..n).collect();
    orden.sort_by(|a, b| piezas[*a].0.y.total_cmp(&piezas[*b].0.y));
    let mut padre: Vec<usize> = (0..n).collect();
    fn raiz(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut activos: Vec<usize> = Vec::new();
    for &i in &orden {
        let c = piezas[i].0;
        activos.retain(|&j| piezas[j].0.abajo() + CERCA >= c.y);
        for &j in &activos {
            let d = piezas[j].0;
            if c.x <= d.derecha() + CERCA && d.x <= c.derecha() + CERCA {
                let (a, b) = (raiz(&mut padre, i), raiz(&mut padre, j));
                if a != b {
                    padre[a] = b;
                }
            }
        }
        activos.push(i);
    }
    let mut grupos: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let k = raiz(&mut padre, i);
        grupos.entry(k).or_default().push(i);
    }
    let mut grupos: Vec<Vec<usize>> = grupos.into_values().collect();
    grupos.sort_by_key(|g| g[0]);
    // Los grupos cercanos (las cajas de un diagrama separadas por sus flechas, las columnas de
    // uno) se juntan: hasta 10 pt entre sus cajas.
    let caja_de = |g: &[usize]| g[1..].iter().fold(piezas[g[0]].0, |c, &i| union(c, piezas[i].0));
    let mut cajas: Vec<Rect> = grupos.iter().map(|g| caja_de(g)).collect();
    loop {
        let mut junto = false;
        let mut a = 0;
        while a < grupos.len() {
            let mut b = a + 1;
            while b < grupos.len() {
                let (ca, cb) = (cajas[a], cajas[b]);
                if ca.x <= cb.derecha() + 10.0 && cb.x <= ca.derecha() + 10.0 && ca.y <= cb.abajo() + 10.0 && cb.y <= ca.abajo() + 10.0 {
                    let g = grupos.swap_remove(b);
                    cajas.swap_remove(b);
                    grupos[a].extend(g);
                    cajas[a] = union(ca, cb);
                    junto = true;
                } else {
                    b += 1;
                }
            }
            a += 1;
        }
        if !junto {
            break;
        }
    }

    let centro = |t: &Tramo, base: f32| (t.x + t.ancho / 2.0, base - t.letra.tam * 0.3);
    let dentro = |c: &Rect, (x, y): (f32, f32), m: f32| x >= c.x - m && x <= c.derecha() + m && y >= c.y - m && y <= c.abajo() + m;
    let mut tomados = vec![false; r.tramos.len()];
    let mut out = Vec::new();
    for g in grupos {
        let curvos: usize = g.iter().map(|&i| piezas[i].2).sum();
        let con_curvas = g.iter().filter(|&&i| piezas[i].2 > 0).count();
        // (Un degradado o una trama que el lector ha pintado es un relleno más, no una foto.)
        let imagenes = g.iter().filter(|&&i| matches!(piezas[i].1, Origen::Imagen(k) if !r.imagenes[k].id.starts_with(ucx_modelo::PREFIJO_PINTADO))).count();
        let caja = caja_de(&g);
        if caja.ancho < 40.0 || caja.alto < 25.0 {
            continue;
        }
        // Curvas de verdad: varias (una gráfica con su curva y sus flechas, un diagrama) o
        // muchos trozos. Un solo recuadro redondeado (4 curvas) o una casilla no lo son.
        let grafica = con_curvas >= 2 && curvos >= 6 || curvos >= 24;
        // Una imagen (una gráfica pegada como foto) cuenta si lleva rótulos alrededor (se mira
        // después, con los rótulos).
        if !grafica && imagenes == 0 {
            continue;
        }
        // Los rótulos: lo de dentro de la caja, y lo pequeño y corto pegado por fuera (las
        // marcas de los ejes, sus títulos), en dos pasadas (las marcas y, tras ellas, el título).
        let mut rotulos: Vec<usize> = Vec::new();
        let mut grandes = 0usize;
        let mut letras = 0usize;
        for (i, (t, base)) in r.tramos.iter().enumerate() {
            if !tomados[i] && dentro(&caja, centro(t, *base), 0.0) {
                let n = t.texto.trim().chars().count();
                letras += n;
                if t.letra.tam >= 0.9 * cuerpo {
                    grandes += n;
                }
                rotulos.push(i);
            }
        }
        // Prosa dentro (un recuadro redondeado con texto, una fórmula grande con sus
        // delimitadores dibujados): no es una figura.
        if grandes > 150 || letras > 0 && grandes * 10 > letras * 6 && curvos < 24 && imagenes == 0 {
            continue;
        }
        let mut total = caja;
        for (i, _) in rotulos.iter().map(|&i| (i, ())) {
            let (t, base) = &r.tramos[i];
            total = union(total, Rect::nuevo(t.x, base - t.letra.tam * 0.8, t.ancho, t.letra.tam));
        }
        for _ in 0..2 {
            let antes = rotulos.len();
            for (i, (t, base)) in r.tramos.iter().enumerate() {
                if tomados[i] || rotulos.contains(&i) {
                    continue;
                }
                let corto = t.texto.trim().chars().count() <= 30;
                let pequeno = t.letra.tam <= 0.8 * cuerpo;
                let margen = 1.2 * t.letra.tam + 2.0;
                let caja_t = Rect::nuevo(t.x, base - t.letra.tam * 0.8, t.ancho, t.letra.tam);
                let cerca = caja_t.x <= total.derecha() + margen && total.x <= caja_t.derecha() + margen && caja_t.y <= total.abajo() + margen && total.y <= caja_t.abajo() + margen;
                if corto && pequeno && cerca {
                    rotulos.push(i);
                }
            }
            for &i in &rotulos[antes..] {
                let (t, base) = &r.tramos[i];
                total = union(total, Rect::nuevo(t.x, base - t.letra.tam * 0.8, t.ancho, t.letra.tam));
            }
            if rotulos.len() == antes {
                break;
            }
        }
        // Una imagen sin trazos es una figura si lleva varios rótulos pequeños (las marcas de
        // los ejes de una gráfica); una foto sola, o con un pie, sigue siendo una imagen.
        if !grafica && rotulos.iter().filter(|&&i| r.tramos[i].0.letra.tam <= 0.8 * cuerpo && r.tramos[i].0.texto.trim().chars().count() <= 30).count() < 3 {
            continue;
        }
        // Las tablas con líneas de dentro: si llevan texto en sus celdas son tablas de verdad
        // (y esto no es una figura); si no, eran la rejilla de la gráfica.
        let mut tablas = Vec::new();
        let mut es_tabla = false;
        for (ti, tc) in crudas.iter().enumerate() {
            let tcaja = Rect::nuevo(tc.xs[0], tc.ys[0], tc.xs.last().unwrap() - tc.xs[0], tc.ys.last().unwrap() - tc.ys[0]);
            if solapa(&tcaja, &total) <= 0.0 {
                continue;
            }
            let con_texto = tc
                .celdas
                .iter()
                .filter(|&&(f, c, nf, nc)| {
                    let cel = Rect::nuevo(tc.xs[c], tc.ys[f], tc.xs[c + nc] - tc.xs[c], tc.ys[f + nf] - tc.ys[f]);
                    r.tramos.iter().any(|(t, b)| dentro(&cel, centro(t, *b), 0.0))
                })
                .count();
            // Una curva ancha dentro (la de una gráfica con su marco y su rejilla) dice que no
            // es una tabla aunque la leyenda caiga en alguna «celda».
            let curva_ancha = g.iter().any(|&i| piezas[i].2 > 0 && piezas[i].0.ancho >= 0.3 * tcaja.ancho && solapa(&piezas[i].0, &tcaja) > 0.0);
            if con_texto * 10 >= tc.celdas.len() * 3 && con_texto >= 3 && !curva_ancha {
                es_tabla = true;
            }
            tablas.push(ti);
        }
        if es_tabla {
            continue;
        }
        for &i in &rotulos {
            tomados[i] = true;
        }
        out.push(Figura { caja: total, piezas: g.iter().map(|&i| piezas[i].1).collect(), rotulos, tablas });
    }
    out
}

/// Las marquitas de las casillas de un carácter: renglones hechos solo de «I» (o «|») sueltos y
/// separados (cuatro o más), sobre una raya horizontal (el fondo de la caja) que los abarca. Salen
/// de los tramos y van, con su texto tal cual, como dibujos en su sitio.
fn marcas_de_casillas(r: &mut Recogido, segs: &[Seg]) -> Vec<Dibujo> {
    let es_marca = |t: &Tramo| {
        let s = t.texto.trim();
        !s.is_empty() && s.chars().all(|c| matches!(c, 'I' | '|' | '¦' | ' '))
    };
    if r.textos.len() != r.tramos.len() {
        return Vec::new();
    }
    let candidatos: Vec<usize> = (0..r.tramos.len()).filter(|&i| es_marca(&r.tramos[i].0)).collect();
    let mut fuera = vec![false; r.tramos.len()];
    let mut out = Vec::new();
    let mut hecho = vec![false; r.tramos.len()];
    for &i in &candidatos {
        if hecho[i] {
            continue;
        }
        let (t, base) = (&r.tramos[i].0, r.tramos[i].1);
        let tam = t.letra.tam.max(1.0);
        let grupo: Vec<usize> = candidatos.iter().copied().filter(|&j| !hecho[j] && (r.tramos[j].1 - base).abs() < 1.0).collect();
        for &j in &grupo {
            hecho[j] = true;
        }
        let marcas: usize = grupo.iter().map(|&j| r.tramos[j].0.texto.chars().filter(|c| !c.is_whitespace()).count()).sum();
        let x0 = grupo.iter().map(|&j| r.tramos[j].0.x).fold(f32::MAX, f32::min);
        let x1 = grupo.iter().map(|&j| r.tramos[j].0.x + r.tramos[j].0.ancho).fold(f32::MIN, f32::max);
        // Separadas: de media más de una letra entre marca y marca.
        let separadas = marcas >= 4 && (x1 - x0) / (marcas as f32) > 0.8 * tam;
        // Sobre (o casi) una raya horizontal que las abarca: el fondo de la caja.
        let con_caja = segs.iter().any(|s| s.h && s.pos > base - 0.5 * tam && s.pos < base + 0.6 * tam && s.a <= x0 + 1.0 && s.b >= x1 - 1.0);
        if !(separadas && con_caja) {
            continue;
        }
        let els: Vec<Elemento> = grupo.iter().map(|&j| Elemento::Texto(r.textos[j].clone())).collect();
        let caja = Rect::nuevo(x0, base - tam, x1 - x0, tam * 1.2);
        for &j in &grupo {
            fuera[j] = true;
        }
        out.push(Dibujo { caja, elementos: els });
    }
    if !out.is_empty() {
        let mut k = 0;
        r.tramos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
        let mut k = 0;
        r.textos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
    }
    out
}

/// Los textos enormes que tienen dentro otros renglones (una marca de agua detrás del texto).
/// Salen de los tramos y van, tal cual, como dibujos en su sitio.
fn marcas_de_agua(r: &mut Recogido, cuerpo: f32) -> Vec<Dibujo> {
    if r.textos.len() != r.tramos.len() {
        return Vec::new();
    }
    let caja = |t: &Tramo, base: f32| Rect::nuevo(t.x, base - 0.75 * t.letra.tam, t.ancho, 0.75 * t.letra.tam);
    let mut fuera = vec![false; r.tramos.len()];
    let mut out = Vec::new();
    for i in 0..r.tramos.len() {
        let (t, base) = (&r.tramos[i].0, r.tramos[i].1);
        let tam = t.letra.tam;
        if tam < 20.0 || tam < 2.5 * cuerpo || t.texto.trim().chars().count() < 3 {
            continue;
        }
        let c = caja(t, base);
        // Renglones de letra normal que caen dentro (el centro de su tramo): dos o más bases.
        let mut bases: Vec<f32> = r
            .tramos
            .iter()
            .enumerate()
            .filter(|&(j, (o, b))| {
                let (cx, cy) = (o.x + o.ancho / 2.0, b - 0.3 * o.letra.tam);
                j != i && o.letra.tam < 0.5 * tam && cx > c.x && cx < c.derecha() && cy > c.y && cy < c.abajo()
            })
            .map(|(_, (_, b))| *b)
            .collect();
        bases.sort_by(f32::total_cmp);
        bases.dedup_by(|a, b| (*a - *b).abs() < 1.0);
        if bases.len() < 2 {
            continue;
        }
        fuera[i] = true;
        out.push(Dibujo { caja: Rect::nuevo(c.x, c.y, c.ancho, tam), elementos: vec![Elemento::Texto(r.textos[i].clone())] });
    }
    if !out.is_empty() {
        let mut k = 0;
        r.tramos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
        let mut k = 0;
        r.textos.retain(|_| {
            k += 1;
            !fuera[k - 1]
        });
    }
    out
}

fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    Rect::nuevo(x0, y0, a.derecha().max(b.derecha()) - x0, a.abajo().max(b.abajo()) - y0)
}

// ───────────────────────────── renglones ─────────────────────────────

/// Junta los tramos en renglones (misma línea base) y parte cada renglón en piezas donde hay
/// un hueco grande (columnas, tabulaciones).
fn renglones(tramos: Vec<(Tramo, f32)>) -> Vec<Renglon> {
    renglones_con(tramos, &[])
}

/// Los canales entre columnas de la hoja: franjas verticales (de 6 pt o más, por el centro de
/// la hoja) que casi ningún renglón cruza y con mucho texto a los dos lados. Un renglón que pasa
/// por encima de uno se parte ahí aunque el hueco sea estrecho (las columnas de un artículo de
/// ACL van a 0,6 cm, menos de lo que separa dos piezas de un renglón).
fn canales(tramos: &[(Tramo, f32)], ancho: f32) -> Vec<(f32, f32)> {
    if !(ancho.is_finite() && ancho > 50.0) || tramos.len() < 40 {
        return Vec::new();
    }
    let n = ancho.ceil() as usize + 1;
    // Por cada x, cuántos renglones (líneas base distintas) la cubren.
    let mut bases: Vec<(f32, f32, f32)> = tramos.iter().map(|(t, b)| (*b, t.x, t.x + t.ancho)).collect();
    bases.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cubre = vec![0u32; n];
    let mut lineas = 0u32;
    let mut i = 0;
    while i < bases.len() {
        let mut j = i;
        while j < bases.len() && bases[j].0 - bases[i].0 < 1.0 {
            j += 1;
        }
        let mut marca = vec![false; n];
        // Un renglón centrado en la hoja de una sola pieza (el título, los autores, el correo
        // de la primera hoja de un artículo) cruza el canal sin ser de ninguna columna: no lo
        // tapa. (Sin esto, en la primera hoja de BERT el canal no se ve y los renglones de las
        // dos columnas se juntan.)
        let (g0, g1) = (bases[i..j].iter().map(|b| b.1).fold(f32::MAX, f32::min), bases[i..j].iter().map(|b| b.2).fold(f32::MIN, f32::max));
        let ocupado: f32 = bases[i..j].iter().map(|b| b.2 - b.1).sum();
        // (Seguido: sin un hueco que lo parta en dos mitades llenas de texto; dos columnas a la
        // par no lo son.)
        let mut xs: Vec<(f32, f32)> = bases[i..j].iter().map(|b| (b.1, b.2)).collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seguido = (1..xs.len()).all(|k| {
            let izq: f32 = xs[..k].iter().map(|p| p.1 - p.0).sum();
            let der: f32 = xs[k..].iter().map(|p| p.1 - p.0).sum();
            xs[k].0 - xs[k - 1].1 < 6.0 || izq < 0.3 * ancho || der < 0.3 * ancho
        });
        let centrado = seguido && ((g0 + g1) / 2.0 - ancho / 2.0).abs() < 0.05 * ancho && ocupado > 0.9 * (g1 - g0) && g0 > 0.1 * ancho && g1 < 0.9 * ancho;
        if centrado {
            i = j;
            continue;
        }
        for &(_, x0, x1) in &bases[i..j] {
            let (a, b) = (x0.max(0.0) as usize, (x1.max(0.0) as usize).min(n - 1));
            for m in marca.iter_mut().take(b + 1).skip(a) {
                *m = true;
            }
        }
        for (c, m) in cubre.iter_mut().zip(&marca) {
            *c += u32::from(*m);
        }
        lineas += 1;
        i = j;
    }
    if lineas < 20 {
        return Vec::new();
    }
    let vacio = (lineas / 20).max(2);
    let lleno = lineas * 3 / 10;
    if std::env::var_os("UCX_DEPURAR_CANALES").is_some() {
        let (a, b) = ((ancho * 0.25) as usize, ((ancho * 0.75) as usize).min(n - 1));
        let min = (a..b).min_by_key(|&x| cubre[x]).unwrap_or(a);
        eprintln!("canales: {lineas} renglones, vacío ≤ {vacio}, lleno ≥ {lleno}; mínimo {} en x={min}", cubre[min]);
    }
    let mut out = Vec::new();
    let mut x = (ancho * 0.25) as usize;
    let fin = ((ancho * 0.75) as usize).min(n - 1);
    while x < fin {
        if cubre[x] > vacio {
            x += 1;
            continue;
        }
        let a = x;
        while x < fin && cubre[x] <= vacio {
            x += 1;
        }
        let b = x;
        // (Lo lleno se busca algo lejos del canal: los renglones de una columna no acaban
        // todos en el mismo sitio, como el resumen sangrado de la primera hoja de un artículo.)
        let v = ((ancho * 0.04) as usize).max(4);
        let izq = cubre[a.saturating_sub(v)..a].iter().copied().max().unwrap_or(0);
        let der = cubre[b..(b + v).min(n)].iter().copied().max().unwrap_or(0);
        if b - a >= 6 && izq >= lleno && der >= lleno {
            out.push((a as f32, b as f32));
        }
    }
    out
}

/// Un texto que puede ser un índice, una llamada de nota o un trozo de fórmula (pocas letras).
fn es_corto(s: &str) -> bool {
    s.trim().chars().count() <= 10
}

fn renglones_con(mut tramos: Vec<(Tramo, f32)>, canales: &[(f32, f32)]) -> Vec<Renglon> {
    tramos.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.x.total_cmp(&b.0.x)));
    let mut lineas: Vec<(f32, Vec<(Tramo, f32)>)> = Vec::new();
    for (t, base) in tramos {
        // Se busca el renglón con la línea base más cercana entre los últimos (un superíndice
        // sube, pero es del mismo renglón si se solapa en vertical).
        let mut mejor: Option<usize> = None;
        for (i, (b, ts)) in lineas.iter().enumerate().rev().take(8) {
            let tam_l = ts.iter().map(|x| x.0.letra.tam).fold(0.0, f32::max);
            let tol = 0.3 * t.letra.tam.min(tam_l).max(1.0);
            let d = base - b;
            // Si el renglón empezó por un exponente («ᴸ» de «Adapterᴸ (0.37M)»), lo de la
            // letra mayor también vale como su base.
            let b_mayor = ts.iter().max_by(|x, y| x.0.letra.tam.total_cmp(&y.0.letra.tam)).map(|x| x.1).unwrap_or(*b);
            if (base - b_mayor).abs() <= tol && (t.letra.tam - tam_l).abs() < 0.05 * tam_l && !ts.iter().any(|(o, _)| t.x < o.x + o.ancho - 1.5 && o.x < t.x + t.ancho - 1.5) {
                mejor = Some(i);
                break;
            }
            let solapa_x = ts.iter().any(|(o, _)| t.x < o.x + o.ancho - 1.5 && o.x < t.x + t.ancho - 1.5);
            if solapa_x && d.abs() > 0.05 * t.letra.tam {
                continue;
            }
            if d.abs() <= tol {
                mejor = Some(i);
                break;
            }
            // Superíndice o subíndice: letra más pequeña, desplazada menos de media letra y
            // pegada (por delante o por detrás) a un tramo del renglón.
            let mayor = t.letra.tam.max(tam_l);
            let menor = t.letra.tam.min(tam_l);
            let pegado = ts.iter().any(|(o, _)| {
                let hueco = (t.x - (o.x + o.ancho)).max(o.x - (t.x + t.ancho));
                hueco < 0.6 * mayor
            });
            // (Un índice mide al menos ~40 % de su letra: un rótulo diminuto junto a un título
            // enorme no lo es.)
            // (Y el índice es corto: unas letras junto a una letra grande, un icono o una
            // capitular, no se suben a ella en un solo renglón.)
            let indice_corto = if t.letra.tam < tam_l { es_corto(&t.texto) } else { ts.iter().all(|(o, _)| o.letra.tam >= 0.85 * tam_l || es_corto(&o.texto)) };
            if menor < 0.85 * mayor && menor >= 0.4 * mayor && d.abs() <= 0.5 * mayor && pegado && indice_corto {
                mejor = Some(i);
                break;
            }
        }
        match mejor {
            Some(i) => lineas[i].1.push((t, base)),
            None => lineas.push((base, vec![(t, base)])),
        }
    }
    // Segunda pasada: los tramos de letra pequeña que quedaron en un renglón propio (llamadas
    // de nota ∗ † ¹, exponentes) van al renglón de letra mayor al que están pegados.
    let n = lineas.len();
    let pegado_a = |t: &Tramo, base: f32, o: &Tramo, b: f32| -> bool {
        let hueco = (t.x - (o.x + o.ancho)).max(o.x - (t.x + t.ancho));
        o.letra.tam * 0.85 > t.letra.tam && t.letra.tam >= 0.4 * o.letra.tam && hueco < 0.6 * o.letra.tam && hueco > -1.5 && (base - b).abs() <= 0.5 * o.letra.tam
    };
    for i in 0..n {
        let mut k = 0;
        while k < lineas[i].1.len() {
            let (t, base) = (&lineas[i].1[k].0, lineas[i].1[k].1);
            // Si ya está pegado a uno mayor de su renglón, se queda. (Y un texto largo no es un
            // índice: los renglones junto a un icono grande siguen siendo renglones.)
            if !es_corto(&t.texto) || lineas[i].1.iter().any(|(o, b)| pegado_a(t, base, o, *b)) {
                k += 1;
                continue;
            }
            let mut destino = None;
            for j in 0..n {
                if j == i {
                    continue;
                }
                // Dentro de la banda de un renglón de letra mayor (subíndices y fracciones de
                // una fórmula): también es suyo.
                // Solo cuenta lo de letra mayor que está cerca en horizontal (no un título de
                // otra columna que comparta línea base).
                let mayores: Vec<&(Tramo, f32)> = lineas[j]
                    .1
                    .iter()
                    .filter(|(o, b)| {
                        let hueco = (t.x - (o.x + o.ancho)).max(o.x - (t.x + t.ancho));
                        o.letra.tam * 0.85 > t.letra.tam && t.letra.tam >= 0.4 * o.letra.tam && (base - b).abs() <= 0.7 * o.letra.tam && hueco < 2.0 * o.letra.tam
                    })
                    .collect();
                let x0 = mayores.iter().map(|x| x.0.x).fold(f32::MAX, f32::min);
                let x1 = mayores.iter().map(|x| x.0.x + x.0.ancho).fold(f32::MIN, f32::max);
                let dentro = !mayores.is_empty() && t.x >= x0 - 2.0 - 2.0 * t.letra.tam && t.x + t.ancho <= x1 + 2.0 + 2.0 * t.letra.tam;
                if dentro || lineas[j].1.iter().any(|(o, b)| pegado_a(t, base, o, *b)) {
                    destino = Some(j);
                    break;
                }
            }
            match destino {
                Some(j) => {
                    let x = lineas[i].1.remove(k);
                    lineas[j].1.push(x);
                }
                None => k += 1,
            }
        }
    }
    lineas.retain(|l| !l.1.is_empty());
    let mut out = Vec::new();
    for (_, mut ts) in lineas {
        ts.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        // La línea base del renglón: la del tramo de letra más grande.
        let base = ts.iter().max_by(|a, b| a.0.letra.tam.total_cmp(&b.0.letra.tam)).map(|x| x.1).unwrap_or(0.0);
        let mut pieza: Vec<Tramo> = Vec::new();
        let mut fin = f32::MIN;
        let mut tam_p = 0.0f32;
        for (mut t, b) in ts {
            t.sube = base - b;
            let hueco = t.x - fin;
            let tam = t.letra.tam.max(tam_p);
            // (Lo de la izquierda puede acabar dentro del canal: en la primera hoja de un artículo el
            // resumen va sangrado y marca el canal más a la izquierda que el texto de debajo.)
            let en_canal = hueco > 0.5 * tam && canales.iter().any(|c| t.x >= c.1 - 1.0 && (fin <= c.0 + 1.0 || (fin <= c.1 - 0.4 * tam && t.x <= c.1 + 2.5 * tam)));
            if !pieza.is_empty() && (hueco > 1.6 * tam.max(4.0) || en_canal) {
                out.push(cerrar_renglon(std::mem::take(&mut pieza), base));
                tam_p = 0.0;
            } else if let Some(u) = pieza.last_mut()
                && hueco > 0.15 * tam
                && !u.texto.ends_with(' ')
                && !t.texto.starts_with(' ')
            {
                u.texto.push(' ');
            }
            fin = fin.max(t.x + t.ancho);
            tam_p = tam_p.max(t.letra.tam);
            // Juntar con el anterior si es el mismo formato y está pegado.
            if let Some(u) = pieza.last_mut()
                && mismo_formato(u, &t)
                && t.x - (u.x + u.ancho) < 0.3 * t.letra.tam
            {
                u.texto.push_str(&t.texto);
                u.ancho = t.x + t.ancho - u.x;
                continue;
            }
            pieza.push(t);
        }
        if !pieza.is_empty() {
            out.push(cerrar_renglon(pieza, base));
        }
    }
    out.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.caja.x.total_cmp(&b.caja.x)));
    out
}

/// En una celda, un trozo suelto que queda a media altura junto a otros renglones (el «×2» a la
/// derecha de una matriz de dos renglones) va en el renglón más cercano: en Word cada renglón de
/// una celda ocupa su alto entero y la fila crecería.
fn juntar_superpuestos(mut rs: Vec<Renglon>) -> Vec<Renglon> {
    let mut i = 0;
    while i < rs.len() {
        let r = &rs[i];
        let largo = |x: &Renglon| x.tramos.iter().map(|t| t.texto.chars().count()).sum::<usize>();
        let destino = (0..rs.len())
            .filter(|&j| {
                let q = &rs[j];
                let tam = tam_renglon(q).max(tam_renglon(r));
                j != i && largo(q) >= largo(r) && (q.base - r.base).abs() > 0.05 * tam && (q.base - r.base).abs() < 0.75 * tam && (r.caja.x >= q.caja.derecha() || r.caja.derecha() <= q.caja.x)
            })
            .min_by(|&a, &b| (rs[a].base - r.base).abs().total_cmp(&(rs[b].base - r.base).abs()));
        match destino {
            Some(j) => {
                let r = rs.remove(i);
                let j = if j > i { j - 1 } else { j };
                let q = &mut rs[j];
                q.tramos.extend(r.tramos);
                q.tramos.sort_by(|a, b| a.x.total_cmp(&b.x));
                let x0 = q.caja.x.min(r.caja.x);
                let x1 = q.caja.derecha().max(r.caja.derecha());
                q.caja.x = x0;
                q.caja.ancho = x1 - x0;
                i = 0;
            }
            None => i += 1,
        }
    }
    rs
}

/// En una celda, las piezas de una misma línea base (dos cifras separadas por un hueco, en una
/// celda que abarca dos columnas) son un renglón con una tabulación, no dos renglones: escritas
/// una debajo de otra la fila crece y las cifras quedan en otra altura que las de al lado.
fn juntar_misma_linea(mut rs: Vec<Renglon>) -> Vec<Renglon> {
    rs.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.caja.x.total_cmp(&b.caja.x)));
    let mut out: Vec<Renglon> = Vec::with_capacity(rs.len());
    for r in rs {
        if let Some(q) = out.last_mut() {
            let tam = tam_renglon(q).min(tam_renglon(&r));
            let ratio = tam_renglon(q).max(tam_renglon(&r)) / tam;
            if (q.base - r.base).abs() < 0.2 * tam && ratio < 1.3 && (r.caja.x >= q.caja.derecha() || r.caja.derecha() <= q.caja.x) {
                q.tramos.extend(r.tramos);
                q.tramos.sort_by(|a, b| a.x.total_cmp(&b.x));
                let x0 = q.caja.x.min(r.caja.x);
                let x1 = q.caja.derecha().max(r.caja.derecha());
                let y0 = q.caja.y.min(r.caja.y);
                let y1 = q.caja.abajo().max(r.caja.abajo());
                q.caja = Rect::nuevo(x0, y0, x1 - x0, y1 - y0);
                continue;
            }
        }
        out.push(r);
    }
    out
}

fn mismo_formato(a: &Tramo, b: &Tramo) -> bool {
    a.letra == b.letra && a.color == b.color && a.subrayado == b.subrayado && a.tachado == b.tachado && (a.sube - b.sube).abs() < 0.5 && a.enlace == b.enlace
}

fn cerrar_renglon(mut tramos: Vec<Tramo>, base: f32) -> Renglon {
    // La línea base de la pieza es la de su letra mayor (una pieza de otra columna que se
    // juntó al renglón por estar casi a la par conserva la suya).
    let mut base = base;
    if let Some(m) = tramos.iter().max_by(|a, b| a.letra.tam.total_cmp(&b.letra.tam)).map(|t| t.sube)
        && m.abs() > 0.01
    {
        base -= m;
        for t in &mut tramos {
            t.sube -= m;
        }
    }
    let x0 = tramos.iter().map(|t| t.x).fold(f32::MAX, f32::min);
    let x1 = tramos.iter().map(|t| t.x + t.ancho).fold(f32::MIN, f32::max);
    let tam = tramos.iter().map(|t| t.letra.tam).fold(0.0, f32::max);
    Renglon { base, caja: Rect::nuevo(x0, base - tam * 0.8, x1 - x0, tam), tramos }
}

fn tam_renglon(r: &Renglon) -> f32 {
    r.tramos.iter().map(|t| t.letra.tam).fold(0.0, f32::max).max(1.0)
}

// ───────────────────────────── bloques, franjas y columnas ─────────────────────────────

/// Un bloque de renglones seguidos que van juntos en vertical, o un objeto del flujo (una tabla
/// o una imagen) que ocupa su sitio en las franjas y columnas como un bloque más.
#[derive(Debug, Clone)]
struct BloqueTexto {
    renglones: Vec<Renglon>,
    /// El objeto: su índice en la lista de objetos de la hoja y su caja.
    objeto: Option<(usize, Rect)>,
}

impl BloqueTexto {
    fn de(renglones: Vec<Renglon>) -> BloqueTexto {
        BloqueTexto { renglones, objeto: None }
    }
    fn x0(&self) -> f32 {
        if let Some((_, c)) = self.objeto {
            return c.x;
        }
        self.renglones.iter().map(|r| r.caja.x).fold(f32::MAX, f32::min)
    }
    fn x1(&self) -> f32 {
        if let Some((_, c)) = self.objeto {
            return c.derecha();
        }
        self.renglones.iter().map(|r| r.caja.derecha()).fold(f32::MIN, f32::max)
    }
    fn y0(&self) -> f32 {
        if let Some((_, c)) = self.objeto {
            return c.y;
        }
        self.renglones.first().map(|r| r.caja.y).unwrap_or(0.0)
    }
    fn y1(&self) -> f32 {
        if let Some((_, c)) = self.objeto {
            return c.abajo();
        }
        self.renglones.last().map(|r| r.base + tam_renglon(r) * 0.25).unwrap_or(0.0)
    }
}

fn bloques(rs: Vec<Renglon>) -> Vec<BloqueTexto> {
    let mut bs: Vec<BloqueTexto> = Vec::new();
    for r in rs {
        let tam = tam_renglon(&r);
        let mut mejor: Option<(usize, f32)> = None;
        for (i, b) in bs.iter().enumerate() {
            let u = b.renglones.last().unwrap();
            let tu = tam_renglon(u);
            let d = r.base - u.base;
            if d <= 0.1 || d > 2.1 * tu.max(tam) {
                continue;
            }
            if (tam / tu) > 1.35 || (tu / tam) > 1.35 {
                continue;
            }
            // Solape horizontal con el bloque (o empiezan a la par).
            let (bx0, bx1) = (b.x0(), b.x1());
            let solape = r.caja.derecha().min(bx1) - r.caja.x.max(bx0);
            if solape <= 0.0 && (r.caja.x - bx0).abs() > 2.0 {
                continue;
            }
            // Un renglón que empieza mucho más a la izquierda que un bloque ya formado no es
            // suyo (un pie de página centrado bajo una columna, una nota a toda la anchura).
            if b.renglones.len() >= 2 && r.caja.x < bx0 - 1.5 * tam.max(tu) {
                continue;
            }
            // Un renglón no puede saltar por encima de otro bloque que esté en medio.
            let p = solape.max(0.0) / r.caja.ancho.max(1.0) - d / 1000.0;
            if mejor.is_none_or(|(_, m)| p > m) {
                mejor = Some((i, p));
            }
        }
        match mejor {
            Some((i, _)) => bs[i].renglones.push(r),
            None => bs.push(BloqueTexto::de(vec![r])),
        }
    }
    bs
}

/// Una banda horizontal de bloques que se solapan en vertical.
struct Banda {
    y0: f32,
    y1: f32,
    bloques: Vec<BloqueTexto>,
    /// Intervalos x de sus columnas.
    columnas: Vec<(f32, f32)>,
}

fn bandas(mut bs: Vec<BloqueTexto>) -> Vec<Banda> {
    bs.sort_by(|a, b| a.y0().total_cmp(&b.y0()));
    let mut out: Vec<Banda> = Vec::new();
    for b in bs {
        let (y0, y1) = (b.y0(), b.y1());
        if let Some(u) = out.last_mut()
            && y0 < u.y1 - 1.0
        {
            u.y1 = u.y1.max(y1);
            u.bloques.push(b);
            continue;
        }
        out.push(Banda { y0, y1, bloques: vec![b], columnas: Vec::new() });
    }
    for banda in &mut out {
        let mut iv: Vec<(f32, f32)> = banda.bloques.iter().map(|b| (b.x0(), b.x1())).collect();
        iv.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cols: Vec<(f32, f32)> = Vec::new();
        for (a, b) in iv {
            if let Some(u) = cols.last_mut()
                && a < u.1 + 4.0
            {
                u.1 = u.1.max(b);
                continue;
            }
            cols.push((a, b));
        }
        banda.columnas = cols;
    }
    out
}

/// Si dos bloques que se solapan en la hoja van renglón a renglón a la par (una lista de dos
/// columnas de números cuyo rótulo de arriba, «Avance %», pasa por encima de la segunda): al
/// menos dos parejas de renglones con la misma base, sin que ningún renglón de uno pise a uno
/// del otro.
fn a_la_par(x: &BloqueTexto, y: &BloqueTexto) -> bool {
    let mut parejas = 0;
    for r in &x.renglones {
        for q in &y.renglones {
            if solapa(&r.caja, &q.caja) > 0.5 {
                return false;
            }
            if (r.base - q.base).abs() < 2.0 {
                parejas += 1;
            }
        }
    }
    parejas >= 2
}

/// Si una banda de varias columnas es en realidad una tabla sin líneas o un formulario (sus
/// renglones comparten línea base de una columna a otra).
fn es_tabular(b: &Banda) -> bool {
    if b.columnas.len() < 2 {
        return false;
    }
    let col_de = |x: f32| b.columnas.iter().position(|c| x >= c.0 - 1.0 && x <= c.1 + 1.0).unwrap_or(0);
    let mut por_col: Vec<Vec<f32>> = vec![Vec::new(); b.columnas.len()];
    for bl in &b.bloques {
        for r in &bl.renglones {
            por_col[col_de(r.caja.x)].push(r.base);
        }
    }
    // Columnas de texto corrido: sus renglones llenan la columna (salvo el último de cada
    // párrafo). Así un artículo a dos columnas, cuyas líneas base suelen ir a la par, no se
    // confunde con un formulario.
    let mut llenas = 0;
    let mut larga = false;
    for (i, c) in b.columnas.iter().enumerate() {
        let ancho = c.1 - c.0;
        let rs: Vec<&Renglon> = b.bloques.iter().flat_map(|bl| bl.renglones.iter()).filter(|r| col_de(r.caja.x) == i).collect();
        let llenos = rs.iter().filter(|r| r.caja.derecha() > c.1 - ancho * 0.15).count();
        // (Una ecuación de varias alturas suelta docenas de trocitos en su columna, que siguen sin
        // hacerla tabular: mandan sus renglones largos.)
        let largos = rs.iter().filter(|r| r.caja.ancho > 0.6 * ancho).count();
        let prosa = largos >= 10 && llenos * 10 >= largos * 7;
        if ancho > 100.0 && rs.len() >= 2 && (llenos * 2 >= rs.len() || prosa) {
            llenas += 1;
        }
        larga |= rs.len() >= 12 && llenos * 10 >= rs.len() * 6;
    }
    if llenas == b.columnas.len() {
        return false;
    }
    // Un artículo a dos columnas anchas con una de texto corrido y otra con una gráfica, fórmulas o
    // una tabla (renglones cortos) tampoco es una tabla.
    if larga && b.columnas.len() == 2 && b.columnas.iter().all(|c| c.1 - c.0 > 170.0) {
        return false;
    }
    let total: usize = por_col.iter().map(|v| v.len()).sum();
    let mut alineados = 0;
    for (i, v) in por_col.iter().enumerate() {
        for &y in v {
            if por_col.iter().enumerate().any(|(j, w)| j != i && w.iter().any(|&z| (z - y).abs() < 2.0)) {
                alineados += 1;
            }
        }
    }
    total > 0 && alineados as f32 / total as f32 >= 0.6
}

// ───────────────────────────── párrafos ─────────────────────────────

fn rotulo_de_lista(texto: &str) -> Option<(String, bool)> {
    let t = texto.trim_start();
    let c = t.chars().next()?;
    if "•●○◦▪■□◆◇➢➤►▸‣⁃–-*·✓✔❖→".contains(c) {
        let resto = &t[c.len_utf8()..];
        if resto.starts_with(' ') || resto.is_empty() || "•●▪■◆➢➤►✓✔❖".contains(c) {
            return Some((c.to_string(), false));
        }
    }
    // 1.  1)  a)  a.  iv.  (1)
    let fin = t.find(' ')?;
    let r = &t[..fin];
    if r.len() > 6 {
        return None;
    }
    let cuerpo = r.trim_start_matches('(').trim_end_matches(['.', ')']);
    let termina = r.ends_with('.') || r.ends_with(')');
    if termina && !cuerpo.is_empty() {
        // (Hasta tres cifras: «1983.» al principio de un renglón es un año, no un número de lista.)
        let num = cuerpo.split('.').all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()));
        let letra = cuerpo.len() == 1 && cuerpo.chars().all(|c| c.is_ascii_alphabetic());
        let romano = cuerpo.len() <= 4 && cuerpo.chars().all(|c| "ivxlcIVXLC".contains(c));
        if num || letra || romano {
            return Some((r.to_string(), true));
        }
    }
    None
}

/// Parte un bloque en párrafos y mide cada uno respecto a su columna `(izq, der)`.
fn parrafos(b: &BloqueTexto, col: (f32, f32)) -> Vec<Parrafo> {
    // Un bloque de derecha a izquierda (árabe, hebreo) se parte y se mide como su imagen en el
    // espejo: allí sus renglones empiezan a la izquierda y acaban en bandera a la derecha.
    if renglones_rtl(&b.renglones) {
        let espejo = BloqueTexto { renglones: b.renglones.iter().map(renglon_en_espejo).collect(), objeto: None };
        return parrafos_ltr(&espejo, (-col.1, -col.0), true).into_iter().map(parrafo_en_espejo).collect();
    }
    parrafos_ltr(b, col, false)
}

/// ¿Es de derecha a izquierda un grupo de renglones? (La mayoría de sus letras fuertes.)
fn renglones_rtl<'a>(rs: impl IntoIterator<Item = &'a Renglon>) -> bool {
    let (mut r, mut l) = (0usize, 0usize);
    for t in rs.into_iter().flat_map(|x| &x.tramos) {
        for c in t.texto.chars() {
            if ucx_modelo::bidi::es_rtl(c) {
                r += 1;
            } else if ucx_modelo::bidi::es_ltr(c) {
                l += 1;
            }
        }
    }
    r > l
}

/// Un renglón reflejado en el espejo (x → −x). Sus tramos siguen en el mismo orden (el visual).
fn renglon_en_espejo(r: &Renglon) -> Renglon {
    let mut r = r.clone();
    r.caja.x = -(r.caja.x + r.caja.ancho);
    for t in &mut r.tramos {
        t.x = -(t.x + t.ancho);
    }
    r
}

/// Un párrafo medido en el espejo, de vuelta a la hoja: la alineación izquierda (el comienzo) es
/// la derecha. Las sangrías quedan contadas desde el comienzo del renglón (la derecha):
/// `sangria` y `sangria_primera` desde la derecha, `sangria_derecha` es la de la izquierda.
fn parrafo_en_espejo(mut p: Parrafo) -> Parrafo {
    p.caja.x = -(p.caja.x + p.caja.ancho);
    p.renglones = p.renglones.iter().map(renglon_en_espejo).collect();
    p.alineacion = match p.alineacion {
        Alineacion::Izquierda => Alineacion::Derecha,
        Alineacion::Derecha => Alineacion::Izquierda,
        a => a,
    };
    p.tabulaciones.clear();
    p
}

fn parrafos_ltr(b: &BloqueTexto, col: (f32, f32), rtl: bool) -> Vec<Parrafo> {
    let rs = &b.renglones;
    if rs.is_empty() {
        return Vec::new();
    }
    let izq_b = b.x0();
    let der_b = b.x1();
    // Interlineado típico del bloque.
    let mut difs: Vec<f32> = rs.windows(2).map(|w| w[1].base - w[0].base).filter(|d| *d > 0.1).collect();
    difs.sort_by(f32::total_cmp);
    let tipico = difs.get(difs.len() / 3).copied();
    let mut grupos: Vec<Vec<&Renglon>> = Vec::new();
    for (i, r) in rs.iter().enumerate() {
        let nuevo = if i == 0 {
            true
        } else {
            let p = &rs[i - 1];
            let tam = tam_renglon(r);
            let d = r.base - p.base;
            let hueco = tipico.is_some_and(|t| d > t * 1.3 + 0.5);
            let cambia_letra = (tam_renglon(p) - tam).abs() > 0.12 * tam || negrita_toda(p) != negrita_toda(r) && (negrita_toda(p) || negrita_toda(r)) && r.texto().len() < 120;
            // El renglón anterior es corto si la primera palabra de este cabía tras él: ahí
            // acababa un párrafo (vale para texto justificado y para el que va en bandera).
            let corto = p.caja.derecha() + ancho_primera_palabra(r, rtl) + 0.25 * tam < der_b - 1.0;
            let sangrado = r.caja.x > izq_b + 0.8 * tam && (i + 1 >= rs.len() || (rs[i + 1].caja.x - izq_b).abs() < 2.0);
            let lista = !rtl && rotulo_de_lista(&r.texto()).is_some();
            // Una entrada de un índice («Título ........ 12») acaba en su número de página.
            let entrada = !rtl && ucx_modelo::puntos_de_guia(&p.texto()).is_some();
            hueco || cambia_letra || lista || entrada || sangrado && corto || corto && (r.caja.x - izq_b).abs() < 2.0 && rotulo_de_lista(&p.texto()).is_none() && (p.caja.x - izq_b).abs() < 2.0
        };
        if nuevo {
            grupos.push(Vec::new());
        }
        grupos.last_mut().unwrap().push(r);
    }
    // Un renglón que sigue a uno de lista con la misma sangría que el texto de la lista es su
    // continuación (ya quedó junto: «corto» no lo separa si el anterior era de lista).
    grupos.into_iter().map(|g| medir_parrafo_ltr(&g, col, tipico, rtl)).collect()
}

/// Lo que mide la primera palabra de un renglón (en proporción a las letras de su tramo). En uno
/// de derecha a izquierda (en orden visual) la primera palabra es la de más a la derecha.
fn ancho_primera_palabra(r: &Renglon, rtl: bool) -> f32 {
    let t = if rtl { r.tramos.last() } else { r.tramos.first() };
    let Some(t) = t else { return 0.0 };
    let texto = if rtl { t.texto.trim_end() } else { t.texto.trim_start() };
    let n = texto.chars().count().max(1);
    let palabra = if rtl { texto.rsplit(' ').next() } else { texto.split(' ').next() }.unwrap_or("").chars().count();
    t.ancho * palabra as f32 / n as f32
}

fn negrita_toda(r: &Renglon) -> bool {
    r.tramos.iter().filter(|t| !t.texto.trim().is_empty()).all(|t| t.letra.negrita)
}

fn medir_parrafo(g: &[&Renglon], col: (f32, f32), tipico: Option<f32>) -> Parrafo {
    if renglones_rtl(g.iter().copied()) {
        let espejo: Vec<Renglon> = g.iter().map(|r| renglon_en_espejo(r)).collect();
        return parrafo_en_espejo(medir_parrafo_ltr(&espejo.iter().collect::<Vec<_>>(), (-col.1, -col.0), tipico, true));
    }
    medir_parrafo_ltr(g, col, tipico, false)
}

fn medir_parrafo_ltr(g: &[&Renglon], col: (f32, f32), tipico: Option<f32>, rtl: bool) -> Parrafo {
    let tam = g.iter().map(|r| tam_renglon(r)).fold(0.0, f32::max);
    let x0s: Vec<f32> = g.iter().map(|r| r.caja.x).collect();
    let x1s: Vec<f32> = g.iter().map(|r| r.caja.derecha()).collect();
    let izq = if g.len() > 1 { x0s[1..].iter().copied().fold(f32::MAX, f32::min) } else { x0s[0] };
    let der = x1s.iter().copied().fold(f32::MIN, f32::max);
    let ancho_col = (col.1 - col.0).max(1.0);
    let centro_col = (col.0 + col.1) / 2.0;
    let disp = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min);
    let alineacion = if g.len() >= 2 {
        let izq_igual = disp(&x0s[1..]) < 2.0;
        let der_igual = disp(&x1s[..x1s.len() - 1]) < 2.0;
        let centros: Vec<f32> = g.iter().map(|r| r.caja.x + r.caja.ancho / 2.0).collect();
        if izq_igual && der_igual && g.len() >= 2 && x1s.len() >= 2 && (x1s[x1s.len() - 1] < der - 2.0 || g.len() > 2) && x1s[..x1s.len() - 1].iter().all(|x| *x > col.1 - 4.0 || disp(&x1s[..x1s.len() - 1]) < 1.0) && g.len() > 2 {
            Alineacion::Justificada
        // (Dos renglones, o tres con los dos últimos iguales, «Medical & / Public / Health»: el
        // centro tiene que ser el mismo, y ninguno llenar la columna, que sería una sangría.)
        } else if disp(&centros) < 3.0 && (!izq_igual || disp(&centros) < 1.0 && disp(&x0s) > 1.5 && der < col.1 - 2.0) {
            Alineacion::Centro
        } else if disp(&x1s) < 2.0 && !izq_igual {
            Alineacion::Derecha
        } else if rtl && g.len() == 2 && disp(&x1s) < 2.0 && x0s[1] > x0s[0] + 2.0 * tam {
            // (De derecha a izquierda, en el espejo: dos renglones que acaban igual y el segundo
            // más corto van alineados al final, no con sangría francesa.)
            Alineacion::Derecha
        } else {
            Alineacion::Izquierda
        }
    } else {
        let c = x0s[0] + (x1s[0] - x0s[0]) / 2.0;
        if (c - centro_col).abs() < 4.0 && x0s[0] > col.0 + 0.1 * ancho_col {
            Alineacion::Centro
        } else if (x1s[0] - col.1).abs() < 3.0 && x0s[0] > col.0 + 0.3 * ancho_col {
            Alineacion::Derecha
        } else {
            Alineacion::Izquierda
        }
    };
    let interlineado = if g.len() >= 2 {
        let mut d: Vec<f32> = g.windows(2).map(|w| w[1].base - w[0].base).collect();
        d.sort_by(f32::total_cmp);
        d[d.len() / 2]
    } else {
        tipico.filter(|t| *t < tam * 1.8).unwrap_or(tam * 1.17)
    };
    let mut renglones: Vec<Renglon> = g.iter().map(|r| (*r).clone()).collect();
    let mut lista = None;
    let primero = renglones[0].texto();
    if let Some((rotulo, numerada)) = rotulo_de_lista(&primero).filter(|_| !rtl) {
        // El color del rótulo: el de su tramo (una viñeta dibujada de color lo conserva).
        let color = renglones[0].tramos.iter().find(|t| !t.texto.trim().is_empty()).filter(|t| t.texto.trim_start().starts_with(rotulo.as_str())).map(|t| t.color);
        lista = Some(Lista { numerada, nivel: 0, rotulo: rotulo.clone(), color, tam: None, sube: 0.0 });
    }
    let (sangria, primera) = match alineacion {
        Alineacion::Centro | Alineacion::Derecha => (0.0, 0.0),
        _ => {
            let s = (izq - col.0).max(0.0);
            (s, x0s[0] - izq)
        }
    };
    let sangria_derecha = if matches!(alineacion, Alineacion::Justificada) { (col.1 - der).max(0.0) } else { 0.0 };
    // Tabulaciones: los tramos de un renglón que van separados por un hueco grande.
    let mut tabulaciones = Vec::new();
    for r in &mut renglones {
        let tam = tam_renglon(r);
        for w in 1..r.tramos.len() {
            let fin = r.tramos[w - 1].x + r.tramos[w - 1].ancho;
            if r.tramos[w].x - fin > 1.5 * tam {
                tabulaciones.push(r.tramos[w].x - col.0);
            }
        }
    }
    tabulaciones.sort_by(f32::total_cmp);
    tabulaciones.dedup_by(|a, b| (*a - *b).abs() < 2.0);
    let caja = {
        let y0 = renglones[0].caja.y;
        let y1 = renglones.last().unwrap().base + tam * 0.25;
        Rect::nuevo(x0s.iter().copied().fold(f32::MAX, f32::min), y0, der - x0s.iter().copied().fold(f32::MAX, f32::min), y1 - y0)
    };
    Parrafo {
        caja,
        renglones,
        alineacion,
        sangria,
        sangria_primera: primera,
        sangria_derecha,
        antes: 0.0,
        interlineado,
        titulo: None,
        lista,
        tabulaciones,
        fondo: None,
    }
}

// ───────────────────────────── la hoja ─────────────────────────────

// ───────────────────────────── texto girado ─────────────────────────────

/// Si una transformación es un giro recto de 90, 180 o 270° (sin escala ni simetría): su parte
/// lineal (a, b, c, d) redondeada.
fn giro_recto(m: &[f32; 6]) -> Option<[i8; 4]> {
    let r = |v: f32| -> Option<i8> {
        if (v - 1.0).abs() < 1e-3 {
            Some(1)
        } else if (v + 1.0).abs() < 1e-3 {
            Some(-1)
        } else if v.abs() < 1e-3 {
            Some(0)
        } else {
            None
        }
    };
    let q = [r(m[0])?, r(m[1])?, r(m[2])?, r(m[3])?];
    let det = q[0] as i32 * q[3] as i32 - q[1] as i32 * q[2] as i32;
    (det == 1 && q != [1, 0, 0, 1]).then_some(q)
}

/// Los textos dentro de grupos girados (con su origen en la hoja y el giro), y cuántas letras
/// hay sin girar.
fn textos_girados(els: &[Elemento], dx: f32, dy: f32, out: &mut Vec<([i8; 4], Texto)>, rectos: &mut usize) {
    for e in els {
        match e {
            Elemento::Texto(t) => *rectos += t.texto.chars().count(),
            Elemento::Efecto { elementos, .. } => textos_girados(elementos, dx, dy, out, rectos),
            Elemento::Grupo { transformada: m, elementos, .. } => {
                if (m[0] - 1.0).abs() < 1e-3 && m[1].abs() < 1e-3 && m[2].abs() < 1e-3 && (m[3] - 1.0).abs() < 1e-3 {
                    textos_girados(elementos, dx + m[4], dy + m[5], out, rectos);
                } else if let Some(q) = giro_recto(m) {
                    // Los textos del grupo (también dentro de traslados), con su origen en la hoja.
                    fn dentro(els: &[Elemento], lx: f32, ly: f32, m: &[f32; 6], dx: f32, dy: f32, q: [i8; 4], out: &mut Vec<([i8; 4], Texto)>) {
                        for e in els {
                            match e {
                                Elemento::Texto(t) => {
                                    let (x, y) = (t.x + lx, t.y + ly);
                                    let mut t = t.clone();
                                    t.x = m[0] * x + m[2] * y + m[4] + dx;
                                    t.y = m[1] * x + m[3] * y + m[5] + dy;
                                    out.push((q, t));
                                }
                                Elemento::Efecto { elementos, .. } => dentro(elementos, lx, ly, m, dx, dy, q, out),
                                Elemento::Grupo { transformada: n, elementos, .. }
                                    if (n[0] - 1.0).abs() < 1e-3 && n[1].abs() < 1e-3 && n[2].abs() < 1e-3 && (n[3] - 1.0).abs() < 1e-3 =>
                                {
                                    dentro(elementos, lx + n[4], ly + n[5], m, dx, dy, q, out)
                                }
                                _ => {}
                            }
                        }
                    }
                    dentro(elementos, 0.0, 0.0, m, dx, dy, q, out);
                }
            }
            _ => {}
        }
    }
}

/// Una hoja cuyo texto va casi todo girado (una hoja con /Rotate, o compuesta de lado): la misma
/// hoja vista derecha, con sus textos en el marco en que se leen. `None` si no lo es.
fn hoja_enderezada(p: &Pagina) -> Option<Pagina> {
    let mut girados = Vec::new();
    let mut rectos = 0usize;
    textos_girados(&p.elementos, 0.0, 0.0, &mut girados, &mut rectos);
    if girados.is_empty() {
        return None;
    }
    let mut cuenta: HashMap<[i8; 4], usize> = HashMap::new();
    for (q, t) in &girados {
        *cuenta.entry(*q).or_default() += t.texto.chars().count();
    }
    let (q, n) = cuenta.into_iter().max_by_key(|x| x.1)?;
    // Prosa girada (renglones), no los rótulos sueltos de una figura (palabras de pocas letras).
    let piezas = girados.iter().filter(|(g, _)| *g == q).count().max(1);
    if n < 20 || n < rectos || n / piezas < 12 {
        return None;
    }
    // Deshacer el giro R: Q = Rᵀ·P, llevado para que la hoja empiece en (0, 0).
    let (a, b, c, d) = (q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32);
    let rt = |x: f32, y: f32| (a * x + b * y, c * x + d * y);
    let (w, h) = (p.ancho.max(0.0), p.alto.max(0.0));
    let esquinas = [rt(0.0, 0.0), rt(w, 0.0), rt(0.0, h), rt(w, h)];
    let mx = esquinas.iter().map(|e| e.0).fold(f32::MAX, f32::min);
    let my = esquinas.iter().map(|e| e.1).fold(f32::MAX, f32::min);
    // Lo que no es texto girado (rayas, cajas, imágenes, trayectos, el texto que iba derecho)
    // también se gira, para que las tablas, las figuras y los fondos sigan con su texto.
    let mut elementos = Vec::new();
    enderezar(&p.elementos, [a, c, b, d, -mx, -my], &mut elementos);
    elementos.extend(girados.into_iter().filter(|(g, _)| *g == q).map(|(_, mut t)| {
        let (x, y) = rt(t.x, t.y);
        t.x = x - mx;
        t.y = y - my;
        Elemento::Texto(t)
    }));
    let (ancho, alto) = if q[0] == 0 { (h, w) } else { (w, h) };
    Some(Pagina { ancho, alto, fondo: p.fondo.clone(), elementos, numero: p.numero })
}

/// La transformada `m` seguida de `n` (primero `m`, luego `n`), en la forma `[a, b, c, d, e, f]`.
fn componer(n: [f32; 6], m: [f32; 6]) -> [f32; 6] {
    [
        n[0] * m[0] + n[2] * m[1],
        n[1] * m[0] + n[3] * m[1],
        n[0] * m[2] + n[2] * m[3],
        n[1] * m[2] + n[3] * m[3],
        n[0] * m[4] + n[2] * m[5] + n[4],
        n[1] * m[4] + n[3] * m[5] + n[5],
    ]
}

/// Los elementos de una hoja que se lee girada, llevados con `m` al marco derecho, salvo los
/// textos que ya van derechos en ese marco (los que [`textos_girados`] sacó). Las rayas, cajas
/// y trayectos se giran de verdad (así siguen siendo tablas y figuras); el texto y las imágenes
/// que quedan girados van en un grupo con su transformada.
fn enderezar(els: &[Elemento], m: [f32; 6], out: &mut Vec<Elemento>) {
    let recto = (m[0] - 1.0).abs() < 1e-3 && m[1].abs() < 1e-3 && m[2].abs() < 1e-3 && (m[3] - 1.0).abs() < 1e-3;
    let giro_recto = [m[0], m[1], m[2], m[3]].iter().all(|v| v.abs() < 1e-3 || (v.abs() - 1.0).abs() < 1e-3);
    let p = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    for e in els {
        match e {
            // Los textos que quedan derechos ya están; los demás, girados en un grupo.
            Elemento::Texto(_) => {
                if !recto {
                    out.push(Elemento::Grupo { transformada: m, recorte: None, elementos: vec![e.clone()] });
                }
            }
            Elemento::Linea { desde, hasta, trazo } => out.push(Elemento::Linea { desde: p(desde.0, desde.1), hasta: p(hasta.0, hasta.1), trazo: *trazo }),
            Elemento::Rect { rect, relleno, borde } if giro_recto => {
                let (x0, y0) = p(rect.x, rect.y);
                let (x1, y1) = p(rect.derecha(), rect.abajo());
                out.push(Elemento::Rect { rect: Rect::nuevo(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()), relleno: relleno.clone(), borde: *borde });
            }
            Elemento::Trayecto { figuras, relleno, borde } => {
                let mut figuras = figuras.clone();
                for f in &mut figuras {
                    f.inicio = p(f.inicio.0, f.inicio.1);
                    for t in &mut f.tramos {
                        match t {
                            ucx_modelo::TramoTrayecto::Linea(x, y) => (*x, *y) = p(*x, *y),
                            ucx_modelo::TramoTrayecto::Bezier(a, b, c) => {
                                *a = p(a.0, a.1);
                                *b = p(b.0, b.1);
                                *c = p(c.0, c.1);
                            }
                        }
                    }
                }
                out.push(Elemento::Trayecto { figuras, relleno: relleno.clone(), borde: *borde });
            }
            Elemento::Imagen { .. } | Elemento::Rect { .. } => {
                if recto {
                    let mut e = e.clone();
                    e.trasladar(m[4], m[5]);
                    out.push(e);
                } else {
                    out.push(Elemento::Grupo { transformada: m, recorte: None, elementos: vec![e.clone()] });
                }
            }
            Elemento::Grupo { transformada, recorte, elementos } => {
                let n = componer(m, *transformada);
                let n_recto = (n[0] - 1.0).abs() < 1e-3 && n[1].abs() < 1e-3 && n[2].abs() < 1e-3 && (n[3] - 1.0).abs() < 1e-3;
                if n_recto {
                    // (Sin su recorte: sus textos ya salieron como texto derecho.)
                    enderezar(elementos, n, out);
                } else {
                    out.push(Elemento::Grupo { transformada: n, recorte: *recorte, elementos: elementos.clone() });
                }
            }
            Elemento::Efecto { efectos, elementos } => {
                let mut dentro = Vec::new();
                enderezar(elementos, m, &mut dentro);
                if !dentro.is_empty() {
                    out.push(Elemento::Efecto { efectos: efectos.clone(), elementos: dentro });
                }
            }
        }
    }
}

fn analizar_hoja(p: &Pagina, cuerpo: f32) -> HojaFlujo {
    let mut h = match hoja_enderezada(p) {
        Some(derecha) => analizar_hoja_recta(&derecha, cuerpo),
        None => analizar_hoja_recta(p, cuerpo),
    };
    // Las fórmulas (aparte y en línea), sobre la hoja ya analizada: ver `formulas.rs`.
    crate::formulas::reconocer(&mut h);
    h
}

fn analizar_hoja_recta(p: &Pagina, cuerpo: f32) -> HojaFlujo {
    let mut r = Recogido::default();
    recoger(&p.elementos, 0.0, 0.0, p.ancho, p.alto, &mut r);
    quitar_repetidos(&mut r);
    let vinetas = vinetas_dibujadas(&mut r);
    let fondo = match &p.fondo {
        Some(Relleno::Solido(c)) if !(c.r > 250 && c.g > 250 && c.b > 250) => Some(*c),
        _ => None,
    };
    let segs = limpiar_segmentos(std::mem::take(&mut r.segs));

    // 1. Subrayados: una línea fina justo bajo un texto es su subrayado.
    let mut usados = vec![false; segs.len()];
    for (t, base) in &mut r.tramos {
        for (i, s) in segs.iter().enumerate() {
            if s.h && s.grosor < 0.12 * t.letra.tam + 0.6 && s.pos > *base && s.pos < *base + 0.3 * t.letra.tam && s.a < t.x + 1.0 && s.b > t.x + t.ancho - 1.0 && s.b - s.a < t.ancho + 0.6 * t.letra.tam
            {
                t.subrayado = true;
                usados[i] = true;
            }
        }
    }
    let mut segs: Vec<Seg> = segs.into_iter().zip(usados).filter(|(_, u)| !u).map(|(s, _)| s).collect();

    // 1b. Las casillas de un carácter de un formulario (el RUC, una fecha: una caja con
    //     marquitas «I» abajo, una por letra) se pintan en su sitio, como un dibujo: en el
    //     flujo, las marquitas acabarían sueltas y fuera de su caja.
    let mut marcas = marcas_de_casillas(&mut r, &segs);
    // 1c. Las marcas de agua (un «Contents» enorme y claro detrás del índice): no son un
    //     párrafo del flujo, que empujaría lo de debajo; se pintan en su sitio.
    marcas.extend(marcas_de_agua(&mut r, cuerpo));

    // 2. Tablas con líneas y figuras (una gráfica con su rejilla y sus rótulos va entera como
    //    un dibujo; su rejilla no es una tabla), y el texto que cae en las celdas.
    let mut crudas = tablas_con_lineas(&segs);
    if std::env::var_os("UCX_DEPURAR_TABLAS").is_some() {
        for s in &segs {
            eprintln!("raya {} {:.1}: {:.1}..{:.1}", if s.h { "h" } else { "v" }, s.pos, s.a, s.b);
        }
        for t in &crudas {
            eprintln!("rejilla xs {:.1?} ys {:.1?}: {} celdas", t.xs, t.ys, t.celdas.len());
        }
        for (t, b) in &r.tramos {
            eprintln!("tramo {:.1}..{:.1} base {b:.1} «{}»", t.x, t.x + t.ancho, t.texto);
        }
    }
    let figs = figuras(&r, &segs, &crudas, (p.ancho, p.alto), cuerpo);
    let mut dibujos_figura: Vec<Dibujo> = marcas;
    if !figs.is_empty() {
        let mut fuera = (vec![false; r.dibujos.len()], vec![false; segs.len()], vec![false; r.fondos.len()], vec![false; r.imagenes.len()], vec![false; r.tramos.len()], vec![false; crudas.len()]);
        for f in &figs {
            let mut els: Vec<Elemento> = Vec::new();
            for o in &f.piezas {
                match *o {
                    Origen::Dibujo(i) => {
                        fuera.0[i] = true;
                        els.push(r.dibujos[i].clone());
                    }
                    Origen::Seg(i) => {
                        fuera.1[i] = true;
                        let s = segs[i];
                        let (desde, hasta) = if s.h { ((s.a, s.pos), (s.b, s.pos)) } else { ((s.pos, s.a), (s.pos, s.b)) };
                        els.push(Elemento::Linea { desde, hasta, trazo: ucx_modelo::Trazo::solido(s.color, s.grosor) });
                    }
                    Origen::Fondo(i) => {
                        fuera.2[i] = true;
                        let (rc, c) = r.fondos[i];
                        els.push(Elemento::Rect { rect: rc, relleno: Some(Relleno::Solido(c)), borde: None });
                    }
                    Origen::Imagen(i) => {
                        fuera.3[i] = true;
                        let im = &r.imagenes[i];
                        els.push(Elemento::Imagen { id: im.id.clone(), rect: im.caja, recorte: None, opacidad: 1.0 });
                    }
                }
            }
            // (Una foto con cuadros de color encima, no debajo.)
            en_orden_de_pintura(&mut els, &p.elementos);
            for &i in &f.rotulos {
                fuera.4[i] = true;
                els.push(Elemento::Texto(r.textos[i].clone()));
            }
            for &i in &f.tablas {
                fuera.5[i] = true;
            }
            if std::env::var_os("UCX_DEPURAR").is_some() {
                eprintln!("figura {:?}: {} piezas, {} rótulos, {} rejillas", f.caja, f.piezas.len(), f.rotulos.len(), f.tablas.len());
            }
            dibujos_figura.push(Dibujo { caja: f.caja, elementos: els });
        }
        fn quitar<T>(v: &mut Vec<T>, f: &[bool]) {
            let mut i = 0;
            v.retain(|_| {
                i += 1;
                !f[i - 1]
            });
        }
        quitar(&mut r.dibujos, &fuera.0);
        quitar(&mut segs, &fuera.1);
        quitar(&mut r.fondos, &fuera.2);
        quitar(&mut r.imagenes, &fuera.3);
        quitar(&mut r.tramos, &fuera.4);
        quitar(&mut r.textos, &fuera.4);
        quitar(&mut crudas, &fuera.5);
    }
    let ocupado: Vec<Rect> = crudas.iter().map(|t| t.caja()).chain(dibujos_figura.iter().map(|d| d.caja)).collect();
    let imagenes: Vec<Rect> = r.imagenes.iter().map(|im| im.caja).collect();
    let mut sin_rejilla = tablas_sin_rejilla(&r.tramos, &segs, &r.fondos, &ocupado, &imagenes);
    for tc in crudas.iter_mut().chain(sin_rejilla.iter_mut()) {
        afinar_rejilla(tc, &r.tramos, &segs, &r.fondos);
    }
    // Los textos de una fila escritos de una vez por encima de varias columnas, partidos.
    // (También en las tablas con rejilla: un PDF hecho con una hoja de cálculo escribe «30
    // 3,765.00» de una vez por encima de la raya entre dos celdas.)
    if !sin_rejilla.is_empty() || !crudas.is_empty() {
        let mut partidos = Vec::with_capacity(r.tramos.len());
        for (t, b) in std::mem::take(&mut r.tramos) {
            let cy = b - t.letra.tam * 0.3;
            // Las líneas de columna de su fila que no quedan dentro de una celda combinada.
            let mut cortes: Vec<f32> = Vec::new();
            for tc in sin_rejilla.iter().chain(crudas.iter()).filter(|tc| cy > tc.ys[0] && cy < *tc.ys.last().unwrap()) {
                let fila = tc.ys.windows(2).position(|w| cy >= w[0] && cy < w[1]).unwrap_or(0);
                for k in 1..tc.xs.len() - 1 {
                    if !tc.celdas.iter().any(|&(f, c, nf, nc)| f <= fila && f + nf > fila && c < k && c + nc > k) {
                        cortes.push(tc.xs[k]);
                    }
                }
            }
            match partir_en(&t, &cortes) {
                Some(v) => partidos.extend(v.into_iter().map(|u| (u, b))),
                None => partidos.push((t, b)),
            }
        }
        r.tramos = partidos;
        r.textos.clear();
    }
    crudas.extend(sin_rejilla);
    let mut tablas: Vec<Tabla> = Vec::new();
    let mut tramos_libres: Vec<(Tramo, f32)> = Vec::new();
    let mut en_tabla: Vec<Vec<Vec<(Tramo, f32)>>> = crudas.iter().map(|t| vec![Vec::new(); t.celdas.len()]).collect();
    'tramos: for (t, base) in std::mem::take(&mut r.tramos) {
        let cx = t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0;
        let cy = base - t.letra.tam * 0.3;
        for (ti, tc) in crudas.iter().enumerate() {
            if cx < tc.xs[0] || cx > *tc.xs.last().unwrap() || cy < tc.ys[0] || cy > *tc.ys.last().unwrap() {
                continue;
            }
            for (ci, &(f, c, nf, nc)) in tc.celdas.iter().enumerate() {
                if cx >= tc.xs[c] && cx <= tc.xs[c + nc] && cy >= tc.ys[f] && cy <= tc.ys[f + nf] {
                    en_tabla[ti][ci].push((t, base));
                    continue 'tramos;
                }
            }
        }
        tramos_libres.push((t, base));
    }
    for (ti, tc) in crudas.iter().enumerate() {
        let borde = Some(Borde { color: tc.color, grosor: tc.grosor });
        let mut celdas = Vec::new();
        for (ci, &(f, c, nf, nc)) in tc.celdas.iter().enumerate() {
            let col = (tc.xs[c], tc.xs[c + nc]);
            let crudos = std::mem::take(&mut en_tabla[ti][ci]);
            let rs = juntar_misma_linea(juntar_superpuestos(renglones(crudos)));
            let b = BloqueTexto::de(rs);
            let mut ps = if b.renglones.is_empty() { Vec::new() } else { parrafos(&b, col) };
            // En una celda, «8.» es el número de la fila, no una lista de Word (que lo
            // escribiría con su propia letra y su sangría).
            for p in &mut ps {
                p.lista = None;
            }
            // Fondo de la celda: el color que se ve en (casi) toda ella.
            let caja = Rect::nuevo(col.0, tc.ys[f], col.1 - col.0, tc.ys[f + nf] - tc.ys[f]);
            let fondo = color_de_celda(&r.pintado, &caja);
            let lados = [
                hay_h(&segs, tc.ys[f], col.0, col.1),
                hay_v(&segs, col.1, tc.ys[f], tc.ys[f + nf]),
                hay_h(&segs, tc.ys[f + nf], col.0, col.1),
                hay_v(&segs, col.0, tc.ys[f], tc.ys[f + nf]),
            ];
            celdas.push(Celda {
                fila: f,
                col: c,
                filas: nf,
                cols: nc,
                parrafos: ps,
                fondo,
                bordes: lados.map(|l| if l { borde } else { None }),
                alineacion_vertical: 0,
            });
        }
        let caja = Rect::nuevo(tc.xs[0], tc.ys[0], tc.xs.last().unwrap() - tc.xs[0], tc.ys.last().unwrap() - tc.ys[0]);
        // Los fondos de dentro de la tabla ya están en sus celdas.
        r.fondos.retain(|(fr, _)| !(fr.x >= caja.x - 2.0 && fr.derecha() <= caja.derecha() + 2.0 && fr.y >= caja.y - 2.0 && fr.abajo() <= caja.abajo() + 2.0));
        tablas.push(Tabla { caja, xs: tc.xs.clone(), ys: tc.ys.clone(), celdas, con_lineas: true });
    }

    // 3. Renglones, bloques y bandas del texto libre. Las tablas y las imágenes del flujo
    //    entran en las bandas como un bloque más: así una tabla o una foto en una columna (o
    //    junto a una) deja las columnas como están y va en la suya.
    let canales = canales(&tramos_libres, p.ancho);
    let rs = renglones_con(tramos_libres, &canales);
    let mut objetos: Vec<Option<Bloque>> = Vec::new();
    let mut flotantes: Vec<Bloque> = Vec::new();
    for mut im in std::mem::take(&mut r.imagenes) {
        let cubre_hoja = im.caja.ancho > p.ancho * 0.8 && im.caja.alto > p.alto * 0.8;
        let pisa = rs.iter().any(|t| solapa(&t.caja, &im.caja) > 4.0);
        if cubre_hoja || pisa {
            im.flotante = true;
            flotantes.push(Bloque::Imagen(im));
        } else {
            objetos.push(Some(Bloque::Imagen(im)));
        }
    }
    for t in tablas {
        objetos.push(Some(Bloque::Tabla(t)));
    }
    let mut bs = bloques(rs);
    for (i, o) in objetos.iter().enumerate() {
        if let Some(o) = o {
            bs.push(BloqueTexto { renglones: Vec::new(), objeto: Some((i, o.caja())) });
        }
    }
    let mut bandas = bandas(bs);

    // Márgenes: lo que ocupa el contenido.
    let mut x0 = f32::MAX;
    let mut x1 = f32::MIN;
    let mut y0 = f32::MAX;
    let mut y1 = f32::MIN;
    for b in &bandas {
        for bl in &b.bloques {
            x0 = x0.min(bl.x0());
            x1 = x1.max(bl.x1());
        }
        y0 = y0.min(b.y0);
        y1 = y1.max(b.y1);
    }
    for b in &flotantes {
        let c = b.caja();
        if c.ancho < p.ancho * 0.95 {
            x0 = x0.min(c.x);
            x1 = x1.max(c.derecha());
            y0 = y0.min(c.y);
            y1 = y1.max(c.abajo());
        }
    }
    if x0 > x1 {
        (x0, x1, y0, y1) = (72.0, p.ancho - 72.0, 72.0, p.alto - 72.0);
    }
    // Sin pánico con hojas degeneradas (ancho o alto negativos o no finitos).
    let entre = |v: f32, max: f32| v.max(0.0).min(if max.is_finite() { max.max(0.0) } else { 0.0 });
    let margenes = [entre(x0, p.ancho * 0.4), entre(y0, p.alto * 0.4), entre(p.ancho - x1, p.ancho * 0.4), entre(p.alto - y1, p.alto * 0.4)];
    let (izq, der) = (margenes[0], p.ancho - margenes[2]);

    // 4. Bandas → franjas. Las tabulares se quedan en una columna (sus renglones con
    //    tabulaciones) o, si tienen filas de sobra, como tabla sin líneas.
    let mut franjas: Vec<Franja> = Vec::new();
    let depurar = std::env::var_os("UCX_DEPURAR").is_some();
    for b in bandas.drain(..) {
        if depurar {
            eprintln!("banda {:.1}..{:.1} columnas {:?} tabular {}", b.y0, b.y1, b.columnas, es_tabular(&b));
            for bl in &b.bloques {
                eprintln!("   bloque x {:.1}..{:.1} y {:.1}..{:.1} obj {:?} «{}»", bl.x0(), bl.x1(), bl.y0(), bl.y1(), bl.objeto.map(|o| o.0), bl.renglones.first().map(|r| r.texto()).unwrap_or_default().chars().take(40).collect::<String>());
            }
        }
        // Bloques lado a lado que no llegan a ser columnas (una rejilla de autores, un
        // membrete): renglones a la par con tabulaciones, para no apilarlos.
        let lado_a_lado = b.columnas.len() == 1
            && b.bloques.iter().enumerate().any(|(i, x)| {
                b.bloques.iter().skip(i + 1).any(|y| x.y1().min(y.y1()) - x.y0().max(y.y0()) > 2.0 && (x.x1() < y.x0() || y.x1() < x.x0() || a_la_par(x, y)))
            });
        // Una «columna» muy estrecha (el número de una ecuación, un rótulo al margen) no es una
        // columna de texto: va en el renglón con tabulaciones.
        let estrecha = b.columnas.len() >= 2 && b.columnas.iter().any(|c| c.1 - c.0 < 60.0);
        let tabular = es_tabular(&b) || lado_a_lado || estrecha;
        let columnas = if b.columnas.len() >= 2 && !tabular { b.columnas.clone() } else { vec![(izq, der)] };
        let mut porcol: Vec<Vec<Bloque>> = vec![Vec::new(); columnas.len()];
        if tabular {
            let con_objetos = b.bloques.iter().any(|x| x.objeto.is_some());
            // Dos listas a la par sin columnas separadas («Semana | Avance %», con el rótulo de
            // la segunda por encima de la primera): una tabla sin líneas, si la alineación del
            // texto la da.
            let a_par = lado_a_lado
                && !con_objetos
                && b.bloques.iter().enumerate().any(|(i, x)| b.bloques.iter().skip(i + 1).any(|y| x.x1() >= y.x0() && y.x1() >= x.x0() && a_la_par(x, y)));
            let de_texto = if a_par { tabla_de_renglones(&b) } else { None };
            if let Some(t) = de_texto.or_else(|| if lado_a_lado || con_objetos { None } else { tabla_sin_lineas(&b) }) {
                porcol[0].push(Bloque::Tabla(t));
            } else {
                // Los objetos van tal cual (lado a lado con el texto: el Word los pone en su sitio).
                for x in &b.bloques {
                    if let Some((i, _)) = x.objeto
                        && let Some(o) = objetos[i].take()
                    {
                        porcol[0].push(o);
                    }
                }
                // Renglones a la par: uno por base, con sus piezas como tabulaciones.
                let mut todos: Vec<Renglon> = b.bloques.into_iter().flat_map(|x| x.renglones).collect();
                todos.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.caja.x.total_cmp(&b.caja.x)));
                let mut juntos: Vec<Renglon> = Vec::new();
                for r in todos {
                    // Un mismo renglón, aunque sus piezas no sean de la misma letra ni estén a la
                    // misma altura exacta (el pie de una diapositiva: «Autores | Tema 5 - 1 |
                    // fecha», cada uno en su caja de texto): basta con que no se pisen. En dos
                    // párrafos, el segundo saldría de su sitio (y de su banda de color).
                    if let Some(u) = juntos.last_mut()
                        && ((u.base - r.base).abs() < 2.0
                            || (u.base - r.base).abs() < 0.2 * tam_renglon(u).min(tam_renglon(&r)) && u.tramos.iter().all(|t| t.x + t.ancho < r.caja.x || t.x > r.caja.derecha()))
                    {
                        u.tramos.extend(r.tramos);
                        let nx1 = u.caja.derecha().max(r.caja.derecha());
                        u.caja.ancho = nx1 - u.caja.x;
                        continue;
                    }
                    juntos.push(r);
                }
                // Un solo renglón (la cabecera de una tabla sin bordes): sus piezas, por x (con
                // bases que difieren algo, la de la izquierda puede haber venido después).
                // (Con más, lo dejado tal cual hace que una hoja mal tomada por tabular no
                // quepa y vaya en modo exacto, que es lo que le va mejor.)
                if let [u] = juntos.as_mut_slice() {
                    let x0 = u.tramos.iter().map(|t| t.x).fold(u.caja.x, f32::min);
                    u.tramos.sort_by(|a, b| a.x.total_cmp(&b.x));
                    u.caja.ancho += u.caja.x - x0;
                    u.caja.x = x0;
                }
                let bl = BloqueTexto::de(juntos);
                for pr in parrafos_sueltos(&bl, (izq, der)) {
                    porcol[0].push(Bloque::Parrafo(pr));
                }
            }
        } else {
            let mut bls = b.bloques;
            bls.sort_by(|a, b| a.y0().total_cmp(&b.y0()));
            for bl in bls {
                let ci = if columnas.len() == 1 { 0 } else { columnas.iter().position(|c| bl.x0() >= c.0 - 4.0 && bl.x0() <= c.1).unwrap_or(0) };
                if let Some((i, _)) = bl.objeto {
                    if let Some(o) = objetos[i].take() {
                        porcol[ci].push(o);
                    }
                    continue;
                }
                for pr in parrafos(&bl, columnas[ci]) {
                    porcol[ci].push(Bloque::Parrafo(pr));
                }
            }
        }
        // ¿Se junta con la franja anterior (mismas columnas)?
        if let Some(u) = franjas.last_mut()
            && u.columnas.len() == columnas.len()
            && (columnas.len() == 1 || u.columnas.iter().zip(&columnas).all(|(a, c)| (a.0 - c.0).abs() < 20.0))
        {
            u.y1 = b.y1;
            for (i, c) in porcol.into_iter().enumerate() {
                u.bloques[i].extend(c);
            }
            if columnas.len() > 1 {
                for (a, c) in u.columnas.iter_mut().zip(&columnas) {
                    a.0 = a.0.min(c.0);
                    a.1 = a.1.max(c.1);
                }
            }
            continue;
        }
        franjas.push(Franja { y0: b.y0, y1: b.y1, columnas, bloques: porcol });
    }

    // 5. Lo que haya quedado sin franja (no debería) va al final, en la última.
    for o in objetos.into_iter().flatten() {
        match franjas.last_mut() {
            Some(f) => f.bloques[0].push(o),
            None => franjas.push(Franja { y0: o.caja().y, y1: o.caja().abajo(), columnas: vec![(izq, der)], bloques: vec![vec![o]] }),
        }
    }
    // Lo vectorial que no es tabla ni subrayado, y los fondos que no son de celda: flotantes.
    let mut resto: Vec<Elemento> = r.dibujos;
    for (rc, c) in r.fondos {
        // Un fondo bajo un solo párrafo es su sombreado, si mide lo que el sombreado de Word (de
        // un lado a otro de la columna y del alto de sus renglones). Una banda mayor (el pie de
        // una diapositiva, la cabecera de un informe, a toda la hoja) va como una forma detrás
        // del texto, en su sitio: como sombreado saldría recortada.
        let mut hecho = false;
        for f in &mut franjas {
            for (ci, b) in f.bloques.iter_mut().enumerate().flat_map(|(i, c)| c.iter_mut().map(move |b| (i, b))) {
                let col = f.columnas[ci];
                if let Bloque::Parrafo(pr) = b
                    && rc.x >= col.0 - 12.0
                    && rc.derecha() <= col.1 + 12.0
                    && rc.x <= pr.caja.x + 1.0
                    && rc.derecha() >= pr.caja.derecha() - 1.0
                    && rc.y <= pr.caja.y + 1.0
                    && rc.abajo() >= pr.caja.abajo() - 1.0
                    && rc.alto < pr.caja.alto + 1.2 * pr.interlineado
                {
                    pr.fondo = Some(c);
                    hecho = true;
                }
            }
        }
        if !hecho {
            resto.push(Elemento::Rect { rect: rc, relleno: Some(Relleno::Solido(c)), borde: None });
        }
    }
    // (Los fondos y los dibujos, en el orden en que se pintaron: una banda de color bajo un mapa
    // no debe acabar encima.)
    en_orden_de_pintura(&mut resto, &p.elementos);
    for s in segs.iter().filter(|s| !en_alguna_tabla(s, &franjas)) {
        let (desde, hasta) = if s.h { ((s.a, s.pos), (s.b, s.pos)) } else { ((s.pos, s.a), (s.pos, s.b)) };
        resto.push(Elemento::Linea { desde, hasta, trazo: ucx_modelo::Trazo::solido(s.color, s.grosor) });
    }
    for d in agrupar_dibujos(resto) {
        flotantes.push(Bloque::Dibujo(d));
    }
    for d in dibujos_figura {
        flotantes.push(Bloque::Dibujo(d));
    }

    // Las listas cuya viñeta era una figura: su tamaño y su altura.
    if !vinetas.is_empty() {
        for b in franjas.iter_mut().flat_map(|f| f.bloques.iter_mut().flatten()) {
            if let Bloque::Parrafo(pr) = b
                && let Some(l) = &mut pr.lista
                && let Some(t) = pr.renglones[0].tramos.first()
                && let Some(v) = vinetas.iter().find(|v| (v.x - t.x).abs() < 0.01 && (v.base - pr.renglones[0].base).abs() < 0.5 * t.letra.tam)
            {
                l.tam = Some(v.tam);
                l.sube = v.sube;
            }
        }
    }

    // 6. Espacio antes de cada bloque (exacto, desde lo anterior de su columna).
    for f in &mut franjas {
        for col in &mut f.bloques {
            col.sort_by(|a, b| a.caja().y.total_cmp(&b.caja().y));
            let mut anterior = f.y0;
            let mut primero = true;
            for b in col.iter_mut() {
                let caja = b.caja();
                match b {
                    Bloque::Parrafo(pr) => {
                        let base = pr.renglones[0].base;
                        // Con interlineado exacto, Word deja la base a ~80 % del renglón.
                        let tope = base - pr.interlineado * 0.8;
                        pr.antes = if primero { 0.0 } else { (tope - anterior).max(0.0) };
                        anterior = pr.renglones.last().unwrap().base + pr.interlineado * 0.2;
                    }
                    _ => anterior = caja.abajo(),
                }
                primero = false;
            }
        }
    }
    HojaFlujo { ancho: p.ancho, alto: p.alto, margenes, franjas, flotantes, fondo, original: Some(Arc::new(p.clone())) }
}

/// Párrafos de renglones sueltos (uno por renglón, sin juntar).
fn parrafos_sueltos(b: &BloqueTexto, col: (f32, f32)) -> Vec<Parrafo> {
    let mut out = Vec::new();
    let mut anterior: Option<f32> = None;
    for r in &b.renglones {
        let mut p = medir_parrafo(&[r], col, anterior.map(|a| r.base - a));
        if renglones_rtl([r]) {
            // De derecha a izquierda: va pegado a la derecha (su comienzo), con su sangría.
            p.alineacion = Alineacion::Derecha;
            p.sangria = (col.1 - r.caja.derecha()).max(0.0);
        } else {
            p.alineacion = Alineacion::Izquierda;
            p.sangria = (r.caja.x - col.0).max(0.0);
        }
        p.sangria_primera = 0.0;
        anterior = Some(r.base);
        out.push(p);
    }
    out
}

/// Una banda tabular con filas de sobra como tabla sin líneas.
/// Una tabla sin líneas de los renglones de una banda, con la rejilla que sale de la alineación
/// de su texto (`rejilla_de_texto`).
fn tabla_de_renglones(b: &Banda) -> Option<Tabla> {
    let tramos: Vec<(Tramo, f32)> = b.bloques.iter().flat_map(|x| x.renglones.iter()).flat_map(|r| r.tramos.iter().map(move |t| (t.clone(), r.base))).collect();
    let x0 = b.bloques.iter().map(|x| x.x0()).fold(f32::MAX, f32::min) - 2.0;
    let x1 = b.bloques.iter().map(|x| x.x1()).fold(f32::MIN, f32::max) + 2.0;
    let caja = Rect::nuevo(x0, b.y0 - 1.0, x1 - x0, b.y1 - b.y0 + 2.0);
    // El primer renglón (los rótulos) no cuenta para buscar las columnas.
    let mut bases: Vec<f32> = b.bloques.iter().flat_map(|x| x.renglones.iter().map(|r| r.base)).collect();
    bases.sort_by(f32::total_cmp);
    bases.dedup_by(|a, b| (*a - *b).abs() < 2.0);
    let tam = b.bloques.iter().flat_map(|x| x.renglones.iter()).map(tam_renglon).fold(0.0, f32::max);
    let cabecera = (bases.len() >= 4).then(|| bases[1] - 0.8 * tam);
    let tc = rejilla_de_texto(&tramos, caja, &[], &[], cabecera, Color::NEGRO, 0.5)?;
    // Los rótulos escritos de una vez por encima de varias columnas, partidos, y otra vez.
    let cortes = &tc.xs[1..tc.xs.len() - 1];
    let mut partidos = false;
    let tramos: Vec<(Tramo, f32)> = tramos
        .into_iter()
        .flat_map(|(t, b)| match partir_en(&t, cortes) {
            Some(v) => {
                partidos = true;
                v.into_iter().map(|u| (u, b)).collect::<Vec<_>>()
            }
            None => vec![(t, b)],
        })
        .collect();
    let tc = if partidos { rejilla_de_texto(&tramos, caja, &[], &[], cabecera, Color::NEGRO, 0.5).unwrap_or(tc) } else { tc };
    let mut en: Vec<Vec<(Tramo, f32)>> = vec![Vec::new(); tc.celdas.len()];
    for (t, base) in tramos {
        let cx = t.x + t.ancho.min(t.letra.tam * 2.0) / 2.0;
        let cy = base - t.letra.tam * 0.3;
        if let Some(ci) = tc.celdas.iter().position(|&(f, c, nf, nc)| cx >= tc.xs[c] && cx <= tc.xs[c + nc] && cy >= tc.ys[f] && cy <= tc.ys[f + nf]) {
            en[ci].push((t, base));
        }
    }
    let mut celdas = Vec::new();
    for (ci, &(f, c, nf, nc)) in tc.celdas.iter().enumerate() {
        let col = (tc.xs[c], tc.xs[c + nc]);
        let rs = juntar_misma_linea(juntar_superpuestos(renglones(std::mem::take(&mut en[ci]))));
        let bl = BloqueTexto::de(rs);
        let mut ps = if bl.renglones.is_empty() { Vec::new() } else { parrafos(&bl, col) };
        for p in &mut ps {
            p.lista = None;
        }
        celdas.push(Celda { fila: f, col: c, filas: nf, cols: nc, parrafos: ps, fondo: None, bordes: [None; 4], alineacion_vertical: 0 });
    }
    Some(Tabla { caja: tc.caja(), xs: tc.xs, ys: tc.ys, celdas, con_lineas: false })
}

fn tabla_sin_lineas(b: &Banda) -> Option<Tabla> {
    let mut rs: Vec<&Renglon> = b.bloques.iter().flat_map(|x| x.renglones.iter()).collect();
    rs.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut bases: Vec<f32> = Vec::new();
    for r in &rs {
        if bases.last().is_none_or(|l| r.base - l > 2.0) {
            bases.push(r.base);
        }
    }
    if bases.len() < 3 || b.columnas.len() < 2 {
        return None;
    }
    let cols = &b.columnas;
    let tam = rs.iter().map(|r| tam_renglon(r)).fold(0.0, f32::max);
    // Renglones a menos de una letra (rótulos de una cabecera, cada uno a su altura) no son
    // filas: saldrían recortados.
    if bases.windows(2).any(|w| w[1] - w[0] < 0.7 * tam) {
        return None;
    }
    // Rejilla: columnas a mitad de los huecos; filas a mitad entre bases.
    let mut xs = vec![cols[0].0 - 2.0];
    for w in cols.windows(2) {
        xs.push((w[0].1 + w[1].0) / 2.0);
    }
    xs.push(cols.last().unwrap().1 + 2.0);
    let mut ys = vec![bases[0] - tam];
    for w in bases.windows(2) {
        ys.push((w[0] + w[1]) / 2.0 + tam * 0.3);
    }
    ys.push(bases.last().unwrap() + tam * 0.4);
    let mut celdas: Vec<Celda> = Vec::new();
    for (fi, &base) in bases.iter().enumerate() {
        for (ci, c) in cols.iter().enumerate() {
            let en: Vec<Renglon> = juntar_misma_linea(rs.iter().filter(|r| (r.base - base).abs() <= 2.0 && r.caja.x >= c.0 - 1.0 && r.caja.x <= c.1 + 1.0).map(|r| (*r).clone()).collect());
            let ps = if en.is_empty() {
                Vec::new()
            } else {
                vec![medir_parrafo(&en.iter().collect::<Vec<_>>(), *c, None)]
            };
            celdas.push(Celda { fila: fi, col: ci, filas: 1, cols: 1, parrafos: ps, fondo: None, bordes: [None; 4], alineacion_vertical: 0 });
        }
    }
    // Una columna casi vacía no es columna (texto suelto que se alineó por casualidad).
    let llenas = (0..cols.len()).filter(|&c| celdas.iter().filter(|x| x.col == c && !x.parrafos.is_empty()).count() * 2 >= bases.len()).count();
    if llenas < 2 {
        return None;
    }
    let caja = Rect::nuevo(xs[0], ys[0], xs.last().unwrap() - xs[0], ys.last().unwrap() - ys[0]);
    Some(Tabla { caja, xs, ys, celdas, con_lineas: false })
}

fn solapa(a: &Rect, b: &Rect) -> f32 {
    let w = a.derecha().min(b.derecha()) - a.x.max(b.x);
    let h = a.abajo().min(b.abajo()) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 { w.min(h) } else { 0.0 }
}

fn en_alguna_tabla(s: &Seg, franjas: &[Franja]) -> bool {
    franjas.iter().flat_map(|f| f.bloques.iter().flatten()).any(|b| {
        // (Las rayas que cruzan una tabla sin bordes se pintan aparte.)
        if let Bloque::Tabla(t) = b
            && t.con_lineas
        {
            let c = t.caja;
            let (x, y) = if s.h { ((s.a + s.b) / 2.0, s.pos) } else { (s.pos, (s.a + s.b) / 2.0) };
            x >= c.x - CRUCE && x <= c.derecha() + CRUCE && y >= c.y - CRUCE && y <= c.abajo() + CRUCE
        } else {
            false
        }
    })
}

/// La caja de un elemento en la hoja.
fn caja_elemento(e: &Elemento) -> Rect {
    match e {
        Elemento::Rect { rect, .. } | Elemento::Imagen { rect, .. } => *rect,
        Elemento::Linea { desde, hasta, .. } => {
            let x0 = desde.0.min(hasta.0);
            let y0 = desde.1.min(hasta.1);
            Rect::nuevo(x0, y0, (desde.0 - hasta.0).abs().max(0.5), (desde.1 - hasta.1).abs().max(0.5))
        }
        Elemento::Trayecto { figuras, .. } => {
            let mut c = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for f in figuras {
                let mut ver = |p: (f32, f32)| {
                    c = (c.0.min(p.0), c.1.min(p.1), c.2.max(p.0), c.3.max(p.1));
                };
                ver(f.inicio);
                for t in &f.tramos {
                    match t {
                        ucx_modelo::TramoTrayecto::Linea(x, y) => ver((*x, *y)),
                        ucx_modelo::TramoTrayecto::Bezier(a, b, d) => {
                            ver(*a);
                            ver(*b);
                            ver(*d);
                        }
                    }
                }
            }
            if c.0 > c.2 { Rect::default() } else { Rect::nuevo(c.0, c.1, c.2 - c.0, c.3 - c.1) }
        }
        Elemento::Grupo { transformada: m, elementos, .. } => {
            // La caja de lo de dentro, transformada (sus cuatro esquinas).
            let mut c = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for e in elementos {
                let r = caja_simple(e);
                for (x, y) in [(r.x, r.y), (r.derecha(), r.y), (r.x, r.abajo()), (r.derecha(), r.abajo())] {
                    let (tx, ty) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
                    c = (c.0.min(tx), c.1.min(ty), c.2.max(tx), c.3.max(ty));
                }
            }
            if c.0 > c.2 { Rect::nuevo(m[4], m[5], 1.0, 1.0) } else { Rect::nuevo(c.0, c.1, c.2 - c.0, c.3 - c.1) }
        }
        Elemento::Texto(t) => Rect::nuevo(t.x, t.y - t.letra.tam, t.ancho, t.letra.tam),
        Elemento::Efecto { .. } => Rect::default(),
    }
}

/// Junta lo vectorial que está cerca en dibujos (un logotipo, un diagrama).
/// Ordena unos elementos de la hoja (ya trasladados) como se pintaron en ella.
fn en_orden_de_pintura(els: &mut [Elemento], hoja: &[Elemento]) {
    if els.len() < 2 || !els.iter().any(|e| matches!(e, Elemento::Rect { .. } | Elemento::Imagen { .. })) {
        return;
    }
    let clave = |e: &Elemento, dx: f32, dy: f32| {
        let c = caja_elemento(e);
        let k = |v: f32| (v * 20.0).round() as i64;
        (std::mem::discriminant(e), k(c.x + dx), k(c.y + dy), k(c.ancho), k(c.alto))
    };
    type Lugares = std::collections::HashMap<(std::mem::Discriminant<Elemento>, i64, i64, i64, i64), usize>;
    fn ver(els: &[Elemento], dx: f32, dy: f32, n: &mut usize, poner: &mut impl FnMut(&Elemento, f32, f32, usize)) {
        for e in els {
            *n += 1;
            poner(e, dx, dy, *n);
            match e {
                Elemento::Grupo { transformada: m, elementos, .. } => ver(elementos, dx + m[4], dy + m[5], n, poner),
                Elemento::Efecto { elementos, .. } => ver(elementos, dx, dy, n, poner),
                _ => {}
            }
        }
    }
    let mut lugares = Lugares::new();
    ver(hoja, 0.0, 0.0, &mut 0, &mut |e, dx, dy, n| {
        lugares.entry(clave(e, dx, dy)).or_insert(n);
    });
    // Lo que no se encuentra (los bordes, sacados de rectángulos y caminos) queda encima.
    let mut orden: Vec<(usize, usize)> = els.iter().enumerate().map(|(i, e)| (lugares.get(&clave(e, 0.0, 0.0)).copied().unwrap_or(usize::MAX), i)).collect();
    orden.sort();
    let copia: Vec<Elemento> = orden.iter().map(|&(_, i)| els[i].clone()).collect();
    els.clone_from_slice(&copia);
}

fn agrupar_dibujos(els: Vec<Elemento>) -> Vec<Dibujo> {
    let caja_de = caja_elemento;
    let mut ds: Vec<Dibujo> = Vec::new();
    for e in els {
        let c = caja_de(&e);
        let cerca = |d: &Dibujo| c.x <= d.caja.derecha() + 6.0 && d.caja.x <= c.derecha() + 6.0 && c.y <= d.caja.abajo() + 6.0 && d.caja.y <= c.abajo() + 6.0;
        if let Some(d) = ds.iter_mut().find(|d| cerca(d)) {
            let x0 = d.caja.x.min(c.x);
            let y0 = d.caja.y.min(c.y);
            let x1 = d.caja.derecha().max(c.derecha());
            let y1 = d.caja.abajo().max(c.abajo());
            d.caja = Rect::nuevo(x0, y0, x1 - x0, y1 - y0);
            d.elementos.push(e);
        } else {
            ds.push(Dibujo { caja: c, elementos: vec![e] });
        }
    }
    ds
}

/// La caja aproximada de un elemento sin transformar (para los grupos).
fn caja_simple(e: &Elemento) -> Rect {
    match e {
        Elemento::Texto(t) => Rect::nuevo(t.x, t.y - t.letra.tam * 0.9, t.ancho.max(t.letra.tam * 0.5), t.letra.tam * 1.15),
        Elemento::Rect { rect, .. } | Elemento::Imagen { rect, .. } => *rect,
        Elemento::Linea { desde, hasta, .. } => Rect::nuevo(desde.0.min(hasta.0), desde.1.min(hasta.1), (desde.0 - hasta.0).abs(), (desde.1 - hasta.1).abs()),
        Elemento::Trayecto { figuras, .. } => {
            let mut c = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for f in figuras {
                let mut ver = |p: (f32, f32)| c = (c.0.min(p.0), c.1.min(p.1), c.2.max(p.0), c.3.max(p.1));
                ver(f.inicio);
                for t in &f.tramos {
                    match t {
                        ucx_modelo::TramoTrayecto::Linea(x, y) => ver((*x, *y)),
                        ucx_modelo::TramoTrayecto::Bezier(_, _, d) => ver(*d),
                    }
                }
            }
            if c.0 > c.2 { Rect::default() } else { Rect::nuevo(c.0, c.1, c.2 - c.0, c.3 - c.1) }
        }
        Elemento::Grupo { transformada: m, .. } => Rect::nuevo(m[4], m[5], 1.0, 1.0),
        Elemento::Efecto { elementos, .. } => elementos.first().map(caja_simple).unwrap_or_default(),
    }
}

/// Los títulos: párrafos cortos con letra mayor que la del cuerpo (o en negrita, solos y del
/// tamaño del cuerpo, si van separados). Los niveles salen de los tamaños, del mayor al menor.
fn titulos(hojas: &mut [HojaFlujo], cuerpo: f32) {
    let es_candidato = |p: &Parrafo| -> Option<f32> {
        let texto = p.texto();
        let largo = texto.chars().count();
        if largo == 0 || largo > 160 || p.renglones.len() > 3 {
            return None;
        }
        let tam = p.renglones.iter().map(tam_renglon).fold(0.0, f32::max);
        // Un «3. Presupuesto» en letra grande es un título numerado, no un elemento de lista.
        if p.lista.as_ref().is_some_and(|l| !l.numerada || tam < cuerpo * 1.15) {
            return None;
        }
        if tam >= cuerpo * 1.15 {
            Some(tam)
        } else if tam >= cuerpo * 0.98 && p.renglones.len() == 1 && p.renglones.iter().all(negrita_toda) && largo < 90 && !texto.trim_end().ends_with(['.', ',', ';', ':']) {
            Some(tam - 0.1)
        } else {
            None
        }
    };
    let mut tams: Vec<f32> = Vec::new();
    for h in hojas.iter() {
        for b in h.bloques() {
            if let Bloque::Parrafo(p) = b
                && let Some(t) = es_candidato(p)
            {
                tams.push((t * 2.0).round() / 2.0);
            }
        }
    }
    tams.sort_by(|a, b| b.total_cmp(a));
    tams.dedup();
    for h in hojas.iter_mut() {
        for f in &mut h.franjas {
            for b in f.bloques.iter_mut().flatten() {
                if let Bloque::Parrafo(p) = b
                    && let Some(t) = es_candidato(p)
                {
                    let t = (t * 2.0).round() / 2.0;
                    let nivel = tams.iter().position(|x| (*x - t).abs() < 0.01).unwrap_or(0) + 1;
                    p.titulo = Some(nivel.min(6) as u8);
                    p.lista = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_modelo::{Letra, Trazo};

    fn texto(x: f32, y: f32, s: &str, tam: f32) -> Elemento {
        Elemento::Texto(Texto {
            x,
            y,
            letra: Letra::nueva("Arial", tam),
            color: Color::NEGRO,
            texto: s.into(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho: s.chars().count() as f32 * tam * 0.5,
            campo: None,
            enlace: None,
        })
    }

    #[test]
    fn una_rejilla_dibujada_es_una_tabla() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        let t = Trazo::solido(Color::NEGRO, 0.5);
        for i in 0..4 {
            let y = 100.0 + i as f32 * 20.0;
            p.elementos.push(Elemento::Linea { desde: (50.0, y), hasta: (350.0, y), trazo: t });
        }
        for x in [50.0, 150.0, 250.0, 350.0] {
            p.elementos.push(Elemento::Linea { desde: (x, 100.0), hasta: (x, 160.0), trazo: t });
        }
        p.elementos.push(texto(55.0, 115.0, "Ítem", 10.0));
        p.elementos.push(texto(155.0, 115.0, "Precio", 10.0));
        p.elementos.push(texto(255.0, 135.0, "12,50", 10.0));
        let h = Hojas { paginas: vec![Arc::new(p)], recursos: ucx_modelo::Recursos::nuevo(), meta: Default::default(), origen: Default::default() };
        let d = analizar(&h);
        let tablas: Vec<&Tabla> = d.hojas[0].bloques().filter_map(|b| if let Bloque::Tabla(t) = b { Some(t) } else { None }).collect();
        assert_eq!(tablas.len(), 1);
        assert_eq!((tablas[0].filas(), tablas[0].cols()), (3, 3));
        assert_eq!(tablas[0].celda(0, 1).unwrap().texto(), "Precio");
        assert_eq!(tablas[0].celda(1, 2).unwrap().texto(), "12,50");
    }

    #[test]
    fn una_ecuacion_en_trozos_no_hace_tabla_de_dos_columnas() {
        // Dos columnas de prosa; en la de la izquierda, arriba, una ecuación en trocitos.
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let mut renglon = |x: f32, y: f32| p.elementos.push(texto(x, y, "texto corrido que llena el renglón de su columna", 10.0));
        for i in 0..40 {
            renglon(320.0, 100.0 + 12.0 * i as f32);
        }
        for i in 14..40 {
            renglon(60.0, 100.0 + 12.0 * i as f32);
        }
        for i in 0..13 {
            for k in 0..4 {
                p.elementos.push(texto(70.0 + 30.0 * k as f32, 100.0 + 12.0 * i as f32 + 3.0 * k as f32, "x+", 7.0));
            }
        }
        let d = analizar(&hojas_de(p));
        assert!(tablas_de(&d).is_empty());
        assert!(d.hojas[0].franjas.iter().any(|f| f.columnas.len() == 2));
    }

    #[test]
    fn los_dibujos_y_fondos_van_en_el_orden_en_que_se_pintaron() {
        let banda = Elemento::Rect { rect: Rect::nuevo(50.0, 300.0, 400.0, 200.0), relleno: Some(Relleno::Solido(Color { r: 200, g: 180, b: 130, a: 255 })), borde: None };
        let mapa = curva(100.0, 350.0, 12, 10.0);
        let hoja = vec![banda.clone(), mapa.clone()];
        let mut els = vec![mapa, banda];
        en_orden_de_pintura(&mut els, &hoja);
        assert!(matches!(els[0], Elemento::Rect { .. }) && matches!(els[1], Elemento::Trayecto { .. }));
    }

    #[test]
    fn dos_columnas_se_leen_por_columnas() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        for i in 0..6 {
            let y = 100.0 + i as f32 * 14.0;
            p.elementos.push(texto(50.0, y, &format!("izquierda {i} con texto largo"), 10.0));
            p.elementos.push(texto(320.0, y + 3.0, &format!("derecha {i} con otro texto"), 10.0));
        }
        let h = Hojas { paginas: vec![Arc::new(p)], recursos: ucx_modelo::Recursos::nuevo(), meta: Default::default(), origen: Default::default() };
        let d = analizar(&h);
        assert_eq!(d.hojas[0].franjas[0].columnas.len(), 2);
        let t = d.texto();
        assert!(t.find("izquierda 5").unwrap() < t.find("derecha 0").unwrap(), "{t}");
    }

    #[test]
    fn una_vineta_dibujada_es_el_rotulo_de_una_lista() {
        use ucx_modelo::{Figura, TramoTrayecto as T};
        let mut p = Pagina { ancho: 595.0, alto: 842.0, ..Default::default() };
        for (i, y) in [170.0f32, 198.0].into_iter().enumerate() {
            let (cx, cy, r, k) = (58.0, y - 4.0, 4.0, 2.21);
            p.elementos.push(Elemento::Trayecto {
                figuras: vec![Figura {
                    inicio: (cx + r, cy),
                    tramos: vec![
                        T::Bezier((cx + r, cy - k), (cx + k, cy - r), (cx, cy - r)),
                        T::Bezier((cx - k, cy - r), (cx - r, cy - k), (cx - r, cy)),
                        T::Bezier((cx - r, cy + k), (cx - k, cy + r), (cx, cy + r)),
                        T::Bezier((cx + k, cy + r), (cx + r, cy + k), (cx + r, cy)),
                    ],
                    cerrada: false,
                    rellenar: true,
                    trazar: false,
                    sombra: Default::default(),
                }],
                relleno: Some(Relleno::Solido(Color::rgb(232, 137, 12))),
                borde: None,
            });
            p.elementos.push(texto(72.0, y, &format!("Elemento {} de la lista con viñeta dibujada", i + 1), 13.0));
        }
        let d = analizar(&hojas_de(p));
        let h = &d.hojas[0];
        let ps: Vec<&Parrafo> = h.bloques().filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p) } else { None }).collect();
        assert_eq!(ps.len(), 2);
        for p in ps {
            let l = p.lista.as_ref().expect("lista");
            assert_eq!(l.rotulo, "●");
            assert_eq!(l.color, Some(Color::rgb(232, 137, 12)));
            assert!(l.tam.is_some_and(|t| (t - 8.0 / 0.432).abs() < 0.5), "{:?}", l.tam);
        }
        assert!(h.flotantes.is_empty(), "la viñeta ya no es un dibujo");
    }

    #[test]
    fn listas_y_titulos() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        p.elementos.push(texto(50.0, 80.0, "Título grande", 20.0));
        p.elementos.push(texto(50.0, 120.0, "• primero de la lista", 10.0));
        p.elementos.push(texto(50.0, 134.0, "• segundo de la lista", 10.0));
        p.elementos.push(texto(50.0, 160.0, "Un párrafo normal del cuerpo del texto.", 10.0));
        let h = Hojas { paginas: vec![Arc::new(p)], recursos: ucx_modelo::Recursos::nuevo(), meta: Default::default(), origen: Default::default() };
        let d = analizar(&h);
        let ps: Vec<&Parrafo> = d.hojas[0].bloques().filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p) } else { None }).collect();
        assert_eq!(ps[0].titulo, Some(1));
        assert!(ps[1].lista.is_some() && ps[2].lista.is_some());
        assert!(ps[3].lista.is_none() && ps[3].titulo.is_none());
    }
    fn hojas_de(p: Pagina) -> Hojas {
        Hojas { paginas: vec![Arc::new(p)], recursos: ucx_modelo::Recursos::nuevo(), meta: Default::default(), origen: Default::default() }
    }

    #[test]
    fn una_hoja_girada_se_lee_derecha() {
        // Cada renglón en un grupo girado 90° (como sale una hoja con /Rotate 90).
        let mut p = Pagina { ancho: 800.0, alto: 600.0, ..Default::default() };
        for i in 0..5 {
            let e = 750.0 - i as f32 * 14.0;
            let t = texto(0.0, 0.0, &format!("renglón {i} de un texto girado que hay que leer"), 10.0);
            p.elementos.push(Elemento::Grupo { transformada: [0.0, 1.0, -1.0, 0.0, e, 50.0], recorte: None, elementos: vec![t] });
        }
        let d = analizar(&hojas_de(p));
        let t = d.texto();
        assert!(t.find("renglón 0").unwrap() < t.find("renglón 4").unwrap(), "{t}");
        // La hoja se ve derecha: alta en vez de ancha.
        assert_eq!((d.hojas[0].ancho, d.hojas[0].alto), (600.0, 800.0));
    }

    #[test]
    fn una_etiqueta_girada_suelta_sigue_en_el_dibujo() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        for i in 0..6 {
            p.elementos.push(texto(50.0, 100.0 + i as f32 * 14.0, &format!("renglón {i} del cuerpo, que no va girado"), 10.0));
        }
        p.elementos.push(Elemento::Grupo { transformada: [0.0, -1.0, 1.0, 0.0, 20.0, 400.0], recorte: None, elementos: vec![texto(0.0, 0.0, "eje", 8.0)] });
        let d = analizar(&hojas_de(p));
        assert_eq!(d.hojas[0].ancho, 600.0);
        assert!(!d.texto().contains("eje"));
        assert!(!d.hojas[0].flotantes.is_empty());
    }

    #[test]
    fn los_rotulos_girados_de_una_figura_no_giran_la_hoja() {
        // Muchas palabras sueltas giradas (los ejes de una figura) y un pie corto: la hoja no se
        // endereza (no es prosa girada).
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for (i, w) in ["The", "Law", "will", "never", "be", "perfect", "but", "its", "application", "should", "be", "just"].iter().cycle().take(60).enumerate() {
            p.elementos.push(Elemento::Grupo { transformada: [0.0, -1.0, 1.0, 0.0, 100.0 + i as f32 * 6.0, 300.0], recorte: None, elementos: vec![texto(0.0, 0.0, w, 7.0)] });
        }
        p.elementos.push(texto(90.0, 600.0, "Figure 4: Two attention heads.", 10.0));
        let d = analizar(&hojas_de(p));
        assert_eq!((d.hojas[0].ancho, d.hojas[0].alto), (612.0, 792.0));
        assert!(d.texto().contains("Figure 4"));
    }

    #[test]
    fn una_hoja_de_ancho_negativo_no_entra_en_panico() {
        let mut p = Pagina { ancho: -100.0, alto: 800.0, ..Default::default() };
        p.elementos.push(texto(50.0, 100.0, "hola", 10.0));
        let d = analizar(&hojas_de(p));
        assert!(d.hojas[0].margenes.iter().all(|m| *m >= 0.0));
        let p = Pagina { ancho: f32::NAN, alto: -5.0, ..Default::default() };
        analizar(&hojas_de(p));
    }

    #[test]
    fn un_pie_a_toda_la_anchura_no_se_junta_a_una_columna() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        for i in 0..8 {
            let y = 100.0 + i as f32 * 12.0;
            p.elementos.push(texto(50.0, y, &format!("columna izquierda renglón {i} con texto"), 10.0));
            p.elementos.push(texto(320.0, y, &format!("columna derecha renglón {i} con texto"), 10.0));
        }
        // Un pie centrado justo debajo de la columna derecha, más ancho que ella.
        p.elementos.push(texto(280.0, 100.0 + 8.0 * 12.0 + 4.0, "Publicación de prueba (2026) número de catálogo 12345 y más", 10.0));
        let d = analizar(&hojas_de(p));
        assert_eq!(d.hojas[0].franjas[0].columnas.len(), 2, "{:?}", d.hojas[0].franjas.iter().map(|f| f.columnas.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn el_numero_de_una_ecuacion_no_es_una_columna() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        p.elementos.push(texto(200.0, 300.0, "f(x) = a + b", 10.0));
        p.elementos.push(texto(540.0, 300.0, "(1)", 10.0));
        let d = analizar(&hojas_de(p));
        assert!(d.hojas[0].franjas.iter().all(|f| f.columnas.len() == 1));
        assert!(d.texto().contains("f(x) = a + b\t(1)"), "{}", d.texto());
    }

    #[test]
    fn un_rotulo_diminuto_junto_a_un_titulo_enorme_no_es_un_indice() {
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        p.elementos.push(texto(120.0, 150.0, "1040", 100.0));
        p.elementos.push(texto(40.0, 140.0, "TAX YEAR", 8.0));
        let d = analizar(&hojas_de(p));
        let ps: Vec<&Parrafo> = d.hojas[0].bloques().filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p) } else { None }).collect();
        // Ningún tramo de 8 pt queda subido o bajado como índice del de 100 pt.
        assert!(ps.iter().flat_map(|p| p.renglones.iter()).flat_map(|r| r.tramos.iter()).all(|t| t.sube.abs() < 0.5));
    }

    fn tablas_de(d: &Documento) -> Vec<Tabla> {
        d.hojas.iter().flat_map(|h| h.bloques()).filter_map(|b| if let Bloque::Tabla(t) = b { Some(t.clone()) } else { None }).collect()
    }

    fn raya(x0: f32, y0: f32, x1: f32, y1: f32) -> Elemento {
        Elemento::Linea { desde: (x0, y0), hasta: (x1, y1), trazo: ucx_modelo::Trazo::solido(Color::NEGRO, 0.5) }
    }

    /// Una curva de datos: una quebrada de muchos trozos en diagonal.
    fn curva(x0: f32, y0: f32, n: usize, paso: f32) -> Elemento {
        let tramos = (1..=n).map(|i| ucx_modelo::TramoTrayecto::Linea(x0 + i as f32 * paso, y0 - ((i % 3) as f32) * 4.0 - i as f32)).collect();
        Elemento::Trayecto {
            figuras: vec![ucx_modelo::Figura { inicio: (x0, y0), tramos, cerrada: false, rellenar: false, trazar: true, ..Default::default() }],
            relleno: None,
            borde: Some(ucx_modelo::Trazo::solido(Color::NEGRO, 0.8)),
        }
    }

    /// Un párrafo de cuerpo (renglones largos a 10 pt) a partir de `y`.
    fn cuerpo_de_texto(p: &mut Pagina, x: f32, y: f32, n: usize) {
        for i in 0..n {
            p.elementos.push(texto(x, y + i as f32 * 12.0, &format!("renglón {i} de un párrafo corriente del cuerpo"), 10.0));
        }
    }

    #[test]
    fn una_grafica_con_sus_rotulos_es_una_sola_figura() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        cuerpo_de_texto(&mut p, 72.0, 100.0, 8);
        // Ejes, rejilla, dos curvas y las marcas de los ejes (rótulos de 6 pt).
        p.elementos.push(raya(100.0, 400.0, 300.0, 400.0));
        p.elementos.push(raya(100.0, 250.0, 100.0, 400.0));
        for k in 1..5 {
            p.elementos.push(raya(100.0, 400.0 - k as f32 * 30.0, 300.0, 400.0 - k as f32 * 30.0));
        }
        p.elementos.push(curva(105.0, 390.0, 30, 6.0));
        p.elementos.push(curva(105.0, 380.0, 30, 6.0));
        for k in 0..5 {
            p.elementos.push(texto(88.0, 402.0 - k as f32 * 30.0, &format!("{}", k * 10), 6.0));
            p.elementos.push(texto(100.0 + k as f32 * 50.0, 410.0, &format!("{}", k), 6.0));
        }
        p.elementos.push(texto(260.0, 300.0, "56-layer", 6.0));
        p.elementos.push(texto(72.0, 440.0, "Figure 1. Training error (left) and test error (right).", 9.0));
        let d = analizar(&hojas_de(p));
        let t = d.texto();
        assert!(!t.contains("56-layer") && !t.contains("\n30\n"), "{t}");
        assert!(t.contains("Figure 1."));
        let figura = d.hojas[0].flotantes.iter().find_map(|b| if let Bloque::Dibujo(x) = b { x.elementos.iter().any(|e| matches!(e, Elemento::Texto(_))).then_some(x) } else { None });
        let figura = figura.expect("una figura con sus rótulos");
        assert!(figura.caja.x < 90.0 && figura.caja.abajo() > 409.0, "{:?}", figura.caja);
        // La rejilla de la gráfica no es una tabla.
        assert!(tablas_de(&d).is_empty());
    }

    #[test]
    fn un_formulario_con_cajas_no_es_una_figura() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let t = ucx_modelo::Trazo::solido(Color::NEGRO, 0.5);
        for i in 0..10 {
            let y = 100.0 + i as f32 * 20.0;
            p.elementos.push(Elemento::Rect { rect: Rect::nuevo(60.0, y, 200.0, 16.0), relleno: None, borde: Some(t) });
            p.elementos.push(texto(64.0, y + 11.0, &format!("Casilla {i}"), 7.0));
        }
        let d = analizar(&hojas_de(p));
        assert!(d.texto().contains("Casilla 9"));
    }

    /// Una tabla de un artículo: rótulos y números a 9 pt en tres columnas a partir de `y`.
    fn filas_de_tabla(p: &mut Pagina, y: f32, filas: usize) -> Vec<f32> {
        let mut bases = Vec::new();
        p.elementos.push(texto(100.0, y, "Model", 9.0));
        p.elementos.push(texto(220.0, y, "BLEU", 9.0));
        p.elementos.push(texto(300.0, y, "Cost", 9.0));
        bases.push(y);
        for i in 0..filas {
            let b = y + 16.0 + i as f32 * 11.0;
            p.elementos.push(texto(100.0, b, &format!("Modelo {i}"), 9.0));
            p.elementos.push(texto(220.0, b, &format!("{}.{}", 20 + i, i), 9.0));
            p.elementos.push(texto(300.0, b, &format!("{}·10", i + 1), 9.0));
            bases.push(b);
        }
        bases
    }

    #[test]
    fn una_tabla_de_rayas_horizontales_es_una_tabla() {
        // booktabs: raya arriba, bajo la cabecera y abajo; ninguna vertical.
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        cuerpo_de_texto(&mut p, 72.0, 100.0, 6);
        let bases = filas_de_tabla(&mut p, 220.0, 4);
        p.elementos.push(raya(95.0, 210.0, 340.0, 210.0));
        p.elementos.push(raya(95.0, 225.0, 340.0, 225.0));
        p.elementos.push(raya(95.0, bases.last().unwrap() + 5.0, 340.0, bases.last().unwrap() + 5.0));
        let d = analizar(&hojas_de(p));
        let ts = tablas_de(&d);
        assert_eq!(ts.len(), 1, "{}", d.texto());
        let t = &ts[0];
        assert_eq!((t.filas(), t.cols()), (5, 3));
        assert_eq!(t.celda(0, 1).unwrap().texto(), "BLEU");
        assert_eq!(t.celda(4, 0).unwrap().texto(), "Modelo 3");
        // Las rayas son los bordes de arriba y de abajo; entre filas del cuerpo, nada.
        assert!(t.celda(0, 0).unwrap().bordes[0].is_some() && t.celda(0, 0).unwrap().bordes[2].is_some());
        assert!(t.celda(2, 0).unwrap().bordes[2].is_none() && t.celda(4, 2).unwrap().bordes[2].is_some());
        assert!(t.celdas.iter().all(|c| c.bordes[1].is_none() && c.bordes[3].is_none()));
        // El texto de la tabla no se repite fuera.
        assert_eq!(d.texto().matches("Modelo 2").count(), 1);
    }

    #[test]
    fn una_cabecera_escrita_de_una_vez_se_parte_en_sus_columnas() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let bases = filas_de_tabla(&mut p, 220.0, 4);
        // La cabecera, un solo texto que pasa por encima de las columnas 2 y 3.
        p.elementos.retain(|e| !matches!(e, Elemento::Texto(t) if t.texto == "BLEU" || t.texto == "Cost"));
        let mut cab = texto(220.0, 220.0, "BLEU score Cost", 9.0);
        if let Elemento::Texto(t) = &mut cab {
            t.ancho = 300.0 + 4.0 * 4.5 - 220.0;
        }
        p.elementos.push(cab);
        p.elementos.push(raya(95.0, 210.0, 340.0, 210.0));
        p.elementos.push(raya(95.0, 225.0, 340.0, 225.0));
        p.elementos.push(raya(95.0, bases.last().unwrap() + 5.0, 340.0, bases.last().unwrap() + 5.0));
        let d = analizar(&hojas_de(p));
        let ts = tablas_de(&d);
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].celda(0, 1).unwrap().texto(), "BLEU score");
        assert_eq!(ts[0].celda(0, 2).unwrap().texto(), "Cost");
    }

    #[test]
    fn un_texto_entre_rayas_no_es_una_tabla() {
        // Un resumen enmarcado por dos rayas (prosa): no es una tabla.
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        cuerpo_de_texto(&mut p, 100.0, 220.0, 6);
        p.elementos.push(raya(95.0, 205.0, 400.0, 205.0));
        p.elementos.push(raya(95.0, 290.0, 400.0, 290.0));
        let d = analizar(&hojas_de(p));
        assert!(tablas_de(&d).is_empty());
    }

    #[test]
    fn una_tabla_de_rayas_verticales_es_una_tabla() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let bases = filas_de_tabla(&mut p, 220.0, 4);
        let abajo = bases.last().unwrap() + 4.0;
        p.elementos.push(raya(205.0, 208.0, 205.0, abajo));
        p.elementos.push(raya(285.0, 208.0, 285.0, abajo));
        let d = analizar(&hojas_de(p));
        let ts = tablas_de(&d);
        assert_eq!(ts.len(), 1, "{}", d.texto());
        assert_eq!(ts[0].cols(), 3, "{:?} {:?}", ts[0].xs, ts[0].ys);
        assert_eq!(ts[0].celda(3, 1).unwrap().texto(), "22.2");
        // Las rayas son los bordes de dentro.
        assert!(ts[0].celda(1, 1).unwrap().bordes[3].is_some() && ts[0].celda(1, 0).unwrap().bordes[3].is_none(), "{:?} {:?} {:?}", ts[0].xs, ts[0].ys, ts[0].celdas.iter().map(|c| c.bordes).collect::<Vec<_>>());
    }

    #[test]
    fn una_tabla_a_rayas_de_colores_es_una_tabla() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let bases = filas_de_tabla(&mut p, 220.0, 6);
        let gris = Relleno::Solido(Color { r: 220, g: 220, b: 220, a: 255 });
        // Una fila sí y otra no, sombreada.
        for b in bases.iter().skip(1).step_by(2) {
            p.elementos.push(Elemento::Rect { rect: Rect::nuevo(95.0, b - 8.5, 250.0, 11.0), relleno: Some(gris.clone()), borde: None });
        }
        let d = analizar(&hojas_de(p));
        let ts = tablas_de(&d);
        assert_eq!(ts.len(), 1, "{}", d.texto());
        assert_eq!(ts[0].cols(), 3);
        assert!(ts[0].celdas.iter().any(|c| c.fondo.is_some()) && ts[0].celdas.iter().any(|c| c.fondo.is_none() && !c.parrafos.is_empty()));
    }

    #[test]
    fn una_tabla_sin_rayas_por_fuera_conserva_sus_columnas_de_los_lados() {
        // Rayas horizontales enteras y verticales solo por dentro (LaTeX `c|c|c`).
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let bases = filas_de_tabla(&mut p, 220.0, 3);
        let ys: Vec<f32> = bases.iter().map(|b| b - 10.0).chain([bases.last().unwrap() + 4.0]).collect();
        for y in &ys {
            p.elementos.push(raya(95.0, *y, 340.0, *y));
        }
        for x in [205.0, 285.0] {
            p.elementos.push(raya(x, ys[0], x, *ys.last().unwrap()));
        }
        let d = analizar(&hojas_de(p));
        let ts = tablas_de(&d);
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].cols(), 3);
        assert_eq!(ts[0].celda(0, 0).unwrap().texto(), "Model");
        assert_eq!(ts[0].celda(0, 2).unwrap().texto(), "Cost");
        // Sin raya por fuera, sin borde por fuera.
        assert!(ts[0].celda(1, 0).unwrap().bordes[3].is_none());
    }

    #[test]
    fn dos_columnas_con_un_canal_estrecho_se_separan() {
        // Columnas a 12 pt (como las de ACL): menos de lo que separa dos piezas de un renglón.
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for i in 0..30 {
            let y = 100.0 + i as f32 * 12.0;
            let mut a = texto(72.0, y, &format!("izquierda {i} con un texto que llena la columna"), 10.0);
            let mut b = texto(306.0, y, &format!("derecha {i} con otro texto que llena la suya"), 10.0);
            for e in [&mut a, &mut b] {
                if let Elemento::Texto(t) = e {
                    t.ancho = 222.0;
                }
            }
            p.elementos.push(a);
            p.elementos.push(b);
        }
        let d = analizar(&hojas_de(p));
        assert_eq!(d.hojas[0].franjas[0].columnas.len(), 2);
        let t = d.texto();
        assert!(t.find("izquierda 29").unwrap() < t.find("derecha 0").unwrap());
    }

    #[test]
    fn un_ano_al_principio_de_un_renglon_no_es_una_lista() {
        assert!(rotulo_de_lista("1983. You must sign").is_none());
        assert!(rotulo_de_lista("12. Partnership").is_some());
    }

    #[test]
    fn una_hoja_girada_conserva_sus_rayas_y_dibujos() {
        // La hoja de lado: renglones girados 90° y una tabla de rayas horizontales girada igual.
        let mut p = Pagina { ancho: 792.0, alto: 612.0, ..Default::default() };
        let giro = |e: Elemento, x: f32, y: f32| Elemento::Grupo { transformada: [0.0, 1.0, -1.0, 0.0, x, y], recorte: None, elementos: vec![e] };
        for i in 0..5 {
            p.elementos.push(giro(texto(0.0, 0.0, &format!("renglón {i} de un texto girado que hay que leer"), 10.0), 750.0 - i as f32 * 14.0, 50.0));
        }
        // Una raya diagonal suelta (un dibujo) en el mismo marco girado.
        p.elementos.push(giro(raya(0.0, 0.0, 80.0, 60.0), 500.0, 300.0));
        let d = analizar(&hojas_de(p));
        assert_eq!((d.hojas[0].ancho, d.hojas[0].alto), (612.0, 792.0));
        let h = &d.hojas[0];
        let dibujo = h.flotantes.iter().find_map(|b| if let Bloque::Dibujo(x) = b { Some(x) } else { None }).expect("la raya sigue en la hoja");
        // En el marco derecho la raya cae dentro de la hoja.
        assert!(dibujo.caja.x >= 0.0 && dibujo.caja.derecha() <= 612.0 && dibujo.caja.y >= 0.0 && dibujo.caja.abajo() <= 792.0, "{:?}", dibujo.caja);
    }

    #[test]
    fn un_texto_en_bandera_no_se_parte_en_parrafos() {
        // Renglones de largo desigual (en bandera) en los que la siguiente palabra no cabía.
        let mut p = Pagina { ancho: 600.0, alto: 800.0, ..Default::default() };
        let rs = ["aa bb cc dd ee ff gg hh ii jj", "extraordinarias cosas pasan", "incomprensiblemente tarde y mal", "desafortunadamente no", "ciertamente fin."];
        for (i, r) in rs.iter().enumerate() {
            p.elementos.push(texto(50.0, 100.0 + i as f32 * 10.0, r, 8.0));
        }
        let d = analizar(&hojas_de(p));
        assert_eq!(d.hojas[0].bloques().count(), 1);
    }
}
