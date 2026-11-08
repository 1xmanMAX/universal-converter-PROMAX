//! **El documento de flujo a Word** (WordprocessingML escrito a mano): estilos, numeración,
//! cabecera y pie, imágenes, enlaces y tablas con combinaciones.

use std::fmt::Write as _;

use crate::modelo::*;
use crate::zipw::Zip;

/// Escapa texto para XML (y quita los caracteres que XML 1.0 no admite).
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\t' | '\n' | '\r' => o.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

fn tw(pt: f32) -> i64 {
    (pt * 20.0).round() as i64
}

fn emu(pt: f32) -> i64 {
    (pt * 12700.0).round() as i64
}

fn hex(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Lo que se va juntando mientras se escribe una parte (relaciones e imágenes).
struct Parte<'a> {
    rels: Vec<(String, String, String, bool)>,
    medios: &'a mut Vec<(String, Vec<u8>)>,
    id_dibujo: &'a mut u32,
}

impl Parte<'_> {
    fn rel(&mut self, tipo: &str, destino: &str, externo: bool) -> String {
        if let Some(r) = self.rels.iter().find(|r| r.1 == tipo && r.2 == destino) {
            return r.0.clone();
        }
        let id = format!("rId{}", self.rels.len() + 10);
        self.rels
            .push((id.clone(), tipo.into(), destino.into(), externo));
        id
    }
    fn imagen(&mut self, d: &[u8]) -> String {
        let pos = match self.medios.iter().position(|(_, x)| x == d) {
            Some(p) => p,
            None => {
                let (ext, _) = tipo_imagen(d);
                let n = format!("media/imagen{}.{ext}", self.medios.len() + 1);
                self.medios.push((n, d.to_vec()));
                self.medios.len() - 1
            }
        };
        let n = self.medios[pos].0.clone();
        self.rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            &n,
            false,
        )
    }
    fn rels_xml(&self) -> String {
        let mut s = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (id, t, d, ext) in &self.rels {
            let _ = write!(
                s,
                r#"<Relationship Id="{id}" Type="{t}" Target="{}"{}/>"#,
                esc(d),
                if *ext {
                    r#" TargetMode="External""#
                } else {
                    ""
                }
            );
        }
        s.push_str("</Relationships>");
        s
    }
}

