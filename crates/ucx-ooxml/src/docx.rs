//! **Documento → Word (`.docx`)**.
//!
//! Dos modos, como recomiendan los que más saben de esto (pdf2docx frente a LibreOffice):
//!
//! * **Flujo** (por defecto, lo editable): párrafos de verdad que se reflujan, en secciones con
//!   las columnas del original; cada párrafo lleva su espacio antes y su interlineado *exactos*,
//!   su sangría (izquierda, primera línea o francesa, derecha), su alineación, sus tabulaciones y
//!   su sombreado; las listas son listas de Word (con su numeración), los títulos son estilos
//!   «Título N» (salen en el panel de navegación) sin perder el aspecto del original; las tablas
//!   son tablas de Word con su rejilla, celdas combinadas, bordes y fondos.
//! * **Exacto** (lo idéntico): cada párrafo en un marco anclado a su posición en la hoja y cada
//!   tabla flotante en su sitio. Se ve igual que el PDF y sigue siendo texto editable.
//!
//! Las imágenes van en línea si están en el flujo y ancladas a la hoja si pisan texto o son
//! fondo. Lo vectorial que Word no tiene (diagramas, logotipos) va como imagen anclada en su
//! sitio, pintada a 200 ppp con transparencia.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use ucx_fuentes::Libreria;
use ucx_modelo::{Alineacion, Bloque, Celda, Documento, HojaFlujo, ImagenBloque, Parrafo, Rect, Renglon, Tabla, Tramo, hex};

use crate::paquete::{Paquete, R_DOC, R_ENLACE, R_ESTILOS, R_IMAGEN, Relaciones, ext_imagen, propiedades};
use crate::{emu, esc, tw};

#[derive(Debug, Clone, Copy, Default)]
pub struct OpcionesDocx {
    /// Cada párrafo en su sitio exacto (marcos) en vez de en flujo.
    pub exacto: bool,
}

const NS: &str = r#"xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14""#;

/// Una sección de Word: hoja, márgenes y columnas.
#[derive(Debug, Clone, PartialEq)]
struct Seccion {
    ancho: f32,
    alto: f32,
    margenes: [f32; 4],
    /// (ancho, espacio tras ella) de cada columna; vacío = una.
    columnas: Vec<(f32, f32)>,
    pagina_nueva: bool,
}

