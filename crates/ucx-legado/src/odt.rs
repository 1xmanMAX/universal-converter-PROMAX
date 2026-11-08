//! **OpenDocument de texto (`.odt`) a Word**: estilos de párrafo y de carácter con su herencia,
//! listas, títulos numerados, tablas (combinadas, bordes, fondos), imágenes, enlaces, campos de
//! página, la página (tamaño, márgenes, columnas) y la cabecera y el pie.

use std::collections::HashMap;

use roxmltree::Node;

use crate::modelo::*;
use crate::odf::*;
use crate::zipw::Paquete;

/// Cuántas filas como mucho (las repetidas cuentan).
const MAX_FILAS: usize = 50_000;
const MAX_PROF: usize = 64;

struct Lector<'a, 'i> {
    est: &'a Estilos<'a, 'i>,
    zip: &'a mut Paquete,
    listas: Vec<Lista>,
    /// Estilo de lista ODF → índice en `listas`.
    mapa_listas: HashMap<String, usize>,
    lista_esquema: Option<usize>,
    imagenes: HashMap<String, Option<Vec<u8>>>,
    ancho_util: f32,
    notas: Vec<Vec<Bloque>>,
    filas: usize,
}

/// El contexto de un párrafo (lista en curso).
#[derive(Clone, Default)]
struct CtxLista {
    estilo: Option<String>,
    nivel: u8,
    /// Ítem en curso: el primer párrafo lleva el número.
    numerar: bool,
    cabecera: bool,
}

fn colapsar(t: &str, o: &mut String, previo_blanco: &mut bool) {
    for c in t.chars() {
        if c == ' ' || c == '\n' || c == '\t' || c == '\r' {
            if !*previo_blanco {
                o.push(' ');
            }
            *previo_blanco = true;
        } else {
            o.push(c);
            *previo_blanco = false;
        }
    }
}

impl<'a, 'i> Lector<'a, 'i> {
    fn imagen(&mut self, href: &str) -> Option<Vec<u8>> {
        if href.starts_with("http") || href.len() > 1000 {
            return None;
        }
        if !self.imagenes.contains_key(href) {
            let d = self.zip.leer(href);
            self.imagenes.insert(href.to_string(), d);
        }
        self.imagenes.get(href).cloned().flatten()
    }

    fn lista(&mut self, nombre: &str) -> Option<usize> {
        if let Some(i) = self.mapa_listas.get(nombre) {
            return Some(*i);
        }
        let n = self.est.listas.get(nombre)?;
        let l = lista_de(*n, self.est);
        self.listas.push(l);
        self.mapa_listas
            .insert(nombre.to_string(), self.listas.len() - 1);
        Some(self.listas.len() - 1)
    }

