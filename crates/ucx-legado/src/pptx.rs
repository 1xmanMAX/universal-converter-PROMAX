//! **Diapositivas a PowerPoint** (PresentationML escrito a mano): tamaño, fondo, cuadros de
//! texto en su sitio con su letra, formas predefinidas con relleno y línea, e imágenes. Lo usan
//! los lectores de ODP y de PowerPoint 97.

use std::fmt::Write as _;

use crate::docx::esc;
use crate::modelo::*;
use crate::zipw::Zip;

/// Una forma de una diapositiva. Medidas en puntos.
#[derive(Debug, Clone, Default)]
pub struct Forma {
    pub x: f32,
    pub y: f32,
    pub ancho: f32,
    pub alto: f32,
    /// Giro en grados (horario).
    pub giro: f32,
    /// Geometría predefinida de DrawingML (`rect`, `ellipse`, `roundRect`, `line`...).
    pub geometria: String,
    pub relleno: Option<Rgb>,
    /// Color y grosor de la línea.
    pub linea: Option<(Rgb, f32)>,
    pub imagen: Option<Vec<u8>>,
    pub parrafos: Vec<ParrafoD>,
    pub ancla: Vertical,
    /// Márgenes internos: izquierda, arriba, derecha, abajo.
    pub margenes: [f32; 4],
    pub ajustar: bool,
    pub voltear_h: bool,
    pub voltear_v: bool,
}

/// Un párrafo de un cuadro de texto.
#[derive(Debug, Clone, Default)]
pub struct ParrafoD {
    pub alineacion: Option<Alineacion>,
    pub sangria: f32,
    pub primera: f32,
    pub antes: Option<f32>,
    pub despues: Option<f32>,
    /// Interlineado proporcional (1.0 = sencillo).
    pub interlineado: Option<f32>,
    /// Viñeta: (carácter, fuente, color).
    pub vineta: Option<(String, Option<String>, Option<Rgb>)>,
    /// Numeración automática (`arabicPeriod`...) y su inicio.
    pub numeracion: Option<(String, u32)>,
    pub tramos: Vec<Linea>,
    /// Formato de la marca de fin (el alto de un párrafo vacío).
    pub car: EstiloCar,
}

#[derive(Debug, Clone, Default)]
pub struct Diapositiva {
    pub fondo: Option<Rgb>,
    pub formas: Vec<Forma>,
    pub notas: String,
}

#[derive(Debug, Clone)]
pub struct Presentacion {
    pub ancho: f32,
    pub alto: f32,
    pub diapositivas: Vec<Diapositiva>,
    pub titulo: Option<String>,
}

fn emu(pt: f32) -> i64 {
    (pt.clamp(-50_000.0, 50_000.0) * 12700.0).round() as i64
}

