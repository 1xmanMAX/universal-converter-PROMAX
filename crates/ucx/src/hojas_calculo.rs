//! **Hojas de cálculo** (`.xlsx`, `.xlsm`, `.xls`) leídas con `pixpin-hojas`:
//!
//! * [`maquetar`]: las hojas impresas, como «Imprimir» de Excel o la exportación a PDF de
//!   LibreOffice: el rango usado de cada hoja visible, partido en páginas (primero hacia abajo,
//!   luego a la derecha) con la orientación, la escala, el «ajustar a N páginas», los márgenes y
//!   los saltos de página de la hoja; los rellenos, los bordes (con su estilo y color, sin la
//!   cuadrícula salvo que la hoja pida imprimirla), los textos con su letra, color, alineación,
//!   ajuste de texto, combinaciones y desbordamiento sobre las celdas vacías vecinas como Excel
//!   (y `###` en los números que no caben), las imágenes y las formas.
//! * [`a_csv`]: los valores tal como se ven, RFC 4180, UTF-8 con BOM.
//! * [`a_html`]: una página sola con una pestaña por hoja y tablas de verdad.
//! * [`a_libro`]: el libro para [`ucx_ooxml::libro_a_xlsx`] (de `.xls` a `.xlsx`), con valores,
//!   fórmulas (de un `.xlsx`), formatos de número, estilos, combinaciones, anchos y altos.
//!
//! Pendiente: gráficos (se omiten), encabezados y pies de página, áreas de impresión
//! (`_xlnm.Print_Area`) y filas o columnas que se repiten en cada página.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use pixpin_hojas::estilos::{EstiloLinea, Fuente, Horizontal, Linea, Relleno as RellenoHoja, Rgb, Vertical, Xf};
use pixpin_hojas::{Celda, Clase, Hoja, Libro, Rango, Regional, Rejilla, TipoHoja, Valor, Visibilidad};
use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{Color, Discontinuo, Elemento, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Subrayado, Texto, Trazo};
use ucx_ooxml::{CeldaXlsx, EstiloBorde, EstiloXlsx, HojaXlsx, HorizontalXlsx, LineaXlsx, ValorXlsx, VerticalXlsx};

use crate::Error;

/// Píxeles de la rejilla (96 ppp) a puntos.
const PT: f64 = 0.75;

fn abrir(bytes: &[u8]) -> Result<Libro, Error> {
    Libro::desde_bytes(bytes.to_vec(), Regional::es_pe()).map_err(|e| Error::Lectura(e.to_string()))
}

fn hoja_entera(libro: &Libro, i: usize) -> Hoja {
    let mut h = libro.abrir_hoja(i);
    h.cargar_todo();
    h
}

fn color(c: Rgb) -> Color {
    Color::rgb(c.r, c.g, c.b)
}

/// Las hojas que se imprimen (visibles y de celdas).
fn hojas_visibles(libro: &Libro) -> Vec<usize> {
    (0..libro.hojas.len()).filter(|&i| libro.hojas[i].visibilidad == Visibilidad::Visible && libro.hojas[i].tipo == TipoHoja::Hoja).collect()
}

// ───────────────────────────── ajustes de página ─────────────────────────────

/// Lo que la hoja dice de cómo se imprime (`pageSetup`, `pageMargins`, `printOptions`, saltos).
#[derive(Debug, Clone, Default)]
struct Ajustes {
    hay_pagina: bool,
    horizontal: Option<bool>,
    escala: Option<f32>,
    ajustar: bool,
    ajustar_ancho: Option<u32>,
    ajustar_alto: Option<u32>,
    papel: Option<u32>,
    /// Izquierdo, derecho, arriba, abajo (pulgadas).
    margenes: Option<[f32; 4]>,
    centrar_h: bool,
    centrar_v: bool,
    cuadricula: bool,
    /// Filas y columnas (base 0) con las que empieza una página nueva.
    saltos_fila: Vec<u32>,
    saltos_col: Vec<u32>,
}

/// Los atributos de la primera etiqueta `<nombre` del XML.
fn etiqueta<'a>(x: &'a str, nombre: &str) -> Option<&'a str> {
    let mut desde = 0;
    while let Some(i) = x[desde..].find(&format!("<{nombre}")) {
        let i = desde + i;
        let resto = &x[i + nombre.len() + 1..];
        if resto.starts_with([' ', '/', '>', '\t', '\n', '\r']) {
            let fin = resto.find('>').unwrap_or(resto.len());
            return Some(&resto[..fin]);
        }
        desde = i + 1;
    }
    None
}

fn atributo<'a>(attrs: &'a str, nombre: &str) -> Option<&'a str> {
    let mut desde = 0;
    while let Some(i) = attrs[desde..].find(nombre) {
        let i = desde + i;
        let antes_ok = i == 0 || attrs.as_bytes()[i - 1].is_ascii_whitespace();
        let resto = &attrs[i + nombre.len()..];
        if antes_ok && resto.starts_with("=\"") {
            let v = &resto[2..];
            return v.find('"').map(|f| &v[..f]);
        }
        desde = i + 1;
    }
    None
}

fn leer_ajustes(xml: &[u8]) -> Ajustes {
    let mut a = Ajustes::default();
    // Lo que importa está fuera de `sheetData` (antes y después): no se mira lo de en medio.
    let s = String::from_utf8_lossy(xml);
    let (cabeza, cola) = match (s.find("<sheetData"), s.rfind("</sheetData>")) {
        (Some(i), Some(f)) => (&s[..i], &s[f..]),
        _ => (&s[..], &s[..]),
    };
    let si = |v: Option<&str>| v.is_some_and(|v| v == "1" || v == "true");
    if let Some(p) = etiqueta(cabeza, "pageSetUpPr") {
        a.ajustar = si(atributo(p, "fitToPage"));
    }
    if let Some(p) = etiqueta(cola, "pageSetup") {
        a.hay_pagina = true;
        a.horizontal = atributo(p, "orientation").map(|o| o == "landscape");
        a.escala = atributo(p, "scale").and_then(|v| v.parse::<f32>().ok()).filter(|v| (10.0..=400.0).contains(v));
        a.ajustar_ancho = atributo(p, "fitToWidth").and_then(|v| v.parse().ok());
        a.ajustar_alto = atributo(p, "fitToHeight").and_then(|v| v.parse().ok());
        a.papel = atributo(p, "paperSize").and_then(|v| v.parse().ok());
    }
    if let Some(p) = etiqueta(cola, "pageMargins") {
        let m = |k: &str, d: f32| atributo(p, k).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && *v >= 0.0 && *v < 10.0).unwrap_or(d);
        a.margenes = Some([m("left", 0.7), m("right", 0.7), m("top", 0.75), m("bottom", 0.75)]);
    }
    if let Some(p) = etiqueta(cola, "printOptions") {
        a.centrar_h = si(atributo(p, "horizontalCentered"));
        a.centrar_v = si(atributo(p, "verticalCentered"));
        a.cuadricula = si(atributo(p, "gridLines"));
    }
    let saltos = |nombre: &str| -> Vec<u32> {
        let Some(i) = cola.find(&format!("<{nombre}")) else { return Vec::new() };
        let fin = cola[i..].find(&format!("</{nombre}>")).map(|f| i + f).unwrap_or(cola.len());
        let trozo = &cola[i..fin];
        let mut v = Vec::new();
        let mut desde = 0;
        while let Some(k) = trozo[desde..].find("<brk") {
            let k = desde + k;
            let fin = trozo[k..].find('>').map(|f| k + f).unwrap_or(trozo.len());
            if let Some(id) = atributo(&trozo[k + 4..fin], "id").and_then(|v| v.parse::<u32>().ok()) {
                v.push(id);
            }
            desde = fin;
        }
        v.sort_unstable();
        v
    };
    a.saltos_fila = saltos("rowBreaks");
    a.saltos_col = saltos("colBreaks");
    a
}

/// Ancho y alto del papel en puntos (vertical).
fn papel(id: Option<u32>) -> (f32, f32) {
    match id {
        Some(1) => (612.0, 792.0),
        Some(5) => (612.0, 1008.0),
        Some(8) => (841.89, 1190.55),
        Some(11) => (419.53, 595.28),
        _ => (595.28, 841.89),
    }
}

// ───────────────────────────── maquetar ─────────────────────────────

/// Lo que hace falta para pintar una hoja.
struct Pintor<'a> {
    libro: &'a Libro,
    hoja: &'a Hoja,
    rej: &'a Rejilla,
    lib: &'a Libreria,
    /// Escala de la impresión.
    e: f32,
    /// La esquina de la página donde cae la de la tira y la celda de esa esquina.
    ox: f32,
    oy: f32,
    c0: u32,
    f0: u32,
    c1: u32,
    f1: u32,
}

/// La hoja de cálculo maquetada en páginas para imprimir.
pub fn maquetar(bytes: &[u8], lib: &Libreria) -> Result<Hojas, Error> {
    let libro = abrir(bytes)?;
    let paquete = pixpin_hojas::paquete::Paquete::nuevo(Arc::from(bytes)).ok();
    let recursos = Recursos::nuevo();
    let mut paginas: Vec<Arc<Pagina>> = Vec::new();
    for i in hojas_visibles(&libro) {
        let hoja = hoja_entera(&libro, i);
        let mut rej = Rejilla::nueva(&hoja, &libro.estilos.fuente_normal);
        autoajustar_filas(&libro, &hoja, &mut rej, lib);
        let ajustes = paquete.as_ref().and_then(|p| p.leer(&libro.hojas[i].ruta)).map(|x| leer_ajustes(&x)).unwrap_or_default();
        let Some(usado) = rango_usado(&libro, &hoja, &rej, lib) else { continue };
        for mut p in paginar(&libro, &hoja, &rej, lib, &ajustes, usado, &recursos) {
            p.numero = paginas.len() as u32 + 1;
            paginas.push(Arc::new(p));
        }
    }
    if paginas.is_empty() {
        paginas.push(Arc::new(Pagina { ancho: 595.28, alto: 841.89, fondo: None, elementos: Vec::new(), numero: 1 }));
    }
    let titulo = paquete.as_ref().and_then(|p| p.leer("docProps/core.xml")).and_then(|b| {
        let s = String::from_utf8_lossy(&b).into_owned();
        let i = s.find("<dc:title>")? + 10;
        let f = s[i..].find("</dc:title>")? + i;
        let t = pixpin_hojas::xml::desescapar(s[i..f].trim().as_bytes()).into_owned();
        (!t.is_empty()).then_some(t)
    });
    Ok(Hojas { paginas, recursos, meta: Meta { titulo, ..Default::default() }, origen: Origen::Hoja })
}

/// Las filas sin alto guardado (`ht`) con texto ajustado o letra grande: Excel las ajusta al
/// abrir a lo que ocupe su texto.
fn autoajustar_filas(libro: &Libro, hoja: &Hoja, rej: &mut Rejilla, lib: &Libreria) {
    let mut altos = Vec::new();
    let mut miradas = Vec::new();
    for f in &hoja.filas {
        if !f.sin_alto || f.oculta {
            continue;
        }
        miradas.push(f.indice);
        let mut alto = 0.0f32;
        for c in hoja.celdas_de(f) {
            if c.valor == Valor::Vacio || hoja.combinada_en(f.indice, c.col).is_some_and(|m| m.fila0 != m.fila1) {
                continue;
            }
            let xf = libro.xf(c);
            let fuente = libro.fuente_de(xf);
            let linea = pixpin_hojas::rejilla::alto_por_fuente(fuente);
            let mut lineas = 1usize;
            if xf.alineacion.ajustar {
                if let Some(cont) = libro.contenido(hoja, c) {
                    let ancho = (rej.ancho(c.col) * PT) as f32 - 3.0;
                    lineas = partir_lineas(&cont.mostrado.texto, &letra_de(fuente, 1.0), ancho, lib).len().max(1);
                }
            }
            alto = alto.max(linea + (lineas as f32 - 1.0) * (linea - 0.0).max(fuente.tam * 1.2));
        }
        let defecto = (rej.alto_defecto * PT) as f32;
        if alto > defecto + 0.5 {
            altos.push((f.indice, (alto.min(409.0) / PT as f32) as f64));
        }
    }
    if !altos.is_empty() {
        rej.fijar_altos(hoja, &miradas, &altos);
    }
}

