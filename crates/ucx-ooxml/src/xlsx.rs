//! **Excel (`.xlsx`)** escrito a mano.
//!
//! Dos caminos:
//!
//! * [`libro_a_xlsx`]: un escritor genérico a partir de un [`Libro`] sencillo (hojas con celdas,
//!   anchos, altos y combinaciones). Lo usan todos los que exportan a Excel (de un PDF, de un
//!   `.xls` antiguo, de un cronograma, de un presupuesto). Los estilos se deduplican (fuentes,
//!   rellenos, bordes, formatos de número y `xf`) y los textos van a `sharedStrings`.
//! * [`documento_a_xlsx`]: PDF → Excel. Cada hoja del documento es una hoja de cálculo
//!   («Página N»); sus tablas (con líneas o sin ellas) se apilan con una fila en blanco entre
//!   ellas y los párrafos sueltos van en la columna A, en orden de lectura, para no perder nada.
//!   Las columnas de todas las tablas de la hoja se unen en una sola rejilla (anchos
//!   proporcionales); una celda que abarca varias columnas de esa rejilla se combina. Los textos
//!   que son números («1,234.56», «1.234,56», «S/ 1 200.00», «15%», «(300.00)») se guardan como
//!   número con un formato que se ve igual; las fechas «dd/mm/aaaa», como fecha.

use std::collections::HashMap;
use std::fmt::Write as _;

use ucx_modelo::{Alineacion, Bloque, Color, Documento, Parrafo, Tabla, hex};

use crate::esc;
use crate::paquete::{Paquete, R_DOC, R_ESTILOS, Relaciones, propiedades};

// ───────────────────────────── el modelo ─────────────────────────────

/// Un libro de Excel para escribir.
#[derive(Debug, Clone, Default)]
pub struct Libro {
    pub hojas: Vec<HojaXlsx>,
}