impl Seccion {
    fn xml(&self) -> String {
        let mut s = format!(
            r#"<w:sectPr><w:type w:val="{}"/><w:pgSz w:w="{}" w:h="{}"{}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="0" w:footer="0" w:gutter="0"/>"#,
            if self.pagina_nueva { "nextPage" } else { "continuous" },
            tw(self.ancho),
            tw(self.alto),
            if self.ancho > self.alto { r#" w:orient="landscape""# } else { "" },
            tw(self.margenes[1]),
            tw(self.margenes[2]),
            tw(self.margenes[3]),
            tw(self.margenes[0]),
        );
        if self.columnas.len() > 1 {
            let _ = write!(s, r#"<w:cols w:num="{}" w:equalWidth="0">"#, self.columnas.len());
            for (i, (w, e)) in self.columnas.iter().enumerate() {
                if i + 1 < self.columnas.len() {
                    let _ = write!(s, r#"<w:col w:w="{}" w:space="{}"/>"#, tw(*w), tw(*e));
                } else {
                    let _ = write!(s, r#"<w:col w:w="{}"/>"#, tw(*w));
                }
            }
            s.push_str("</w:cols>");
        } else {
            s.push_str(r#"<w:cols w:space="720"/>"#);
        }
        s.push_str("</w:sectPr>");
        s
    }

    fn igual_salvo_tipo(&self, o: &Seccion) -> bool {
        (self.ancho - o.ancho).abs() < 1.0 && (self.alto - o.alto).abs() < 1.0 && self.columnas.len() <= 1 && o.columnas.len() <= 1 && self.margenes.iter().zip(&o.margenes).all(|(a, b)| (a - b).abs() < 1.0)
    }
}

/// Un formato de numeración de lista.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FormatoLista {
    formato: &'static str,
    texto: String,
}

struct Escritor<'a> {
    doc: &'a Documento,
    lib: &'a Libreria,
    rels: Relaciones,
    paquete: Paquete,
    imagenes: HashMap<Arc<str>, String>,
    n_imagen: usize,
    n_dibujo: usize,
    /// Anclas que van en el próximo párrafo (las flotantes de la hoja).
    anclas: String,
    formatos: Vec<FormatoLista>,
    /// (formato, inicio) de cada `w:num`.
    numeros: Vec<(usize, u32)>,
    /// La lista abierta: (formato, num, último valor).
    lista_abierta: Option<(usize, usize, u32)>,
    exacto: bool,
    fuentes: HashMap<String, usize>,
}

/// Escribe el documento como `.docx`.
pub fn documento_a_docx(d: &Documento, op: &OpcionesDocx, lib: &Libreria) -> Result<Vec<u8>, String> {
    let mut e = Escritor {
        doc: d,
        lib,
        rels: Relaciones::default(),
        paquete: Paquete::nuevo(),
        imagenes: HashMap::new(),
        n_imagen: 0,
        n_dibujo: 0,
        anclas: String::new(),
        formatos: Vec::new(),
        numeros: Vec::new(),
        lista_abierta: None,
        exacto: op.exacto,
        fuentes: HashMap::new(),
    };
    let cuerpo = e.cuerpo();
    e.terminar(cuerpo)
}

fn familia(t: &Tramo) -> String {
    ucx_fuentes::nombre_office(&t.letra.familia)
}

impl Escritor<'_> {
    fn cuerpo(&mut self) -> String {
        let mut secciones: Vec<(String, Seccion)> = Vec::new();
        for (hi, h) in self.doc.hojas.iter().enumerate() {
            if self.exacto {
                let mut s = String::new();
                self.anclas_de_hoja(h);
                self.hoja_exacta(h, &mut s);
                let sec = Seccion { ancho: h.ancho, alto: h.alto, margenes: h.margenes, columnas: Vec::new(), pagina_nueva: hi > 0 };
                secciones.push((s, sec));
                continue;
            }
            self.anclas_de_hoja(h);
            // El margen de arriba es donde empieza el primer renglón tal como lo coloca Word
            // (con interlineado exacto, la base queda a ~80 % del renglón).
            let mut h_aj = h.clone();
            if let Some(t) = h.franjas.first().and_then(|f| f.bloques.iter().filter_map(|c| c.first()).map(tope_de).reduce(f32::min)) {
                h_aj.margenes[1] = h.margenes[1].min(t).max(0.0);
            }
            // Abajo, un renglón de holgura: el contenido ya va colocado por sus espacios, y así un
            // último renglón que en Word mida un poco más no salta a otra hoja.
            h_aj.margenes[3] = (h.margenes[3] - 36.0).max(h.margenes[3].min(8.0));
            let h = &h_aj;
            let mut fondo_previo = h.margenes[1];
            if h.franjas.is_empty() {
                let mut s = String::new();
                self.parrafo_vacio(&mut s);
                secciones.push((s, Seccion { ancho: h.ancho, alto: h.alto, margenes: h.margenes, columnas: Vec::new(), pagina_nueva: hi > 0 }));
                continue;
            }
            for (fi, f) in h.franjas.iter().enumerate() {
                let mut s = String::new();
                let n = f.columnas.len();
                let mut margenes = h.margenes;
                let mut columnas = Vec::new();
                if n > 1 {
                    margenes[0] = f.columnas[0].0.min(h.margenes[0]);
                    margenes[2] = (h.ancho - f.columnas[n - 1].1).min(h.margenes[2]).max(0.0);
                    for (i, c) in f.columnas.iter().enumerate() {
                        let izq = if i == 0 { margenes[0] } else { c.0 };
                        let der = if i + 1 == n { h.ancho - margenes[2] } else { c.1 };
                        let esp = if i + 1 < n { (f.columnas[i + 1].0 - der).max(0.0) } else { 0.0 };
                        columnas.push((der - izq, esp));
                    }
                }
                let mut fin_franja = fondo_previo;
                for (ci, col) in f.bloques.iter().enumerate() {
                    let c = if n > 1 { (if ci == 0 { margenes[0] } else { f.columnas[ci].0 }, f.columnas[ci].1) } else { (h.margenes[0], h.ancho - h.margenes[2]) };
                    let mut previo = fondo_previo;
                    if col.is_empty() && n > 1 {
                        self.parrafo_vacio(&mut s);
                    }
                    for b in col {
                        previo = self.bloque(b, c, previo, &mut s);
                    }
                    fin_franja = fin_franja.max(previo);
                    if ci + 1 < n {
                        s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:rPr><w:sz w:val="2"/></w:rPr><w:br w:type="column"/></w:r></w:p>"#);
                    }
                }
                fondo_previo = fin_franja;
                let sec = Seccion { ancho: h.ancho, alto: h.alto, margenes, columnas, pagina_nueva: hi > 0 && fi == 0 };
                secciones.push((s, sec));
            }
        }
        // Juntar secciones iguales (una columna, misma hoja): sin saltos de sección de más.
        let mut juntas: Vec<(String, Seccion)> = Vec::new();
        for (s, sec) in secciones {
            if let Some((us, usec)) = juntas.last_mut()
                && usec.igual_salvo_tipo(&sec)
            {
                if sec.pagina_nueva {
                    us.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:rPr><w:sz w:val="2"/></w:rPr><w:br w:type="page"/></w:r></w:p>"#);
                }
                us.push_str(&s);
                continue;
            }
            juntas.push((s, sec));
        }
        let mut out = String::new();
        let n = juntas.len();
        for (i, (s, sec)) in juntas.into_iter().enumerate() {
            out.push_str(&s);
            if i + 1 < n {
                let _ = write!(out, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr>{}</w:pPr></w:p>"#, sec.xml());
            } else {
                out.push_str(&sec.xml());
            }
        }
        out
    }

    fn parrafo_vacio(&mut self, s: &mut String) {
        let anclas = std::mem::take(&mut self.anclas);
        let _ = write!(s, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>{anclas}</w:p>"#);
    }

    /// Las imágenes y dibujos flotantes de una hoja, como anclas para su primer párrafo.
    fn anclas_de_hoja(&mut self, h: &HojaFlujo) {
        for b in &h.flotantes {
            match b {
                Bloque::Imagen(im) => {
                    let detras = im.caja.ancho > h.ancho * 0.8 && im.caja.alto > h.alto * 0.8;
                    if let Some(rid) = self.imagen(&im.id) {
                        let a = self.ancla(&rid, im.caja, detras);
                        self.anclas.push_str(&a);
                    }
                }
                Bloque::Dibujo(d) => {
                    if d.caja.ancho < 0.1 && d.caja.alto < 0.1 {
                        continue;
                    }
                    let caja = Rect::nuevo(d.caja.x - 2.0, d.caja.y - 2.0, d.caja.ancho + 4.0, d.caja.alto + 4.0);
                    if let Some(png) = ucx_pdf::elementos_a_png(&d.elementos, caja, &self.doc.recursos, self.lib, 200.0) {
                        self.n_dibujo += 1;
                        let id: Arc<str> = Arc::from(format!("dibujo{}", self.n_dibujo));
                        self.doc.recursos.poner(id.clone(), Arc::from(png));
                        if let Some(rid) = self.imagen(&id) {
                            let a = self.ancla(&rid, caja, true);
                            self.anclas.push_str(&a);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Escribe un bloque en su columna `c` (izquierda, derecha); `previo` es dónde acabó lo
    /// anterior (y de la hoja). Devuelve dónde acaba este.
    fn bloque(&mut self, b: &Bloque, c: (f32, f32), previo: f32, s: &mut String) -> f32 {
        match b {
            Bloque::Parrafo(p) => {
                // `previo` es donde está el cursor de Word (no donde acabó lo anterior en el
                // original): si un bloque se solapa con el anterior, el desfase se recupera en
                // los huecos siguientes en vez de acumularse hasta desbordar la hoja.
                let linea = p.interlineado.max(tam(&p.renglones[0]));
                let tope = p.renglones[0].base - linea * 0.8;
                let antes = (tope - previo).max(0.0);
                self.parrafo(p, c, antes, None, s);
                previo + antes + linea + (p.renglones.len() as f32 - 1.0) * p.interlineado.max(1.0)
            }
            Bloque::Tabla(t) => {
                self.lista_abierta = None;
                let antes = (t.caja.y - previo).max(0.0);
                if antes > 1.0 || !self.anclas.is_empty() {
                    // Un párrafo mínimo que da el espacio antes de la tabla (y lleva las anclas).
                    let anclas = std::mem::take(&mut self.anclas);
                    let alto = antes.max(1.0);
                    let _ = write!(s, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="{}" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>{anclas}</w:p>"#, tw(alto));
                }
                self.tabla(t, c, None, s);
                previo.max(t.caja.y) + t.caja.alto
            }
            Bloque::Imagen(im) => {
                self.lista_abierta = None;
                let antes = (im.caja.y - previo).max(0.0);
                self.imagen_en_linea(im, c, antes, s);
                previo.max(im.caja.y) + im.caja.alto
            }
            Bloque::Dibujo(_) => previo,
        }
    }

    fn imagen(&mut self, id: &Arc<str>) -> Option<String> {
        if let Some(r) = self.imagenes.get(id) {
            return Some(r.clone());
        }
        let b = self.doc.recursos.bytes(id)?;
        let ext = ext_imagen(&b);
        self.n_imagen += 1;
        let nombre = format!("media/imagen{}.{ext}", self.n_imagen);
        self.paquete.parte(&format!("word/{nombre}"), None, b.to_vec());
        let rid = self.rels.nueva(R_IMAGEN, &nombre, false);
        self.imagenes.insert(id.clone(), rid.clone());
        Some(rid)
    }

    fn grafico(&self, rid: &str, w: i64, h: i64, n: usize) -> String {
        format!(
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="Imagen {n}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        )
    }

    fn ancla(&mut self, rid: &str, caja: Rect, detras: bool) -> String {
        self.n_imagen += 1;
        let n = self.n_imagen + 1000;
        let (w, h) = (emu(caja.ancho), emu(caja.alto));
        format!(
            r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{n}" behindDoc="{}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{n}" name="Imagen {n}"/><wp:cNvGraphicFramePr/>{}</wp:anchor></w:drawing></w:r>"#,
            detras as u8,
            emu(caja.x),
            emu(caja.y),
            self.grafico(rid, w, h, n)
        )
    }

    fn imagen_en_linea(&mut self, im: &ImagenBloque, c: (f32, f32), antes: f32, s: &mut String) {
        let Some(rid) = self.imagen(&im.id) else { return };
        let ancho_col = c.1 - c.0;
        let centro = (im.caja.x + im.caja.ancho / 2.0 - (c.0 + c.1) / 2.0).abs() < 6.0 && im.caja.x > c.0 + 6.0;
        let (w, h) = (emu(im.caja.ancho.min(ancho_col.max(10.0))), emu(im.caja.alto * (im.caja.ancho.min(ancho_col.max(10.0)) / im.caja.ancho.max(0.01))));
        self.n_imagen += 1;
        let n = self.n_imagen + 1000;
        let anclas = std::mem::take(&mut self.anclas);
        let ind = if centro { String::new() } else { format!(r#"<w:ind w:left="{}"/>"#, tw((im.caja.x - c.0).max(0.0))) };
        let _ = write!(
            s,
            r#"<w:p><w:pPr><w:spacing w:before="{}" w:after="0" w:line="240" w:lineRule="auto"/>{ind}{}</w:pPr>{anclas}<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{n}" name="Imagen {n}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr>{}</wp:inline></w:drawing></w:r></w:p>"#,
            tw(antes),
            if centro { r#"<w:jc w:val="center"/>"# } else { "" },
            self.grafico(&rid, w, h, n)
        );
    }

    /// Un párrafo. `marco`: su caja si va en un marco (modo exacto).
    fn parrafo(&mut self, p: &Parrafo, c: (f32, f32), antes: f32, marco: Option<Rect>, s: &mut String) {
        let mut ppr = String::new();
        if let Some(t) = p.titulo {
            let _ = write!(ppr, r#"<w:pStyle w:val="Ttulo{t}"/>"#);
        } else if p.lista.is_some() {
            ppr.push_str(r#"<w:pStyle w:val="Prrafodelista"/>"#);
        }
        if let Some(m) = marco {
            let _ = write!(
                ppr,
                r#"<w:framePr w:w="{}" w:x="{}" w:y="{}" w:hAnchor="page" w:vAnchor="page" w:wrap="around"/>"#,
                tw(m.ancho + 2.0),
                tw(m.x),
                tw(m.y)
            );
        }
        // Lista: numeración de Word y el rótulo fuera del texto.
        let mut renglones: Vec<Renglon> = p.renglones.clone();
        let mut sangria = p.sangria;
        let mut primera = p.sangria_primera;
        let mut es_lista = false;
        if let Some(l) = &p.lista
            && marco.is_none()
            && p.titulo.is_none()
            && let Some((fmt, inicio)) = formato_de(&l.rotulo, l.numerada)
        {
            let x_rotulo = renglones[0].caja.x;
            let x_texto = if renglones.len() > 1 {
                renglones[1].caja.x
            } else if renglones[0].tramos.len() > 1 && renglones[0].tramos[0].texto.trim() == l.rotulo {
                renglones[0].tramos[1].x
            } else {
                x_rotulo + self.lib_ancho(&format!("{} ", l.rotulo), &renglones[0].tramos[0]) + 4.0
            };
            quitar_rotulo(&mut renglones[0], &l.rotulo);
            let fi = match self.formatos.iter().position(|f| *f == fmt) {
                Some(i) => i,
                None => {
                    self.formatos.push(fmt.clone());
                    self.formatos.len() - 1
                }
            };
            let num = match self.lista_abierta {
                Some((f, n, ultimo)) if f == fi && (!l.numerada || inicio == ultimo + 1) => n,
                _ => {
                    self.numeros.push((fi, inicio));
                    self.numeros.len()
                }
            };
            self.lista_abierta = Some((fi, num, inicio));
            let _ = write!(ppr, r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr>"#);
            sangria = (x_texto - c.0).max(0.0);
            primera = -(x_texto - x_rotulo).max(0.0);
            es_lista = true;
        } else {
            self.lista_abierta = None;
        }
        if let Some(f) = p.fondo {
            let _ = write!(ppr, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(f));
        }
        let tabs: Vec<f32> = if es_lista { vec![sangria] } else { p.tabulaciones.clone() };
        if !tabs.is_empty() {
            ppr.push_str("<w:tabs>");
            for t in &tabs {
                let _ = write!(ppr, r#"<w:tab w:val="left" w:pos="{}"/>"#, tw(*t));
            }
            ppr.push_str("</w:tabs>");
        }
        let linea = p.interlineado.max(p.renglones.iter().map(tam).fold(0.0, f32::max) * 1.0);
        let _ = write!(ppr, r#"<w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/>"#, tw(antes), tw(linea));
        // Sangrías. En multilínea, la derecha hace que se parta donde se partía.
        let der = if marco.is_none() && p.renglones.len() > 1 && !matches!(p.alineacion, Alineacion::Centro) {
            let max_der = p.renglones.iter().map(|r| r.caja.derecha()).fold(f32::MIN, f32::max);
            (c.1 - max_der - 1.0).max(0.0)
        } else {
            0.0
        };
        let (izq, pri) = if marco.is_some() { (0.0, primera.max(0.0)) } else { (sangria, primera) };
        let pri_xml = if pri > 0.05 {
            format!(r#" w:firstLine="{}""#, tw(pri))
        } else if pri < -0.05 {
            format!(r#" w:hanging="{}""#, tw(-pri))
        } else {
            String::new()
        };
        if izq > 0.05 || der > 0.05 || !pri_xml.is_empty() {
            let _ = write!(ppr, r#"<w:ind w:left="{}" w:right="{}"{pri_xml}/>"#, tw(izq), tw(der));
        }
        let jc = match p.alineacion {
            Alineacion::Centro => "center",
            Alineacion::Derecha => "right",
            Alineacion::Justificada => "both",
            Alineacion::Izquierda => "left",
        };
        let _ = write!(ppr, r#"<w:jc w:val="{jc}"/>"#);
        s.push_str("<w:p><w:pPr>");
        s.push_str(&ppr);
        s.push_str("</w:pPr>");
        s.push_str(&std::mem::take(&mut self.anclas));
        self.runs(&renglones, p.alineacion == Alineacion::Justificada, s);
        s.push_str("</w:p>");
    }

    fn lib_ancho(&self, t: &str, tramo: &Tramo) -> f32 {
        use ucx_fuentes::Medidor;
        self.lib.ancho(t, &tramo.letra)
    }

    /// Los tramos de todos los renglones, juntando los renglones con un espacio (o sin él tras
    /// un guion de partición) y los huecos grandes con tabuladores.
    fn runs(&mut self, renglones: &[Renglon], justificado: bool, s: &mut String) {
        let mut enlace_abierto: Option<Arc<str>> = None;
        let n = renglones.len();
        for (ri, r) in renglones.iter().enumerate() {
            let tam_r = tam(r);
            for (ti, t) in r.tramos.iter().enumerate() {
                let mut texto = t.texto.clone();
                if ti > 0 {
                    let fin = r.tramos[ti - 1].x + r.tramos[ti - 1].ancho;
                    if t.x - fin > 1.5 * tam_r {
                        self.cerrar_enlace(&mut enlace_abierto, s);
                        s.push_str("<w:r><w:tab/></w:r>");
                        texto = texto.trim_start().to_string();
                    }
                }
                let ultimo = ti + 1 == r.tramos.len();
                if ultimo && ri + 1 < n {
                    // Fin de renglón: espacio, salvo guion de partición.
                    let siguiente = renglones[ri + 1].texto();
                    let partido = texto.ends_with('-') && !texto.ends_with(" -") && siguiente.chars().next().is_some_and(|c| c.is_lowercase()) && justificado;
                    if partido {
                        texto.pop();
                    } else if !texto.ends_with(' ') {
                        texto.push(' ');
                    }
                }
                if t.enlace != enlace_abierto {
                    self.cerrar_enlace(&mut enlace_abierto, s);
                    if let Some(u) = &t.enlace {
                        let rid = self.rels.nueva(R_ENLACE, u, true);
                        let _ = write!(s, r#"<w:hyperlink r:id="{rid}">"#);
                        enlace_abierto = Some(u.clone());
                    }
                }
                // En un renglón justificado (salvo el último) el ancho incluye el estiramiento.
                let ajustar = !(justificado && ri + 1 < n);
                self.run(t, &texto, ajustar, s);
            }
        }
        self.cerrar_enlace(&mut enlace_abierto, s);
    }

    fn cerrar_enlace(&self, e: &mut Option<Arc<str>>, s: &mut String) {
        if e.take().is_some() {
            s.push_str("</w:hyperlink>");
        }
    }

    fn run(&mut self, t: &Tramo, texto: &str, ajustar: bool, s: &mut String) {
        if texto.is_empty() {
            return;
        }
        let f = familia(t);
        *self.fuentes.entry(f.clone()).or_default() += texto.len();
        let mut rpr = format!(r#"<w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}" w:eastAsia="{0}"/>"#, esc(&f));
        if t.letra.negrita {
            rpr.push_str("<w:b/><w:bCs/>");
        }
        if t.letra.cursiva {
            rpr.push_str("<w:i/><w:iCs/>");
        }
        if t.tachado {
            rpr.push_str("<w:strike/>");
        }
        if (t.color.r, t.color.g, t.color.b) != (0, 0, 0) {
            let _ = write!(rpr, r#"<w:color w:val="{}"/>"#, hex(t.color));
        }
        // Interletrado para que el tramo mida lo que medía en el original aunque la letra se
        // sustituya (como pdf2htmlEX con `letter-spacing`): así los renglones se parten igual.
        let base = t.texto.trim_end();
        let n = base.chars().count();
        if ajustar && n >= 2 && t.ancho > 0.0 {
            use ucx_fuentes::Medidor;
            let mut letra = t.letra.clone();
            letra.familia = Arc::from(f.as_str());
            let natural = self.lib.ancho(base, &letra);
            let extra = (t.ancho - natural) / n as f32;
            if extra.abs() > 0.02 && extra.abs() < t.letra.tam * 0.25 {
                let _ = write!(rpr, r#"<w:spacing w:val="{}"/>"#, tw(extra));
            }
        }
        if t.sube.abs() > 0.5 {
            let _ = write!(rpr, r#"<w:position w:val="{}"/>"#, (t.sube * 2.0).round() as i32);
        }
        let mp = (t.letra.tam * 2.0).round().max(2.0) as i32;
        let _ = write!(rpr, r#"<w:sz w:val="{mp}"/><w:szCs w:val="{mp}"/>"#);
        if t.subrayado {
            rpr.push_str(r#"<w:u w:val="single"/>"#);
        }
        if let Some(c) = t.resaltado {
            let _ = write!(rpr, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(c));
        }
        let _ = write!(s, r#"<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#, esc(texto));
    }

    fn tabla(&mut self, t: &Tabla, c: (f32, f32), flotante: Option<Rect>, s: &mut String) {
        let anchos: Vec<f32> = t.xs.windows(2).map(|w| (w[1] - w[0]).max(1.0)).collect();
        let total: f32 = anchos.iter().sum();
        s.push_str("<w:tbl><w:tblPr>");
        if let Some(r) = flotante {
            let _ = write!(
                s,
                r#"<w:tblpPr w:leftFromText="0" w:rightFromText="0" w:vertAnchor="page" w:horzAnchor="page" w:tblpX="{}" w:tblpY="{}"/><w:tblOverlap w:val="overlap"/>"#,
                tw(r.x),
                tw(r.y)
            );
        }
        let _ = write!(s, r#"<w:tblW w:w="{}" w:type="dxa"/>"#, tw(total));
        if flotante.is_none() {
            let _ = write!(s, r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, tw((t.xs[0] - c.0).max(0.0)));
        }
        if !t.con_lineas {
            s.push_str(r#"<w:tblBorders><w:top w:val="nil"/><w:left w:val="nil"/><w:bottom w:val="nil"/><w:right w:val="nil"/><w:insideH w:val="nil"/><w:insideV w:val="nil"/></w:tblBorders>"#);
        }
        s.push_str(r#"<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="0000"/></w:tblPr><w:tblGrid>"#);
        for a in &anchos {
            let _ = write!(s, r#"<w:gridCol w:w="{}"/>"#, tw(*a));
        }
        s.push_str("</w:tblGrid>");
        let filas = t.filas();
        let cols = t.cols();
        for f in 0..filas {
            let alto = t.ys[f + 1] - t.ys[f];
            let _ = write!(s, r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="atLeast"/></w:trPr>"#, tw(alto * 0.98));
            let mut ci = 0;
            while ci < cols {
                if let Some(cel) = t.celdas.iter().find(|x| x.fila == f && x.col == ci) {
                    self.celda(t, cel, false, s);
                    ci += cel.cols.max(1);
                } else if let Some(arriba) = t.celdas.iter().find(|x| x.col == ci && x.fila < f && x.fila + x.filas > f) {
                    self.celda(t, arriba, true, s);
                    ci += arriba.cols.max(1);
                } else {
                    let _ = write!(s, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/></w:tcPr><w:p><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr></w:p></w:tc>"#, tw(anchos[ci]));
                    ci += 1;
                }
            }
            s.push_str("</w:tr>");
        }
        s.push_str("</w:tbl>");
    }

    fn celda(&mut self, t: &Tabla, cel: &Celda, continua: bool, s: &mut String) {
        let x0 = t.xs[cel.col];
        let x1 = t.xs[(cel.col + cel.cols).min(t.xs.len() - 1)];
        let _ = write!(s, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, tw(x1 - x0));
        if cel.cols > 1 {
            let _ = write!(s, r#"<w:gridSpan w:val="{}"/>"#, cel.cols);
        }
        if cel.filas > 1 {
            s.push_str(if continua { "<w:vMerge/>" } else { r#"<w:vMerge w:val="restart"/>"# });
        }
        if t.con_lineas {
            s.push_str("<w:tcBorders>");
            for (i, nombre) in ["top", "right", "bottom", "left"].iter().enumerate() {
                match cel.bordes[i] {
                    Some(b) => {
                        let _ = write!(s, r#"<w:{nombre} w:val="single" w:sz="{}" w:space="0" w:color="{}"/>"#, ((b.grosor * 8.0).round() as i32).clamp(2, 96), hex(b.color));
                    }
                    None => {
                        let _ = write!(s, r#"<w:{nombre} w:val="nil"/>"#);
                    }
                }
            }
            s.push_str("</w:tcBorders>");
        }
        if let Some(f) = cel.fondo {
            let _ = write!(s, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(f));
        }
        s.push_str("</w:tcPr>");
        if continua || cel.parrafos.is_empty() {
            s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr></w:p>"#);
        } else {
            let caja = (x0, x1);
            let mut previo = t.ys[cel.fila];
            for p in &cel.parrafos {
                let tope = p.renglones[0].base - p.interlineado.max(tam(&p.renglones[0])) * 0.8;
                let antes = (tope - previo).max(0.0);
                self.parrafo(p, caja, antes, None, s);
                previo = p.renglones.last().unwrap().base + p.interlineado * 0.2;
            }
        }
        s.push_str("</w:tc>");
    }

    /// Modo exacto: cada párrafo en un marco y cada tabla flotante, en su sitio.
    fn hoja_exacta(&mut self, h: &HojaFlujo, s: &mut String) {
        let mut hay = false;
        for f in &h.franjas {
            for (ci, col) in f.bloques.iter().enumerate() {
                let c = f.columnas[ci];
                for b in col {
                    match b {
                        Bloque::Parrafo(p) => {
                            let alto_l = p.interlineado.max(tam(&p.renglones[0]));
                            let caja = Rect::nuevo(p.caja.x, p.renglones[0].base - alto_l * 0.8, p.caja.ancho + 1.0, p.caja.alto);
                            self.parrafo(p, (p.caja.x, p.caja.derecha()), 0.0, Some(caja), s);
                            hay = true;
                        }
                        Bloque::Tabla(t) => {
                            if !self.anclas.is_empty() {
                                self.parrafo_vacio(s);
                            }
                            self.tabla(t, c, Some(t.caja), s);
                            // Una tabla flotante debe ir seguida de un párrafo.
                            self.parrafo_vacio(s);
                            hay = true;
                        }
                        Bloque::Imagen(im) => {
                            if let Some(rid) = self.imagen(&im.id) {
                                let a = self.ancla(&rid, im.caja, false);
                                self.anclas.push_str(&a);
                            }
                        }
                        Bloque::Dibujo(_) => {}
                    }
                }
            }
        }
        if !hay || !self.anclas.is_empty() {
            self.parrafo_vacio(s);
        }
    }

    fn terminar(mut self, cuerpo: String) -> Result<Vec<u8>, String> {
        let documento = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{cuerpo}</w:body></w:document>"#);
        // Estilos: la letra del cuerpo es la más usada.
        let cuerpo_letra = self.fuentes.iter().max_by_key(|x| x.1).map(|x| x.0.clone()).unwrap_or_else(|| "Calibri".into());
        let mut estilos = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}" w:eastAsia="{0}"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="es-ES"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:widowControl w:val="0"/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Prrafodelista"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="34"/><w:qFormat/></w:style><w:style w:type="table" w:default="1" w:styleId="Tablanormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="character" w:styleId="Hipervnculo"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>"#,
            esc(&cuerpo_letra)
        );
        for n in 1..=6 {
            let _ = write!(
                estilos,
                r#"<w:style w:type="paragraph" w:styleId="Ttulo{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:outlineLvl w:val="{}"/></w:pPr></w:style>"#,
                n - 1
            );
        }
        estilos.push_str("</w:styles>");
        self.paquete.parte("word/styles.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"), estilos);
        self.rels.nueva(R_ESTILOS, "styles.xml", false);
        if !self.numeros.is_empty() {
            let mut num = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#);
            for (i, f) in self.formatos.iter().enumerate() {
                let fuente = if f.formato == "bullet" { r#"<w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/></w:rPr>"# } else { "" };
                let _ = write!(
                    num,
                    r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="{}"/><w:lvlText w:val="{}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>{fuente}</w:lvl></w:abstractNum>"#,
                    f.formato,
                    esc(&f.texto)
                );
            }
            for (i, (f, inicio)) in self.numeros.iter().enumerate() {
                let _ = write!(
                    num,
                    r#"<w:num w:numId="{}"><w:abstractNumId w:val="{f}"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="{inicio}"/></w:lvlOverride></w:num>"#,
                    i + 1
                );
            }
            num.push_str("</w:numbering>");
            self.paquete.parte("word/numbering.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"), num);
            self.rels.nueva("http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering", "numbering.xml", false);
        }
        let ajustes = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:defaultTabStop w:val="708"/><w:characterSpacingControl w:val="doNotCompress"/></w:settings>"#;
        self.paquete.parte("word/settings.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"), ajustes);
        self.rels.nueva("http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings", "settings.xml", false);
        self.paquete.parte("word/document.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"), documento);
        self.paquete.parte("word/_rels/document.xml.rels", None, self.rels.xml());
        let mut raiz = Relaciones::default();
        raiz.nueva(R_DOC, "word/document.xml", false);
        propiedades(&mut self.paquete, &mut raiz, self.doc.meta.titulo.as_deref(), self.doc.meta.autor.as_deref());
        self.paquete.parte("_rels/.rels", None, raiz.xml());
        self.paquete.terminar()
    }
}

fn tope_de(b: &Bloque) -> f32 {
    match b {
        Bloque::Parrafo(p) => p.renglones[0].base - p.interlineado.max(tam(&p.renglones[0])) * 0.8,
        otro => otro.caja().y,
    }
}

fn tam(r: &Renglon) -> f32 {
    r.tramos.iter().map(|t| t.letra.tam).fold(0.0, f32::max).max(1.0)
}

/// El formato de numeración de Word para un rótulo, y su valor inicial.
fn formato_de(rotulo: &str, numerada: bool) -> Option<(FormatoLista, u32)> {
    if !numerada {
        return Some((FormatoLista { formato: "bullet", texto: rotulo.to_string() }, 1));
    }
    let abre = rotulo.starts_with('(');
    let cierre = if rotulo.ends_with(')') { ")" } else { "." };
    let cuerpo = rotulo.trim_start_matches('(').trim_end_matches(['.', ')']);
    if cuerpo.contains('.') {
        return None; // 1.2. — numeración de varios niveles: se deja como texto.
    }
    let texto = format!("{}%1{cierre}", if abre { "(" } else { "" });
    if let Ok(n) = cuerpo.parse::<u32>() {
        return Some((FormatoLista { formato: "decimal", texto }, n));
    }
    let c = cuerpo.chars().next()?;
    if cuerpo.chars().count() == 1 && c.is_ascii_alphabetic() && !"ivxIVX".contains(c) {
        let n = (c.to_ascii_lowercase() as u32) - ('a' as u32) + 1;
        let f = if c.is_ascii_lowercase() { "lowerLetter" } else { "upperLetter" };
        return Some((FormatoLista { formato: f, texto }, n));
    }
    let romano = |s: &str| -> Option<u32> {
        let v = |c: char| match c.to_ascii_lowercase() {
            'i' => Some(1),
            'v' => Some(5),
            'x' => Some(10),
            'l' => Some(50),
            'c' => Some(100),
            _ => None,
        };
        let ds: Option<Vec<u32>> = s.chars().map(v).collect();
        let ds = ds?;
        let mut t = 0i32;
        for (i, d) in ds.iter().enumerate() {
            if ds.get(i + 1).is_some_and(|n| n > d) {
                t -= *d as i32;
            } else {
                t += *d as i32;
            }
        }
        (t > 0).then_some(t as u32)
    };
    let n = romano(cuerpo)?;
    let f = if c.is_ascii_lowercase() { "lowerRoman" } else { "upperRoman" };
    Some((FormatoLista { formato: f, texto }, n))
}

fn quitar_rotulo(r: &mut Renglon, rotulo: &str) {
    if let Some(t) = r.tramos.first_mut() {
        let s = t.texto.trim_start();
        if let Some(resto) = s.strip_prefix(rotulo) {
            t.texto = resto.trim_start().to_string();
        }
    }
    if r.tramos.first().is_some_and(|t| t.texto.is_empty()) {
        r.tramos.remove(0);
    }
    if let Some(t) = r.tramos.first_mut() {
        t.texto = t.texto.trim_start().to_string();
    }
}