fn rpr(e: &EstiloCar, o: &mut String) {
    let mut s = String::new();
    if let Some(f) = &e.fuente {
        let f = esc(f);
        let _ = write!(
            s,
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#
        );
    }
    if let Some(b) = e.negrita {
        s.push_str(if b {
            "<w:b/><w:bCs/>"
        } else {
            r#"<w:b w:val="0"/><w:bCs w:val="0"/>"#
        });
    }
    if let Some(b) = e.cursiva {
        s.push_str(if b {
            "<w:i/><w:iCs/>"
        } else {
            r#"<w:i w:val="0"/><w:iCs w:val="0"/>"#
        });
    }
    if e.mayusculas {
        s.push_str("<w:caps/>");
    }
    if e.versalitas {
        s.push_str("<w:smallCaps/>");
    }
    if let Some(b) = e.tachado {
        s.push_str(if b {
            "<w:strike/>"
        } else {
            r#"<w:strike w:val="0"/>"#
        });
    }
    if e.oculto {
        s.push_str("<w:vanish/>");
    }
    if let Some(c) = e.color {
        let _ = write!(s, r#"<w:color w:val="{}"/>"#, hex(c));
    }
    if let Some(sp) = e.espaciado {
        let _ = write!(s, r#"<w:spacing w:val="{}"/>"#, tw(sp));
    }
    if let Some(t) = e.tam {
        let t = (t * 2.0).round().clamp(2.0, 3276.0) as i64;
        let _ = write!(s, r#"<w:sz w:val="{t}"/><w:szCs w:val="{t}"/>"#);
    }
    if let Some(u) = e.subrayado {
        s.push_str(if u {
            r#"<w:u w:val="single"/>"#
        } else {
            r#"<w:u w:val="none"/>"#
        });
    }
    if let Some(c) = e.fondo {
        let _ = write!(
            s,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            hex(c)
        );
    }
    match e.vertical {
        1 => s.push_str(r#"<w:vertAlign w:val="superscript"/>"#),
        -1 => s.push_str(r#"<w:vertAlign w:val="subscript"/>"#),
        _ => {}
    }
    if !s.is_empty() {
        o.push_str("<w:rPr>");
        o.push_str(&s);
        o.push_str("</w:rPr>");
    }
}

fn borde(nombre: &str, b: &Option<Borde>, o: &mut String) {
    match b {
        Some(b) if b.grosor > 0.0 => {
            let v = match b.tipo {
                TipoLinea::Simple => "single",
                TipoLinea::Doble => "double",
                TipoLinea::Discontinua => "dashed",
                TipoLinea::Punteada => "dotted",
            };
            let sz = (b.grosor * 8.0).round().clamp(2.0, 96.0) as i64;
            let _ = write!(
                o,
                r#"<w:{nombre} w:val="{v}" w:sz="{sz}" w:space="0" w:color="{}"/>"#,
                hex(b.color)
            );
        }
        Some(_) => {
            let _ = write!(o, r#"<w:{nombre} w:val="nil"/>"#);
        }
        None => {}
    }
}

fn ppr_cuerpo(p: &EstiloPar, o: &mut String) {
    if p.con_siguiente {
        o.push_str("<w:keepNext/>");
    }
    if p.juntas {
        o.push_str("<w:keepLines/>");
    }
    if p.salto_antes {
        o.push_str("<w:pageBreakBefore/>");
    }
    if p.contextual {
        o.push_str("<w:contextualSpacing/>");
    }
    if p.bordes.iter().any(|b| b.is_some()) {
        o.push_str("<w:pBdr>");
        borde("top", &p.bordes[0], o);
        borde("left", &p.bordes[1], o);
        borde("bottom", &p.bordes[2], o);
        borde("right", &p.bordes[3], o);
        o.push_str("</w:pBdr>");
    }
    if let Some(c) = p.fondo {
        let _ = write!(
            o,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            hex(c)
        );
    }
    if !p.tabs.is_empty() {
        o.push_str("<w:tabs>");
        for (pos, t) in &p.tabs {
            let v = match t {
                TipoTab::Izquierda => "left",
                TipoTab::Centro => "center",
                TipoTab::Derecha => "right",
                TipoTab::Decimal => "decimal",
            };
            let _ = write!(o, r#"<w:tab w:val="{v}" w:pos="{}"/>"#, tw(*pos).max(0));
        }
        o.push_str("</w:tabs>");
    }
    if p.antes.is_some() || p.despues.is_some() || p.interlineado.is_some() {
        o.push_str("<w:spacing");
        if let Some(a) = p.antes {
            let _ = write!(o, r#" w:before="{}" w:beforeAutospacing="0""#, tw(a).max(0));
        }
        if let Some(a) = p.despues {
            let _ = write!(o, r#" w:after="{}" w:afterAutospacing="0""#, tw(a).max(0));
        }
        match p.interlineado {
            Some(Interlineado::Multiple(m)) => {
                let _ = write!(
                    o,
                    r#" w:line="{}" w:lineRule="auto""#,
                    (m * 240.0).round().clamp(24.0, 31680.0) as i64
                );
            }
            Some(Interlineado::Exacto(m)) => {
                let _ = write!(
                    o,
                    r#" w:line="{}" w:lineRule="exact""#,
                    tw(m).clamp(20, 31680)
                );
            }
            Some(Interlineado::Minimo(m)) => {
                let _ = write!(
                    o,
                    r#" w:line="{}" w:lineRule="atLeast""#,
                    tw(m).clamp(0, 31680)
                );
            }
            None => {}
        }
        o.push_str("/>");
    }
    if p.sangria_izq.is_some() || p.sangria_der.is_some() || p.primera.is_some() {
        o.push_str("<w:ind");
        if let Some(v) = p.sangria_izq {
            let _ = write!(o, r#" w:left="{}""#, tw(v));
        }
        if let Some(v) = p.sangria_der {
            let _ = write!(o, r#" w:right="{}""#, tw(v));
        }
        match p.primera {
            Some(v) if v < 0.0 => {
                let _ = write!(o, r#" w:hanging="{}""#, tw(-v));
            }
            Some(v) => {
                let _ = write!(o, r#" w:firstLine="{}""#, tw(v));
            }
            None => {}
        }
        o.push_str("/>");
    }
    if let Some(a) = p.alineacion {
        let v = match a {
            Alineacion::Izquierda => "left",
            Alineacion::Centro => "center",
            Alineacion::Derecha => "right",
            Alineacion::Justificada => "both",
        };
        let _ = write!(o, r#"<w:jc w:val="{v}"/>"#);
    }
}

fn texto_run(t: &str, e: &EstiloCar, o: &mut String) {
    if t.is_empty() {
        return;
    }
    o.push_str("<w:r>");
    rpr(e, o);
    // Los saltos de renglón dentro de un tramo, como <w:br/>.
    for (i, trozo) in t.split('\n').enumerate() {
        if i > 0 {
            o.push_str("<w:br/>");
        }
        for (j, t2) in trozo.split('\t').enumerate() {
            if j > 0 {
                o.push_str("<w:tab/>");
            }
            if !t2.is_empty() {
                let _ = write!(o, r#"<w:t xml:space="preserve">{}</w:t>"#, esc(t2));
            }
        }
    }
    o.push_str("</w:r>");
}

fn imagen_xml(img: &Imagen, parte: &mut Parte, o: &mut String) {
    let rid = parte.imagen(&img.datos);
    *parte.id_dibujo += 1;
    let id = *parte.id_dibujo;
    let (cx, cy) = (
        emu(img.ancho.clamp(1.0, 5000.0)),
        emu(img.alto.clamp(1.0, 5000.0)),
    );
    let _ = write!(
        o,
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Imagen {id}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{id}" name="Imagen {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    );
}

fn campo(instr: &str, e: &EstiloCar, muestra: &str, o: &mut String) {
    let mut r = String::new();
    rpr(e, &mut r);
    let _ = write!(
        o,
        r#"<w:r>{r}<w:fldChar w:fldCharType="begin"/></w:r><w:r>{r}<w:instrText xml:space="preserve"> {instr} </w:instrText></w:r><w:r>{r}<w:fldChar w:fldCharType="separate"/></w:r><w:r>{r}<w:t>{muestra}</w:t></w:r><w:r>{r}<w:fldChar w:fldCharType="end"/></w:r>"#
    );
}

fn lineas(v: &[Linea], parte: &mut Parte, o: &mut String) {
    for l in v {
        match l {
            Linea::Texto(t, e) => texto_run(t, e, o),
            Linea::Tab(e) => {
                o.push_str("<w:r>");
                rpr(e, o);
                o.push_str("<w:tab/></w:r>");
            }
            Linea::Salto => o.push_str("<w:r><w:br/></w:r>"),
            Linea::SaltoPagina => o.push_str(r#"<w:r><w:br w:type="page"/></w:r>"#),
            Linea::Imagen(i) => imagen_xml(i, parte, o),
            Linea::Enlace(url, c) => {
                if let Some(ancla) = url.strip_prefix('#') {
                    let _ = write!(o, r#"<w:hyperlink w:anchor="{}">"#, esc(ancla));
                } else {
                    let url: String = url.chars().filter(|c| !c.is_control()).take(2000).collect();
                    let id = parte.rel("http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink", &url, true);
                    let _ = write!(o, r#"<w:hyperlink r:id="{id}">"#);
                }
                lineas(c, parte, o);
                o.push_str("</w:hyperlink>");
            }
            Linea::NumPagina(e) => campo("PAGE", e, "1", o),
            Linea::NumPaginas(e) => campo("NUMPAGES", e, "1", o),
        }
    }
}

fn parrafo(p: &Parrafo, doc: &Doc, parte: &mut Parte, o: &mut String, sect: Option<&str>) {
    o.push_str("<w:p><w:pPr>");
    if let Some(n) = p.titulo {
        let _ = write!(o, r#"<w:pStyle w:val="Heading{}"/>"#, n.clamp(1, 6));
    } else if let Some(c) = &p.clase {
        let _ = write!(o, r#"<w:pStyle w:val="{}"/>"#, id_clase(c));
    } else if p.lista.is_some() {
        o.push_str(r#"<w:pStyle w:val="ListParagraph"/>"#);
    }
    if let Some((l, n)) = p.lista
        && l < doc.listas.len()
    {
        let _ = write!(
            o,
            r#"<w:numPr><w:ilvl w:val="{}"/><w:numId w:val="{}"/></w:numPr>"#,
            n.min(8),
            l + 1
        );
    }
    ppr_cuerpo(&p.estilo, o);
    rpr(&p.car, o);
    if let Some(s) = sect {
        o.push_str(s);
    }
    o.push_str("</w:pPr>");
    lineas(&p.contenido, parte, o);
    o.push_str("</w:p>");
}

/// Un nombre de estilo como identificador de Word.
fn id_clase(c: &str) -> String {
    let s: String = c
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(40)
        .collect();
    format!("Clase{s}")
}

fn clases(v: &[Bloque], o: &mut Vec<String>) {
    for b in v {
        match b {
            Bloque::Parrafo(p) => {
                if let Some(c) = &p.clase
                    && p.titulo.is_none()
                {
                    let id = id_clase(c);
                    if !o.contains(&id) && o.len() < 2000 {
                        o.push(id);
                    }
                }
            }
            Bloque::Tabla(t) => t
                .filas
                .iter()
                .flat_map(|f| &f.celdas)
                .for_each(|c| clases(&c.bloques, o)),
        }
    }
}

fn tabla(t: &Tabla, doc: &Doc, parte: &mut Parte, o: &mut String, prof: usize) {
    let ncol = t
        .anchos
        .len()
        .max(
            t.filas
                .iter()
                .map(|f| {
                    f.celdas
                        .iter()
                        .map(|c| c.columnas.max(1) as usize)
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(1),
        )
        .max(1);
    let mut anchos = t.anchos.clone();
    let media = if anchos.is_empty() {
        450.0 / ncol as f32
    } else {
        anchos.iter().sum::<f32>() / anchos.len() as f32
    };
    anchos.resize(ncol, media.max(10.0));
    let total: f32 = anchos.iter().sum();
    let _ = write!(
        o,
        r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/>"#,
        tw(total)
    );
    match t.alineacion {
        Some(Alineacion::Centro) => o.push_str(r#"<w:jc w:val="center"/>"#),
        Some(Alineacion::Derecha) => o.push_str(r#"<w:jc w:val="right"/>"#),
        _ => {}
    }
    if t.sangria != 0.0 {
        let _ = write!(o, r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, tw(t.sangria));
    }
    o.push_str("<w:tblBorders>");
    for n in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        borde(
            n,
            &Some(t.bordes.unwrap_or(Borde {
                grosor: 0.0,
                color: [0, 0, 0],
                tipo: TipoLinea::Simple,
            })),
            o,
        );
    }
    o.push_str(r#"</w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="0000"/></w:tblPr><w:tblGrid>"#);
    for a in &anchos {
        let _ = write!(o, r#"<w:gridCol w:w="{}"/>"#, tw(*a));
    }
    o.push_str("</w:tblGrid>");
    for f in &t.filas {
        o.push_str("<w:tr>");
        if f.alto.is_some() || f.cabecera {
            o.push_str("<w:trPr>");
            if let Some((a, ex)) = f.alto {
                let _ = write!(
                    o,
                    r#"<w:trHeight w:val="{}" w:hRule="{}"/>"#,
                    tw(a).clamp(0, 31680),
                    if ex { "exact" } else { "atLeast" }
                );
            }
            if f.cabecera {
                o.push_str("<w:tblHeader/>");
            }
            o.push_str("</w:trPr>");
        }
        let mut col = 0usize;
        for c in &f.celdas {
            let span = (c.columnas.max(1) as usize).min(ncol.saturating_sub(col).max(1));
            let ancho: f32 = anchos.iter().skip(col).take(span).sum();
            col += span;
            let _ = write!(
                o,
                r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#,
                tw(ancho)
            );
            if span > 1 {
                let _ = write!(o, r#"<w:gridSpan w:val="{span}"/>"#);
            }
            match c.combinar_v {
                Some(true) => o.push_str(r#"<w:vMerge w:val="restart"/>"#),
                Some(false) => o.push_str("<w:vMerge/>"),
                None => {}
            }
            if c.bordes.iter().any(|b| b.is_some()) {
                o.push_str("<w:tcBorders>");
                borde("top", &c.bordes[0], o);
                borde("left", &c.bordes[1], o);
                borde("bottom", &c.bordes[2], o);
                borde("right", &c.bordes[3], o);
                o.push_str("</w:tcBorders>");
            }
            if let Some(f) = c.fondo {
                let _ = write!(
                    o,
                    r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
                    hex(f)
                );
            }
            if let Some(m) = c.margenes {
                let _ = write!(
                    o,
                    r#"<w:tcMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/><w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tcMar>"#,
                    tw(m[0]).max(0),
                    tw(m[1]).max(0),
                    tw(m[2]).max(0),
                    tw(m[3]).max(0)
                );
            }
            match c.vertical {
                Vertical::Centro => o.push_str(r#"<w:vAlign w:val="center"/>"#),
                Vertical::Abajo => o.push_str(r#"<w:vAlign w:val="bottom"/>"#),
                _ => {}
            }
            o.push_str("</w:tcPr>");
            bloques(&c.bloques, doc, parte, o, prof + 1);
            // Una celda acaba siempre en un párrafo.
            if !matches!(c.bloques.last(), Some(Bloque::Parrafo(_))) {
                o.push_str("<w:p/>");
            }
            o.push_str("</w:tc>");
        }
        if f.celdas.is_empty() {
            let _ = write!(
                o,
                r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/><w:gridSpan w:val="{ncol}"/></w:tcPr><w:p/></w:tc>"#,
                tw(total)
            );
        }
        o.push_str("</w:tr>");
    }
    o.push_str("</w:tbl>");
}

fn bloques(v: &[Bloque], doc: &Doc, parte: &mut Parte, o: &mut String, prof: usize) {
    for b in v {
        match b {
            Bloque::Parrafo(p) => parrafo(p, doc, parte, o, None),
            // Tablas anidadas demasiado hondo: solo su texto.
            Bloque::Tabla(t) if prof > 12 => {
                for f in &t.filas {
                    for c in &f.celdas {
                        bloques(&c.bloques, doc, parte, o, prof);
                    }
                }
            }
            Bloque::Tabla(t) => tabla(t, doc, parte, o, prof),
        }
    }
}

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;

fn estilos_xml(doc: &Doc) -> String {
    let mut o = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {NS}><w:docDefaults><w:rPrDefault>"#
    );
    let mut car = doc.car.clone();
    if car.fuente.is_none() {
        car.fuente = Some("Times New Roman".into());
    }
    if car.tam.is_none() {
        car.tam = Some(12.0);
    }
    let mut r = String::new();
    rpr(&car, &mut r);
    if r.is_empty() {
        r.push_str("<w:rPr/>");
    }
    o.push_str(&r);
    o.push_str("</w:rPrDefault><w:pPrDefault><w:pPr>");
    let mut par = doc.par.clone();
    if par.antes.is_none() {
        par.antes = Some(0.0);
    }
    if par.despues.is_none() {
        par.despues = Some(0.0);
    }
    if par.interlineado.is_none() {
        par.interlineado = Some(Interlineado::Multiple(1.0));
    }
    ppr_cuerpo(&par, &mut o);
    o.push_str(r#"</w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:semiHidden/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:semiHidden/></w:style><w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/></w:style>"#);
    let mut cl = Vec::new();
    clases(&doc.bloques, &mut cl);
    clases(&doc.pagina.cabecera, &mut cl);
    clases(&doc.pagina.pie, &mut cl);
    for c in cl {
        let _ = write!(
            o,
            r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="{c}"><w:name w:val="{c}"/><w:basedOn w:val="Normal"/></w:style>"#
        );
    }
    for n in 1..=6u8 {
        let _ = write!(
            o,
            r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr>"#
        );
        let t = doc.titulos.get(n as usize - 1);
        if let Some(t) = t {
            ppr_cuerpo(&t.par, &mut o);
        }
        let _ = write!(o, r#"<w:outlineLvl w:val="{}"/></w:pPr>"#, n - 1);
        if let Some(t) = t {
            rpr(&t.car, &mut o);
        }
        o.push_str("</w:style>");
    }
    o.push_str("</w:styles>");
    o
}

fn numeracion_xml(doc: &Doc) -> String {
    let mut o =
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {NS}>"#);
    for (i, l) in doc.listas.iter().enumerate() {
        let _ = write!(
            o,
            r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="hybridMultilevel"/>"#
        );
        for (n, nv) in l.niveles.iter().take(9).enumerate() {
            let texto: String = nv
                .texto
                .chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect();
            let _ = write!(
                o,
                r#"<w:lvl w:ilvl="{n}"><w:start w:val="{}"/><w:numFmt w:val="{}"/><w:lvlText w:val="{}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{}" w:hanging="{}"/></w:pPr>"#,
                nv.inicio,
                esc(&nv.formato),
                esc(&texto),
                tw(nv.sangria),
                tw(nv.colgante).max(0)
            );
            let mut car = nv.car.clone();
            if nv.fuente.is_some() {
                car.fuente = nv.fuente.clone();
            }
            rpr(&car, &mut o);
            o.push_str("</w:lvl>");
        }
        o.push_str("</w:abstractNum>");
    }
    for i in 0..doc.listas.len() {
        let _ = write!(
            o,
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="{i}"/></w:num>"#,
            i + 1
        );
    }
    o.push_str("</w:numbering>");
    o
}

/// Escribe el documento como `.docx`.
pub fn escribir(doc: &Doc) -> Result<Vec<u8>, String> {
    let mut medios: Vec<(String, Vec<u8>)> = Vec::new();
    let mut id_dibujo = 0u32;
    let mut z = Zip::nuevo();

    // Cabecera y pie.
    let mut sect_refs = String::new();
    let mut partes_extra: Vec<(String, String)> = Vec::new();
    let mut rels_doc: Vec<(String, String, String, bool)> = Vec::new();
    for (nombre, bl, raiz, tipo) in [
        ("header1.xml", &doc.pagina.cabecera, "hdr", "header"),
        ("footer1.xml", &doc.pagina.pie, "ftr", "footer"),
    ] {
        if bl.is_empty() {
            continue;
        }
        let mut parte = Parte {
            rels: Vec::new(),
            medios: &mut medios,
            id_dibujo: &mut id_dibujo,
        };
        let mut o =
            format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{raiz} {NS}>"#);
        bloques(bl, doc, &mut parte, &mut o, 0);
        if !matches!(bl.last(), Some(Bloque::Parrafo(_))) {
            o.push_str("<w:p/>");
        }
        let _ = write!(o, "</w:{raiz}>");
        if !parte.rels.is_empty() {
            partes_extra.push((format!("word/_rels/{nombre}.rels"), parte.rels_xml()));
        }
        partes_extra.push((format!("word/{nombre}"), o));
        let id = format!("rIdH{}", rels_doc.len() + 1);
        rels_doc.push((
            id.clone(),
            format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{tipo}"),
            nombre.into(),
            false,
        ));
        let _ = write!(
            sect_refs,
            r#"<w:{tipo}Reference w:type="default" r:id="{id}"/>"#
        );
    }

    let pg = &doc.pagina;
    let (ancho, alto) = (pg.ancho.clamp(72.0, 1584.0), pg.alto.clamp(72.0, 1584.0));
    let mut sect = format!(
        r#"<w:sectPr>{sect_refs}<w:pgSz w:w="{}" w:h="{}"{}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#,
        tw(ancho),
        tw(alto),
        if ancho > alto {
            r#" w:orient="landscape""#
        } else {
            ""
        },
        tw(pg.margenes[0].clamp(0.0, alto / 3.0)),
        tw(pg.margenes[1].clamp(0.0, ancho / 3.0)),
        tw(pg.margenes[2].clamp(0.0, alto / 3.0)),
        tw(pg.margenes[3].clamp(0.0, ancho / 3.0)),
        tw(pg.dist_cabecera.clamp(0.0, alto / 3.0)),
        tw(pg.dist_pie.clamp(0.0, alto / 3.0)),
    );
    if pg.columnas > 1 {
        let _ = write!(
            sect,
            r#"<w:cols w:num="{}" w:space="708"/>"#,
            pg.columnas.min(10)
        );
    }
    sect.push_str("</w:sectPr>");

    let mut parte = Parte {
        rels: rels_doc,
        medios: &mut medios,
        id_dibujo: &mut id_dibujo,
    };
    let mut o = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>"#
    );
    bloques(&doc.bloques, doc, &mut parte, &mut o, 0);
    o.push_str(&sect);
    o.push_str("</w:body></w:document>");
    parte.rels.push((
        "rIdS1".into(),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles".into(),
        "styles.xml".into(),
        false,
    ));
    parte.rels.push((
        "rIdS2".into(),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings".into(),
        "settings.xml".into(),
        false,
    ));
    if !doc.listas.is_empty() {
        parte.rels.push((
            "rIdS3".into(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering".into(),
            "numbering.xml".into(),
            false,
        ));
    }
    let rels = parte.rels_xml();

    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
    );
    let mut exts: Vec<&str> = Vec::new();
    for (_, d) in medios.iter() {
        let (e, m) = tipo_imagen(d);
        if !exts.contains(&e) {
            exts.push(e);
            let _ = write!(ct, r#"<Default Extension="{e}" ContentType="{m}"/>"#);
        }
    }
    ct.push_str(r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    if !doc.listas.is_empty() {
        ct.push_str(r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#);
    }
    for (n, _) in &partes_extra {
        if n.ends_with(".rels") {
            continue;
        }
        let t = if n.contains("header") {
            "header"
        } else {
            "footer"
        };
        let _ = write!(
            ct,
            r#"<Override PartName="/{n}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{t}+xml"/>"#
        );
    }
    ct.push_str("</Types>");

    z.texto("[Content_Types].xml", &ct)?;
    z.texto("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#)?;
    z.texto(
        "docProps/core.xml",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>Universal Converter PROMAX</dc:creator></cp:coreProperties>"#,
            esc(doc.titulo.as_deref().unwrap_or(""))
        ),
    )?;
    z.texto("word/document.xml", &o)?;
    z.texto("word/_rels/document.xml.rels", &rels)?;
    z.texto("word/styles.xml", &estilos_xml(doc))?;
    z.texto("word/settings.xml", &format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {NS}><w:defaultTabStop w:val="708"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#))?;
    if !doc.listas.is_empty() {
        z.texto("word/numbering.xml", &numeracion_xml(doc))?;
    }
    for (n, x) in &partes_extra {
        z.texto(n, x)?;
    }
    for (n, d) in &medios {
        z.binario(&format!("word/{n}"), d)?;
    }
    z.fin()
}