/// Una hoja de cálculo. Filas y columnas desde 0.
#[derive(Debug, Clone, Default)]
pub struct HojaXlsx {
    /// Se limpia al escribir (31 caracteres, sin `[]:*?/\`, sin repetir).
    pub nombre: String,
    pub celdas: Vec<CeldaXlsx>,
    /// (columna, ancho en caracteres de Excel). Ver [`ancho_de_puntos`].
    pub anchos: Vec<(u32, f32)>,
    /// (fila, alto en puntos).
    pub altos: Vec<(u32, f32)>,
    /// (fila0, col0, fila1, col1), inclusivos.
    pub combinadas: Vec<(u32, u32, u32, u32)>,
    /// Hoja oculta.
    pub oculta: bool,
    /// Hoja de derecha a izquierda (la columna A a la derecha: árabe, hebreo).
    pub derecha_a_izquierda: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CeldaXlsx {
    pub fila: u32,
    pub col: u32,
    pub valor: ValorXlsx,
    pub estilo: EstiloXlsx,
}

impl CeldaXlsx {
    pub fn nueva(fila: u32, col: u32, valor: ValorXlsx) -> CeldaXlsx {
        CeldaXlsx { fila, col, valor, estilo: EstiloXlsx::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum ValorXlsx {
    Texto(String),
    Numero(f64),
    /// Número de serie de Excel (sistema 1900). Sin formato propio va con `dd/mm/yyyy`.
    Fecha(f64),
    /// Fórmula (sin el `=`) y su resultado numérico guardado, si se sabe.
    Formula(String, Option<f64>),
    /// Fórmula cuyo resultado guardado es un texto.
    FormulaTexto(String, String),
    Logico(bool),
    /// Un error (`#N/A`, `#DIV/0!`...).
    Error(String),
    /// Solo estilo (bordes, fondo).
    #[default]
    Vacio,
}

/// Cómo se traza un lado del borde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EstiloBorde {
    Pelo,
    #[default]
    Fino,
    Medio,
    Grueso,
    Doble,
    Punteado,
    Discontinuo,
    RayaPunto,
    RayaPuntoPunto,
    MedioDiscontinuo,
    MedioRayaPunto,
    MedioRayaPuntoPunto,
    RayaPuntoInclinada,
}

impl EstiloBorde {
    fn xml(self) -> &'static str {
        match self {
            EstiloBorde::Pelo => "hair",
            EstiloBorde::Fino => "thin",
            EstiloBorde::Medio => "medium",
            EstiloBorde::Grueso => "thick",
            EstiloBorde::Doble => "double",
            EstiloBorde::Punteado => "dotted",
            EstiloBorde::Discontinuo => "dashed",
            EstiloBorde::RayaPunto => "dashDot",
            EstiloBorde::RayaPuntoPunto => "dashDotDot",
            EstiloBorde::MedioDiscontinuo => "mediumDashed",
            EstiloBorde::MedioRayaPunto => "mediumDashDot",
            EstiloBorde::MedioRayaPuntoPunto => "mediumDashDotDot",
            EstiloBorde::RayaPuntoInclinada => "slantDashDot",
        }
    }

    /// El estilo que corresponde a un grosor en puntos.
    pub fn de_grosor(g: f32) -> EstiloBorde {
        if g >= 2.25 {
            EstiloBorde::Grueso
        } else if g >= 1.25 {
            EstiloBorde::Medio
        } else {
            EstiloBorde::Fino
        }
    }
}

/// Un lado del borde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineaXlsx {
    pub estilo: EstiloBorde,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HorizontalXlsx {
    #[default]
    General,
    Izquierda,
    Centro,
    Derecha,
    Justificada,
    Rellenar,
    CentroSeleccion,
    Distribuida,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VerticalXlsx {
    Arriba,
    Centro,
    #[default]
    Abajo,
    Justificada,
    Distribuida,
}

/// El aspecto de una celda. Lo que va a `None`/`false` es lo de por defecto (Calibri 11, negro,
/// sin fondo ni borde, General).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EstiloXlsx {
    pub negrita: bool,
    pub cursiva: bool,
    pub subrayado: bool,
    pub tachado: bool,
    /// Tamaño de la letra en puntos.
    pub tam: Option<f32>,
    pub color: Option<Color>,
    pub fondo: Option<Color>,
    /// Arriba, derecha, abajo, izquierda (como [`ucx_modelo::Celda::bordes`]).
    pub borde: [Option<LineaXlsx>; 4],
    pub alineacion: HorizontalXlsx,
    pub vertical: VerticalXlsx,
    /// Ajustar texto (varias líneas).
    pub ajustar: bool,
    pub sangria: u8,
    /// Giro como en el XML: 0-90 contrarreloj, 91-180 = -1..-90, 255 apilado.
    pub giro: u16,
    /// Código de formato de Excel (`#,##0.00`, `dd/mm/yyyy`, `"S/ "#,##0.00`...).
    pub formato_numero: Option<String>,
    /// Familia de la letra (`None`: Calibri).
    pub familia: Option<String>,
}

/// Puntos a ancho de columna de Excel (caracteres del dígito de Calibri 11, 7 px a 96 ppp).
pub fn ancho_de_puntos(pt: f32) -> f32 {
    // px = pt·96/72; ancho = px / 7 (el relleno de 5 px ya va dentro de lo que se mide).
    let px = pt * 96.0 / 72.0;
    ((px / 7.0) * 256.0).round() / 256.0
}

/// Ancho de columna de Excel a puntos (la inversa de [`ancho_de_puntos`]).
pub fn puntos_de_ancho(ancho: f32) -> f32 {
    ancho * 7.0 * 72.0 / 96.0
}

// ───────────────────────────── el escritor ─────────────────────────────

const CT_LIBRO: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const CT_HOJA: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const CT_ESTILOS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
const CT_TEXTOS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";
const R_HOJA: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const R_TEXTOS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings";
const NS_HOJA: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// Los estilos ya deduplicados.
struct Estilos {
    formatos: Vec<(u32, String)>,
    mapa_formatos: HashMap<String, u32>,
    fuentes: Vec<String>,
    mapa_fuentes: HashMap<String, usize>,
    rellenos: Vec<String>,
    mapa_rellenos: HashMap<String, usize>,
    bordes: Vec<String>,
    mapa_bordes: HashMap<String, usize>,
    xfs: Vec<String>,
    mapa_xfs: HashMap<String, usize>,
    /// Del estilo (en Debug, que es estable) a su xf: el atajo de las celdas repetidas.
    cache: HashMap<String, usize>,
}

/// Los formatos integrados de Excel que no hace falta declarar.
fn formato_integrado(codigo: &str) -> Option<u32> {
    Some(match codigo {
        "General" | "general" => 0,
        "0" => 1,
        "0.00" => 2,
        "#,##0" => 3,
        "#,##0.00" => 4,
        "0%" => 9,
        "0.00%" => 10,
        "0.00E+00" => 11,
        "# ?/?" => 12,
        "# ??/??" => 13,
        "mm-dd-yy" => 14,
        "d-mmm-yy" => 15,
        "d-mmm" => 16,
        "mmm-yy" => 17,
        "h:mm AM/PM" => 18,
        "h:mm:ss AM/PM" => 19,
        "h:mm" => 20,
        "h:mm:ss" => 21,
        "m/d/yy h:mm" => 22,
        "#,##0 ;(#,##0)" => 37,
        "#,##0 ;[Red](#,##0)" => 38,
        "#,##0.00;(#,##0.00)" => 39,
        "#,##0.00;[Red](#,##0.00)" => 40,
        "mm:ss" => 45,
        "[h]:mm:ss" => 46,
        "mmss.0" => 47,
        "##0.0E+0" => 48,
        "@" => 49,
        _ => return None,
    })
}

fn color_xml(etiqueta: &str, c: Color) -> String {
    format!(r#"<{etiqueta} rgb="FF{}"/>"#, hex(c))
}

impl Estilos {
    fn nuevos() -> Estilos {
        let mut e = Estilos {
            formatos: Vec::new(),
            mapa_formatos: HashMap::new(),
            fuentes: Vec::new(),
            mapa_fuentes: HashMap::new(),
            rellenos: Vec::new(),
            mapa_rellenos: HashMap::new(),
            bordes: Vec::new(),
            mapa_bordes: HashMap::new(),
            xfs: Vec::new(),
            mapa_xfs: HashMap::new(),
            cache: HashMap::new(),
        };
        // Lo que Excel exige al principio: la fuente normal, los rellenos «none» y «gray125», el
        // borde vacío y el xf 0.
        let f = e.fuente(&EstiloXlsx::default());
        debug_assert_eq!(f, 0);
        e.rellenos.push(r#"<fill><patternFill patternType="none"/></fill>"#.into());
        e.rellenos.push(r#"<fill><patternFill patternType="gray125"/></fill>"#.into());
        e.bordes.push("<border><left/><right/><top/><bottom/><diagonal/></border>".into());
        e.mapa_bordes.insert(e.bordes[0].clone(), 0);
        let x = r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#.to_string();
        e.mapa_xfs.insert(x.clone(), 0);
        e.xfs.push(x);
        e
    }

    fn formato(&mut self, codigo: &str) -> u32 {
        if let Some(i) = formato_integrado(codigo) {
            return i;
        }
        if let Some(&i) = self.mapa_formatos.get(codigo) {
            return i;
        }
        let id = 164 + self.formatos.len() as u32;
        self.formatos.push((id, codigo.to_string()));
        self.mapa_formatos.insert(codigo.to_string(), id);
        id
    }

    fn fuente(&mut self, e: &EstiloXlsx) -> usize {
        let mut s = String::from("<font>");
        if e.negrita {
            s.push_str("<b/>");
        }
        if e.cursiva {
            s.push_str("<i/>");
        }
        if e.tachado {
            s.push_str("<strike/>");
        }
        if e.subrayado {
            s.push_str("<u/>");
        }
        let tam = e.tam.filter(|t| t.is_finite() && *t >= 1.0 && *t <= 409.0).unwrap_or(11.0);
        let _ = write!(s, r#"<sz val="{}"/>"#, (tam * 2.0).round() / 2.0);
        match e.color {
            Some(c) => s.push_str(&color_xml("color", c)),
            None => s.push_str(r#"<color theme="1"/>"#),
        }
        let familia = e.familia.as_deref().map(str::trim).filter(|f| !f.is_empty()).unwrap_or("Calibri");
        let _ = write!(s, r#"<name val="{}"/><family val="2"/>"#, esc(familia));
        if familia == "Calibri" {
            s.push_str(r#"<scheme val="minor"/>"#);
        }
        s.push_str("</font>");
        dedup(&mut self.fuentes, &mut self.mapa_fuentes, s)
    }

    fn relleno(&mut self, c: Option<Color>) -> usize {
        let Some(c) = c else { return 0 };
        let s = format!(r#"<fill><patternFill patternType="solid">{}<bgColor indexed="64"/></patternFill></fill>"#, color_xml("fgColor", c));
        if let Some(&i) = self.mapa_rellenos.get(&s) {
            return i;
        }
        self.rellenos.push(s.clone());
        self.mapa_rellenos.insert(s, self.rellenos.len() - 1);
        self.rellenos.len() - 1
    }

    fn borde(&mut self, b: &[Option<LineaXlsx>; 4]) -> usize {
        if b.iter().all(Option::is_none) {
            return 0;
        }
        let lado = |nombre: &str, l: Option<LineaXlsx>| match l {
            Some(l) => format!(r#"<{nombre} style="{}">{}</{nombre}>"#, l.estilo.xml(), color_xml("color", l.color)),
            None => format!("<{nombre}/>"),
        };
        // El orden del esquema: left, right, top, bottom, diagonal.
        let s = format!("<border>{}{}{}{}<diagonal/></border>", lado("left", b[3]), lado("right", b[1]), lado("top", b[0]), lado("bottom", b[2]));
        dedup(&mut self.bordes, &mut self.mapa_bordes, s)
    }

    /// El xf de un estilo (y el formato por defecto de las fechas).
    fn xf(&mut self, e: &EstiloXlsx, fecha: bool) -> usize {
        let clave = format!("{e:?}{fecha}");
        if let Some(&i) = self.cache.get(&clave) {
            return i;
        }
        let codigo = e.formato_numero.clone().or_else(|| fecha.then(|| "dd/mm/yyyy".to_string()));
        let num = codigo.as_deref().map(|c| self.formato(c)).unwrap_or(0);
        let fuente = self.fuente(e);
        let relleno = self.relleno(e.fondo);
        let borde = self.borde(&e.borde);
        let mut s = format!(r#"<xf numFmtId="{num}" fontId="{fuente}" fillId="{relleno}" borderId="{borde}" xfId="0""#);
        if num != 0 {
            s.push_str(r#" applyNumberFormat="1""#);
        }
        if fuente != 0 {
            s.push_str(r#" applyFont="1""#);
        }
        if relleno != 0 {
            s.push_str(r#" applyFill="1""#);
        }
        if borde != 0 {
            s.push_str(r#" applyBorder="1""#);
        }
        let mut al = String::new();
        let h = match e.alineacion {
            HorizontalXlsx::General => None,
            HorizontalXlsx::Izquierda => Some("left"),
            HorizontalXlsx::Centro => Some("center"),
            HorizontalXlsx::Derecha => Some("right"),
            HorizontalXlsx::Justificada => Some("justify"),
            HorizontalXlsx::Rellenar => Some("fill"),
            HorizontalXlsx::CentroSeleccion => Some("centerContinuous"),
            HorizontalXlsx::Distribuida => Some("distributed"),
        };
        if let Some(h) = h {
            let _ = write!(al, r#" horizontal="{h}""#);
        }
        let v = match e.vertical {
            VerticalXlsx::Abajo => None,
            VerticalXlsx::Arriba => Some("top"),
            VerticalXlsx::Centro => Some("center"),
            VerticalXlsx::Justificada => Some("justify"),
            VerticalXlsx::Distribuida => Some("distributed"),
        };
        if let Some(v) = v {
            let _ = write!(al, r#" vertical="{v}""#);
        }
        if e.giro != 0 && (e.giro <= 180 || e.giro == 255) {
            let _ = write!(al, r#" textRotation="{}""#, e.giro);
        }
        if e.ajustar {
            al.push_str(r#" wrapText="1""#);
        }
        if e.sangria > 0 {
            let _ = write!(al, r#" indent="{}""#, e.sangria.min(250));
        }
        if al.is_empty() {
            s.push_str("/>");
        } else {
            let _ = write!(s, r#" applyAlignment="1"><alignment{al}/></xf>"#);
        }
        let i = dedup(&mut self.xfs, &mut self.mapa_xfs, s);
        self.cache.insert(clave, i);
        i
    }

    fn xml(&self) -> String {
        let mut s = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#);
        if !self.formatos.is_empty() {
            let _ = write!(s, r#"<numFmts count="{}">"#, self.formatos.len());
            for (id, c) in &self.formatos {
                let _ = write!(s, r#"<numFmt numFmtId="{id}" formatCode="{}"/>"#, esc(c));
            }
            s.push_str("</numFmts>");
        }
        let lista = |s: &mut String, nombre: &str, v: &[String]| {
            let _ = write!(s, r#"<{nombre} count="{}">"#, v.len());
            for x in v {
                s.push_str(x);
            }
            let _ = write!(s, "</{nombre}>");
        };
        lista(&mut s, "fonts", &self.fuentes);
        lista(&mut s, "fills", &self.rellenos);
        lista(&mut s, "borders", &self.bordes);
        s.push_str(r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#);
        lista(&mut s, "cellXfs", &self.xfs);
        s.push_str(r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="0"/><tableStyles count="0" defaultTableStyle="TableStyleMedium2" defaultPivotStyle="PivotStyleLight16"/></styleSheet>"#);
        s
    }
}

fn dedup(v: &mut Vec<String>, m: &mut HashMap<String, usize>, s: String) -> usize {
    if let Some(&i) = m.get(&s) {
        return i;
    }
    v.push(s.clone());
    m.insert(s, v.len() - 1);
    v.len() - 1
}

/// Los textos compartidos.
#[derive(Default)]
struct Textos {
    lista: Vec<String>,
    mapa: HashMap<String, usize>,
    usos: usize,
}

impl Textos {
    fn indice(&mut self, t: &str) -> usize {
        self.usos += 1;
        if let Some(&i) = self.mapa.get(t) {
            return i;
        }
        self.lista.push(t.to_string());
        self.mapa.insert(t.to_string(), self.lista.len() - 1);
        self.lista.len() - 1
    }

    fn xml(&self) -> String {
        let mut s = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{}" uniqueCount="{}">"#,
            self.usos,
            self.lista.len()
        );
        for t in &self.lista {
            s.push_str("<si>");
            t_xml(&mut s, t);
            s.push_str("</si>");
        }
        s.push_str("</sst>");
        s
    }
}

/// `<t>` con `xml:space` si hace falta (y los saltos de línea normalizados).
fn t_xml(s: &mut String, t: &str) {
    let t = t.replace("\r\n", "\n").replace('\r', "\n");
    let t = truncar(&t, 32_767);
    let espacios = t.starts_with(char::is_whitespace) || t.ends_with(char::is_whitespace) || t.contains("  ") || t.contains('\n');
    if espacios {
        let _ = write!(s, r#"<t xml:space="preserve">{}</t>"#, esc(t));
    } else {
        let _ = write!(s, "<t>{}</t>", esc(t));
    }
}

fn truncar(s: &str, max: usize) -> &str {
    if s.chars().count() <= max {
        return s;
    }
    let fin = s.char_indices().nth(max).map(|x| x.0).unwrap_or(s.len());
    &s[..fin]
}

/// `A`, `B`, ..., `AA`.
pub fn nombre_columna(mut c: u32) -> String {
    let mut v = Vec::new();
    loop {
        v.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    v.reverse();
    String::from_utf8(v).unwrap_or_default()
}

fn referencia(fila: u32, col: u32) -> String {
    format!("{}{}", nombre_columna(col), fila + 1)
}

/// Un número en `<v>` (la representación más corta que vuelve al mismo `f64`).
fn numero_xml(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Nombres de hoja válidos y distintos.
fn nombres_de_hojas(l: &Libro) -> Vec<String> {
    let mut usados: Vec<String> = Vec::new();
    let mut v = Vec::new();
    for (i, h) in l.hojas.iter().enumerate() {
        let limpio: String = h.nombre.chars().filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') && !c.is_control()).collect();
        let limpio = limpio.trim().trim_matches('\'').to_string();
        let base = if limpio.is_empty() || limpio.eq_ignore_ascii_case("history") { format!("Hoja{}", i + 1) } else { limpio };
        let mut nombre = truncar(&base, 31).to_string();
        let mut k = 2;
        while usados.iter().any(|u| u.to_lowercase() == nombre.to_lowercase()) {
            let sufijo = format!(" ({k})");
            nombre = format!("{}{sufijo}", truncar(&base, 31 - sufijo.chars().count()));
            k += 1;
        }
        usados.push(nombre.clone());
        v.push(nombre);
    }
    v
}

/// Escribe un libro como `.xlsx`.
pub fn libro_a_xlsx(l: &Libro) -> Result<Vec<u8>, String> {
    let mut p = Paquete::nuevo();
    let mut rels = Relaciones::default();
    let mut rels_libro = Relaciones::default();
    let mut estilos = Estilos::nuevos();
    let mut textos = Textos::default();
    let vacio = HojaXlsx { nombre: "Hoja1".into(), ..Default::default() };
    let hojas: Vec<&HojaXlsx> = if l.hojas.is_empty() { vec![&vacio] } else { l.hojas.iter().collect() };
    let libro_tmp;
    let nombres = if l.hojas.is_empty() {
        libro_tmp = Libro { hojas: vec![vacio.clone()] };
        nombres_de_hojas(&libro_tmp)
    } else {
        nombres_de_hojas(l)
    };
    let mut formulas = false;
    // La primera hoja visible es la activa (Excel no admite que la activa esté oculta).
    let activa = hojas.iter().position(|h| !h.oculta).unwrap_or(0);
    let mut lista_hojas = String::new();
    for (i, h) in hojas.iter().enumerate() {
        let (xml, con_formulas) = hoja_xml(h, &mut estilos, &mut textos, i == activa);
        formulas |= con_formulas;
        let ruta = format!("xl/worksheets/sheet{}.xml", i + 1);
        p.parte(&ruta, Some(CT_HOJA), xml);
        let id = rels_libro.nueva(R_HOJA, &format!("worksheets/sheet{}.xml", i + 1), false);
        let oculta = h.oculta && i != activa;
        let _ = write!(
            lista_hojas,
            r#"<sheet name="{}" sheetId="{}"{} r:id="{id}"/>"#,
            esc(&nombres[i]),
            i + 1,
            if oculta { r#" state="hidden""# } else { "" }
        );
    }
    let calc = if formulas { r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"# } else { r#"<calcPr calcId="191029"/>"# };
    let libro = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook {NS_HOJA}><workbookPr defaultThemeVersion="164011"/><bookViews><workbookView xWindow="0" yWindow="0" windowWidth="28800" windowHeight="12300" activeTab="{activa}"/></bookViews><sheets>{lista_hojas}</sheets>{calc}</workbook>"#
    );
    p.parte("xl/workbook.xml", Some(CT_LIBRO), libro);
    p.parte("xl/styles.xml", Some(CT_ESTILOS), estilos.xml());
    rels_libro.nueva(R_ESTILOS, "styles.xml", false);
    if !textos.lista.is_empty() {
        p.parte("xl/sharedStrings.xml", Some(CT_TEXTOS), textos.xml());
        rels_libro.nueva(R_TEXTOS, "sharedStrings.xml", false);
    }
    p.parte("xl/_rels/workbook.xml.rels", None, rels_libro.xml());
    rels.nueva(R_DOC, "xl/workbook.xml", false);
    propiedades(&mut p, &mut rels, None, None);
    p.parte("_rels/.rels", None, rels.xml());
    p.terminar()
}

/// El XML de una hoja, y si tiene fórmulas.
fn hoja_xml(h: &HojaXlsx, estilos: &mut Estilos, textos: &mut Textos, activa: bool) -> (String, bool) {
    const MAX_FILA: u32 = 1_048_575;
    const MAX_COL: u32 = 16_383;
    // Celdas ordenadas, sin repetir (gana la última).
    let mut celdas: Vec<&CeldaXlsx> = h.celdas.iter().filter(|c| c.fila <= MAX_FILA && c.col <= MAX_COL).collect();
    celdas.sort_by_key(|c| (c.fila, c.col));
    let mut unicas: Vec<&CeldaXlsx> = Vec::with_capacity(celdas.len());
    for c in celdas {
        if let Some(u) = unicas.last_mut().filter(|u| u.fila == c.fila && u.col == c.col) {
            *u = c;
        } else {
            unicas.push(c);
        }
    }
    let mut altos: Vec<(u32, f32)> = h.altos.iter().copied().filter(|(f, a)| *f <= MAX_FILA && a.is_finite() && *a >= 0.0).collect();
    altos.sort_by_key(|x| x.0);
    altos.dedup_by_key(|x| x.0);
    let alto_de = |f: u32| altos.binary_search_by_key(&f, |x| x.0).ok().map(|i| altos[i].1);

    let mut datos = String::with_capacity(unicas.len() * 40 + 64);
    let mut formulas = false;
    let (mut max_f, mut max_c, mut min_f, mut min_c) = (0u32, 0u32, u32::MAX, u32::MAX);
    let mut i = 0;
    let mut k_alto = 0;
    let fila_xml = |datos: &mut String, f: u32| {
        let _ = write!(datos, r#"<row r="{}""#, f + 1);
        if let Some(a) = alto_de(f) {
            let a = a.min(409.0);
            if a <= 0.0 {
                datos.push_str(r#" hidden="1""#);
            } else {
                let _ = write!(datos, r#" ht="{}" customHeight="1""#, (a * 100.0).round() / 100.0);
            }
        }
        datos.push('>');
    };
    while i < unicas.len() || k_alto < altos.len() {
        let f_celda = unicas.get(i).map(|c| c.fila).unwrap_or(u32::MAX);
        let f_alto = altos.get(k_alto).map(|x| x.0).unwrap_or(u32::MAX);
        let f = f_celda.min(f_alto);
        while k_alto < altos.len() && altos[k_alto].0 <= f {
            k_alto += 1;
        }
        fila_xml(&mut datos, f);
        while i < unicas.len() && unicas[i].fila == f {
            let c = unicas[i];
            i += 1;
            let fecha = matches!(c.valor, ValorXlsx::Fecha(_));
            let s = estilos.xf(&c.estilo, fecha);
            if c.valor == ValorXlsx::Vacio && s == 0 {
                continue;
            }
            max_f = max_f.max(c.fila);
            max_c = max_c.max(c.col);
            min_f = min_f.min(c.fila);
            min_c = min_c.min(c.col);
            let r = referencia(c.fila, c.col);
            let sa = if s != 0 { format!(r#" s="{s}""#) } else { String::new() };
            match &c.valor {
                ValorXlsx::Vacio => {
                    let _ = write!(datos, r#"<c r="{r}"{sa}/>"#);
                }
                ValorXlsx::Texto(t) => {
                    let n = textos.indice(t);
                    let _ = write!(datos, r#"<c r="{r}"{sa} t="s"><v>{n}</v></c>"#);
                }
                ValorXlsx::Numero(v) | ValorXlsx::Fecha(v) => {
                    if v.is_finite() {
                        let _ = write!(datos, r#"<c r="{r}"{sa}><v>{}</v></c>"#, numero_xml(*v));
                    } else {
                        let _ = write!(datos, r#"<c r="{r}"{sa} t="e"><v>#NUM!</v></c>"#);
                    }
                }
                ValorXlsx::Formula(fx, v) => {
                    formulas = true;
                    let fx = esc(fx.trim_start_matches('='));
                    match v.filter(|v| v.is_finite()) {
                        Some(v) => {
                            let _ = write!(datos, r#"<c r="{r}"{sa}><f>{fx}</f><v>{}</v></c>"#, numero_xml(v));
                        }
                        None => {
                            let _ = write!(datos, r#"<c r="{r}"{sa}><f>{fx}</f></c>"#);
                        }
                    }
                }
                ValorXlsx::FormulaTexto(fx, t) => {
                    formulas = true;
                    let _ = write!(datos, r#"<c r="{r}"{sa} t="str"><f>{}</f><v>{}</v></c>"#, esc(fx.trim_start_matches('=')), esc(truncar(t, 32_767)));
                }
                ValorXlsx::Logico(b) => {
                    let _ = write!(datos, r#"<c r="{r}"{sa} t="b"><v>{}</v></c>"#, u8::from(*b));
                }
                ValorXlsx::Error(e) => {
                    const VALIDOS: [&str; 7] = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A"];
                    let e = if VALIDOS.contains(&e.as_str()) { e.as_str() } else { "#N/A" };
                    let _ = write!(datos, r#"<c r="{r}"{sa} t="e"><v>{e}</v></c>"#);
                }
            }
        }
        datos.push_str("</row>");
    }
    let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet {NS_HOJA}>"#);
    if min_f == u32::MAX {
        s.push_str(r#"<dimension ref="A1"/>"#);
    } else if (min_f, min_c) == (max_f, max_c) {
        let _ = write!(s, r#"<dimension ref="{}"/>"#, referencia(min_f, min_c));
    } else {
        let _ = write!(s, r#"<dimension ref="{}:{}"/>"#, referencia(min_f, min_c), referencia(max_f, max_c));
    }
    let _ = write!(
        s,
        r#"<sheetViews><sheetView{}{} workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/>"#,
        if h.derecha_a_izquierda { r#" rightToLeft="1""# } else { "" },
        if activa { r#" tabSelected="1""# } else { "" }
    );
    // Columnas: ordenadas, sin repetir, y las seguidas con el mismo ancho en un solo `<col>`.
    let mut anchos: Vec<(u32, f32)> = h.anchos.iter().copied().filter(|(c, a)| *c <= MAX_COL && a.is_finite() && *a >= 0.0).collect();
    anchos.sort_by_key(|x| x.0);
    anchos.dedup_by_key(|x| x.0);
    if !anchos.is_empty() {
        s.push_str("<cols>");
        let mut k = 0;
        while k < anchos.len() {
            let (c0, a) = anchos[k];
            let a = (a.min(255.0) * 256.0).round() / 256.0;
            let mut c1 = c0;
            while k + 1 < anchos.len() && anchos[k + 1].0 == c1 + 1 && ((anchos[k + 1].1.min(255.0) * 256.0).round() / 256.0 - a).abs() < 1e-6 {
                k += 1;
                c1 += 1;
            }
            if a <= 0.0 {
                let _ = write!(s, r#"<col min="{}" max="{}" width="0" hidden="1" customWidth="1"/>"#, c0 + 1, c1 + 1);
            } else {
                let _ = write!(s, r#"<col min="{}" max="{}" width="{a}" customWidth="1"/>"#, c0 + 1, c1 + 1);
            }
            k += 1;
        }
        s.push_str("</cols>");
    }
    s.push_str("<sheetData>");
    s.push_str(&datos);
    s.push_str("</sheetData>");
    // Combinaciones válidas y que no se pisen (Excel repara el libro si se solapan).
    let mut comb: Vec<(u32, u32, u32, u32)> = Vec::new();
    for &(f0, c0, f1, c1) in &h.combinadas {
        let (f0, f1, c0, c1) = (f0.min(f1), f0.max(f1).min(MAX_FILA), c0.min(c1), c0.max(c1).min(MAX_COL));
        if (f0, c0) == (f1, c1) || f0 > MAX_FILA || c0 > MAX_COL {
            continue;
        }
        if comb.iter().any(|&(a0, b0, a1, b1)| f0 <= a1 && f1 >= a0 && c0 <= b1 && c1 >= b0) {
            continue;
        }
        comb.push((f0, c0, f1, c1));
    }
    if !comb.is_empty() {
        let _ = write!(s, r#"<mergeCells count="{}">"#, comb.len());
        for (f0, c0, f1, c1) in comb {
            let _ = write!(s, r#"<mergeCell ref="{}:{}"/>"#, referencia(f0, c0), referencia(f1, c1));
        }
        s.push_str("</mergeCells>");
    }
    s.push_str(r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#);
    (s, formulas)
}

// ───────────────────────────── números y fechas ─────────────────────────────

/// Lo que se entiende de un texto de celda: su valor y el formato que lo hace verse igual.
pub fn interpretar(texto: &str) -> (ValorXlsx, Option<String>) {
    let t = texto.trim();
    if let Some(r) = como_fecha(t) {
        return r;
    }
    if let Some(r) = como_numero(t) {
        return r;
    }
    (ValorXlsx::Texto(texto.to_string()), None)
}

/// El número de serie (sistema 1900) de una fecha civil.
pub fn serie_de_fecha(y: i64, m: u32, d: u32) -> Option<f64> {
    let dias_mes = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m) || d < 1 || d > dias_mes[(m - 1) as usize] || !(1900..=9999).contains(&y) {
        return None;
    }
    let dias = |y: i64, m: u32, d: u32| -> i64 {
        let y2 = if m <= 2 { y - 1 } else { y };
        let era = y2.div_euclid(400);
        let yoe = y2 - era * 400;
        let mp = (m as i64 + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d as i64 - 1;
        era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
    };
    let n = dias(y, m, d) - dias(1899, 12, 30);
    // El 29 de febrero de 1900 que Excel cree que existió.
    Some(if n <= 60 { n - 1 } else { n } as f64)
}

fn como_fecha(t: &str) -> Option<(ValorXlsx, Option<String>)> {
    if t.len() < 8 || t.len() > 10 {
        return None;
    }
    let sep = if t.contains('/') { '/' } else if t.contains('-') { '-' } else if t.contains('.') { '.' } else { return None };
    let partes: Vec<&str> = t.split(sep).collect();
    if partes.len() != 3 || partes.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let (y, m, d, codigo) = if partes[0].len() == 4 {
        // aaaa-mm-dd
        (partes[0].parse().ok()?, partes[1].parse().ok()?, partes[2].parse().ok()?, format!("yyyy{sep}mm{sep}dd"))
    } else if partes[2].len() == 4 && partes[0].len() <= 2 && partes[1].len() <= 2 {
        let cero = partes[0].len() == 2 && partes[1].len() == 2;
        let s = if sep == '/' { "/".to_string() } else { format!("\\{sep}") };
        let s = if sep == '-' { "-".to_string() } else { s };
        let codigo = if cero { format!("dd{s}mm{s}yyyy") } else { format!("d{s}m{s}yyyy") };
        (partes[2].parse().ok()?, partes[1].parse().ok()?, partes[0].parse().ok()?, codigo)
    } else {
        return None;
    };
    let v = serie_de_fecha(y, m, d)?;
    Some((ValorXlsx::Fecha(v), Some(codigo)))
}

/// Un número escrito como lo escribe la gente (con miles, decimales, moneda, porcentaje o
/// paréntesis de negativo).
fn como_numero(t: &str) -> Option<(ValorXlsx, Option<String>)> {
    if t.is_empty() || t.len() > 40 {
        return None;
    }
    let mut s = t.to_string();
    let mut negativo = false;
    let mut parentesis = false;
    if s.starts_with('(') && s.ends_with(')') {
        parentesis = true;
        negativo = true;
        s = s[1..s.len() - 1].trim().to_string();
    }
    // Moneda delante (con o sin espacio) o detrás.
    const MONEDAS: [&str; 9] = ["US$", "S/.", "S/", "USD", "PEN", "EUR", "$", "€", "£"];
    let mut moneda: Option<(String, bool, bool)> = None; // (símbolo, delante, con espacio)
    if s.starts_with('-') && !negativo {
        negativo = true;
        s = s[1..].trim_start().to_string();
    }
    for m in MONEDAS {
        if let Some(r) = s.strip_prefix(m) {
            let espacio = r.starts_with(char::is_whitespace);
            moneda = Some((m.to_string(), true, espacio));
            s = r.trim_start().to_string();
            break;
        }
        if let Some(r) = s.strip_suffix(m) {
            let espacio = r.ends_with(char::is_whitespace);
            moneda = Some((m.to_string(), false, espacio));
            s = r.trim_end().to_string();
            break;
        }
    }
    if s.starts_with('-') && !negativo {
        negativo = true;
        s = s[1..].trim_start().to_string();
    }
    let mut porcentaje = false;
    if let Some(r) = s.strip_suffix('%') {
        porcentaje = true;
        s = r.trim_end().to_string();
    }
    if moneda.is_some() && porcentaje {
        return None;
    }
    // Espacios finos o normales como separador de miles: «1 234 567».
    let s: String = s.chars().map(|c| if c == '\u{a0}' || c == '\u{202f}' || c == '\u{2009}' { ' ' } else { c }).collect();
    let (entero, decimales, con_miles) = partir_numero(&s)?;
    if entero.len() > 1 && entero.starts_with('0') && !con_miles {
        // «007», «0123»: códigos, no números.
        return None;
    }
    if entero.len() + decimales.len() > 15 {
        return None;
    }
    let texto_num = if decimales.is_empty() { entero.clone() } else { format!("{entero}.{decimales}") };
    let mut v: f64 = texto_num.parse().ok()?;
    if negativo {
        v = -v;
    }
    let simple = moneda.is_none() && !porcentaje && !con_miles && !parentesis;
    if simple {
        // «12.50» se ve con sus dos decimales; «12» o «3.14159» van en General.
        let codigo = if !decimales.is_empty() && decimales.ends_with('0') { Some(format!("0.{}", "0".repeat(decimales.len()))) } else { None };
        return Some((ValorXlsx::Numero(v), codigo));
    }
    let mut cuerpo = if con_miles { "#,##0".to_string() } else { "0".to_string() };
    if !decimales.is_empty() {
        cuerpo.push('.');
        cuerpo.push_str(&"0".repeat(decimales.len()));
    }
    if porcentaje {
        v /= 100.0;
        cuerpo.push('%');
    }
    if let Some((m, delante, espacio)) = &moneda {
        let lit = if *espacio { if *delante { format!("\"{m} \"") } else { format!("\" {m}\"") } } else { format!("\"{m}\"") };
        cuerpo = if *delante { format!("{lit}{cuerpo}") } else { format!("{cuerpo}{lit}") };
    }
    let codigo = if parentesis { format!("{cuerpo};({cuerpo})") } else { cuerpo };
    Some((ValorXlsx::Numero(v), Some(codigo)))
}

/// Parte «1,234.56» o «1.234,56» (o «1 234,5») en entero y decimales. `None` si no es un número.
fn partir_numero(s: &str) -> Option<(String, String, bool)> {
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c == ' ') {
        return None;
    }
    if !s.starts_with(|c: char| c.is_ascii_digit()) || !s.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let comas = s.matches(',').count();
    let puntos = s.matches('.').count();
    let espacios = s.matches(' ').count();
    // El separador decimal: el último de los dos si están ambos; si solo hay uno, decide su uso.
    let (miles, decimal): (Option<char>, Option<char>) = match (comas, puntos) {
        (0, 0) => (None, None),
        (_, 0) => {
            if comas == 1 && !grupos_de_miles(s, ',') {
                (None, Some(','))
            } else {
                (Some(','), None)
            }
        }
        (0, _) => {
            if puntos > 1 {
                (Some('.'), None)
            } else {
                (None, Some('.'))
            }
        }
        _ => {
            let ultima_coma = s.rfind(',')?;
            let ultimo_punto = s.rfind('.')?;
            if ultimo_punto > ultima_coma { (Some(','), Some('.')) } else { (Some('.'), Some(',')) }
        }
    };
    if espacios > 0 && miles.is_some() {
        return None;
    }
    let miles = if espacios > 0 { Some(' ') } else { miles };
    let (entero, dec) = match decimal {
        Some(d) => {
            if s.matches(d).count() != 1 {
                return None;
            }
            let (a, b) = s.split_once(d)?;
            (a.to_string(), b.to_string())
        }
        None => (s.to_string(), String::new()),
    };
    if dec.contains([',', '.', ' ']) {
        return None;
    }
    if let Some(m) = miles {
        if !grupos_de_miles(&entero, m) {
            return None;
        }
    } else if entero.contains([',', '.', ' ']) {
        return None;
    }
    let limpio: String = entero.chars().filter(char::is_ascii_digit).collect();
    if limpio.is_empty() {
        return None;
    }
    Some((limpio, dec, miles.is_some()))
}

/// «1,234,567»: grupos de tres tras el primero (de 1 a 3).
fn grupos_de_miles(s: &str, sep: char) -> bool {
    let g: Vec<&str> = s.split(sep).collect();
    g.len() >= 2 && (1..=3).contains(&g[0].len()) && g[1..].iter().all(|x| x.len() == 3) && g.iter().all(|x| x.bytes().all(|b| b.is_ascii_digit()))
}

// ───────────────────────────── documento → libro ─────────────────────────────

/// PDF → Excel: una hoja por página con sus tablas y su texto.
pub fn documento_a_xlsx(d: &Documento) -> Result<Vec<u8>, String> {
    libro_a_xlsx(&documento_a_libro(d))
}

/// El libro que sale de un documento (lo que escribe [`documento_a_xlsx`]).
pub fn documento_a_libro(d: &Documento) -> Libro {
    let mut hojas = Vec::new();
    for (i, h) in d.hojas.iter().enumerate() {
        let bloques: Vec<&Bloque> = h.bloques().collect();
        let tablas: Vec<&Tabla> = bloques.iter().filter_map(|b| if let Bloque::Tabla(t) = b { Some(t) } else { None }).collect();
        let rejilla = Rejilla::de(&tablas);
        let mut hoja = HojaXlsx { nombre: format!("Página {}", i + 1), ..Default::default() };
        for (c, w) in rejilla.anchos().into_iter().enumerate() {
            hoja.anchos.push((c as u32, ancho_de_puntos(w)));
        }
        let mut fila = 0u32;
        let mut previo_tabla: Option<bool> = None;
        for b in bloques {
            match b {
                Bloque::Parrafo(p) => {
                    let texto = p.texto();
                    if texto.trim().is_empty() {
                        continue;
                    }
                    if previo_tabla == Some(true) {
                        fila += 1;
                    }
                    let mut estilo = estilo_de_parrafo(p);
                    // Suelto en la columna A: a la izquierda (centrado se saldría por los lados).
                    estilo.alineacion = HorizontalXlsx::General;
                    let tam = estilo.tam.unwrap_or(11.0);
                    if tam > 12.0 {
                        hoja.altos.push((fila, (tam * 1.3).max(15.0)));
                    }
                    hoja.celdas.push(CeldaXlsx { fila, col: 0, valor: ValorXlsx::Texto(texto), estilo });
                    fila += 1;
                    previo_tabla = Some(false);
                }
                Bloque::Tabla(t) => {
                    if previo_tabla.is_some() {
                        fila += 1;
                    }
                    fila = tabla_a_celdas(t, &rejilla, fila, &mut hoja);
                    previo_tabla = Some(true);
                }
                Bloque::Formula(e) => {
                    // La fórmula en su forma lineal, en la columna A.
                    if previo_tabla == Some(true) {
                        fila += 1;
                    }
                    hoja.celdas.push(CeldaXlsx { fila, col: 0, valor: ValorXlsx::Texto(e.formula.texto()), estilo: EstiloXlsx::default() });
                    fila += 1;
                    previo_tabla = Some(false);
                }
                Bloque::Imagen(_) | Bloque::Dibujo(_) => {}
            }
        }
        if hoja_rtl(h) {
            en_espejo(&mut hoja);
        }
        hojas.push(hoja);
    }
    if hojas.is_empty() {
        hojas.push(HojaXlsx { nombre: "Página 1".into(), ..Default::default() });
    }
    Libro { hojas }
}

/// ¿Es de derecha a izquierda una hoja? (La mayoría de las letras fuertes de sus párrafos y
/// celdas lo son.)
fn hoja_rtl(h: &ucx_modelo::HojaFlujo) -> bool {
    let mut texto = String::new();
    for b in h.bloques() {
        match b {
            Bloque::Parrafo(p) => texto.push_str(&p.texto()),
            Bloque::Tabla(t) => {
                for c in &t.celdas {
                    texto.push_str(&c.texto());
                }
            }
            _ => {}
        }
    }
    ucx_modelo::bidi::es_texto_rtl(&texto)
}

/// Una hoja de derecha a izquierda: las columnas en el espejo (la de más a la derecha en el
/// original pasa a ser la A, que Excel pinta a la derecha).
fn en_espejo(h: &mut HojaXlsx) {
    let max = h.celdas.iter().map(|c| c.col).chain(h.combinadas.iter().map(|m| m.3)).chain(h.anchos.iter().map(|a| a.0)).max().unwrap_or(0);
    for c in &mut h.celdas {
        c.col = max - c.col;
    }
    // Una combinada empieza (arriba a la izquierda) en la que era su última columna.
    let mut inicio: HashMap<(u32, u32), u32> = HashMap::new();
    for m in &mut h.combinadas {
        let (c0, c1) = (max - m.3, max - m.1);
        inicio.insert((m.0, max - m.1), c0);
        m.1 = c0;
        m.3 = c1;
    }
    for c in &mut h.celdas {
        if let Some(&c0) = inicio.get(&(c.fila, c.col)) {
            c.col = c0;
        }
    }
    for a in &mut h.anchos {
        a.0 = max - a.0;
    }
    h.derecha_a_izquierda = true;
}

/// Las columnas de todas las tablas de una hoja, unidas: cada x de cada tabla cae en una
/// frontera de esta rejilla.
struct Rejilla {
    fronteras: Vec<f32>,
}

impl Rejilla {
    fn de(tablas: &[&Tabla]) -> Rejilla {
        let mut xs: Vec<f32> = tablas.iter().flat_map(|t| t.xs.iter().copied()).filter(|x| x.is_finite()).collect();
        xs.sort_by(f32::total_cmp);
        // La tolerancia: menos de la mitad de la columna más estrecha, y nunca más de 4 pt.
        let minima = tablas.iter().flat_map(|t| t.xs.windows(2).map(|w| w[1] - w[0])).filter(|w| *w > 0.0).fold(f32::INFINITY, f32::min);
        let tol = (minima * 0.45).min(4.0).max(0.01);
        let mut fronteras: Vec<f32> = Vec::new();
        for x in xs {
            if fronteras.last().is_none_or(|u| x - u > tol) {
                fronteras.push(x);
            }
        }
        Rejilla { fronteras }
    }

    /// La frontera más cercana a `x`.
    fn indice(&self, x: f32) -> u32 {
        let mut mejor = 0;
        let mut d = f32::INFINITY;
        for (i, f) in self.fronteras.iter().enumerate() {
            if (f - x).abs() < d {
                d = (f - x).abs();
                mejor = i;
            }
        }
        mejor as u32
    }

    fn anchos(&self) -> Vec<f32> {
        self.fronteras.windows(2).map(|w| w[1] - w[0]).collect()
    }
}

/// Las celdas de una tabla desde la fila `desde`; devuelve la fila siguiente a la tabla.
fn tabla_a_celdas(t: &Tabla, rejilla: &Rejilla, desde: u32, hoja: &mut HojaXlsx) -> u32 {
    let filas = t.filas() as u32;
    if filas == 0 || t.cols() == 0 {
        return desde;
    }
    for f in 0..t.filas() {
        let alto = t.ys[f + 1] - t.ys[f];
        if alto.is_finite() && alto > 0.0 {
            hoja.altos.push((desde + f as u32, alto.clamp(3.0, 409.0)));
        }
    }
    let col_de = |c: usize| rejilla.indice(t.xs[c.min(t.xs.len() - 1)]);
    for celda in &t.celdas {
        let nf = celda.filas.max(1);
        let nc = celda.cols.max(1);
        if celda.fila >= t.filas() || celda.col >= t.cols() {
            continue;
        }
        let f0 = desde + celda.fila as u32;
        let f1 = desde + (celda.fila + nf).min(t.filas()) as u32 - 1;
        let c0 = col_de(celda.col);
        let c1 = col_de((celda.col + nc).min(t.cols())).saturating_sub(1).max(c0);
        let texto = celda.texto();
        let mut estilo = celda.parrafos.first().map(estilo_de_parrafo).unwrap_or_default();
        estilo.fondo = celda.fondo.filter(|c| c.a > 10);
        estilo.borde = celda.bordes.map(|b| b.map(|b| LineaXlsx { estilo: EstiloBorde::de_grosor(b.grosor), color: Color { a: 255, ..b.color } }));
        estilo.ajustar = celda.parrafos.len() > 1 || celda.parrafos.iter().any(|p| p.renglones.len() > 1);
        // La alineación vertical: dónde queda el texto dentro de la celda.
        let (y0, y1) = (t.ys[celda.fila], t.ys[(celda.fila + nf).min(t.filas())]);
        estilo.vertical = vertical_de(celda.parrafos.as_slice(), y0, y1);
        let (x0, x1) = (t.xs[celda.col], t.xs[(celda.col + nc).min(t.cols())]);
        if let Some(h) = horizontal_de(celda.parrafos.as_slice(), x0, x1) {
            estilo.alineacion = h;
        }
        let (valor, formato) = if estilo.ajustar || texto.contains('\n') { (ValorXlsx::Texto(texto.clone()), None) } else { interpretar(&texto) };
        if let ValorXlsx::Texto(_) = valor {
        } else {
            estilo.formato_numero = formato;
            if estilo.alineacion == HorizontalXlsx::Derecha {
                // Los números ya van a la derecha: General.
                estilo.alineacion = HorizontalXlsx::General;
            }
        }
        let valor = if texto.trim().is_empty() { ValorXlsx::Vacio } else { valor };
        // Una combinación lleva el estilo en todas sus celdas (así se ven sus bordes de fuera).
        if f1 > f0 || c1 > c0 {
            hoja.combinadas.push((f0, c0, f1, c1));
            let mut cubierta = estilo.clone();
            cubierta.formato_numero = None;
            for f in f0..=f1 {
                for c in c0..=c1 {
                    if (f, c) != (f0, c0) {
                        hoja.celdas.push(CeldaXlsx { fila: f, col: c, valor: ValorXlsx::Vacio, estilo: cubierta.clone() });
                    }
                }
            }
        }
        hoja.celdas.push(CeldaXlsx { fila: f0, col: c0, valor, estilo });
    }
    desde + filas
}

/// La alineación horizontal de un texto de una sola línea por dónde queda dentro de la celda
/// (la del análisis no sabe de celdas). `None`: la del párrafo.
fn horizontal_de(ps: &[Parrafo], x0: f32, x1: f32) -> Option<HorizontalXlsx> {
    if ps.len() != 1 || ps[0].renglones.len() != 1 {
        return None;
    }
    let tramos = &ps[0].renglones[0].tramos;
    let izq = tramos.iter().map(|t| t.x).fold(f32::INFINITY, f32::min);
    let der = tramos.iter().map(|t| t.x + t.ancho).fold(f32::NEG_INFINITY, f32::max);
    if !izq.is_finite() || !der.is_finite() {
        return None;
    }
    let (hi, hd) = ((izq - x0).max(0.0), (x1 - der).max(0.0));
    let holgura = hi + hd;
    // Sin holgura no se sabe: lo de Excel (texto a la izquierda, números a la derecha).
    if holgura < 8.0 {
        return Some(HorizontalXlsx::General);
    }
    Some(if (hi - hd).abs() <= (holgura * 0.2).max(1.5) {
        HorizontalXlsx::Centro
    } else if hi <= hd {
        HorizontalXlsx::Izquierda
    } else {
        HorizontalXlsx::Derecha
    })
}

fn vertical_de(ps: &[Parrafo], y0: f32, y1: f32) -> VerticalXlsx {
    let alto = y1 - y0;
    if ps.is_empty() || alto <= 0.0 {
        return VerticalXlsx::Abajo;
    }
    let arriba = ps.iter().map(|p| p.caja.y).fold(f32::INFINITY, f32::min);
    let abajo = ps.iter().map(|p| p.caja.abajo()).fold(f32::NEG_INFINITY, f32::max);
    let hueco_arriba = (arriba - y0).max(0.0);
    let hueco_abajo = (y1 - abajo).max(0.0);
    let holgura = hueco_arriba + hueco_abajo;
    if holgura < 4.0 || (hueco_arriba - hueco_abajo).abs() < holgura * 0.3 {
        VerticalXlsx::Centro
    } else if hueco_arriba < hueco_abajo {
        VerticalXlsx::Arriba
    } else {
        VerticalXlsx::Abajo
    }
}

/// El estilo del primer tramo de un párrafo y su alineación.
fn estilo_de_parrafo(p: &Parrafo) -> EstiloXlsx {
    let mut e = EstiloXlsx::default();
    if let Some(t) = p.renglones.iter().flat_map(|r| r.tramos.iter()).find(|t| !t.texto.trim().is_empty()) {
        e.negrita = t.letra.negrita;
        e.cursiva = t.letra.cursiva;
        e.subrayado = t.subrayado;
        e.tachado = t.tachado;
        e.tam = Some((t.letra.tam * 2.0).round() / 2.0).filter(|x| *x >= 1.0);
        e.color = Some(t.color).filter(|c| (c.r, c.g, c.b) != (0, 0, 0)).map(|c| Color { a: 255, ..c });
        let f = ucx_fuentes::nombre_office(&t.letra.familia);
        e.familia = (!f.is_empty() && f != "Calibri").then_some(f);
    }
    e.alineacion = match p.alineacion {
        Alineacion::Izquierda => HorizontalXlsx::General,
        Alineacion::Centro => HorizontalXlsx::Centro,
        Alineacion::Derecha => HorizontalXlsx::Derecha,
        Alineacion::Justificada => HorizontalXlsx::Justificada,
    };
    if p.alineacion == Alineacion::Izquierda {
        e.alineacion = HorizontalXlsx::Izquierda;
    }
    e.fondo = p.fondo;
    e
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Read;
    use std::sync::Arc;
    use ucx_modelo::{Borde, Celda, Franja, HojaFlujo, Letra, Meta, Origen, Rect, Recursos, Renglon, Tramo};

    fn parte(x: &[u8], nombre: &str) -> String {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(x)).unwrap();
        let mut s = String::new();
        z.by_name(nombre).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn numeros_como_los_escribe_la_gente() {
        let n = |s: &str| interpretar(s);
        assert_eq!(n("1,234.56"), (ValorXlsx::Numero(1234.56), Some("#,##0.00".into())));
        assert_eq!(n("1.234,56"), (ValorXlsx::Numero(1234.56), Some("#,##0.00".into())));
        assert_eq!(n("1.234.567"), (ValorXlsx::Numero(1234567.0), Some("#,##0".into())));
        assert_eq!(n("12"), (ValorXlsx::Numero(12.0), None));
        assert_eq!(n("12.50"), (ValorXlsx::Numero(12.5), Some("0.00".into())));
        assert_eq!(n("3,5"), (ValorXlsx::Numero(3.5), None));
        assert_eq!(n("15%"), (ValorXlsx::Numero(0.15), Some("0%".into())));
        assert_eq!(n("12.5 %"), (ValorXlsx::Numero(0.125), Some("0.0%".into())));
        assert_eq!(n("S/ 1,200.00"), (ValorXlsx::Numero(1200.0), Some("\"S/ \"#,##0.00".into())));
        assert_eq!(n("$99.90"), (ValorXlsx::Numero(99.9), Some("\"$\"0.00".into())));
        assert_eq!(n("1.234,50 €"), (ValorXlsx::Numero(1234.5), Some("#,##0.00\" €\"".into())));
        assert_eq!(n("(300.00)"), (ValorXlsx::Numero(-300.0), Some("0.00;(0.00)".into())));
        assert_eq!(n("-1,000"), (ValorXlsx::Numero(-1000.0), Some("#,##0".into())));
        assert_eq!(n("15/03/2023"), (ValorXlsx::Fecha(45000.0), Some("dd/mm/yyyy".into())));
        assert_eq!(n("2023-03-15"), (ValorXlsx::Fecha(45000.0), Some("yyyy-mm-dd".into())));
        assert!(matches!(n("007").0, ValorXlsx::Texto(_)));
        assert!(matches!(n("1,2,3").0, ValorXlsx::Texto(_)));
        assert!(matches!(n("31/02/2023").0, ValorXlsx::Texto(_)));
        assert!(matches!(n("Total").0, ValorXlsx::Texto(_)));
        assert!(matches!(n("12345678901234567").0, ValorXlsx::Texto(_)));
    }

    #[test]
    fn libro_minimo_valido() {
        let mut h = HojaXlsx { nombre: "Datos/1".into(), ..Default::default() };
        h.celdas.push(CeldaXlsx::nueva(0, 0, ValorXlsx::Texto("Nombre".into())));
        h.celdas.push(CeldaXlsx {
            fila: 1,
            col: 1,
            valor: ValorXlsx::Numero(3.5),
            estilo: EstiloXlsx { negrita: true, formato_numero: Some("#,##0.00".into()), fondo: Some(Color::rgb(255, 255, 0)), ..Default::default() },
        });
        h.celdas.push(CeldaXlsx::nueva(2, 1, ValorXlsx::Formula("B2*2".into(), Some(7.0))));
        h.combinadas.push((0, 0, 0, 2));
        h.anchos.push((0, 20.0));
        h.altos.push((0, 30.0));
        let x = libro_a_xlsx(&Libro { hojas: vec![h] }).unwrap();
        let hoja = parte(&x, "xl/worksheets/sheet1.xml");
        assert!(hoja.contains(r#"<mergeCell ref="A1:C1"/>"#), "{hoja}");
        assert!(hoja.contains(r#"<f>B2*2</f><v>7</v>"#));
        assert!(hoja.contains(r#"ht="30" customHeight="1""#));
        let libro = parte(&x, "xl/workbook.xml");
        assert!(libro.contains(r#"name="Datos1""#));
        let estilos = parte(&x, "xl/styles.xml");
        assert!(estilos.contains(r#"<fgColor rgb="FFFFFF00"/>"#));
        assert!(estilos.contains(r#"numFmtId="4""#));
    }

    fn tramo(texto: &str, x: f32, negrita: bool) -> Tramo {
        Tramo {
            texto: texto.into(),
            letra: Letra { familia: Arc::from("Liberation Sans"), tam: 10.0, negrita, cursiva: false },
            color: Color::NEGRO,
            x,
            ancho: texto.len() as f32 * 5.0,
            subrayado: false,
            tachado: false,
            sube: 0.0,
            enlace: None,
            resaltado: None,
            formula: None,
        }
    }

    fn parrafo(texto: &str, x: f32, y: f32, negrita: bool, al: Alineacion) -> Parrafo {
        Parrafo {
            caja: Rect::nuevo(x, y, 50.0, 12.0),
            renglones: vec![Renglon { base: y + 10.0, caja: Rect::nuevo(x, y, 50.0, 12.0), tramos: vec![tramo(texto, x, negrita)] }],
            alineacion: al,
            sangria: 0.0,
            sangria_primera: 0.0,
            sangria_derecha: 0.0,
            antes: 0.0,
            interlineado: 12.0,
            titulo: None,
            lista: None,
            tabulaciones: Vec::new(),
            fondo: None,
        }
    }

    fn celda(f: usize, c: usize, nf: usize, nc: usize, p: Parrafo) -> Celda {
        let b = Some(Borde { color: Color::NEGRO, grosor: 0.5 });
        Celda { fila: f, col: c, filas: nf, cols: nc, parrafos: vec![p], fondo: None, bordes: [b; 4], alineacion_vertical: 0 }
    }

    pub(crate) fn documento_de_prueba() -> Documento {
        // Una tabla de 3×3 con la cabecera combinada en las tres columnas.
        let xs = vec![50.0, 150.0, 250.0, 350.0];
        let ys = vec![100.0, 120.0, 140.0, 160.0];
        let celdas = vec![
            celda(0, 0, 1, 3, parrafo("Presupuesto", 150.0, 104.0, true, Alineacion::Centro)),
            celda(1, 0, 1, 1, parrafo("Cemento", 52.0, 124.0, false, Alineacion::Izquierda)),
            celda(1, 1, 1, 1, parrafo("1,234.50", 200.0, 124.0, false, Alineacion::Derecha)),
            celda(1, 2, 1, 1, parrafo("15/03/2023", 260.0, 124.0, false, Alineacion::Izquierda)),
            celda(2, 0, 1, 1, parrafo("Arena", 52.0, 144.0, false, Alineacion::Izquierda)),
            celda(2, 1, 1, 1, parrafo("S/ 99.90", 200.0, 144.0, false, Alineacion::Derecha)),
            celda(2, 2, 1, 1, parrafo("12%", 260.0, 144.0, false, Alineacion::Izquierda)),
        ];
        let tabla = Tabla { caja: Rect::nuevo(50.0, 100.0, 300.0, 60.0), xs, ys, celdas, con_lineas: true };
        let titulo = parrafo("Informe de obra", 50.0, 60.0, true, Alineacion::Izquierda);
        let nota = parrafo("Nota final", 50.0, 200.0, false, Alineacion::Izquierda);
        let franja = Franja { y0: 0.0, y1: 842.0, columnas: vec![(50.0, 545.0)], bloques: vec![vec![Bloque::Parrafo(titulo), Bloque::Tabla(tabla), Bloque::Parrafo(nota)]] };
        let hoja = HojaFlujo { ancho: 595.0, alto: 842.0, margenes: [50.0; 4], franjas: vec![franja], flotantes: Vec::new(), fondo: None, original: None };
        Documento { hojas: vec![hoja], recursos: Recursos::nuevo(), meta: Meta::default(), origen: Origen::Pdf }
    }

    #[test]
    fn documento_con_combinada() {
        let d = documento_de_prueba();
        let l = documento_a_libro(&d);
        let h = &l.hojas[0];
        assert_eq!(h.nombre, "Página 1");
        // Título en A1, fila en blanco, tabla desde A3, fila en blanco, nota.
        assert!(h.combinadas.contains(&(2, 0, 2, 2)), "{:?}", h.combinadas);
        let en = |f: u32, c: u32| h.celdas.iter().rev().find(|x| x.fila == f && x.col == c).map(|x| x.valor.clone());
        assert_eq!(en(0, 0), Some(ValorXlsx::Texto("Informe de obra".into())));
        assert_eq!(en(2, 0), Some(ValorXlsx::Texto("Presupuesto".into())));
        assert_eq!(en(3, 1), Some(ValorXlsx::Numero(1234.5)));
        assert_eq!(en(3, 2), Some(ValorXlsx::Fecha(45000.0)));
        assert_eq!(en(4, 2), Some(ValorXlsx::Numero(0.12)));
        assert_eq!(en(6, 0), Some(ValorXlsx::Texto("Nota final".into())));
        assert_eq!(h.anchos.len(), 3);
        assert!((h.anchos[0].1 - ancho_de_puntos(100.0)).abs() < 0.01);
        let x = documento_a_xlsx(&d).unwrap();
        let hoja = parte(&x, "xl/worksheets/sheet1.xml");
        assert!(hoja.contains(r#"<mergeCell ref="A3:C3"/>"#), "{hoja}");
        let estilos = parte(&x, "xl/styles.xml");
        assert!(estilos.contains("Arial"), "{estilos}");
        assert!(estilos.contains(r#"style="thin""#));
    }
}