fn hex(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

struct Rels {
    v: Vec<(String, String, String, bool)>,
}

impl Rels {
    fn rel(&mut self, tipo: &str, destino: &str, externo: bool) -> String {
        if let Some(r) = self.v.iter().find(|r| r.1 == tipo && r.2 == destino) {
            return r.0.clone();
        }
        let id = format!("rId{}", self.v.len() + 1);
        self.v
            .push((id.clone(), tipo.into(), destino.into(), externo));
        id
    }
    fn xml(&self) -> String {
        let mut s = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (id, t, d, e) in &self.v {
            let _ = write!(
                s,
                r#"<Relationship Id="{id}" Type="{t}" Target="{}"{}/>"#,
                esc(d),
                if *e { r#" TargetMode="External""# } else { "" }
            );
        }
        s.push_str("</Relationships>");
        s
    }
}

const R_IMG: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const R_LINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

fn rpr(e: &EstiloCar, etiqueta: &str, enlace: Option<&str>, o: &mut String) {
    let _ = write!(o, r#"<a:{etiqueta} lang="es-ES""#);
    if let Some(t) = e.tam {
        let _ = write!(
            o,
            r#" sz="{}""#,
            (t * 100.0).round().clamp(100.0, 400_000.0) as i64
        );
    }
    if let Some(b) = e.negrita {
        let _ = write!(o, r#" b="{}""#, b as u8);
    }
    if let Some(b) = e.cursiva {
        let _ = write!(o, r#" i="{}""#, b as u8);
    }
    if let Some(u) = e.subrayado {
        let _ = write!(o, r#" u="{}""#, if u { "sng" } else { "none" });
    }
    if let Some(s) = e.tachado {
        let _ = write!(
            o,
            r#" strike="{}""#,
            if s { "sngStrike" } else { "noStrike" }
        );
    }
    if e.mayusculas {
        o.push_str(r#" cap="all""#);
    } else if e.versalitas {
        o.push_str(r#" cap="small""#);
    }
    match e.vertical {
        1 => o.push_str(r#" baseline="30000""#),
        -1 => o.push_str(r#" baseline="-25000""#),
        _ => {}
    }
    if let Some(s) = e.espaciado {
        let _ = write!(o, r#" spc="{}""#, (s * 100.0).round() as i64);
    }
    o.push('>');
    if let Some(c) = e.color {
        let _ = write!(
            o,
            r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#,
            hex(c)
        );
    }
    if let Some(c) = e.fondo {
        let _ = write!(
            o,
            r#"<a:highlight><a:srgbClr val="{}"/></a:highlight>"#,
            hex(c)
        );
    }
    if let Some(f) = &e.fuente {
        let f = esc(f);
        let _ = write!(
            o,
            r#"<a:latin typeface="{f}"/><a:ea typeface="{f}"/><a:cs typeface="{f}"/>"#
        );
    }
    if let Some(url) = enlace {
        o.push_str(url);
    }
    let _ = write!(o, "</a:{etiqueta}>");
}

fn tramos(v: &[Linea], rels: &mut Rels, enlace: Option<&str>, o: &mut String) {
    for l in v {
        match l {
            Linea::Texto(t, e) => {
                for (i, trozo) in t.split('\n').enumerate() {
                    if i > 0 {
                        o.push_str("<a:br/>");
                    }
                    if trozo.is_empty() {
                        continue;
                    }
                    o.push_str("<a:r>");
                    rpr(e, "rPr", enlace, o);
                    let _ = write!(o, "<a:t>{}</a:t></a:r>", esc(trozo));
                }
            }
            Linea::Tab(e) => {
                o.push_str("<a:r>");
                rpr(e, "rPr", enlace, o);
                o.push_str("<a:t>\t</a:t></a:r>");
            }
            Linea::Salto | Linea::SaltoPagina => o.push_str("<a:br/>"),
            Linea::Enlace(url, c) => {
                let url: String = url.chars().filter(|c| !c.is_control()).take(2000).collect();
                let id = rels.rel(R_LINK, &url, true);
                let h = format!(r#"<a:hlinkClick r:id="{id}"/>"#);
                tramos(c, rels, Some(&h), o);
            }
            Linea::NumPagina(e) => {
                let _ = write!(
                    o,
                    r#"<a:fld id="{{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}}" type="slidenum">"#
                );
                rpr(e, "rPr", None, o);
                o.push_str("<a:t>‹#›</a:t></a:fld>");
            }
            Linea::NumPaginas(_) | Linea::Imagen(_) => {}
        }
    }
}

fn cuerpo_texto(f: &Forma, rels: &mut Rels, o: &mut String) {
    let anchor = match f.ancla {
        Vertical::Arriba => "t",
        Vertical::Centro => "ctr",
        Vertical::Abajo => "b",
    };
    let m = f.margenes;
    let _ = write!(
        o,
        r#"<p:txBody><a:bodyPr wrap="{}" lIns="{}" tIns="{}" rIns="{}" bIns="{}" anchor="{anchor}" rtlCol="0"><a:noAutofit/></a:bodyPr><a:lstStyle/>"#,
        if f.ajustar { "square" } else { "none" },
        emu(m[0].max(0.0)),
        emu(m[1].max(0.0)),
        emu(m[2].max(0.0)),
        emu(m[3].max(0.0))
    );
    if f.parrafos.is_empty() {
        o.push_str("<a:p/>");
    }
    for p in &f.parrafos {
        o.push_str("<a:p><a:pPr");
        if p.sangria != 0.0 {
            let _ = write!(o, r#" marL="{}""#, emu(p.sangria));
        }
        if p.primera != 0.0 {
            let _ = write!(o, r#" indent="{}""#, emu(p.primera));
        }
        if let Some(a) = p.alineacion {
            let _ = write!(
                o,
                r#" algn="{}""#,
                match a {
                    Alineacion::Izquierda => "l",
                    Alineacion::Centro => "ctr",
                    Alineacion::Derecha => "r",
                    Alineacion::Justificada => "just",
                }
            );
        }
        o.push('>');
        if let Some(i) = p.interlineado {
            let _ = write!(
                o,
                r#"<a:lnSpc><a:spcPct val="{}"/></a:lnSpc>"#,
                (i * 100_000.0).round().clamp(10_000.0, 1_000_000.0) as i64
            );
        }
        if let Some(a) = p.antes {
            let _ = write!(
                o,
                r#"<a:spcBef><a:spcPts val="{}"/></a:spcBef>"#,
                (a * 100.0).round().clamp(0.0, 158_400.0) as i64
            );
        }
        if let Some(a) = p.despues {
            let _ = write!(
                o,
                r#"<a:spcAft><a:spcPts val="{}"/></a:spcAft>"#,
                (a * 100.0).round().clamp(0.0, 158_400.0) as i64
            );
        }
        match (&p.vineta, &p.numeracion) {
            (Some((c, fuente, color)), _) => {
                if let Some(col) = color {
                    let _ = write!(o, r#"<a:buClr><a:srgbClr val="{}"/></a:buClr>"#, hex(*col));
                }
                if let Some(f) = fuente {
                    let _ = write!(o, r#"<a:buFont typeface="{}"/>"#, esc(f));
                }
                let c: String = c.chars().filter(|c| !c.is_control()).take(1).collect();
                let _ = write!(
                    o,
                    r#"<a:buChar char="{}"/>"#,
                    esc(if c.is_empty() { "•" } else { &c })
                );
            }
            (None, Some((t, ini))) => {
                let _ = write!(
                    o,
                    r#"<a:buAutoNum type="{}" startAt="{}"/>"#,
                    esc(t),
                    (*ini).clamp(1, 32767)
                );
            }
            _ => o.push_str("<a:buNone/>"),
        }
        o.push_str("</a:pPr>");
        tramos(&p.tramos, rels, None, o);
        rpr(&p.car, "endParaRPr", None, o);
        o.push_str("</a:p>");
    }
    o.push_str("</p:txBody>");
}

fn forma_xml(f: &Forma, id: usize, rels: &mut Rels, medios: &mut Vec<Vec<u8>>, o: &mut String) {
    let rot = if f.giro != 0.0 {
        format!(
            r#" rot="{}""#,
            ((f.giro.rem_euclid(360.0)) * 60000.0).round() as i64
        )
    } else {
        String::new()
    };
    let flip = format!(
        "{}{}",
        if f.voltear_h { r#" flipH="1""# } else { "" },
        if f.voltear_v { r#" flipV="1""# } else { "" }
    );
    let xfrm = format!(
        r#"<a:xfrm{rot}{flip}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#,
        emu(f.x),
        emu(f.y),
        emu(f.ancho.max(0.0)),
        emu(f.alto.max(0.0))
    );
    if let Some(img) = &f.imagen {
        let k = match medios.iter().position(|m| m == img) {
            Some(k) => k,
            None => {
                medios.push(img.clone());
                medios.len() - 1
            }
        };
        let (ext, _) = tipo_imagen(img);
        let rid = rels.rel(R_IMG, &format!("../media/imagen{}.{ext}", k + 1), false);
        let _ = write!(
            o,
            r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Imagen {id}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#
        );
        if let Some((c, g)) = f.linea {
            let _ = write!(
                o,
                r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                emu(g),
                hex(c)
            );
        }
        o.push_str("</p:spPr></p:pic>");
        return;
    }
    let geom = if f.geometria.is_empty() {
        "rect"
    } else {
        &f.geometria
    };
    let caja = if f.relleno.is_none() && f.linea.is_none() && geom == "rect" {
        r#" txBox="1""#
    } else {
        ""
    };
    let _ = write!(
        o,
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Forma {id}"/><p:cNvSpPr{caja}/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst="{}"><a:avLst/></a:prstGeom>"#,
        esc(geom)
    );
    match f.relleno {
        Some(c) => {
            let _ = write!(
                o,
                r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#,
                hex(c)
            );
        }
        None => o.push_str("<a:noFill/>"),
    }
    match f.linea {
        Some((c, g)) => {
            let _ = write!(
                o,
                r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                emu(g.max(0.0)),
                hex(c)
            );
        }
        None => o.push_str("<a:ln><a:noFill/></a:ln>"),
    }
    o.push_str("</p:spPr>");
    cuerpo_texto(f, rels, o);
    o.push_str("</p:sp>");
}

const NS_P: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

const TEMA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;

/// Escribe la presentación como `.pptx`.
pub fn escribir(p: &Presentacion) -> Result<Vec<u8>, String> {
    let mut z = Zip::nuevo();
    let (cx, cy) = (
        emu(p.ancho.clamp(72.0, 4000.0)),
        emu(p.alto.clamp(72.0, 4000.0)),
    );
    let n = p.diapositivas.len().max(1);
    let mut medios: Vec<Vec<u8>> = Vec::new();
    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#,
    );
    let mut pres_rels = Rels { v: Vec::new() };
    pres_rels.rel(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster",
        "slideMasters/slideMaster1.xml",
        false,
    );
    let mut ids = String::new();
    let vacia = Diapositiva::default();
    for i in 0..n {
        let d = p.diapositivas.get(i).unwrap_or(&vacia);
        let mut rels = Rels { v: Vec::new() };
        rels.rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout",
            "../slideLayouts/slideLayout1.xml",
            false,
        );
        let mut o = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {NS_P}><p:cSld>"#
        );
        if let Some(f) = d.fondo {
            let _ = write!(
                o,
                r#"<p:bg><p:bgPr><a:solidFill><a:srgbClr val="{}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"#,
                hex(f)
            );
        }
        o.push_str(r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#);
        for (k, f) in d.formas.iter().take(5000).enumerate() {
            forma_xml(f, k + 2, &mut rels, &mut medios, &mut o);
        }
        o.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>");
        z.texto(&format!("ppt/slides/slide{}.xml", i + 1), &o)?;
        z.texto(
            &format!("ppt/slides/_rels/slide{}.xml.rels", i + 1),
            &rels.xml(),
        )?;
        let rid = pres_rels.rel(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide",
            &format!("slides/slide{}.xml", i + 1),
            false,
        );
        let _ = write!(ids, r#"<p:sldId id="{}" r:id="{rid}"/>"#, 256 + i);
        let _ = write!(
            ct,
            r#"<Override PartName="/ppt/slides/slide{}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#,
            i + 1
        );
    }
    pres_rels.rel(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
        "theme/theme1.xml",
        false,
    );
    let mut exts: Vec<&str> = Vec::new();
    for (k, m) in medios.iter().enumerate() {
        let (e, mime) = tipo_imagen(m);
        if !exts.contains(&e) {
            exts.push(e);
            let _ = write!(ct, r#"<Default Extension="{e}" ContentType="{mime}"/>"#);
        }
        z.binario(&format!("ppt/media/imagen{}.{e}", k + 1), m)?;
    }
    ct.push_str("</Types>");
    let master_id = pres_rels
        .v
        .iter()
        .find(|r| r.1.ends_with("/slideMaster"))
        .map(|r| r.0.clone())
        .unwrap_or_default();
    let pres = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation {NS_P} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="{master_id}"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="{cx}" cy="{cy}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle><a:defPPr><a:defRPr lang="es-ES"/></a:defPPr></p:defaultTextStyle></p:presentation>"#
    );
    z.texto("[Content_Types].xml", &ct)?;
    z.texto("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#)?;
    z.texto(
        "docProps/core.xml",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>Universal Converter PROMAX</dc:creator></cp:coreProperties>"#,
            esc(p.titulo.as_deref().unwrap_or(""))
        ),
    )?;
    z.texto("ppt/presentation.xml", &pres)?;
    z.texto("ppt/_rels/presentation.xml.rels", &pres_rels.xml())?;
    z.texto(
        "ppt/slideMasters/slideMaster1.xml",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldMaster {NS_P}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz="4400"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr sz="2800"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#
        ),
    )?;
    z.texto("ppt/slideMasters/_rels/slideMaster1.xml.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/></Relationships>"#)?;
    z.texto(
        "ppt/slideLayouts/slideLayout1.xml",
        &format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout {NS_P} type="blank" preserve="1"><p:cSld name="En blanco"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#),
    )?;
    z.texto("ppt/slideLayouts/_rels/slideLayout1.xml.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#)?;
    z.texto("ppt/theme/theme1.xml", TEMA)?;
    z.fin()
}
