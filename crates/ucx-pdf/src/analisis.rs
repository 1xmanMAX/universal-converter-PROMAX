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
    segs: Vec<Seg>,
    fondos: Vec<(Rect, Color)>,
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
                }
            }
            Elemento::Linea { desde, hasta, trazo } => {
                let (x0, y0, x1, y1) = (desde.0 + dx, desde.1 + dy, hasta.0 + dx, hasta.1 + dy);
                if (y0 - y1).abs() < 0.5 {
                    r.segs.push(Seg { h: true, pos: (y0 + y1) / 2.0, a: x0.min(x1), b: x0.max(x1), color: trazo.color, grosor: trazo.grosor });
                } else if (x0 - x1).abs() < 0.5 {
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
                let mut todo_recto = borde.is_some() && relleno.is_none();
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
    for (_, g) in grupos {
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

// ───────────────────────────── renglones ─────────────────────────────

/// Junta los tramos en renglones (misma línea base) y parte cada renglón en piezas donde hay
/// un hueco grande (columnas, tabulaciones).
fn renglones(mut tramos: Vec<(Tramo, f32)>) -> Vec<Renglon> {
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
            if menor < 0.85 * mayor && menor >= 0.4 * mayor && d.abs() <= 0.5 * mayor && pegado {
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
            // Si ya está pegado a uno mayor de su renglón, se queda.
            if lineas[i].1.iter().any(|(o, b)| pegado_a(t, base, o, *b)) {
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
            if !pieza.is_empty() && hueco > 1.6 * tam.max(4.0) {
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
    for (i, c) in b.columnas.iter().enumerate() {
        let ancho = c.1 - c.0;
        let rs: Vec<&Renglon> = b.bloques.iter().flat_map(|bl| bl.renglones.iter()).filter(|r| col_de(r.caja.x) == i).collect();
        let llenos = rs.iter().filter(|r| r.caja.derecha() > c.1 - ancho * 0.15).count();
        if ancho > 100.0 && rs.len() >= 2 && llenos * 2 >= rs.len() {
            llenas += 1;
        }
    }
    if llenas == b.columnas.len() {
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
        let num = cuerpo.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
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
            let corto = p.caja.derecha() + ancho_primera_palabra(r) + 0.25 * tam < der_b - 1.0;
            let sangrado = r.caja.x > izq_b + 0.8 * tam && (i + 1 >= rs.len() || (rs[i + 1].caja.x - izq_b).abs() < 2.0);
            let lista = rotulo_de_lista(&r.texto()).is_some();
            hueco || cambia_letra || lista || sangrado && corto || corto && (r.caja.x - izq_b).abs() < 2.0 && rotulo_de_lista(&p.texto()).is_none() && (p.caja.x - izq_b).abs() < 2.0
        };
        if nuevo {
            grupos.push(Vec::new());
        }
        grupos.last_mut().unwrap().push(r);
    }
    // Un renglón que sigue a uno de lista con la misma sangría que el texto de la lista es su
    // continuación (ya quedó junto: «corto» no lo separa si el anterior era de lista).
    grupos.into_iter().map(|g| medir_parrafo(&g, col, tipico)).collect()
}

/// Lo que mide la primera palabra de un renglón (en proporción a las letras de su tramo).
fn ancho_primera_palabra(r: &Renglon) -> f32 {
    let Some(t) = r.tramos.first() else { return 0.0 };
    let texto = t.texto.trim_start();
    let n = texto.chars().count().max(1);
    let palabra = texto.split(' ').next().unwrap_or("").chars().count();
    t.ancho * palabra as f32 / n as f32
}

fn negrita_toda(r: &Renglon) -> bool {
    r.tramos.iter().filter(|t| !t.texto.trim().is_empty()).all(|t| t.letra.negrita)
}

fn medir_parrafo(g: &[&Renglon], col: (f32, f32), tipico: Option<f32>) -> Parrafo {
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
        } else if disp(&centros) < 3.0 && !izq_igual {
            Alineacion::Centro
        } else if disp(&x1s) < 2.0 && !izq_igual {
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
    if let Some((rotulo, numerada)) = rotulo_de_lista(&primero) {
        lista = Some(Lista { numerada, nivel: 0, rotulo: rotulo.clone() });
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
    let elementos = girados
        .into_iter()
        .filter(|(g, _)| *g == q)
        .map(|(_, mut t)| {
            let (x, y) = rt(t.x, t.y);
            t.x = x - mx;
            t.y = y - my;
            Elemento::Texto(t)
        })
        .collect();
    let (ancho, alto) = if q[0] == 0 { (h, w) } else { (w, h) };
    Some(Pagina { ancho, alto, fondo: p.fondo.clone(), elementos, numero: p.numero })
}

fn analizar_hoja(p: &Pagina, cuerpo: f32) -> HojaFlujo {
    if let Some(derecha) = hoja_enderezada(p) {
        return analizar_hoja_recta(&derecha, cuerpo);
    }
    analizar_hoja_recta(p, cuerpo)
}

fn analizar_hoja_recta(p: &Pagina, _cuerpo: f32) -> HojaFlujo {
    let mut r = Recogido::default();
    recoger(&p.elementos, 0.0, 0.0, p.ancho, p.alto, &mut r);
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
    let segs: Vec<Seg> = segs.into_iter().zip(usados).filter(|(_, u)| !u).map(|(s, _)| s).collect();

    // 2. Tablas con líneas, y el texto que cae en sus celdas.
    let crudas = tablas_con_lineas(&segs);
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
            let rs = renglones(std::mem::take(&mut en_tabla[ti][ci]));
            let b = BloqueTexto::de(rs);
            let ps = if b.renglones.is_empty() { Vec::new() } else { parrafos(&b, col) };
            // Fondo de la celda: un relleno que la cubre.
            let caja = Rect::nuevo(col.0, tc.ys[f], col.1 - col.0, tc.ys[f + nf] - tc.ys[f]);
            let fondo = r.fondos.iter().find(|(fr, _)| fr.x <= caja.x + 2.0 && fr.derecha() >= caja.derecha() - 2.0 && fr.y <= caja.y + 2.0 && fr.abajo() >= caja.abajo() - 2.0).map(|x| x.1);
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
    let rs = renglones(tramos_libres);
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
                b.bloques.iter().skip(i + 1).any(|y| x.y1().min(y.y1()) - x.y0().max(y.y0()) > 2.0 && (x.x1() < y.x0() || y.x1() < x.x0()))
            });
        // Una «columna» muy estrecha (el número de una ecuación, un rótulo al margen) no es una
        // columna de texto: va en el renglón con tabulaciones.
        let estrecha = b.columnas.len() >= 2 && b.columnas.iter().any(|c| c.1 - c.0 < 60.0);
        let tabular = es_tabular(&b) || lado_a_lado || estrecha;
        let columnas = if b.columnas.len() >= 2 && !tabular { b.columnas.clone() } else { vec![(izq, der)] };
        let mut porcol: Vec<Vec<Bloque>> = vec![Vec::new(); columnas.len()];
        if tabular {
            let con_objetos = b.bloques.iter().any(|x| x.objeto.is_some());
            if let Some(t) = if lado_a_lado || con_objetos { None } else { tabla_sin_lineas(&b) } {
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
                    if let Some(u) = juntos.last_mut()
                        && (u.base - r.base).abs() < 2.0
                    {
                        u.tramos.extend(r.tramos);
                        let nx1 = u.caja.derecha().max(r.caja.derecha());
                        u.caja.ancho = nx1 - u.caja.x;
                        continue;
                    }
                    juntos.push(r);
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
        // Un fondo bajo un solo párrafo es su sombreado.
        let mut hecho = false;
        for f in &mut franjas {
            for b in f.bloques.iter_mut().flatten() {
                if let Bloque::Parrafo(pr) = b
                    && rc.x <= pr.caja.x + 1.0
                    && rc.derecha() >= pr.caja.derecha() - 1.0
                    && rc.y <= pr.caja.y + 1.0
                    && rc.abajo() >= pr.caja.abajo() - 1.0
                    && rc.alto < pr.caja.alto + 3.0 * pr.interlineado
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
    for s in segs.iter().filter(|s| !en_alguna_tabla(s, &franjas)) {
        let (desde, hasta) = if s.h { ((s.a, s.pos), (s.b, s.pos)) } else { ((s.pos, s.a), (s.pos, s.b)) };
        resto.push(Elemento::Linea { desde, hasta, trazo: ucx_modelo::Trazo::solido(s.color, s.grosor) });
    }
    for d in agrupar_dibujos(resto) {
        flotantes.push(Bloque::Dibujo(d));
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
        p.alineacion = Alineacion::Izquierda;
        p.sangria = (r.caja.x - col.0).max(0.0);
        p.sangria_primera = 0.0;
        anterior = Some(r.base);
        out.push(p);
    }
    out
}

/// Una banda tabular con filas de sobra como tabla sin líneas.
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
            let en: Vec<Renglon> = rs.iter().filter(|r| (r.base - base).abs() <= 2.0 && r.caja.x >= c.0 - 1.0 && r.caja.x <= c.1 + 1.0).map(|r| (*r).clone()).collect();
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
        if let Bloque::Tabla(t) = b {
            let c = t.caja;
            let (x, y) = if s.h { ((s.a + s.b) / 2.0, s.pos) } else { (s.pos, (s.a + s.b) / 2.0) };
            x >= c.x - CRUCE && x <= c.derecha() + CRUCE && y >= c.y - CRUCE && y <= c.abajo() + CRUCE
        } else {
            false
        }
    })
}

/// Junta lo vectorial que está cerca en dibujos (un logotipo, un diagrama).
fn agrupar_dibujos(els: Vec<Elemento>) -> Vec<Dibujo> {
    let caja_de = |e: &Elemento| -> Rect {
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
    };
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