    /// El contenido en línea de un párrafo (o de un span).
    fn en_linea(
        &mut self,
        n: Node,
        car: &EstiloCar,
        o: &mut Vec<Linea>,
        extra: &mut Vec<Bloque>,
        blanco: &mut bool,
        prof: usize,
    ) {
        if prof > MAX_PROF {
            return;
        }
        for c in n.children() {
            if c.is_text() {
                let mut s = String::new();
                colapsar(c.text().unwrap_or(""), &mut s, blanco);
                empujar(o, s, car);
                continue;
            }
            if !c.is_element() {
                continue;
            }
            let ns = c.tag_name().namespace();
            let nombre = c.tag_name().name();
            match (ns, nombre) {
                (Some(NS_TEXT), "span") => {
                    let e = self.est.car("text", at(c, NS_TEXT, "style-name"), car);
                    self.en_linea(c, &e, o, extra, blanco, prof + 1);
                }
                (Some(NS_TEXT), "s") => {
                    let k = at(c, NS_TEXT, "c")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .min(1000);
                    empujar(o, " ".repeat(k), car);
                    *blanco = true;
                }
                (Some(NS_TEXT), "tab") => {
                    o.push(Linea::Tab(car.clone()));
                    *blanco = true;
                }
                (Some(NS_TEXT), "line-break") => {
                    o.push(Linea::Salto);
                    *blanco = true;
                }
                (Some(NS_TEXT), "a") => {
                    let href = at(c, NS_XLINK, "href").unwrap_or("").to_string();
                    let e = self.est.car("text", at(c, NS_TEXT, "style-name"), car);
                    let mut sub = Vec::new();
                    self.en_linea(c, &e, &mut sub, extra, blanco, prof + 1);
                    if href.is_empty() {
                        o.extend(sub)
                    } else {
                        o.push(Linea::Enlace(href, sub))
                    }
                }
                (Some(NS_TEXT), "page-number") => o.push(Linea::NumPagina(car.clone())),
                (Some(NS_TEXT), "page-count") => o.push(Linea::NumPaginas(car.clone())),
                (Some(NS_TEXT), "note") => {
                    // La llamada como superíndice; el cuerpo, al final del documento.
                    let cita = hijo(c, NS_TEXT, "note-citation")
                        .and_then(|x| x.text())
                        .unwrap_or("*")
                        .to_string();
                    let mut e = car.clone();
                    e.vertical = 1;
                    empujar(o, cita.clone(), &e);
                    if let Some(cuerpo) = hijo(c, NS_TEXT, "note-body") {
                        let mut b = self.bloques(cuerpo, &CtxLista::default(), prof + 1);
                        if let Some(Bloque::Parrafo(p)) = b.first_mut() {
                            let mut ec = p.car.clone();
                            ec.vertical = 1;
                            p.contenido.insert(0, Linea::Texto(format!("{cita} "), ec));
                        }
                        self.notas.push(b);
                    }
                }
                (
                    Some(NS_TEXT),
                    "bookmark"
                    | "bookmark-start"
                    | "bookmark-end"
                    | "reference-mark"
                    | "reference-mark-start"
                    | "reference-mark-end"
                    | "soft-page-break"
                    | "alphabetical-index-mark"
                    | "toc-mark"
                    | "change-start"
                    | "change-end"
                    | "change",
                ) => {}
                (Some(NS_OFFICE), "annotation" | "annotation-end") => {}
                (Some(NS_DRAW), "frame") => self.marco(c, car, o, extra, prof),
                (Some(NS_DRAW), "a") => {
                    for f in c.children().filter(|x| es(*x, NS_DRAW, "frame")) {
                        self.marco(f, car, o, extra, prof);
                    }
                }
                (
                    Some(NS_DRAW),
                    "g" | "custom-shape" | "rect" | "line" | "ellipse" | "polygon" | "path"
                    | "connector",
                ) => {
                    // Formas: solo su texto, como párrafos tras este.
                    let b = self.bloques(c, &CtxLista::default(), prof + 1);
                    extra.extend(b);
                }
                _ => {
                    // Campos y demás: su texto tal cual.
                    self.en_linea(c, car, o, extra, blanco, prof + 1);
                }
            }
        }
    }