/// ¿Tiene la celda algo que se imprime (valor, relleno o borde)?
fn se_ve(libro: &Libro, xf: u32) -> bool {
    let x = libro.estilos.xf(xf);
    let b = libro.estilos.borde(x);
    libro.estilos.relleno(x) != RellenoHoja::Nada
        || [b.arriba, b.abajo, b.izquierda, b.derecha].iter().any(|l| l.estilo != EstiloLinea::Ninguno)
        || (b.diagonal.estilo != EstiloLinea::Ninguno && (b.diagonal_sube || b.diagonal_baja))
}

/// El rango que se imprime: de la primera a la última celda con algo.
fn rango_usado(libro: &Libro, hoja: &Hoja, rej: &Rejilla, lib: &Libreria) -> Option<Rango> {
    let mut r: Option<Rango> = None;
    let poner = |r: &mut Option<Rango>, f: u32, c: u32| {
        *r = Some(match *r {
            None => Rango { fila0: f, col0: c, fila1: f, col1: c },
            Some(x) => Rango { fila0: x.fila0.min(f), col0: x.col0.min(c), fila1: x.fila1.max(f), col1: x.col1.max(c) },
        })
    };
    for f in &hoja.filas {
        if f.oculta {
            continue;
        }
        for c in hoja.celdas_de(f) {
            if c.valor != Valor::Vacio || se_ve(libro, c.xf) {
                poner(&mut r, f.indice, c.col);
            }
        }
    }
    let mut extra = Vec::new();
    for m in &hoja.cola.combinadas {
        extra.push((m.fila0, m.col0));
        extra.push((m.fila1, m.col1));
    }
    if r.is_none() {
        extra.clear();
    }
    // Las imágenes y formas también cuentan.
    for d in &hoja.cola.dibujos {
        if matches!(d.contenido, pixpin_hojas::ContenidoDibujo::Grafico { .. }) {
            continue;
        }
        let k = rej.caja_dibujo(d);
        let (c0, f0) = (rej.col_en(k[0]), rej.fila_en(k[1]));
        let (c1, f1) = (rej.col_en(k[0] + k[2] - 0.5), rej.fila_en(k[1] + k[3] - 0.5));
        extra.push((f0, c0));
        extra.push((f1, c1));
    }
    for (f, c) in extra {
        poner(&mut r, f, c);
    }
    // El texto de las últimas columnas que se desborda a la derecha también se imprime (como
    // hacen Excel y LibreOffice): se alarga el rango hasta donde llega.
    let mut u = r?;
    let mut fin = u.col1;
    for fila in hoja.filas_entre(u.fila0, u.fila1) {
        for c in hoja.celdas_de(fila) {
            if c.col + 12 < u.col1 || c.col > u.col1 || c.valor == Valor::Vacio || hoja.combinada_en(fila.indice, c.col).is_some() {
                continue;
            }
            let xf = libro.xf(c);
            if xf.alineacion.ajustar || xf.alineacion.giro != 0 {
                continue;
            }
            let Some(cont) = libro.contenido(hoja, c) else { continue };
            if cont.clase != Clase::Texto || !matches!(cont.horizontal, Horizontal::Izquierda | Horizontal::General) {
                continue;
            }
            let w = lib.ancho(&cont.mostrado.texto, &letra_de(libro.fuente_de(xf), 1.0)) as f64 / PT;
            let hasta = rej.col_en(rej.x(c.col) + w + 3.0 + xf.alineacion.sangria as f64 * 10.0);
            let mut k = c.col + 1;
            while k <= hasta && k <= c.col + 64 && Rejilla::libre(hoja, fila.indice, k) {
                fin = fin.max(k);
                k += 1;
            }
        }
    }
    u.col1 = fin;
    Some(u)
}

/// Tiras de `desde..=hasta` que caben en `cabe` (puntos sin escalar), con los saltos manuales.
fn tiras(desde: u32, hasta: u32, medida: impl Fn(u32) -> f32, cabe: f32, saltos: &[u32]) -> Vec<(u32, u32)> {
    let mut v = Vec::new();
    let mut ini = desde;
    let mut lleva = 0.0f32;
    let mut k = desde;
    while k <= hasta {
        let m = medida(k);
        let salto = k > ini && saltos.binary_search(&k).is_ok();
        if k > ini && (lleva + m > cabe + 0.01 || salto) {
            v.push((ini, k - 1));
            ini = k;
            lleva = 0.0;
        }
        lleva += m;
        k += 1;
    }
    v.push((ini, hasta));
    v
}

fn paginar(libro: &Libro, hoja: &Hoja, rej: &Rejilla, lib: &Libreria, a: &Ajustes, u: Rango, recursos: &Arc<Recursos>) -> Vec<Pagina> {
    let ancho_col = |c: u32| (rej.ancho(c) * PT) as f32;
    let alto_fila = |f: u32| (rej.alto(f) * PT) as f32;
    let ancho_total = ((rej.x(u.col1 + 1) - rej.x(u.col0)) * PT) as f32;
    let alto_total = ((rej.y(u.fila1 + 1) - rej.y(u.fila0)) * PT) as f32;
    let (pw, ph) = papel(a.papel);
    let m = a.margenes.unwrap_or([0.7, 0.7, 0.75, 0.75]).map(|x| x * 72.0);
    let util = |horizontal: bool| {
        let (w, h) = if horizontal { (ph, pw) } else { (pw, ph) };
        ((w - m[0] - m[1]).max(72.0), (h - m[2] - m[3]).max(72.0))
    };
    let (horizontal, e) = if a.hay_pagina || a.ajustar {
        let horizontal = a.horizontal.unwrap_or(false);
        let (uw, uh) = util(horizontal);
        let e = if a.ajustar {
            let fw = a.ajustar_ancho.unwrap_or(1);
            let fh = a.ajustar_alto.unwrap_or(1);
            let ew = if fw == 0 { f32::INFINITY } else { fw as f32 * uw / ancho_total.max(1.0) };
            let eh = if fh == 0 { f32::INFINITY } else { fh as f32 * uh / alto_total.max(1.0) };
            ew.min(eh).min(1.0).max(0.1)
        } else {
            a.escala.unwrap_or(100.0) / 100.0
        };
        (horizontal, e)
    } else {
        // Sin ajustes: horizontal si lo usado es más ancho que alto y no cabe en vertical, y
        // reducido hasta la mitad para que quepa a lo ancho.
        let (uw, _) = util(false);
        let horizontal = ancho_total > uw && ancho_total > alto_total;
        let (uw, _) = util(horizontal);
        (horizontal, (uw / ancho_total.max(1.0)).clamp(0.5, 1.0))
    };
    let (uw, uh) = util(horizontal);
    let (pw, ph) = if horizontal { (ph, pw) } else { (pw, ph) };
    let cols = tiras(u.col0, u.col1, ancho_col, uw / e, &a.saltos_col);
    let filas = tiras(u.fila0, u.fila1, alto_fila, uh / e, &a.saltos_fila);
    let mut paginas = Vec::new();
    // Las celdas con algo: una tira sin nada no da página (una hoja con una celda en A1 y otra
    // en XFD1048576 no son millones de páginas en blanco).
    let tira = |v: &[(u32, u32)], x: u32| v.partition_point(|t| t.1 < x);
    let mut ocupadas: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for f in &hoja.filas {
        let fi = tira(&filas, f.indice);
        for c in hoja.celdas_de(f) {
            if c.valor != Valor::Vacio || c.xf != 0 {
                ocupadas.insert((fi, tira(&cols, c.col)));
            }
        }
    }
    let hay_dibujos = !hoja.cola.dibujos.is_empty();
    // Primero hacia abajo, luego a la derecha (lo de Excel por defecto).
    for (ci, &(c0, c1)) in cols.iter().enumerate() {
        for (fi, &(f0, f1)) in filas.iter().enumerate() {
            if !hay_dibujos && !ocupadas.contains(&(fi, ci)) {
                continue;
            }
            if paginas.len() >= MAX_PAGINAS {
                break;
            }
            let w = ((rej.x(c1 + 1) - rej.x(c0)) * PT) as f32 * e;
            let h = ((rej.y(f1 + 1) - rej.y(f0)) * PT) as f32 * e;
            let ox = m[0] + if a.centrar_h { ((uw - w) / 2.0).max(0.0) } else { 0.0 };
            let oy = m[2] + if a.centrar_v { ((uh - h) / 2.0).max(0.0) } else { 0.0 };
            let p = Pintor { libro, hoja, rej, lib, e, ox, oy, c0, f0, c1, f1 };
            let mut els = Vec::new();
            p.rellenos(&mut els);
            if a.cuadricula {
                p.cuadricula(&mut els);
            }
            p.textos(&mut els);
            p.bordes(&mut els);
            p.dibujos(&mut els, recursos);
            paginas.push(Pagina { ancho: pw, alto: ph, fondo: None, elementos: els, numero: 0 });
        }
    }
    paginas
}

fn letra_de(f: &Fuente, e: f32) -> Letra {
    Letra { familia: f.nombre.clone(), tam: (f.tam * e).max(0.5), negrita: f.negrita, cursiva: f.cursiva }
}

/// Parte un texto en líneas que caben en `ancho` (por palabras; una palabra larga, por letras).
fn partir_lineas(texto: &str, letra: &Letra, ancho: f32, lib: &Libreria) -> Vec<String> {
    let mut v = Vec::new();
    for parrafo in texto.split('\n') {
        let parrafo = parrafo.trim_end_matches('\r');
        let mut linea = String::new();
        for palabra in parrafo.split(' ') {
            let prueba = if linea.is_empty() { palabra.to_string() } else { format!("{linea} {palabra}") };
            if lib.ancho(&prueba, letra) <= ancho || linea.is_empty() && lib.ancho(palabra, letra) <= ancho {
                linea = prueba;
                continue;
            }
            if !linea.is_empty() {
                v.push(std::mem::take(&mut linea));
            }
            // La palabra sola no cabe: por letras.
            let mut trozo = String::new();
            for ch in palabra.chars() {
                trozo.push(ch);
                if lib.ancho(&trozo, letra) > ancho && trozo.chars().count() > 1 {
                    trozo.pop();
                    v.push(std::mem::take(&mut trozo));
                    trozo.push(ch);
                }
            }
            linea = trozo;
        }
        v.push(linea);
    }
    v
}

/// Un tramo de texto con su letra.
struct Pieza {
    texto: String,
    fuente: Fuente,
    color: Color,
}