    /// Un `draw:frame`: imagen en línea o cuadro de texto (sus párrafos, tras este).
    fn marco(
        &mut self,
        f: Node,
        car: &EstiloCar,
        o: &mut Vec<Linea>,
        extra: &mut Vec<Bloque>,
        prof: usize,
    ) {
        let w = at(f, NS_SVG, "width").and_then(medida);
        let h = at(f, NS_SVG, "height").and_then(medida);
        if let Some(tb) = hijo(f, NS_DRAW, "text-box") {
            let b = self.bloques(tb, &CtxLista::default(), prof + 1);
            extra.extend(b);
            return;
        }
        let Some(img) = f.children().find(|x| es(*x, NS_DRAW, "image")) else {
            return;
        };
        // Preferir una imagen de mapa de bits si hay varias (SVG + PNG de reserva).
        let mut datos = None;
        for im in f.children().filter(|x| es(*x, NS_DRAW, "image")) {
            let d = if let Some(href) = at(im, NS_XLINK, "href") {
                self.imagen(href)
            } else {
                hijo(im, NS_OFFICE, "binary-data")
                    .and_then(|b| b.text())
                    .and_then(|t| {
                        use base64::Engine as _;
                        let limpio: String = t.chars().filter(|c| !c.is_whitespace()).collect();
                        base64::engine::general_purpose::STANDARD
                            .decode(limpio)
                            .ok()
                    })
            };
            if let Some(d) = d {
                let raster = matches!(tipo_imagen(&d).0, "png" | "jpeg" | "gif" | "bmp");
                if datos.is_none() || raster {
                    datos = Some(d);
                }
                if raster {
                    break;
                }
            }
        }
        let _ = img;
        let Some(d) = datos else { return };
        let (pw, ph) = tam_imagen(&d)
            .map(|(a, b)| (a as f32 * 0.75, b as f32 * 0.75))
            .unwrap_or((144.0, 108.0));
        let (w, h) = match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ph / pw.max(1.0)),
            (None, Some(h)) => (h * pw / ph.max(1.0), h),
            _ => (pw, ph),
        };
        let _ = car;
        o.push(Linea::Imagen(Imagen {
            datos: d,
            ancho: w.max(1.0),
            alto: h.max(1.0),
        }));
    }

    fn parrafo(&mut self, n: Node, ctx: &CtxLista, prof: usize) -> Vec<Bloque> {
        let nombre = at(n, NS_TEXT, "style-name");
        let (mut par, car) = self.est.par("paragraph", nombre);
        // La clase: el primer estilo con nombre propio (no automático) de la cadena.
        let clase = {
            let mut n = nombre.map(String::from);
            let mut k = 0;
            while let Some(x) = n.clone() {
                k += 1;
                match self.est.mapa.get(&("paragraph".to_string(), x.clone())) {
                    Some(e)
                        if e.nodo
                            .parent()
                            .is_some_and(|p| p.tag_name().name() == "automatic-styles")
                            && k < 16 =>
                    {
                        n = e.padre.clone()
                    }
                    _ => break,
                }
            }
            n
        };
        let mut p = Parrafo {
            car: car.clone(),
            clase,
            ..Default::default()
        };
        // Lista: la del contexto, o la del estilo de párrafo.
        let estilo_lista = ctx.estilo.clone().or_else(|| {
            let mut r = None;
            for e in self.est.cadena("paragraph", nombre) {
                if let Some(l) = at(e, NS_STYLE, "list-style-name") {
                    r = Some(l.to_string());
                }
            }
            r
        });
        let es_titulo = es(n, NS_TEXT, "h");
        if es_titulo {
            let nivel = at(n, NS_TEXT, "outline-level")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(1)
                .clamp(1, 10);
            p.titulo = Some(nivel.min(6));
            if ctx.estilo.is_none()
                && let Some(l) = self.lista_esquema
                && self.listas[l]
                    .niveles
                    .get(nivel as usize - 1)
                    .is_some_and(|nv| nv.formato != "none" && !nv.texto.is_empty())
            {
                p.lista = Some((l, nivel - 1));
            }
        }
        if ctx.estilo.is_some()
            && let Some(l) = estilo_lista.as_deref().and_then(|e| self.lista(e))
        {
            if ctx.numerar {
                p.lista = Some((l, ctx.nivel.min(8)));
            }
            // La sangría la pone la lista, salvo que el párrafo diga otra cosa.
            let nv = &self.listas[l].niveles[ctx.nivel.min(8) as usize];
            if par.sangria_izq.unwrap_or(0.0) == 0.0 {
                par.sangria_izq = Some(nv.sangria);
                par.primera = if ctx.numerar {
                    Some(-nv.colgante)
                } else {
                    Some(0.0)
                };
            }
        }
        // Tabulaciones de ODF: relativas a la sangría.
        let izq = par.sangria_izq.unwrap_or(0.0);
        for t in par.tabs.iter_mut() {
            t.0 += izq;
        }
        p.estilo = par;
        let mut extra = Vec::new();
        let mut blanco = true;
        let mut contenido = Vec::new();
        self.en_linea(n, &car, &mut contenido, &mut extra, &mut blanco, prof);
        // Sin blanco final.
        if let Some(Linea::Texto(t, _)) = contenido.last_mut() {
            let k = t.trim_end_matches(' ').len();
            t.truncate(k);
        }
        p.contenido = contenido;
        let mut v = vec![Bloque::Parrafo(p)];
        v.extend(extra);
        v
    }

    fn bloques(&mut self, n: Node, ctx: &CtxLista, prof: usize) -> Vec<Bloque> {
        let mut v = Vec::new();
        if prof > MAX_PROF {
            return v;
        }
        let mut ctx = ctx.clone();
        for c in n.children().filter(|c| c.is_element()) {
            let ns = c.tag_name().namespace();
            match (ns, c.tag_name().name()) {
                (Some(NS_TEXT), "p" | "h") => {
                    let b = self.parrafo(c, &ctx, prof + 1);
                    v.extend(b);
                    ctx.numerar = false;
                }
                (Some(NS_TEXT), "list") => {
                    let mut c2 = ctx.clone();
                    if let Some(e) = at(c, NS_TEXT, "style-name") {
                        c2.estilo = Some(e.to_string());
                    }
                    if ctx.estilo.is_some() && prof > 0 && n.tag_name().name().starts_with("list-")
                    {
                        c2.nivel = ctx.nivel + 1;
                    }
                    // Reiniciar la numeración de una lista nueva de primer nivel ya usada.
                    if !n.tag_name().name().starts_with("list-")
                        && at(c, NS_TEXT, "continue-numbering") != Some("true")
                        && at(c, NS_TEXT, "continue-list").is_none()
                        && let Some(e) = c2.estilo.clone()
                        && let Some(&i) = self.mapa_listas.get(&e)
                        && self.listas[i].niveles.iter().any(|n| n.formato != "bullet")
                        && self.listas.len() < 5000
                    {
                        let copia = self.listas[i].clone();
                        self.listas.push(copia);
                        self.mapa_listas.insert(e, self.listas.len() - 1);
                    }
                    let b = self.bloques_lista(c, &c2, prof + 1);
                    v.extend(b);
                }
                (Some(NS_TABLE), "table") => {
                    if let Some(t) = self.tabla(c, prof + 1) {
                        v.push(Bloque::Tabla(t));
                    }
                }
                (
                    Some(NS_TEXT),
                    "section" | "index-body" | "table-of-content" | "alphabetical-index"
                    | "illustration-index" | "table-index" | "object-index" | "user-index"
                    | "bibliography",
                ) => {
                    let b = self.bloques(c, &ctx, prof + 1);
                    v.extend(b);
                }
                (Some(NS_TEXT), "index-title") => {
                    let b = self.bloques(c, &ctx, prof + 1);
                    v.extend(b);
                }
                (Some(NS_DRAW), "frame") => {
                    let mut o = Vec::new();
                    let mut extra = Vec::new();
                    self.marco(c, &EstiloCar::default(), &mut o, &mut extra, prof + 1);
                    if !o.is_empty() {
                        v.push(Bloque::Parrafo(Parrafo {
                            contenido: o,
                            ..Default::default()
                        }));
                    }
                    v.extend(extra);
                }
                _ => {}
            }
        }
        v
    }

    fn bloques_lista(&mut self, l: Node, ctx: &CtxLista, prof: usize) -> Vec<Bloque> {
        let mut v = Vec::new();
        for it in l.children().filter(|c| c.is_element()) {
            let cab = es(it, NS_TEXT, "list-header");
            if !(es(it, NS_TEXT, "list-item") || cab) {
                continue;
            }
            let mut c = ctx.clone();
            c.numerar = !cab;
            c.cabecera = cab;
            // Una lista anidada directamente en el ítem sube de nivel.
            let mut c_hijo = c.clone();
            c_hijo.nivel = c.nivel;
            let mut primero = true;
            for x in it.children().filter(|x| x.is_element()) {
                if es(x, NS_TEXT, "list") {
                    let mut c3 = ctx.clone();
                    c3.nivel = ctx.nivel.saturating_add(1).min(8);
                    if let Some(e) = at(x, NS_TEXT, "style-name") {
                        c3.estilo = Some(e.to_string());
                    }
                    let b = self.bloques_lista(x, &c3, prof + 1);
                    v.extend(b);
                    primero = false;
                    continue;
                }
                let mut c4 = c.clone();
                c4.numerar = c.numerar && primero;
                let tmp = self.bloques_un(x, &c4, prof + 1);
                if es(x, NS_TEXT, "p") || es(x, NS_TEXT, "h") {
                    primero = false;
                }
                v.extend(tmp);
            }
        }
        v
    }

    /// Un solo hijo como bloques.
    fn bloques_un(&mut self, x: Node, ctx: &CtxLista, prof: usize) -> Vec<Bloque> {
        match (x.tag_name().namespace(), x.tag_name().name()) {
            (Some(NS_TEXT), "p" | "h") => self.parrafo(x, ctx, prof),
            (Some(NS_TABLE), "table") => {
                self.tabla(x, prof).map(Bloque::Tabla).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn tabla(&mut self, t: Node, prof: usize) -> Option<Tabla> {
        let est_t = at(t, NS_TABLE, "style-name");
        let mut tabla = Tabla::default();
        let ancho_t = self
            .est
            .propiedad("table", est_t, "table-properties", NS_STYLE, "width")
            .and_then(medida);
        tabla.alineacion =
            match self
                .est
                .propiedad("table", est_t, "table-properties", NS_TABLE, "align")
            {
                Some("center") => Some(Alineacion::Centro),
                Some("right") => Some(Alineacion::Derecha),
                _ => None,
            };
        tabla.sangria = self
            .est
            .propiedad("table", est_t, "table-properties", NS_FO, "margin-left")
            .and_then(medida)
            .unwrap_or(0.0)
            .clamp(-200.0, 500.0);
        let fondo_t = self
            .est
            .propiedad(
                "table",
                est_t,
                "table-properties",
                NS_FO,
                "background-color",
            )
            .and_then(color);
        // Columnas (también dentro de table-columns / table-header-columns).
        let mut cols: Vec<f32> = Vec::new();
        let mut filas_n: Vec<(Node, bool)> = Vec::new();
        fn recoger<'a, 'i>(
            n: Node<'a, 'i>,
            cols: &mut Vec<Option<&'a str>>,
            filas: &mut Vec<(Node<'a, 'i>, bool)>,
            cab: bool,
            prof: usize,
        ) {
            if prof > 8 {
                return;
            }
            for c in n
                .children()
                .filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS_TABLE))
            {
                match c.tag_name().name() {
                    "table-column" => {
                        let rep = at(c, NS_TABLE, "number-columns-repeated")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(1)
                            .min(1024);
                        for _ in 0..rep {
                            if cols.len() < 1024 {
                                cols.push(at(c, NS_TABLE, "style-name"));
                            }
                        }
                    }
                    "table-columns" | "table-header-columns" | "table-column-group" => {
                        recoger(c, cols, filas, cab, prof + 1)
                    }
                    "table-row" => filas.push((c, cab)),
                    "table-header-rows" => recoger(c, cols, filas, true, prof + 1),
                    "table-rows" | "table-row-group" => recoger(c, cols, filas, cab, prof + 1),
                    _ => {}
                }
            }
        }
        let mut cols_est: Vec<Option<&str>> = Vec::new();
        recoger(t, &mut cols_est, &mut filas_n, false, 0);
        for e in &cols_est {
            let w = self
                .est
                .propiedad(
                    "table-column",
                    *e,
                    "table-column-properties",
                    NS_STYLE,
                    "column-width",
                )
                .and_then(medida);
            cols.push(w.unwrap_or(0.0));
        }
        // Columnas sin ancho: reparto del ancho de la tabla.
        let n_sin = cols.iter().filter(|w| **w <= 0.0).count();
        if n_sin > 0 {
            let total = ancho_t.unwrap_or(self.ancho_util);
            let usado: f32 = cols.iter().filter(|w| **w > 0.0).sum();
            let resto = ((total - usado) / n_sin as f32).max(20.0);
            cols.iter_mut()
                .filter(|w| **w <= 0.0)
                .for_each(|w| *w = resto);
        }
        // Combinaciones verticales en curso por columna: (filas que quedan, columnas, bordes, fondo).
        let mut vcont: Vec<Option<(u32, u32, [Option<Borde>; 4], Option<Rgb>)>> =
            vec![None; cols.len().max(1)];
        let ancho_previo = self.ancho_util;
        for (f, cab) in filas_n {
            let rep = at(f, NS_TABLE, "number-rows-repeated")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_FILAS);
            let est_f = at(f, NS_TABLE, "style-name");
            let alto = self
                .est
                .propiedad(
                    "table-row",
                    est_f,
                    "table-row-properties",
                    NS_STYLE,
                    "row-height",
                )
                .and_then(medida)
                .map(|h| (h, true))
                .or_else(|| {
                    self.est
                        .propiedad(
                            "table-row",
                            est_f,
                            "table-row-properties",
                            NS_STYLE,
                            "min-row-height",
                        )
                        .and_then(medida)
                        .map(|h| (h, false))
                });
            let fondo_f = self
                .est
                .propiedad(
                    "table-row",
                    est_f,
                    "table-row-properties",
                    NS_FO,
                    "background-color",
                )
                .and_then(color);
            for _ in 0..rep {
                self.filas += 1;
                if self.filas > MAX_FILAS {
                    break;
                }
                let mut fila = Fila {
                    alto,
                    cabecera: cab,
                    celdas: Vec::new(),
                };
                let mut col = 0usize;
                let mut saltar = 0u32;
                for c in f
                    .children()
                    .filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS_TABLE))
                {
                    let cubierta = c.tag_name().name() == "covered-table-cell";
                    if !cubierta && c.tag_name().name() != "table-cell" {
                        continue;
                    }
                    let rep_c = at(c, NS_TABLE, "number-columns-repeated")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 1024);
                    for _ in 0..rep_c {
                        if col >= 1024 {
                            break;
                        }
                        if vcont.len() <= col {
                            vcont.resize(col + 1, None);
                        }
                        if cubierta {
                            if saltar > 0 {
                                saltar -= 1;
                            } else if let Some((resto, span, bordes, fondo)) = vcont[col] {
                                fila.celdas.push(Celda {
                                    columnas: span,
                                    combinar_v: Some(false),
                                    bordes,
                                    fondo,
                                    ..Default::default()
                                });
                                saltar = span.saturating_sub(1);
                                let quedan = resto.saturating_sub(1);
                                for k in col..(col + span as usize).min(vcont.len()) {
                                    vcont[k] = if quedan > 0 {
                                        Some((quedan, span, bordes, fondo))
                                    } else {
                                        None
                                    };
                                }
                            } else {
                                fila.celdas.push(Celda {
                                    columnas: 1,
                                    bloques: Vec::new(),
                                    ..Default::default()
                                });
                            }
                            col += 1;
                            continue;
                        }
                        let cs = at(c, NS_TABLE, "number-columns-spanned")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, 1024);
                        let rs = at(c, NS_TABLE, "number-rows-spanned")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, MAX_FILAS as u32);
                        let est_c = at(c, NS_TABLE, "style-name");
                        let prop = |a: &str, ns: &str| {
                            self.est
                                .propiedad("table-cell", est_c, "table-cell-properties", ns, a)
                        };
                        let mut bordes = [None; 4];
                        if let Some(b) = prop("border", NS_FO).and_then(borde) {
                            bordes = [Some(b); 4];
                        }
                        for (i, lado) in
                            ["border-top", "border-left", "border-bottom", "border-right"]
                                .iter()
                                .enumerate()
                        {
                            if let Some(b) = prop(lado, NS_FO).and_then(borde) {
                                bordes[i] = Some(b);
                            }
                        }
                        let fondo = prop("background-color", NS_FO)
                            .and_then(color)
                            .or(fondo_f)
                            .or(fondo_t);
                        let pad = prop("padding", NS_FO).and_then(medida);
                        let lado = |a: &str| prop(a, NS_FO).and_then(medida).or(pad);
                        let margenes = [
                            lado("padding-top"),
                            lado("padding-left"),
                            lado("padding-bottom"),
                            lado("padding-right"),
                        ];
                        let margenes = if margenes.iter().any(|m| m.is_some()) {
                            Some(margenes.map(|m| m.unwrap_or(0.0).clamp(0.0, 200.0)))
                        } else {
                            None
                        };
                        let vertical = match prop("vertical-align", NS_STYLE) {
                            Some("middle") => Vertical::Centro,
                            Some("bottom") => Vertical::Abajo,
                            _ => Vertical::Arriba,
                        };
                        let ancho: f32 = cols.iter().skip(col).take(cs as usize).sum();
                        self.ancho_util = ancho.max(20.0);
                        let bloques = self.bloques(c, &CtxLista::default(), prof + 1);
                        self.ancho_util = ancho_previo;
                        if rs > 1 {
                            for k in col..col + cs as usize {
                                if vcont.len() <= k {
                                    vcont.resize(k + 1, None);
                                }
                                vcont[k] = Some((rs - 1, cs, bordes, fondo));
                            }
                        }
                        fila.celdas.push(Celda {
                            columnas: cs,
                            combinar_v: if rs > 1 { Some(true) } else { None },
                            bloques,
                            fondo,
                            bordes,
                            vertical,
                            margenes,
                        });
                        saltar = cs - 1;
                        col += 1;
                    }
                }
                tabla.filas.push(fila);
            }
        }
        // Rejilla: tantas columnas como la fila más ancha.
        let ncol = tabla
            .filas
            .iter()
            .map(|f| {
                f.celdas
                    .iter()
                    .map(|c| c.columnas.max(1) as usize)
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        if ncol == 0 {
            return None;
        }
        if cols.len() < ncol {
            let m = if cols.is_empty() {
                self.ancho_util / ncol as f32
            } else {
                cols.iter().sum::<f32>() / cols.len() as f32
            };
            cols.resize(ncol, m);
        }
        cols.truncate(ncol);
        tabla.anchos = cols;
        Some(tabla)
    }
}

fn empujar(o: &mut Vec<Linea>, s: String, car: &EstiloCar) {
    if s.is_empty() {
        return;
    }
    if let Some(Linea::Texto(t, e)) = o.last_mut()
        && e == car
    {
        t.push_str(&s);
        return;
    }
    o.push(Linea::Texto(s, car.clone()));
}

/// Quita el blanco del principio del primer tramo.
fn recortar_inicio(b: &mut [Bloque]) {
    for x in b {
        if let Bloque::Parrafo(p) = x
            && let Some(Linea::Texto(t, _)) = p.contenido.first_mut()
        {
            let k = t.len() - t.trim_start_matches(' ').len();
            t.drain(..k);
        }
    }
}

/// `.odt` (o `.fodt`, el XML plano) a documento de flujo.
pub fn odt_a_doc(bytes: &[u8]) -> Result<Doc, String> {
    let plano = bytes.trim_ascii_start().starts_with(b"<");
    let (mut zip, contenido, estilos) = if plano {
        // ODF de un solo XML: hace de content.xml y de styles.xml.
        let s = String::from_utf8_lossy(bytes).into_owned();
        (Paquete::abrir(&vacio_zip()?)?, s.clone(), s)
    } else {
        let mut z = Paquete::abrir(bytes)?;
        let c = z
            .texto("content.xml")
            .ok_or("al .odt le falta content.xml")?;
        let s = z.texto("styles.xml").unwrap_or_default();
        (z, c, s)
    };
    let dc = xml(&contenido)?;
    let ds = if estilos.is_empty() || plano {
        None
    } else {
        Some(xml(&estilos)?)
    };
    let mut est = Estilos::default();
    if let Some(ds) = &ds {
        est.leer(ds);
    }
    est.leer(&dc);

    let mut doc = Doc::default();
    // Lo de por defecto.
    let (par0, car0) = est.par("paragraph", Some("Standard"));
    doc.car = car0;
    doc.par = EstiloPar {
        alineacion: None,
        tabs: Vec::new(),
        ..par0
    };

    // La página: la maestra del primer párrafo que la nombre, o «Standard», o la primera.
    let cuerpo = dc
        .descendants()
        .find(|n| es(*n, NS_OFFICE, "text"))
        .ok_or("el .odt no tiene texto")?;
    let maestra_nombre = cuerpo
        .descendants()
        .filter(|n| es(*n, NS_TEXT, "p") || es(*n, NS_TEXT, "h"))
        .take(50)
        .find_map(|p| {
            est.cadena("paragraph", at(p, NS_TEXT, "style-name"))
                .iter()
                .rev()
                .find_map(|e| {
                    at(*e, NS_STYLE, "master-page-name")
                        .filter(|m| !m.is_empty())
                        .map(String::from)
                })
        });
    let maestra = maestra_nombre
        .as_deref()
        .and_then(|m| {
            est.maestras
                .iter()
                .find(|x| at(**x, NS_STYLE, "name") == Some(m))
        })
        .or_else(|| {
            est.maestras
                .iter()
                .find(|x| at(**x, NS_STYLE, "name") == Some("Standard"))
        })
        .or(est.maestras.first())
        .copied();
    let mut pg = Pagina::default();
    let mut alto_cab = 0.0;
    let mut alto_pie = 0.0;
    if let Some(m) = maestra
        && let Some(pl) = at(m, NS_STYLE, "page-layout-name").and_then(|n| est.disposiciones.get(n))
    {
        if let Some(pp) = hijo(*pl, NS_STYLE, "page-layout-properties") {
            let g = |a: &str| at(pp, NS_FO, a).and_then(medida);
            pg.ancho = g("page-width").unwrap_or(pg.ancho);
            pg.alto = g("page-height").unwrap_or(pg.alto);
            let m0 = g("margin");
            pg.margenes = [
                g("margin-top").or(m0).unwrap_or(56.7),
                g("margin-right").or(m0).unwrap_or(56.7),
                g("margin-bottom").or(m0).unwrap_or(56.7),
                g("margin-left").or(m0).unwrap_or(56.7),
            ];
            if let Some(c) = hijo(pp, NS_STYLE, "columns")
                .and_then(|c| at(c, NS_FO, "column-count"))
                .and_then(|v| v.parse::<u32>().ok())
            {
                pg.columnas = c.clamp(1, 10);
            }
        }
        let hf = |nombre: &str| {
            hijo(*pl, NS_STYLE, nombre).and_then(|h| hijo(h, NS_STYLE, "header-footer-properties"))
        };
        if let Some(h) = hf("header-style") {
            // min-height ya incluye el espacio hasta el cuerpo.
            alto_cab = at(h, NS_FO, "min-height")
                .and_then(medida)
                .unwrap_or(0.0)
                .max(
                    at(h, NS_FO, "margin-bottom")
                        .and_then(medida)
                        .unwrap_or(0.0),
                );
        }
        if let Some(h) = hf("footer-style") {
            alto_pie = at(h, NS_FO, "min-height")
                .and_then(medida)
                .unwrap_or(0.0)
                .max(at(h, NS_FO, "margin-top").and_then(medida).unwrap_or(0.0));
        }
    }
    let ancho_util = (pg.ancho - pg.margenes[1] - pg.margenes[3]).max(72.0);

    let mut lector = Lector {
        est: &est,
        zip: &mut zip,
        listas: Vec::new(),
        mapa_listas: HashMap::new(),
        lista_esquema: None,
        imagenes: HashMap::new(),
        ancho_util,
        notas: Vec::new(),
        filas: 0,
    };
    if let Some(e) = est.esquema {
        let l = lista_de(e, &est);
        if l.niveles
            .iter()
            .any(|n| n.formato != "bullet" && n.formato != "none" && !n.texto.is_empty())
        {
            lector.listas.push(l);
            lector.lista_esquema = Some(lector.listas.len() - 1);
        }
    }
    // Cabecera y pie de la maestra (en ODF van sobre el margen; en Word, la distancia al borde).
    if let Some(m) = maestra {
        if let Some(h) =
            hijo(m, NS_STYLE, "header").filter(|h| at(*h, NS_STYLE, "display") != Some("false"))
        {
            let b = lector.bloques(h, &CtxLista::default(), 0);
            if !b.is_empty() {
                pg.cabecera = b;
                pg.dist_cabecera = pg.margenes[0];
                pg.margenes[0] += alto_cab.max(14.0);
            }
        }
        if let Some(h) =
            hijo(m, NS_STYLE, "footer").filter(|h| at(*h, NS_STYLE, "display") != Some("false"))
        {
            let b = lector.bloques(h, &CtxLista::default(), 0);
            if !b.is_empty() {
                pg.pie = b;
                pg.dist_pie = pg.margenes[2];
                pg.margenes[2] += alto_pie.max(14.0);
            }
        }
    }
    let mut bloques = lector.bloques(cuerpo, &CtxLista::default(), 0);
    recortar_inicio(&mut bloques);
    let notas = std::mem::take(&mut lector.notas);
    if !notas.is_empty() {
        bloques.push(Bloque::Parrafo(Parrafo {
            estilo: EstiloPar {
                bordes: [None, None, Some(Borde::fino()), None],
                ..Default::default()
            },
            ..Default::default()
        }));
        for n in notas {
            bloques.extend(n);
        }
    }
    doc.listas = lector.listas;
    doc.bloques = bloques;
    doc.pagina = pg;
    doc.titulo = dc
        .descendants()
        .find(|n| n.tag_name().name() == "title")
        .and_then(|n| n.text())
        .map(String::from);
    Ok(doc)
}

fn vacio_zip() -> Result<Vec<u8>, String> {
    crate::zipw::Zip::nuevo().fin()
}