impl Pintor<'_> {
    fn x(&self, c: u32) -> f32 {
        self.ox + ((self.rej.x(c) - self.rej.x(self.c0)) * PT) as f32 * self.e
    }

    fn y(&self, f: u32) -> f32 {
        self.oy + ((self.rej.y(f) - self.rej.y(self.f0)) * PT) as f32 * self.e
    }

    /// La caja de un rango, en la página.
    fn caja(&self, r: Rango) -> Rect {
        let (x0, y0) = (self.x(r.col0), self.y(r.fila0));
        Rect::nuevo(x0, y0, self.x(r.col1 + 1) - x0, self.y(r.fila1 + 1) - y0)
    }

    /// La caja de la tira de esta página.
    fn tira(&self) -> Rect {
        self.caja(Rango { fila0: self.f0, col0: self.c0, fila1: self.f1, col1: self.c1 })
    }

    fn visible_col(&self, c: u32) -> bool {
        self.rej.ancho(c) > 0.0
    }

    fn visible_fila(&self, f: u32) -> bool {
        self.rej.alto(f) > 0.0
    }

    /// El relleno de una celda (con el del formato condicional).
    fn relleno_en(&self, f: u32, c: u32) -> Option<Color> {
        if let Some(celda) = self.hoja.celda(f, c) {
            if let Some(ef) = self.libro.efecto_condicional(self.hoja, f, celda) {
                if let Some(r) = ef.dxf.relleno.or(ef.escala) {
                    return Some(color(r));
                }
            }
        }
        let xf = self.libro.estilos.xf(self.hoja.xf_en(f, c));
        match self.libro.estilos.relleno(xf) {
            RellenoHoja::Liso(r) => Some(color(r)),
            RellenoHoja::Nada => None,
        }
    }

    fn rellenos(&self, els: &mut Vec<Elemento>) {
        let mut hechas: Vec<Rango> = Vec::new();
        for f in self.f0..=self.f1 {
            if !self.visible_fila(f) {
                continue;
            }
            // Tramos seguidos del mismo color en la fila.
            let mut tramo: Option<(u32, u32, Color)> = None;
            let cerrar = |t: Option<(u32, u32, Color)>, els: &mut Vec<Elemento>| {
                if let Some((a, b, col)) = t {
                    let r = self.caja(Rango { fila0: f, col0: a, fila1: f, col1: b });
                    els.push(Elemento::Rect { rect: r, relleno: Some(Relleno::Solido(col)), borde: None });
                }
            };
            for c in self.c0..=self.c1 {
                if let Some(m) = self.hoja.combinada_en(f, c) {
                    cerrar(tramo.take(), els);
                    if !hechas.contains(&m) {
                        hechas.push(m);
                        if let Some(col) = self.relleno_en(m.fila0, m.col0) {
                            let r = self.recortar(m);
                            els.push(Elemento::Rect { rect: self.caja(r), relleno: Some(Relleno::Solido(col)), borde: None });
                        }
                    }
                    continue;
                }
                let col = self.relleno_en(f, c);
                match (col, tramo) {
                    (Some(k), Some((a, b, t))) if t == k && b + 1 == c => tramo = Some((a, c, t)),
                    (Some(k), _) => {
                        cerrar(tramo.take(), els);
                        tramo = Some((c, c, k));
                    }
                    (None, _) => cerrar(tramo.take(), els),
                }
            }
            cerrar(tramo, els);
        }
    }

    /// Un rango recortado a la tira de la página.
    fn recortar(&self, m: Rango) -> Rango {
        Rango { fila0: m.fila0.max(self.f0), col0: m.col0.max(self.c0), fila1: m.fila1.min(self.f1), col1: m.col1.min(self.c1) }
    }

    fn cuadricula(&self, els: &mut Vec<Elemento>) {
        let t = self.tira();
        let trazo = Trazo::solido(Color::rgb(0xD0, 0xD0, 0xD0), 0.5 * self.e);
        for f in self.f0..=self.f1 + 1 {
            let y = self.y(f);
            els.push(Elemento::Linea { desde: (t.x, y), hasta: (t.derecha(), y), trazo });
        }
        for c in self.c0..=self.c1 + 1 {
            let x = self.x(c);
            els.push(Elemento::Linea { desde: (x, t.y), hasta: (x, t.abajo()), trazo });
        }
    }

    fn borde_de(&self, f: u32, c: u32) -> pixpin_hojas::Borde {
        let xf = self.libro.estilos.xf(self.hoja.xf_en(f, c));
        let mut b = self.libro.estilos.borde(xf);
        if let Some(celda) = self.hoja.celda(f, c) {
            if let Some(ef) = self.libro.efecto_condicional(self.hoja, f, celda) {
                let d = &ef.dxf;
                b.arriba = d.arriba.unwrap_or(b.arriba);
                b.abajo = d.abajo.unwrap_or(b.abajo);
                b.izquierda = d.izquierda.unwrap_or(b.izquierda);
                b.derecha = d.derecha.unwrap_or(b.derecha);
            }
        }
        b
    }

    fn bordes(&self, els: &mut Vec<Elemento>) {
        let (nf, nc) = ((self.f1 - self.f0 + 1) as usize, (self.c1 - self.c0 + 1) as usize);
        // Los bordes de la tira y de su vuelta (la fila de encima y la columna de la izquierda).
        let mut b = Vec::with_capacity((nf + 2) * (nc + 2));
        for f in self.f0 as i64 - 1..=self.f1 as i64 + 1 {
            for c in self.c0 as i64 - 1..=self.c1 as i64 + 1 {
                b.push(if f < 0 || c < 0 { pixpin_hojas::Borde::default() } else { self.borde_de(f as u32, c as u32) });
            }
        }
        let en = |f: u32, c: u32| &b[(f + 1 - self.f0) as usize * (nc + 2) + (c + 1 - self.c0) as usize];
        let dentro = |f0: u32, c0: u32, f1: u32, c1: u32| -> bool {
            // Las dos celdas en la misma combinación: no hay línea entre ellas.
            self.hoja.combinada_en(f0, c0).is_some_and(|m| m.contiene(f1, c1))
        };
        // Horizontales: la línea de arriba de cada fila `f` (y la de abajo de la última).
        let mut segs: Vec<(bool, f32, f32, f32, Linea)> = Vec::new();
        for f in self.f0..=self.f1 + 1 {
            if f <= self.f1 && !self.visible_fila(f) {
                continue;
            }
            let y = self.y(f);
            for c in self.c0..=self.c1 {
                if !self.visible_col(c) {
                    continue;
                }
                let arriba = if f > 0 { en(f - 1, c).abajo } else { Linea::default() };
                let abajo = if f <= self.f1 + 1 { en(f, c).arriba } else { Linea::default() };
                let l = arriba.max(abajo);
                if l.estilo == EstiloLinea::Ninguno || (f > 0 && dentro(f - 1, c, f, c)) {
                    continue;
                }
                segs.push((true, y, self.x(c), self.x(c + 1), l));
            }
        }
        for c in self.c0..=self.c1 + 1 {
            if c <= self.c1 && !self.visible_col(c) {
                continue;
            }
            let x = self.x(c);
            for f in self.f0..=self.f1 {
                if !self.visible_fila(f) {
                    continue;
                }
                let izq = if c > 0 { en(f, c - 1).derecha } else { Linea::default() };
                let der = en(f, c).izquierda;
                let l = izq.max(der);
                if l.estilo == EstiloLinea::Ninguno || (c > 0 && dentro(f, c - 1, f, c)) {
                    continue;
                }
                segs.push((false, x, self.y(f), self.y(f + 1), l));
            }
        }
        // Se juntan los seguidos iguales.
        let mut juntos: Vec<(bool, f32, f32, f32, Linea)> = Vec::new();
        for s in segs {
            if let Some(u) = juntos.last_mut() {
                if u.0 == s.0 && (u.1 - s.1).abs() < 0.01 && (u.3 - s.2).abs() < 0.01 && u.4 == s.4 {
                    u.3 = s.3;
                    continue;
                }
            }
            juntos.push(s);
        }
        for (h, pos, a, bb, l) in juntos {
            self.linea(els, h, pos, a, bb, l);
        }
        // Diagonales.
        for f in self.f0..=self.f1 {
            for c in self.c0..=self.c1 {
                let bd = en(f, c);
                if bd.diagonal.estilo == EstiloLinea::Ninguno || !(bd.diagonal_sube || bd.diagonal_baja) {
                    continue;
                }
                let r = self.caja(self.hoja.combinada_en(f, c).map(|m| self.recortar(m)).unwrap_or(Rango { fila0: f, col0: c, fila1: f, col1: c }));
                let trazo = trazo_de(bd.diagonal, self.e);
                if bd.diagonal_baja {
                    els.push(Elemento::Linea { desde: (r.x, r.y), hasta: (r.derecha(), r.abajo()), trazo });
                }
                if bd.diagonal_sube {
                    els.push(Elemento::Linea { desde: (r.x, r.abajo()), hasta: (r.derecha(), r.y), trazo });
                }
            }
        }
    }

    fn linea(&self, els: &mut Vec<Elemento>, h: bool, pos: f32, a: f32, b: f32, l: Linea) {
        let trazo = trazo_de(l, self.e);
        let mut una = |d: f32| {
            if h {
                els.push(Elemento::Linea { desde: (a, pos + d), hasta: (b, pos + d), trazo });
            } else {
                els.push(Elemento::Linea { desde: (pos + d, a), hasta: (pos + d, b), trazo });
            }
        };
        if l.estilo == EstiloLinea::Doble {
            let d = 0.75 * self.e;
            una(-d);
            una(d);
        } else {
            una(0.0);
        }
    }

    fn textos(&self, els: &mut Vec<Elemento>) {
        for fila in self.hoja.filas_entre(self.f0, self.f1) {
            if !self.visible_fila(fila.indice) {
                continue;
            }
            for c in self.hoja.celdas_de(fila) {
                if c.col < self.c0 || c.col > self.c1 || c.valor == Valor::Vacio || !self.visible_col(c.col) {
                    continue;
                }
                self.texto(els, fila.indice, c);
            }
        }
        // Las combinaciones que empiezan antes de la tira y llegan a ella: su texto también.
        for m in self.hoja.combinadas_en(self.f0, self.f1, self.c0, self.c1) {
            if m.fila0 >= self.f0 && m.col0 >= self.c0 {
                continue;
            }
            if let Some(c) = self.hoja.celda(m.fila0, m.col0).filter(|c| c.valor != Valor::Vacio) {
                self.texto(els, m.fila0, c);
            }
        }
    }

    /// El texto de una celda.
    fn texto(&self, els: &mut Vec<Elemento>, f: u32, celda: &Celda) {
        let libro = self.libro;
        let Some(cont) = libro.contenido(self.hoja, celda) else { return };
        if cont.mostrado.texto.is_empty() {
            return;
        }
        let xf: &Xf = libro.xf(celda);
        let mut fuente = libro.fuente_de(xf).clone();
        let mut col = color(libro.color_texto(xf, &cont.mostrado));
        if let Some(ef) = libro.efecto_condicional(self.hoja, f, celda) {
            if ef.ocultar_valor {
                return;
            }
            if let Some(c) = ef.dxf.color_fuente {
                col = color(c);
            }
            fuente.negrita = ef.dxf.negrita.unwrap_or(fuente.negrita);
            fuente.cursiva = ef.dxf.cursiva.unwrap_or(fuente.cursiva);
        }
        let comb = self.hoja.combinada_en(f, celda.col).filter(|m| m.fila0 == f && m.col0 == celda.col);
        if self.hoja.combinada_en(f, celda.col).is_some() && comb.is_none() {
            return;
        }
        let rango = comb.unwrap_or(Rango { fila0: f, col0: celda.col, fila1: f, col1: celda.col });
        let caja = self.caja(rango);
        let al = xf.alineacion;
        let e = self.e;
        let pad = 1.5 * e;
        let piezas: Vec<Pieza> = match &cont.tramos {
            Some(ts) => ts
                .iter()
                .map(|t| Pieza { texto: t.texto.clone(), color: t.fuente.color.map(color).unwrap_or(col), fuente: t.fuente.clone() })
                .collect(),
            None => vec![Pieza { texto: cont.mostrado.texto.clone(), fuente: fuente.clone(), color: col }],
        };
        let enlace = self.hoja.hipervinculo_en(f, celda.col).filter(|h| h.externo).map(|h| Arc::<str>::from(h.destino.as_str()));
        let letra = letra_de(&fuente, e);
        let met = self.lib.metricas(&letra);
        let ajustar = al.ajustar || matches!(al.horizontal, Horizontal::Justificar | Horizontal::Distribuido) || matches!(al.vertical, Vertical::Justificar | Vertical::Distribuido);
        let sangria = al.sangria as f32 * 7.5 * e;

        // Texto girado o apilado: centrado en la celda, sin recortar.
        if al.giro != 0 {
            self.texto_girado(els, &piezas, &fuente, caja, al.giro, e);
            return;
        }

        if ajustar && !cont.mostrado.texto.is_empty() {
            let ancho = (caja.ancho - 2.0 * pad - sangria).max(1.0);
            let texto: String = piezas.iter().map(|p| p.texto.as_str()).collect();
            let lineas = partir_lineas(&texto, &letra, ancho, self.lib);
            let lh = pixpin_hojas::rejilla::alto_por_fuente(&fuente) * e;
            let total = lineas.len() as f32 * lh;
            let arriba = match al.vertical {
                Vertical::Arriba | Vertical::Justificar | Vertical::Distribuido => caja.y,
                Vertical::Centro => caja.y + (caja.alto - total) / 2.0,
                Vertical::Abajo => caja.abajo() - total,
            };
            let mut dentro = Vec::new();
            let n = lineas.len();
            for (i, l) in lineas.into_iter().enumerate() {
                let w = self.lib.ancho(&l, &letra);
                let base = arriba + i as f32 * lh + (lh - met.ascenso - met.descenso) / 2.0 + met.ascenso;
                let justificar = matches!(al.horizontal, Horizontal::Justificar | Horizontal::Distribuido) && i + 1 < n;
                let espacios = l.matches(' ').count();
                let (x, extra, ancho_t) = if justificar && espacios > 0 {
                    (caja.x + pad + sangria, (ancho - w) / espacios as f32, ancho)
                } else {
                    let x = match cont.horizontal {
                        Horizontal::Centro | Horizontal::CentroSeleccion => caja.x + (caja.ancho - w) / 2.0,
                        Horizontal::Derecha => caja.derecha() - pad - sangria - w,
                        _ => caja.x + pad + sangria,
                    };
                    (x, 0.0, w)
                };
                let mut t = texto_elemento(x, base, letra.clone(), piezas[0].color, l, ancho_t, &fuente, enlace.clone());
                t.extra_espacio = extra;
                dentro.push(Elemento::Texto(t));
            }
            let recorte = interseccion(caja, self.tira());
            els.push(Elemento::Grupo { transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], recorte: Some(recorte), elementos: dentro });
            return;
        }

        // Una línea.
        let mut piezas = piezas;
        let medir = |ps: &[Pieza]| -> f32 { ps.iter().map(|p| self.lib.ancho(&p.texto, &letra_de(&p.fuente, e))).sum() };
        let mut w = medir(&piezas);
        let disponible = caja.ancho - 2.0 * pad - sangria;
        let mut relleno = cont.mostrado.relleno.filter(|_| piezas.len() == 1);
        if cont.clase == Clase::Numero && w > disponible + 0.5 {
            // Un número que no cabe: con menos decimales si es General; si no, almohadillas.
            let mut hecho = false;
            if let Valor::Numero(v) = celda.valor {
                if xf.formato.es_general && v.abs() < 1e11 {
                    for d in (0..10).rev() {
                        let s = pixpin_hojas::formato::general_en(v, &libro.regional, d + 2);
                        let ws = self.lib.ancho(&s, &letra);
                        if ws <= disponible {
                            piezas = vec![Pieza { texto: s, fuente: fuente.clone(), color: col }];
                            w = ws;
                            hecho = true;
                            break;
                        }
                    }
                }
            }
            if !hecho {
                let ancho_almohadilla = self.lib.ancho("#", &letra).max(0.1);
                let n = ((disponible / ancho_almohadilla).floor() as usize).max(1);
                piezas = vec![Pieza { texto: "#".repeat(n), fuente: fuente.clone(), color: col }];
                w = n as f32 * ancho_almohadilla;
                relleno = None;
            }
        }
        let base = match al.vertical {
            Vertical::Arriba => caja.y + 0.75 * e + met.ascenso,
            Vertical::Centro => caja.y + caja.alto / 2.0 + (met.ascenso - met.descenso) / 2.0,
            _ => caja.abajo() - 0.75 * e - met.descenso,
        };
        // Lo que puede ocupar: la celda o, si es texto sin combinar, las vacías vecinas.
        let mut zona = caja;
        let desborda = cont.clase == Clase::Texto && comb.is_none() && w > disponible && relleno.is_none();
        if desborda {
            let (izq, der) = match cont.horizontal {
                Horizontal::Izquierda | Horizontal::General | Horizontal::Rellenar => (false, true),
                Horizontal::Derecha => (true, false),
                _ => (true, true),
            };
            let falta = w - disponible;
            let necesita_der = if izq && der { falta / 2.0 } else { falta };
            let necesita_izq = necesita_der;
            if der {
                let mut c = celda.col + 1;
                while zona.derecha() - caja.derecha() < necesita_der && c <= self.c1 && Rejilla::libre(self.hoja, f, c) {
                    zona.ancho = self.x(c + 1) - zona.x;
                    c += 1;
                }
            }
            if izq {
                let mut c = celda.col;
                while caja.x - zona.x < necesita_izq && c > self.c0 && Rejilla::libre(self.hoja, f, c - 1) {
                    c -= 1;
                    let x0 = self.x(c);
                    zona.ancho += zona.x - x0;
                    zona.x = x0;
                }
            }
        }
        let mut x = match cont.horizontal {
            Horizontal::Centro | Horizontal::CentroSeleccion | Horizontal::Distribuido => caja.x + (caja.ancho - w) / 2.0,
            Horizontal::Derecha => caja.derecha() - pad - sangria - w,
            _ => caja.x + pad + sangria,
        };
        let mut dentro = Vec::new();
        if let Some(pos) = relleno.filter(|&p| p <= piezas[0].texto.len() && piezas[0].texto.is_char_boundary(p)) {
            // Formato contable: lo de antes del `*` a la izquierda y lo de después a la derecha.
            let (a, b) = piezas[0].texto.split_at(pos);
            let (a, b) = (a.to_string(), b.to_string());
            let wa = self.lib.ancho(&a, &letra);
            let wb = self.lib.ancho(&b, &letra);
            if !a.trim().is_empty() {
                dentro.push(Elemento::Texto(texto_elemento(caja.x + pad, base, letra.clone(), col, a, wa, &fuente, enlace.clone())));
            }
            if !b.trim().is_empty() {
                dentro.push(Elemento::Texto(texto_elemento(caja.derecha() - pad - wb, base, letra.clone(), col, b, wb, &fuente, enlace.clone())));
            }
            w = wa + wb;
        } else {
            if matches!(cont.horizontal, Horizontal::Rellenar) && w > 0.0 && w < disponible {
                let veces = (disponible / w).floor().max(1.0) as usize;
                for p in &mut piezas {
                    p.texto = p.texto.repeat(veces);
                }
                w *= veces as f32;
            }
            for p in &piezas {
                let l = letra_de(&p.fuente, e);
                let wp = self.lib.ancho(&p.texto, &l);
                if !p.texto.is_empty() {
                    dentro.push(Elemento::Texto(texto_elemento(x, base, l, p.color, p.texto.clone(), wp, &p.fuente, enlace.clone())));
                }
                x += wp;
            }
        }
        if dentro.is_empty() {
            return;
        }
        let tira = self.tira();
        let alto_texto = met.ascenso + met.descenso;
        let cabe = w <= zona.ancho - pad + 0.01 && alto_texto <= caja.alto + 0.5 && zona.x >= tira.x - 0.01 && zona.derecha() <= tira.derecha() + 0.01;
        if cabe {
            els.extend(dentro);
        } else {
            els.push(Elemento::Grupo { transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], recorte: Some(interseccion(zona, tira)), elementos: dentro });
        }
    }

    fn texto_girado(&self, els: &mut Vec<Elemento>, piezas: &[Pieza], fuente: &Fuente, caja: Rect, giro: u16, e: f32) {
        let letra = letra_de(fuente, e);
        let met = self.lib.metricas(&letra);
        let texto: String = piezas.iter().map(|p| p.texto.as_str()).collect();
        let col = piezas.first().map(|p| p.color).unwrap_or(Color::NEGRO);
        let (cx, cy) = (caja.x + caja.ancho / 2.0, caja.y + caja.alto / 2.0);
        if giro == 255 {
            // Apilado: una letra debajo de otra.
            let lh = met.ascenso + met.descenso;
            let n = texto.chars().count() as f32;
            let mut y = cy - n * lh / 2.0 + met.ascenso;
            for ch in texto.chars() {
                let s = ch.to_string();
                let w = self.lib.ancho(&s, &letra);
                els.push(Elemento::Texto(texto_elemento(cx - w / 2.0, y, letra.clone(), col, s, w, fuente, None)));
                y += lh;
            }
            return;
        }
        let grados = if giro <= 90 { giro as f32 } else { -((giro - 90) as f32) };
        let w = self.lib.ancho(&texto, &letra);
        // Contrarreloj en la pantalla (y hacia abajo): ángulo negativo.
        let (s, c) = (-grados).to_radians().sin_cos();
        let t = texto_elemento(-w / 2.0, (met.ascenso - met.descenso) / 2.0, letra, col, texto, w, fuente, None);
        els.push(Elemento::Grupo { transformada: [c, s, -s, c, cx, cy], recorte: None, elementos: vec![Elemento::Texto(t)] });
    }

    fn dibujos(&self, els: &mut Vec<Elemento>, recursos: &Arc<Recursos>) {
        let tira = self.tira();
        for d in &self.hoja.cola.dibujos {
            let k = self.rej.caja_dibujo(d);
            // En la página: relativo a la esquina de la tira.
            let x = self.ox + ((k[0] - self.rej.x(self.c0)) * PT) as f32 * self.e;
            let y = self.oy + ((k[1] - self.rej.y(self.f0)) * PT) as f32 * self.e;
            let r = Rect::nuevo(x, y, (k[2] * PT) as f32 * self.e, (k[3] * PT) as f32 * self.e);
            if r.ancho <= 0.0 || r.alto <= 0.0 || r.x >= tira.derecha() || r.derecha() <= tira.x || r.y >= tira.abajo() || r.abajo() <= tira.y {
                continue;
            }
            let el = match &d.contenido {
                pixpin_hojas::ContenidoDibujo::Imagen { ruta, recorte } => {
                    let id: Arc<str> = Arc::from(ruta.as_str());
                    if !recursos.tiene(&id) {
                        let Some(b) = self.libro.parte(ruta) else { continue };
                        recursos.poner(id.clone(), Arc::from(b));
                    }
                    let recorte = recorte.iter().any(|v| v.abs() > 1e-4).then_some(*recorte);
                    Elemento::Imagen { id, rect: r, recorte, opacidad: 1.0 }
                }
                pixpin_hojas::ContenidoDibujo::Forma { texto, relleno, linea, alinear, vertical } => {
                    let mut v = vec![Elemento::Rect {
                        rect: r,
                        relleno: relleno.map(|c| Relleno::Solido(color(c))),
                        borde: linea.map(|c| Trazo::solido(color(c), 0.75 * self.e)),
                    }];
                    if !texto.trim().is_empty() {
                        let f = &self.libro.estilos.fuente_normal;
                        let letra = letra_de(f, self.e);
                        let met = self.lib.metricas(&letra);
                        let lineas = partir_lineas(texto, &letra, (r.ancho - 7.2 * self.e).max(1.0), self.lib);
                        let lh = met.ascenso + met.descenso + met.hueco;
                        let total = lh * lineas.len() as f32;
                        let arriba = match vertical {
                            0 => r.y + 3.6 * self.e,
                            1 => r.y + (r.alto - total) / 2.0,
                            _ => r.abajo() - 3.6 * self.e - total,
                        };
                        for (i, l) in lineas.into_iter().enumerate() {
                            let w = self.lib.ancho(&l, &letra);
                            let x = match alinear {
                                1 => r.x + (r.ancho - w) / 2.0,
                                2 => r.derecha() - 3.6 * self.e - w,
                                _ => r.x + 3.6 * self.e,
                            };
                            v.push(Elemento::Texto(texto_elemento(x, arriba + i as f32 * lh + met.ascenso, letra.clone(), Color::NEGRO, l, w, f, None)));
                        }
                    }
                    Elemento::Grupo { transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], recorte: Some(r), elementos: v }
                }
                // TODO: pintar los gráficos con sus datos guardados.
                pixpin_hojas::ContenidoDibujo::Grafico { .. } => continue,
            };
            let dentro = r.x >= tira.x - 0.5 && r.y >= tira.y - 0.5 && r.derecha() <= tira.derecha() + 0.5 && r.abajo() <= tira.abajo() + 0.5;
            if dentro {
                els.push(el);
            } else {
                els.push(Elemento::Grupo { transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], recorte: Some(tira), elementos: vec![el] });
            }
        }
    }
}

fn interseccion(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.derecha().min(b.derecha());
    let y1 = a.abajo().min(b.abajo());
    Rect::nuevo(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

#[allow(clippy::too_many_arguments)]
fn texto_elemento(x: f32, y: f32, letra: Letra, color: Color, texto: String, ancho: f32, f: &Fuente, enlace: Option<Arc<str>>) -> Texto {
    Texto {
        x,
        y,
        letra,
        color,
        texto,
        subrayado: match f.subrayado {
            pixpin_hojas::Subrayado::Ninguno => None,
            pixpin_hojas::Subrayado::Simple => Some(Subrayado::Simple),
            pixpin_hojas::Subrayado::Doble => Some(Subrayado::Doble),
        },
        tachado: f.tachado,
        espaciado: 0.0,
        extra_espacio: 0.0,
        ancho,
        campo: None,
        enlace,
    }
}

fn trazo_de(l: Linea, e: f32) -> Trazo {
    let grosor = match l.estilo {
        EstiloLinea::Pelo => 0.4,
        EstiloLinea::Medio | EstiloLinea::MedioDiscontinuo | EstiloLinea::MedioRayaPunto | EstiloLinea::MedioRayaPuntoPunto | EstiloLinea::RayaPuntoInclinada => 1.5,
        EstiloLinea::Grueso => 2.25,
        EstiloLinea::Doble => 0.5,
        _ => 0.75,
    } * e.max(0.5);
    let discontinuo = match l.estilo {
        EstiloLinea::Punteado | EstiloLinea::Pelo => Discontinuo::Puntos,
        EstiloLinea::Discontinuo | EstiloLinea::MedioDiscontinuo => Discontinuo::Rayas,
        EstiloLinea::RayaPunto | EstiloLinea::RayaPuntoPunto | EstiloLinea::MedioRayaPunto | EstiloLinea::MedioRayaPuntoPunto | EstiloLinea::RayaPuntoInclinada => {
            Discontinuo::RayaPunto
        }
        _ => Discontinuo::Solida,
    };
    let discontinuo = if l.estilo == EstiloLinea::Pelo { Discontinuo::Solida } else { discontinuo };
    Trazo { color: color(l.color), grosor, discontinuo }
}

// ───────────────────────────── CSV ─────────────────────────────

/// Lo que se ve en una celda, como texto plano (sin el relleno contable).
fn mostrado(libro: &Libro, hoja: &Hoja, c: &Celda) -> String {
    match libro.contenido(hoja, c) {
        Some(m) if m.clase == Clase::Numero => m.mostrado.texto.trim().to_string(),
        Some(m) => m.mostrado.texto,
        None => String::new(),
    }
}

/// Una hoja (la activa si `hoja` es `None`) como CSV: los valores tal como se ven, separados
/// por comas, RFC 4180 (comillas cuando hace falta, CRLF), UTF-8 con BOM.
/// Lo más que se recorre celda a celda (filas × columnas) al pasar una hoja a CSV o HTML.
const MAX_CELDAS_RECORRIDAS: u64 = 20_000_000;
/// Lo más que se imprime de una hoja.
const MAX_PAGINAS: usize = 10_000;

pub fn a_csv(bytes: &[u8], hoja: Option<usize>) -> Result<Vec<u8>, Error> {
    let libro = abrir(bytes)?;
    let i = hoja.unwrap_or(libro.hoja_activa);
    if i >= libro.hojas.len() {
        return Err(Error::Lectura(format!("el libro no tiene la hoja {}", i + 1)));
    }
    let h = hoja_entera(&libro, i);
    // De A1 a la última celda con valor.
    let (mut ultima_f, mut ultima_c) = (None::<u32>, 0u32);
    for f in &h.filas {
        for c in h.celdas_de(f) {
            if c.valor != Valor::Vacio {
                ultima_f = Some(ultima_f.map_or(f.indice, |u: u32| u.max(f.indice)));
                ultima_c = ultima_c.max(c.col);
            }
        }
    }
    let mut s = String::from("\u{feff}");
    let Some(ultima_f) = ultima_f else { return Ok(s.into_bytes()) };
    if (ultima_f as u64 + 1) * (ultima_c as u64 + 1) > MAX_CELDAS_RECORRIDAS {
        return Err(Error::Lectura(format!("la hoja ocupa {} × {} celdas: demasiado dispersa para CSV", ultima_f + 1, ultima_c + 1)));
    }
    let mut k = 0;
    for f in 0..=ultima_f {
        let mut valores = vec![String::new(); ultima_c as usize + 1];
        while k < h.filas.len() && h.filas[k].indice < f {
            k += 1;
        }
        if let Some(fila) = h.filas.get(k).filter(|x| x.indice == f) {
            for c in h.celdas_de(fila) {
                if c.col <= ultima_c && c.valor != Valor::Vacio {
                    valores[c.col as usize] = mostrado(&libro, &h, c);
                }
            }
        }
        for (j, v) in valores.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            if v.contains([',', '"', '\n', '\r']) {
                s.push('"');
                s.push_str(&v.replace('"', "\"\""));
                s.push('"');
            } else {
                s.push_str(v);
            }
        }
        s.push_str("\r\n");
    }
    Ok(s.into_bytes())
}

// ───────────────────────────── HTML ─────────────────────────────

fn esc_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

fn css_color(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn css_borde(l: Linea) -> String {
    let (w, estilo) = match l.estilo {
        EstiloLinea::Ninguno => return String::new(),
        EstiloLinea::Pelo | EstiloLinea::Fino => ("1px", "solid"),
        EstiloLinea::Punteado => ("1px", "dotted"),
        EstiloLinea::Discontinuo | EstiloLinea::RayaPunto | EstiloLinea::RayaPuntoPunto => ("1px", "dashed"),
        EstiloLinea::Medio => ("2px", "solid"),
        EstiloLinea::MedioDiscontinuo | EstiloLinea::MedioRayaPunto | EstiloLinea::MedioRayaPuntoPunto | EstiloLinea::RayaPuntoInclinada => ("2px", "dashed"),
        EstiloLinea::Grueso => ("3px", "solid"),
        EstiloLinea::Doble => ("3px", "double"),
    };
    format!("{w} {estilo} {}", css_color(l.color))
}

/// Una página HTML sola (sin recursos de fuera) con una pestaña por hoja visible.
pub fn a_html(bytes: &[u8], titulo: &str) -> Result<String, Error> {
    let libro = abrir(bytes)?;
    let mut clases: HashMap<String, usize> = HashMap::new();
    let mut paneles = String::new();
    let mut pestanas = String::new();
    let mut css_paneles = String::new();
    let visibles = hojas_visibles(&libro);
    let activa = visibles.iter().position(|&i| i == libro.hoja_activa).unwrap_or(0);
    for (n, &i) in visibles.iter().enumerate() {
        let hoja = hoja_entera(&libro, i);
        let rej = Rejilla::nueva(&hoja, &libro.estilos.fuente_normal);
        let _ = write!(
            pestanas,
            r#"<input type="radio" name="hoja" id="h{n}"{}><label for="h{n}">{}</label>"#,
            if n == activa { " checked" } else { "" },
            esc_html(&libro.hojas[i].nombre)
        );
        let _ = write!(css_paneles, "#h{n}:checked~.paneles>#p{n}{{display:block}}");
        let _ = write!(paneles, r#"<section class="panel" id="p{n}">"#);
        tabla_html(&libro, &hoja, &rej, &mut clases, &mut paneles);
        paneles.push_str("</section>");
    }
    let f = &libro.estilos.fuente_normal;
    let mut css = format!(
        r#":root{{color-scheme:light dark;--fondo:#f3f3f3;--tinta:#1f1f1f;--borde:#c8c8c8;--cab:#e6e6e6;--cab-tinta:#444;--activa:#fff;--acento:#217346}}
@media (prefers-color-scheme:dark){{:root{{--fondo:#1e1e1e;--tinta:#e8e8e8;--borde:#555;--cab:#2d2d2d;--cab-tinta:#bbb;--activa:#3a3a3a;--acento:#5cb85c}}}}
*{{box-sizing:border-box}}body{{margin:0;font-family:system-ui,-apple-system,"Segoe UI",sans-serif;background:var(--fondo);color:var(--tinta)}}
header{{padding:12px 16px 4px}}h1{{font-size:18px;margin:0;font-weight:600}}
.libro{{display:flex;flex-wrap:wrap;padding:0 16px 16px}}.libro>input{{position:absolute;opacity:0;pointer-events:none}}
.libro>label{{order:1;padding:6px 14px;margin:0 2px 0 0;border:1px solid var(--borde);border-bottom:none;border-radius:6px 6px 0 0;background:var(--cab);cursor:pointer;font-size:13px;white-space:nowrap}}
.libro>input:checked+label{{background:var(--activa);color:var(--acento);font-weight:600;box-shadow:inset 0 -2px 0 var(--acento)}}
.libro>input:focus-visible+label{{outline:2px solid var(--acento)}}
.paneles{{order:2;flex-basis:100%;border:1px solid var(--borde);background:var(--activa);overflow:auto;max-height:calc(100vh - 90px)}}
.panel{{display:none}}
table.hoja{{border-collapse:collapse;table-layout:fixed;background:#fff;color:#000;font-family:"{}",Carlito,Calibri,sans-serif;font-size:{}pt}}
table.hoja td{{padding:0 3px;overflow:hidden;white-space:nowrap;vertical-align:bottom;border:1px solid transparent}}
table.hoja td.v{{overflow:visible}}
table.hoja th{{position:sticky;background:var(--cab);color:var(--cab-tinta);font-weight:normal;font-size:11px;border:1px solid var(--borde);padding:0 4px;z-index:1}}
table.hoja thead th{{top:0;text-align:center}}table.hoja tbody th{{left:0;text-align:center}}table.hoja thead th:first-child{{left:0;z-index:2}}
{css_paneles}
"#,
        esc_html(&f.nombre),
        f.tam
    );
    let mut lista: Vec<(&String, &usize)> = clases.iter().collect();
    lista.sort_by_key(|x| *x.1);
    for (decl, k) in lista {
        let _ = writeln!(css, "table.hoja td.e{k}{{{decl}}}");
    }
    Ok(format!(
        r#"<!DOCTYPE html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{t}</title><style>{css}</style></head><body><header><h1>{t}</h1></header><main class="libro">{pestanas}<div class="paneles">{paneles}</div></main></body></html>"#,
        t = esc_html(titulo)
    ))
}

fn tabla_html(libro: &Libro, hoja: &Hoja, rej: &Rejilla, clases: &mut HashMap<String, usize>, s: &mut String) {
    // De A1 hasta la última celda con algo.
    let (mut uf, mut uc) = (0u32, 0u32);
    let mut algo = false;
    for f in &hoja.filas {
        for c in hoja.celdas_de(f) {
            if c.valor != Valor::Vacio || se_ve(libro, c.xf) {
                uf = uf.max(f.indice);
                uc = uc.max(c.col);
                algo = true;
            }
        }
    }
    for m in &hoja.cola.combinadas {
        if m.fila0 <= uf && m.col0 <= uc {
            uf = uf.max(m.fila1);
            uc = uc.max(m.col1);
        }
    }
    if !algo {
        s.push_str(r#"<p style="padding:16px">(hoja vacía)</p>"#);
        return;
    }
    // Una hoja con algo en una esquina lejana (XFD1048576) no se pinta celda a celda.
    if (uf as u64 + 1) * (uc as u64 + 1) > MAX_CELDAS_RECORRIDAS {
        let _ = write!(s, r#"<p style="padding:16px">La hoja ocupa {} × {} celdas: demasiado dispersa para mostrarla como tabla.</p>"#, uf + 1, uc + 1);
        return;
    }
    let total: f64 = (0..=uc).map(|c| rej.ancho(c)).sum::<f64>() + 40.0;
    let _ = write!(s, r#"<table class="hoja" style="width:{}px"><colgroup><col style="width:40px">"#, total.round());
    for c in 0..=uc {
        let _ = write!(s, r#"<col style="width:{}px">"#, rej.ancho(c).round());
    }
    s.push_str("</colgroup><thead><tr><th></th>");
    for c in 0..=uc {
        if rej.ancho(c) > 0.0 {
            let _ = write!(s, "<th>{}</th>", pixpin_hojas::nombre_columna(c));
        } else {
            s.push_str(r#"<th style="display:none"></th>"#);
        }
    }
    s.push_str("</tr></thead><tbody>");
    for f in 0..=uf {
        let alto = rej.alto(f);
        if alto <= 0.0 {
            continue;
        }
        let _ = write!(s, r#"<tr style="height:{}px"><th>{}</th>"#, alto.round(), f + 1);
        for c in 0..=uc {
            let m = hoja.combinada_en(f, c);
            if m.is_some_and(|m| (m.fila0, m.col0) != (f, c)) {
                continue;
            }
            if rej.ancho(c) <= 0.0 && m.is_none() {
                s.push_str(r#"<td style="display:none"></td>"#);
                continue;
            }
            let xf_i = hoja.xf_en(f, c);
            let xf = libro.estilos.xf(xf_i);
            let celda = hoja.celda(f, c);
            let cont = celda.and_then(|x| libro.contenido(hoja, x));
            let mut d = String::new();
            let fuente = libro.estilos.fuente(xf);
            let normal = &libro.estilos.fuente_normal;
            if fuente.nombre != normal.nombre {
                let _ = write!(d, "font-family:'{}',sans-serif;", fuente.nombre.replace(['\'', '<', '>', '{', '}', ';'], ""));
            }
            if (fuente.tam - normal.tam).abs() > 0.01 {
                let _ = write!(d, "font-size:{}pt;", fuente.tam);
            }
            if fuente.negrita {
                d.push_str("font-weight:bold;");
            }
            if fuente.cursiva {
                d.push_str("font-style:italic;");
            }
            match (fuente.subrayado != pixpin_hojas::Subrayado::Ninguno, fuente.tachado) {
                (true, true) => d.push_str("text-decoration:underline line-through;"),
                (true, false) => d.push_str("text-decoration:underline;"),
                (false, true) => d.push_str("text-decoration:line-through;"),
                _ => {}
            }
            let mut tinta = fuente.color;
            let mut fondo = match libro.estilos.relleno(xf) {
                RellenoHoja::Liso(r) => Some(r),
                RellenoHoja::Nada => None,
            };
            let mut ocultar = false;
            if let Some(cel) = celda {
                if let Some(ef) = libro.efecto_condicional(hoja, f, cel) {
                    fondo = ef.dxf.relleno.or(ef.escala).or(fondo);
                    tinta = ef.dxf.color_fuente.or(tinta);
                    if ef.dxf.negrita == Some(true) {
                        d.push_str("font-weight:bold;");
                    }
                    ocultar = ef.ocultar_valor;
                }
            }
            if let Some(m) = cont.as_ref().and_then(|c| c.mostrado.color) {
                tinta = Some(Rgb { r: m[0], g: m[1], b: m[2] });
            }
            if let Some(t) = tinta.filter(|t| *t != Rgb::NEGRO) {
                let _ = write!(d, "color:{};", css_color(t));
            }
            if let Some(b) = fondo {
                let _ = write!(d, "background:{};", css_color(b));
            }
            let b = libro.estilos.borde(xf);
            for (lado, l) in [("top", b.arriba), ("right", b.derecha), ("bottom", b.abajo), ("left", b.izquierda)] {
                let v = css_borde(l);
                if !v.is_empty() {
                    let _ = write!(d, "border-{lado}:{v};");
                }
            }
            let h = cont.as_ref().map(|c| c.horizontal).unwrap_or(xf.alineacion.horizontal);
            match h {
                Horizontal::Centro | Horizontal::CentroSeleccion | Horizontal::Distribuido => d.push_str("text-align:center;"),
                Horizontal::Derecha => d.push_str("text-align:right;"),
                Horizontal::Justificar => d.push_str("text-align:justify;"),
                _ => {}
            }
            match xf.alineacion.vertical {
                Vertical::Arriba => d.push_str("vertical-align:top;"),
                Vertical::Centro | Vertical::Justificar | Vertical::Distribuido => d.push_str("vertical-align:middle;"),
                Vertical::Abajo => {}
            }
            if xf.alineacion.ajustar {
                d.push_str("white-space:pre-wrap;word-wrap:break-word;");
            }
            if xf.alineacion.sangria > 0 {
                let _ = write!(d, "padding-left:{}px;", 3 + xf.alineacion.sangria as u32 * 9);
            }
            let mut atributos = String::new();
            if let Some(m) = m {
                if m.col1 > m.col0 {
                    let _ = write!(atributos, r#" colspan="{}""#, m.col1 - m.col0 + 1);
                }
                if m.fila1 > m.fila0 {
                    let _ = write!(atributos, r#" rowspan="{}""#, m.fila1 - m.fila0 + 1);
                }
            }
            let mut clase = Vec::new();
            if !d.is_empty() {
                let n = clases.len();
                let k = *clases.entry(d).or_insert(n);
                clase.push(format!("e{k}"));
            }
            // El texto que no cabe se ve sobre la vecina vacía (como en Excel).
            let texto = if ocultar { None } else { cont.as_ref().map(|c| c.mostrado.texto.as_str()).filter(|t| !t.is_empty()) };
            if texto.is_some() && m.is_none() && !xf.alineacion.ajustar && cont.as_ref().is_some_and(|c| c.clase == Clase::Texto && matches!(c.horizontal, Horizontal::Izquierda | Horizontal::General)) && Rejilla::libre(hoja, f, c + 1) {
                clase.push("v".into());
            }
            if !clase.is_empty() {
                let _ = write!(atributos, r#" class="{}""#, clase.join(" "));
            }
            match (texto, hoja.hipervinculo_en(f, c).filter(|h| h.externo && (h.destino.starts_with("http") || h.destino.starts_with("mailto:")))) {
                (Some(t), Some(h)) => {
                    let _ = write!(s, r#"<td{atributos}><a href="{}">{}</a></td>"#, esc_html(&h.destino), esc_html(t));
                }
                (Some(t), None) => {
                    let _ = write!(s, "<td{atributos}>{}</td>", esc_html(t));
                }
                (None, _) => {
                    let _ = write!(s, "<td{atributos}></td>");
                }
            }
        }
        s.push_str("</tr>");
    }
    s.push_str("</tbody></table>");
}

// ───────────────────────────── a .xlsx ─────────────────────────────

/// El código canónico de un formato integrado (el que [`ucx_ooxml::libro_a_xlsx`] reconoce).
fn codigo_integrado(id: u32) -> Option<String> {
    let c = match id {
        0 => return None,
        14 | 27..=36 | 50..=58 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        _ => return pixpin_hojas::formato::integrado(id).filter(|c| !c.contains(['\u{1}', '\u{2}', '\u{3}']) && *c != "General").map(str::to_string),
    };
    Some(c.to_string())
}

/// El código de formato de número de cada `xf` (leído del `styles.xml` del libro o del que
/// arma el lector de `.xls`).
fn codigos_de_formato(bytes: &[u8]) -> Vec<Option<String>> {
    let estilos = if pixpin_hojas::cfb::es_cfb(bytes) {
        pixpin_hojas::xls::XlsAbierto::abrir(bytes).ok().map(|x| x.estilos_xml)
    } else {
        pixpin_hojas::paquete::Paquete::nuevo(Arc::from(bytes)).ok().and_then(|p| {
            let libro = p.relaciones("").into_iter().find(|r| r.tipo == "officeDocument").map(|r| r.destino).unwrap_or_else(|| "xl/workbook.xml".into());
            let ruta = p.relaciones(&libro).into_iter().find(|r| r.tipo == "styles").map(|r| r.destino).unwrap_or_else(|| "xl/styles.xml".into());
            p.leer(&ruta)
        })
    };
    let Some(estilos) = estilos else { return Vec::new() };
    let raiz = pixpin_hojas::xml::arbol(&estilos);
    let Some(hoja) = raiz.hijo("styleSheet") else { return Vec::new() };
    let mut propios: HashMap<u32, String> = HashMap::new();
    if let Some(nf) = hoja.hijo("numFmts") {
        for n in nf.hijos_de("numFmt") {
            if let (Some(id), Some(c)) = (n.attr("numFmtId").and_then(|v| v.parse().ok()), n.attr("formatCode")) {
                propios.insert(id, c.to_string());
            }
        }
    }
    let Some(cx) = hoja.hijo("cellXfs") else { return Vec::new() };
    cx.hijos_de("xf")
        .map(|x| {
            let id: u32 = x.attr("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
            propios.get(&id).cloned().filter(|c| c != "General").or_else(|| codigo_integrado(id))
        })
        .collect()
}

/// Las fórmulas de una hoja de un `.xlsx` (las compartidas solo en su celda maestra).
fn formulas_de(xml: &[u8]) -> HashMap<(u32, u32), String> {
    let mut m = HashMap::new();
    if !xml.windows(3).any(|w| w == b"<f>" || w == b"<f ") {
        return m;
    }
    let raiz = pixpin_hojas::xml::arbol(xml);
    let Some(datos) = raiz.buscar("sheetData") else { return m };
    for fila in datos.hijos_de("row") {
        for c in fila.hijos_de("c") {
            let Some(f) = c.hijo("f") else { continue };
            let texto = f.texto.trim();
            if texto.is_empty() {
                continue;
            }
            let Some((fi, co)) = c.attr("r").and_then(|r| pixpin_hojas::hoja::referencia(r.as_bytes())) else { continue };
            m.insert((fi, co), texto.to_string());
        }
    }
    m
}

fn linea_xlsx(l: Linea) -> Option<LineaXlsx> {
    let estilo = match l.estilo {
        EstiloLinea::Ninguno => return None,
        EstiloLinea::Pelo => EstiloBorde::Pelo,
        EstiloLinea::Punteado => EstiloBorde::Punteado,
        EstiloLinea::RayaPuntoPunto => EstiloBorde::RayaPuntoPunto,
        EstiloLinea::RayaPunto => EstiloBorde::RayaPunto,
        EstiloLinea::Discontinuo => EstiloBorde::Discontinuo,
        EstiloLinea::Fino => EstiloBorde::Fino,
        EstiloLinea::MedioRayaPuntoPunto => EstiloBorde::MedioRayaPuntoPunto,
        EstiloLinea::RayaPuntoInclinada => EstiloBorde::RayaPuntoInclinada,
        EstiloLinea::MedioRayaPunto => EstiloBorde::MedioRayaPunto,
        EstiloLinea::MedioDiscontinuo => EstiloBorde::MedioDiscontinuo,
        EstiloLinea::Medio => EstiloBorde::Medio,
        EstiloLinea::Doble => EstiloBorde::Doble,
        EstiloLinea::Grueso => EstiloBorde::Grueso,
    };
    Some(LineaXlsx { estilo, color: color(l.color) })
}

fn estilo_xlsx(libro: &Libro, xf_i: u32, codigos: &[Option<String>]) -> EstiloXlsx {
    let xf = libro.estilos.xf(xf_i);
    let f = libro.estilos.fuente(xf);
    let b = libro.estilos.borde(xf);
    let al = xf.alineacion;
    EstiloXlsx {
        negrita: f.negrita,
        cursiva: f.cursiva,
        subrayado: f.subrayado != pixpin_hojas::Subrayado::Ninguno,
        tachado: f.tachado,
        tam: Some(f.tam),
        color: f.color.map(color),
        fondo: match libro.estilos.relleno(xf) {
            RellenoHoja::Liso(r) => Some(color(r)),
            RellenoHoja::Nada => None,
        },
        borde: [linea_xlsx(b.arriba), linea_xlsx(b.derecha), linea_xlsx(b.abajo), linea_xlsx(b.izquierda)],
        alineacion: match al.horizontal {
            Horizontal::General => HorizontalXlsx::General,
            Horizontal::Izquierda => HorizontalXlsx::Izquierda,
            Horizontal::Centro => HorizontalXlsx::Centro,
            Horizontal::Derecha => HorizontalXlsx::Derecha,
            Horizontal::Rellenar => HorizontalXlsx::Rellenar,
            Horizontal::Justificar => HorizontalXlsx::Justificada,
            Horizontal::CentroSeleccion => HorizontalXlsx::CentroSeleccion,
            Horizontal::Distribuido => HorizontalXlsx::Distribuida,
        },
        vertical: match al.vertical {
            Vertical::Arriba => VerticalXlsx::Arriba,
            Vertical::Centro => VerticalXlsx::Centro,
            Vertical::Abajo => VerticalXlsx::Abajo,
            Vertical::Justificar => VerticalXlsx::Justificada,
            Vertical::Distribuido => VerticalXlsx::Distribuida,
        },
        ajustar: al.ajustar,
        sangria: al.sangria,
        giro: al.giro,
        formato_numero: codigos.get(xf_i as usize).cloned().flatten(),
        familia: Some(f.nombre.to_string()),
    }
}

/// El libro entero para [`ucx_ooxml::libro_a_xlsx`]: de `.xls` (o `.xlsx`) a `.xlsx`.
pub fn a_libro(bytes: &[u8]) -> Result<ucx_ooxml::Libro, Error> {
    let libro = abrir(bytes)?;
    let codigos = codigos_de_formato(bytes);
    let paquete = pixpin_hojas::paquete::Paquete::nuevo(Arc::from(bytes)).ok();
    let mut hojas = Vec::new();
    let mut cache: HashMap<u32, EstiloXlsx> = HashMap::new();
    for (i, info) in libro.hojas.iter().enumerate() {
        if info.tipo != TipoHoja::Hoja {
            continue;
        }
        let hoja = hoja_entera(&libro, i);
        let formulas = paquete.as_ref().and_then(|p| p.leer(&info.ruta)).map(|x| formulas_de(&x)).unwrap_or_default();
        let mut h = HojaXlsx { nombre: info.nombre.clone(), oculta: info.visibilidad != Visibilidad::Visible, ..Default::default() };
        for col in &hoja.cabecera.columnas {
            let ancho = if col.oculta { Some(0.0) } else { col.ancho };
            if let Some(a) = ancho {
                for c in col.min..=col.max.min(16_383) {
                    h.anchos.push((c, a as f32));
                }
            }
        }
        for f in &hoja.filas {
            if f.oculta {
                h.altos.push((f.indice, 0.0));
            } else if f.alto.is_finite() && !f.sin_alto {
                h.altos.push((f.indice, f.alto));
            }
            for c in hoja.celdas_de(f) {
                let estilo = cache.entry(c.xf).or_insert_with(|| estilo_xlsx(&libro, c.xf, &codigos)).clone();
                let xf = libro.xf(c);
                let formula = formulas.get(&(f.indice, c.col));
                let valor = match (c.valor, formula) {
                    (Valor::Numero(v), Some(fx)) => ValorXlsx::Formula(fx.clone(), Some(v)),
                    (Valor::Vacio, Some(fx)) => ValorXlsx::Formula(fx.clone(), None),
                    (_, Some(fx)) => ValorXlsx::FormulaTexto(fx.clone(), libro.texto_crudo(&hoja, c)),
                    (Valor::Vacio, None) => ValorXlsx::Vacio,
                    (Valor::Numero(v), None) if xf.formato.es_fecha => ValorXlsx::Fecha(v),
                    (Valor::Numero(v), None) => ValorXlsx::Numero(v),
                    (Valor::Compartido(_) | Valor::Propio(_), None) => ValorXlsx::Texto(libro.texto_crudo(&hoja, c)),
                    (Valor::Logico(b), None) => ValorXlsx::Logico(b),
                    (Valor::Error(_), None) => ValorXlsx::Error(libro.texto_crudo(&hoja, c)),
                };
                h.celdas.push(CeldaXlsx { fila: f.indice, col: c.col, valor, estilo });
            }
        }
        h.combinadas = hoja.cola.combinadas.iter().map(|m| (m.fila0, m.col0, m.fila1, m.col1)).collect();
        hojas.push(h);
    }
    Ok(ucx_ooxml::Libro { hojas })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_ooxml::{Libro as LibroXlsx, libro_a_xlsx};

    fn libro_de_prueba() -> Vec<u8> {
        let mut h = HojaXlsx { nombre: "Datos".into(), ..Default::default() };
        let negrita = EstiloXlsx {
            negrita: true,
            fondo: Some(Color::rgb(0xDD, 0xEB, 0xF7)),
            borde: [Some(LineaXlsx { estilo: EstiloBorde::Fino, color: Color::NEGRO }); 4],
            alineacion: HorizontalXlsx::Centro,
            ..Default::default()
        };
        h.celdas.push(CeldaXlsx { fila: 0, col: 0, valor: ValorXlsx::Texto("Presupuesto de obra, 2024".into()), estilo: negrita.clone() });
        for c in 1..3 {
            h.celdas.push(CeldaXlsx { fila: 0, col: c, valor: ValorXlsx::Vacio, estilo: negrita.clone() });
        }
        h.combinadas.push((0, 0, 0, 2));
        let dinero = EstiloXlsx { formato_numero: Some("#,##0.00".into()), ..Default::default() };
        h.celdas.push(CeldaXlsx::nueva(1, 0, ValorXlsx::Texto("Cemento \"Sol\"".into())));
        h.celdas.push(CeldaXlsx { fila: 1, col: 1, valor: ValorXlsx::Numero(1234.5), estilo: dinero.clone() });
        h.celdas.push(CeldaXlsx::nueva(1, 2, ValorXlsx::Fecha(45000.0)));
        h.celdas.push(CeldaXlsx::nueva(2, 0, ValorXlsx::Texto("Total".into())));
        h.celdas.push(CeldaXlsx { fila: 2, col: 1, valor: ValorXlsx::Formula("B2*2".into(), Some(2469.0)), estilo: dinero });
        h.celdas.push(CeldaXlsx::nueva(2, 2, ValorXlsx::Logico(true)));
        h.anchos = vec![(0, 30.0), (1, 14.0), (2, 12.0)];
        h.altos = vec![(0, 24.0)];
        let mut otra = HojaXlsx { nombre: "Notas".into(), ..Default::default() };
        otra.celdas.push(CeldaXlsx::nueva(0, 0, ValorXlsx::Texto("línea 1\nlínea 2".into())));
        libro_a_xlsx(&LibroXlsx { hojas: vec![h, otra] }).unwrap()
    }

    #[test]
    fn ida_y_vuelta_por_pixpin() {
        let x = libro_de_prueba();
        let libro = abrir(&x).unwrap();
        assert_eq!(libro.hojas.len(), 2);
        assert_eq!(libro.hojas[0].nombre, "Datos");
        let h = hoja_entera(&libro, 0);
        let texto = |f: u32, c: u32| h.celda(f, c).and_then(|x| libro.contenido(&h, x)).map(|c| c.mostrado.texto).unwrap_or_default();
        assert_eq!(texto(0, 0), "Presupuesto de obra, 2024");
        assert_eq!(texto(1, 1), "1,234.50");
        assert_eq!(texto(1, 2), "15/03/2023");
        assert_eq!(texto(2, 1), "2,469.00");
        assert_eq!(texto(2, 2), "VERDADERO");
        assert_eq!(h.cola.combinadas.len(), 1);
        let xf = libro.xf(h.celda(0, 0).unwrap());
        assert!(libro.fuente_de(xf).negrita);
        assert_eq!(libro.estilos.relleno(xf), RellenoHoja::Liso(Rgb { r: 0xDD, g: 0xEB, b: 0xF7 }));
        assert_eq!(libro.estilos.borde(xf).abajo.estilo, EstiloLinea::Fino);
        assert_eq!(h.cabecera.columnas.iter().find(|c| c.min == 0).and_then(|c| c.ancho), Some(30.0));
        assert_eq!(h.fila(0).map(|f| f.alto), Some(24.0));
    }

    #[test]
    fn csv_html_y_libro() {
        let x = libro_de_prueba();
        let csv = String::from_utf8(a_csv(&x, Some(0)).unwrap()).unwrap();
        assert!(csv.starts_with('\u{feff}'));
        let lineas: Vec<&str> = csv.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(lineas[0], "\"Presupuesto de obra, 2024\",,");
        assert_eq!(lineas[1], "\"Cemento \"\"Sol\"\"\",\"1,234.50\",15/03/2023");
        let csv2 = String::from_utf8(a_csv(&x, Some(1)).unwrap()).unwrap();
        assert!(csv2.contains("\"línea 1\nlínea 2\""));

        let html = a_html(&x, "Prueba <1>").unwrap();
        assert!(html.contains("<title>Prueba &lt;1&gt;</title>"));
        assert!(html.contains(r#"colspan="3""#));
        assert!(html.contains("Cemento &quot;Sol&quot;"));
        assert!(html.contains(r#"<label for="h1">Notas</label>"#));
        assert!(!html.contains("http://") && !html.contains("https://"));

        // De ida y vuelta por a_libro: mismos valores, fórmula y formato.
        let l = a_libro(&x).unwrap();
        assert_eq!(l.hojas.len(), 2);
        let b3 = l.hojas[0].celdas.iter().find(|c| c.fila == 2 && c.col == 1).unwrap();
        assert_eq!(b3.valor, ValorXlsx::Formula("B2*2".into(), Some(2469.0)));
        assert_eq!(b3.estilo.formato_numero.as_deref(), Some("#,##0.00"));
        let c2 = l.hojas[0].celdas.iter().find(|c| c.fila == 1 && c.col == 2).unwrap();
        assert!(matches!(c2.valor, ValorXlsx::Fecha(v) if v == 45000.0));
        assert_eq!(l.hojas[0].combinadas, vec![(0, 0, 0, 2)]);
        let y = libro_a_xlsx(&l).unwrap();
        let csv3 = String::from_utf8(a_csv(&y, Some(0)).unwrap()).unwrap();
        assert_eq!(csv, csv3);
    }

    #[test]
    fn maqueta_el_libro_de_prueba() {
        let lib = Libreria::global();
        let x = libro_de_prueba();
        let h = maquetar(&x, lib).unwrap();
        assert_eq!(h.paginas.len(), 2);
        let p = &h.paginas[0];
        assert!((p.ancho - 595.28).abs() < 0.1);
        let textos: Vec<String> = p.textos().iter().map(|(t, _)| t.texto.clone()).collect();
        assert!(textos.iter().any(|t| t == "Presupuesto de obra, 2024"), "{textos:?}");
        assert!(textos.iter().any(|t| t == "1,234.50"), "{textos:?}");
        // El título centrado en la combinación A1:C1.
        let (t, _) = p.textos().into_iter().find(|(t, _)| t.texto.starts_with("Presupuesto")).unwrap();
        let ancho_comb = puntos_de(&[30.0, 14.0, 12.0]);
        let centro = 50.4 + ancho_comb / 2.0;
        assert!((t.x + t.ancho / 2.0 - centro).abs() < 2.0, "{} {}", t.x + t.ancho / 2.0, centro);
        assert!(t.letra.negrita);
        // Rellenos y bordes.
        assert!(p.elementos.iter().any(|e| matches!(e, Elemento::Rect { relleno: Some(Relleno::Solido(c)), .. } if *c == Color::rgb(0xDD, 0xEB, 0xF7))));
        assert!(p.elementos.iter().filter(|e| matches!(e, Elemento::Linea { .. })).count() >= 4);
    }

    /// Los anchos en caracteres a puntos como los calcula la rejilla (Calibri 11, 7 px).
    fn puntos_de(anchos: &[f64]) -> f32 {
        anchos.iter().map(|a| pixpin_hojas::rejilla::px_de_ancho(*a, 7.0) * 0.75).sum::<f64>() as f32
    }

    #[test]
    fn ajustes_de_pagina() {
        let x = br#"<worksheet><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetData><row r="1"/></sheetData><printOptions horizontalCentered="1"/><pageMargins left="0.25" right="0.25" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape" fitToHeight="0"/><rowBreaks count="1" manualBreakCount="1"><brk id="40" max="16383" man="1"/></rowBreaks></worksheet>"#;
        let a = leer_ajustes(x);
        assert!(a.ajustar && a.hay_pagina && a.centrar_h);
        assert_eq!(a.horizontal, Some(true));
        assert_eq!(a.ajustar_alto, Some(0));
        assert_eq!(a.margenes, Some([0.25, 0.25, 0.75, 0.75]));
        assert_eq!(a.saltos_fila, vec![40]);
        assert_eq!(tiras(0, 9, |_| 10.0, 35.0, &[]), vec![(0, 2), (3, 5), (6, 8), (9, 9)]);
        assert_eq!(tiras(0, 9, |_| 10.0, 100.0, &[4]), vec![(0, 3), (4, 9)]);
    }

    #[test]
    fn presupuesto_de_pruebas() {
        let ruta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../pruebas/archivos/presupuesto.xlsx");
        let Ok(x) = std::fs::read(ruta) else { return };
        let lib = Libreria::global();
        let h = maquetar(&x, lib).unwrap();
        assert!(!h.paginas.is_empty());
        assert!(h.paginas.iter().any(|p| !p.textos().is_empty()));
        let pdf = ucx_pdf::hojas_a_pdf(&h, lib).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        if let Ok(dir) = std::env::var("UCX_SALIDA_HOJAS") {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(format!("{dir}/presupuesto.pdf"), &pdf);
            let _ = std::fs::write(format!("{dir}/presupuesto.csv"), a_csv(&x, None).unwrap());
            let _ = std::fs::write(format!("{dir}/presupuesto.html"), a_html(&x, "Presupuesto").unwrap());
            let l = a_libro(&x).unwrap();
            let _ = std::fs::write(format!("{dir}/presupuesto_copia.xlsx"), libro_a_xlsx(&l).unwrap());
            let _ = std::fs::write(format!("{dir}/de_prueba.xlsx"), libro_de_prueba());
            let d = ucx_pdf::analizar(&h);
            let _ = std::fs::write(format!("{dir}/presupuesto_de_pdf.xlsx"), ucx_ooxml::documento_a_xlsx(&d).unwrap());
        }
        assert!(!a_csv(&x, None).unwrap().is_empty());
        let l = a_libro(&x).unwrap();
        let y = libro_a_xlsx(&l).unwrap();
        assert_eq!(a_csv(&x, None).unwrap(), a_csv(&y, None).unwrap());
    }

    /// Un libro con lo difícil: desbordes, ajuste de texto, combinadas, giro, contable, `###` y
    /// una hoja ancha (horizontal y reducida).
    fn libro_dificil() -> Vec<u8> {
        let mut h = HojaXlsx { nombre: "Difícil".into(), ..Default::default() };
        let t = |f, c, s: &str| CeldaXlsx::nueva(f, c, ValorXlsx::Texto(s.into()));
        h.celdas.push(t(0, 0, "Un texto largo que se desborda sobre las celdas vacías de la derecha"));
        h.celdas.push(t(1, 0, "Este también es largo pero choca"));
        h.celdas.push(t(1, 1, "B2"));
        h.celdas.push(CeldaXlsx {
            fila: 2,
            col: 0,
            valor: ValorXlsx::Texto("Texto ajustado en varias líneas dentro de la celda".into()),
            estilo: EstiloXlsx { ajustar: true, vertical: VerticalXlsx::Arriba, ..Default::default() },
        });
        h.altos.push((2, 48.0));
        let marco = [Some(LineaXlsx { estilo: EstiloBorde::Medio, color: Color::rgb(0xC0, 0, 0) }); 4];
        let comb = EstiloXlsx { alineacion: HorizontalXlsx::Centro, vertical: VerticalXlsx::Centro, borde: marco, fondo: Some(Color::rgb(0xFF, 0xF2, 0xCC)), tam: Some(14.0), ..Default::default() };
        h.celdas.push(CeldaXlsx { fila: 2, col: 2, valor: ValorXlsx::Texto("Combinada".into()), estilo: comb.clone() });
        for (f, c) in [(2, 3), (3, 2), (3, 3)] {
            h.celdas.push(CeldaXlsx { fila: f, col: c, valor: ValorXlsx::Vacio, estilo: comb.clone() });
        }
        h.combinadas.push((2, 2, 3, 3));
        h.celdas.push(CeldaXlsx { fila: 2, col: 4, valor: ValorXlsx::Texto("Girado".into()), estilo: EstiloXlsx { giro: 90, ..Default::default() } });
        let contable = EstiloXlsx { formato_numero: Some(r#"_-"S/"* #,##0.00_-;-"S/"* #,##0.00_-;_-"S/"* "-"??_-;_-@_-"#.into()), ..Default::default() };
        h.celdas.push(CeldaXlsx { fila: 4, col: 0, valor: ValorXlsx::Numero(1234.5), estilo: contable });
        h.celdas.push(CeldaXlsx { fila: 4, col: 1, valor: ValorXlsx::Numero(123456789.123), estilo: EstiloXlsx { formato_numero: Some("#,##0.00".into()), ..Default::default() } });
        h.celdas.push(CeldaXlsx::nueva(4, 2, ValorXlsx::Numero(1.0 / 3.0)));
        h.celdas.push(CeldaXlsx { fila: 4, col: 3, valor: ValorXlsx::Texto("derecha larga que se va a la izquierda".into()), estilo: EstiloXlsx { alineacion: HorizontalXlsx::Derecha, ..Default::default() } });
        h.anchos = vec![(0, 18.0), (1, 9.0), (2, 9.0), (3, 9.0), (4, 6.0)];
        let mut ancha = HojaXlsx { nombre: "Ancha".into(), ..Default::default() };
        for c in 0..24 {
            ancha.celdas.push(CeldaXlsx {
                fila: 0,
                col: c,
                valor: ValorXlsx::Texto(format!("Columna {}", c + 1)),
                estilo: EstiloXlsx { negrita: true, borde: [Some(LineaXlsx { estilo: EstiloBorde::Fino, color: Color::NEGRO }); 4], ..Default::default() },
            });
            for f in 1..30 {
                ancha.celdas.push(CeldaXlsx {
                    fila: f,
                    col: c,
                    valor: ValorXlsx::Numero((f * 100 + c) as f64),
                    estilo: EstiloXlsx { borde: [Some(LineaXlsx { estilo: EstiloBorde::Fino, color: Color::rgb(0x80, 0x80, 0x80) }); 4], ..Default::default() },
                });
            }
            ancha.anchos.push((c, 11.0));
        }
        libro_a_xlsx(&LibroXlsx { hojas: vec![h, ancha] }).unwrap()
    }

    #[test]
    fn maqueta_lo_dificil() {
        let lib = Libreria::global();
        let x = libro_dificil();
        let h = maquetar(&x, lib).unwrap();
        // La hoja ancha cabe en una página horizontal (reducida).
        assert_eq!(h.paginas.len(), 2, "{}", h.paginas.len());
        assert!(h.paginas[1].ancho > h.paginas[1].alto);
        let textos: Vec<String> = h.paginas[0].textos().iter().map(|(t, _)| t.texto.clone()).collect();
        assert!(textos.iter().any(|t| t.starts_with('#')), "{textos:?}");
        assert!(textos.iter().any(|t| t == "0.333333"), "{textos:?}");
        if let Ok(dir) = std::env::var("UCX_SALIDA_HOJAS") {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(format!("{dir}/dificil.xlsx"), &x);
            let _ = std::fs::write(format!("{dir}/dificil.pdf"), ucx_pdf::hojas_a_pdf(&h, lib).unwrap());
            let _ = std::fs::write(format!("{dir}/dificil.html"), a_html(&x, "Difícil").unwrap());
        }
    }
}
