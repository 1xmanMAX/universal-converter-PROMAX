//! **El documento de flujo** común a todos los lectores de texto (ODT, RTF, DOC, HTML, Markdown):
//! párrafos con su formato *resuelto*, tablas, listas, imágenes y la página. Lo escribe
//! [`crate::docx::escribir`] como un Word que el motor de PixPin maqueta.

/// Un color RGB.
pub type Rgb = [u8; 3];

/// El formato de un tramo de texto. `None` = lo del estilo de debajo (el de por defecto del
/// documento).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EstiloCar {
    pub fuente: Option<String>,
    /// Tamaño en puntos.
    pub tam: Option<f32>,
    pub negrita: Option<bool>,
    pub cursiva: Option<bool>,
    pub subrayado: Option<bool>,
    pub tachado: Option<bool>,
    pub color: Option<Rgb>,
    /// Fondo del texto (sombreado del tramo).
    pub fondo: Option<Rgb>,
    /// 1 = superíndice, -1 = subíndice.
    pub vertical: i8,
    pub versalitas: bool,
    pub mayusculas: bool,
    pub oculto: bool,
    /// Interletrado en puntos.
    pub espaciado: Option<f32>,
}

impl EstiloCar {
    /// `self` encima de `base`: lo que `self` no dice lo pone `base`.
    pub fn sobre(&self, base: &EstiloCar) -> EstiloCar {
        EstiloCar {
            fuente: self.fuente.clone().or_else(|| base.fuente.clone()),
            tam: self.tam.or(base.tam),
            negrita: self.negrita.or(base.negrita),
            cursiva: self.cursiva.or(base.cursiva),
            subrayado: self.subrayado.or(base.subrayado),
            tachado: self.tachado.or(base.tachado),
            color: self.color.or(base.color),
            fondo: self.fondo.or(base.fondo),
            vertical: if self.vertical != 0 {
                self.vertical
            } else {
                base.vertical
            },
            versalitas: self.versalitas || base.versalitas,
            mayusculas: self.mayusculas || base.mayusculas,
            oculto: self.oculto || base.oculto,
            espaciado: self.espaciado.or(base.espaciado),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alineacion {
    #[default]
    Izquierda,
    Centro,
    Derecha,
    Justificada,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interlineado {
    /// Múltiplo del renglón sencillo (1.0, 1.15, 1.5...).
    Multiple(f32),
    /// Exacto, en puntos.
    Exacto(f32),
    /// Al menos, en puntos.
    Minimo(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TipoLinea {
    #[default]
    Simple,
    Doble,
    Discontinua,
    Punteada,
}

/// Una línea de borde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Borde {
    /// Grosor en puntos.
    pub grosor: f32,
    pub color: Rgb,
    pub tipo: TipoLinea,
}

impl Borde {
    pub fn fino() -> Borde {
        Borde {
            grosor: 0.5,
            color: [0, 0, 0],
            tipo: TipoLinea::Simple,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoTab {
    Izquierda,
    Centro,
    Derecha,
    Decimal,
}

/// El formato de un párrafo. Medidas en puntos.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EstiloPar {
    pub alineacion: Option<Alineacion>,
    pub sangria_izq: Option<f32>,
    pub sangria_der: Option<f32>,
    /// Sangría de primera línea (negativa = francesa).
    pub primera: Option<f32>,
    pub antes: Option<f32>,
    pub despues: Option<f32>,
    pub interlineado: Option<Interlineado>,
    pub fondo: Option<Rgb>,
    /// Arriba, izquierda, abajo, derecha.
    pub bordes: [Option<Borde>; 4],
    pub salto_antes: bool,
    pub con_siguiente: bool,
    pub juntas: bool,
    pub tabs: Vec<(f32, TipoTab)>,
    /// Sin espacio antes/después entre párrafos de la misma clase (`contextualSpacing`).
    pub contextual: bool,
}

/// Una imagen incrustada (los bytes tal cual: PNG, JPEG, GIF, BMP, EMF, WMF...).
#[derive(Debug, Clone, PartialEq)]
pub struct Imagen {
    pub datos: Vec<u8>,
    /// Tamaño en puntos.
    pub ancho: f32,
    pub alto: f32,
}

/// Lo que va dentro de un párrafo.
#[derive(Debug, Clone, PartialEq)]
pub enum Linea {
    Texto(String, EstiloCar),
    Tab(EstiloCar),
    Salto,
    SaltoPagina,
    Imagen(Imagen),
    Enlace(String, Vec<Linea>),
    /// Número de página (campo PAGE).
    NumPagina(EstiloCar),
    /// Total de páginas (campo NUMPAGES).
    NumPaginas(EstiloCar),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parrafo {
    pub estilo: EstiloPar,
    /// Formato de la marca de párrafo (el alto de un párrafo vacío) y base de los tramos.
    pub car: EstiloCar,
    pub contenido: Vec<Linea>,
    /// Título de nivel 1..=6 (estilo «Heading N»).
    pub titulo: Option<u8>,
    /// Lista: (índice en `Doc::listas`, nivel desde 0).
    pub lista: Option<(usize, u8)>,
    /// Nombre del estilo de origen (Word lo usa para el espaciado contextual).
    pub clase: Option<String>,
}

impl Parrafo {
    pub fn texto(&self) -> String {
        fn t(v: &[Linea], o: &mut String) {
            for l in v {
                match l {
                    Linea::Texto(s, _) => o.push_str(s),
                    Linea::Tab(_) => o.push('\t'),
                    Linea::Salto => o.push('\n'),
                    Linea::Enlace(_, c) => t(c, o),
                    _ => {}
                }
            }
        }
        let mut o = String::new();
        t(&self.contenido, &mut o);
        o
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vertical {
    #[default]
    Arriba,
    Centro,
    Abajo,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Celda {
    /// Columnas que ocupa.
    pub columnas: u32,
    /// Combinación vertical: `Some(true)` empieza, `Some(false)` continúa la de arriba.
    pub combinar_v: Option<bool>,
    pub bloques: Vec<Bloque>,
    pub fondo: Option<Rgb>,
    /// Arriba, izquierda, abajo, derecha.
    pub bordes: [Option<Borde>; 4],
    pub vertical: Vertical,
    /// Márgenes internos: arriba, izquierda, abajo, derecha (puntos).
    pub margenes: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fila {
    /// Alto en puntos y si es exacto (si no, mínimo).
    pub alto: Option<(f32, bool)>,
    pub cabecera: bool,
    pub celdas: Vec<Celda>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tabla {
    /// Ancho de cada columna de la rejilla, en puntos.
    pub anchos: Vec<f32>,
    pub filas: Vec<Fila>,
    pub alineacion: Option<Alineacion>,
    pub sangria: f32,
    /// Bordes por defecto de todas las celdas (los de cada celda mandan).
    pub bordes: Option<Borde>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bloque {
    Parrafo(Parrafo),
    Tabla(Tabla),
}

/// Un nivel de una lista.
#[derive(Debug, Clone, PartialEq)]
pub struct NivelLista {
    /// `bullet`, `decimal`, `lowerLetter`, `upperLetter`, `lowerRoman`, `upperRoman`, `none`.
    pub formato: String,
    /// El texto del número (`%1.`) o la viñeta.
    pub texto: String,
    pub inicio: u32,
    /// Sangría izquierda del texto y la francesa del número, en puntos.
    pub sangria: f32,
    pub colgante: f32,
    pub fuente: Option<String>,
    pub car: EstiloCar,
}

impl NivelLista {
    pub fn vineta(nivel: u8) -> NivelLista {
        let (t, f) = match nivel % 3 {
            0 => ("\u{2022}", Some("Symbol")),
            1 => ("o", Some("Courier New")),
            _ => ("\u{25AA}", None),
        };
        let t = if f == Some("Symbol") { "\u{F0B7}" } else { t };
        NivelLista {
            formato: "bullet".into(),
            texto: t.into(),
            inicio: 1,
            sangria: 36.0 * (nivel as f32 + 1.0),
            colgante: 18.0,
            fuente: f.map(String::from),
            car: EstiloCar::default(),
        }
    }
    pub fn numero(nivel: u8) -> NivelLista {
        let formato = match nivel % 3 {
            0 => "decimal",
            1 => "lowerLetter",
            _ => "lowerRoman",
        };
        NivelLista {
            formato: formato.into(),
            texto: format!("%{}.", nivel + 1),
            inicio: 1,
            sangria: 36.0 * (nivel as f32 + 1.0),
            colgante: 18.0,
            fuente: None,
            car: EstiloCar::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lista {
    pub niveles: Vec<NivelLista>,
}

impl Lista {
    pub fn vinetas() -> Lista {
        Lista {
            niveles: (0..9).map(NivelLista::vineta).collect(),
        }
    }
    pub fn numerada() -> Lista {
        Lista {
            niveles: (0..9).map(NivelLista::numero).collect(),
        }
    }
}

/// La página. Medidas en puntos.
#[derive(Debug, Clone, PartialEq)]
pub struct Pagina {
    pub ancho: f32,
    pub alto: f32,
    /// Arriba, derecha, abajo, izquierda.
    pub margenes: [f32; 4],
    pub cabecera: Vec<Bloque>,
    pub pie: Vec<Bloque>,
    /// Distancia del borde a la cabecera y al pie.
    pub dist_cabecera: f32,
    pub dist_pie: f32,
    pub columnas: u32,
}

impl Default for Pagina {
    /// A4 con márgenes de 2,5 cm.
    fn default() -> Self {
        let m = 2.5 / 2.54 * 72.0;
        Pagina {
            ancho: 595.3,
            alto: 841.9,
            margenes: [m, m, m, m],
            cabecera: Vec::new(),
            pie: Vec::new(),
            dist_cabecera: 35.4,
            dist_pie: 35.4,
            columnas: 1,
        }
    }
}

/// Un estilo de título (para los formatos sin formato propio: HTML y Markdown).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EstiloTitulo {
    pub par: EstiloPar,
    pub car: EstiloCar,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    pub pagina: Pagina,
    pub bloques: Vec<Bloque>,
    pub listas: Vec<Lista>,
    /// Lo de por defecto (docDefaults).
    pub car: EstiloCar,
    pub par: EstiloPar,
    /// Formato de los estilos «Heading 1..6» (vacío = solo el nivel de esquema).
    pub titulos: Vec<EstiloTitulo>,
    pub titulo: Option<String>,
}

impl Doc {
    /// Un documento vacío con los valores de Word: A4, 2,5 cm, Calibri 11, títulos azules.
    pub fn con_estilos_word() -> Doc {
        let azul = [0x2F, 0x54, 0x96];
        let t = |tam: f32, antes: f32, negrita: bool, cursiva: bool, color: Rgb, fuente: &str| {
            EstiloTitulo {
                par: EstiloPar {
                    antes: Some(antes),
                    despues: Some(0.0),
                    con_siguiente: true,
                    juntas: true,
                    ..Default::default()
                },
                car: EstiloCar {
                    fuente: Some(fuente.into()),
                    tam: Some(tam),
                    negrita: Some(negrita),
                    cursiva: Some(cursiva),
                    color: Some(color),
                    ..Default::default()
                },
            }
        };
        Doc {
            car: EstiloCar {
                fuente: Some("Calibri".into()),
                tam: Some(11.0),
                ..Default::default()
            },
            par: EstiloPar {
                despues: Some(8.0),
                interlineado: Some(Interlineado::Multiple(1.08)),
                ..Default::default()
            },
            titulos: vec![
                t(16.0, 12.0, false, false, azul, "Calibri Light"),
                t(13.0, 2.0 + 6.0, false, false, azul, "Calibri Light"),
                t(
                    12.0,
                    2.0 + 6.0,
                    false,
                    false,
                    [0x1F, 0x37, 0x63],
                    "Calibri Light",
                ),
                t(11.0, 2.0 + 4.0, false, true, azul, "Calibri Light"),
                t(11.0, 2.0 + 4.0, false, false, azul, "Calibri Light"),
                t(
                    11.0,
                    2.0 + 4.0,
                    false,
                    false,
                    [0x1F, 0x37, 0x63],
                    "Calibri Light",
                ),
            ],
            ..Default::default()
        }
    }
}

/// Tipo de imagen por su firma: (extensión, tipo MIME).
pub fn tipo_imagen(d: &[u8]) -> (&'static str, &'static str) {
    if d.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else if d.starts_with(&[0xFF, 0xD8]) {
        ("jpeg", "image/jpeg")
    } else if d.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if d.starts_with(b"BM") {
        ("bmp", "image/bmp")
    } else if d.len() > 44 && d[0..4] == [1, 0, 0, 0] && &d[40..44] == b" EMF" {
        ("emf", "image/x-emf")
    } else if d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) || d.starts_with(&[1, 0, 9, 0]) {
        ("wmf", "image/x-wmf")
    } else if d.starts_with(b"II*\0") || d.starts_with(b"MM\0*") {
        ("tiff", "image/tiff")
    } else if d.windows(4).take(512).any(|w| w == b"<svg") {
        ("svg", "image/svg+xml")
    } else {
        ("bin", "application/octet-stream")
    }
}

/// El tamaño en píxeles de un PNG, JPEG, GIF o BMP.
pub fn tam_imagen(d: &[u8]) -> Option<(u32, u32)> {
    let be32 = |i: usize| {
        d.get(i..i + 4)
            .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    };
    let le32 = |i: usize| {
        d.get(i..i + 4)
            .map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    match tipo_imagen(d).0 {
        "png" => Some((be32(16)?, be32(20)?)),
        "gif" => Some((
            u16::from_le_bytes([*d.get(6)?, *d.get(7)?]) as u32,
            u16::from_le_bytes([*d.get(8)?, *d.get(9)?]) as u32,
        )),
        "bmp" => Some((le32(18)?.unsigned_abs(), le32(22)?.unsigned_abs())),
        "jpeg" => {
            let mut i = 2;
            while i + 9 < d.len() {
                if d[i] != 0xFF {
                    return None;
                }
                let m = d[i + 1];
                let l = u16::from_be_bytes([d[i + 2], d[i + 3]]) as usize;
                if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                    return Some((
                        u16::from_be_bytes([d[i + 7], d[i + 8]]) as u32,
                        u16::from_be_bytes([d[i + 5], d[i + 6]]) as u32,
                    ));
                }
                i += 2 + l;
            }
            None
        }
        _ => None,
    }
}

/// Un color `#rrggbb` o `rrggbb` (también `#rgb`).
pub fn color_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    let h = |i: usize, n: usize| u8::from_str_radix(s.get(i..i + n)?, 16).ok();
    match s.len() {
        6 => Some([h(0, 2)?, h(2, 2)?, h(4, 2)?]),
        3 => Some([h(0, 1)? * 17, h(1, 1)? * 17, h(2, 1)? * 17]),
        _ => None,
    }
}

/// Una posición dentro de una lista de tramos: (índice, bytes del último texto). Sirve para
/// cortar justo ahí aunque luego se hayan juntado tramos del mismo formato.
pub fn marca(v: &[Linea]) -> (usize, usize) {
    match v.last() {
        Some(Linea::Texto(t, _)) => (v.len() - 1, t.len()),
        _ => (v.len(), 0),
    }
}

/// Separa lo que hay después de `m` (ver [`marca`]).
pub fn separar(v: &mut Vec<Linea>, m: (usize, usize)) -> Vec<Linea> {
    let (i, n) = m;
    if i >= v.len() {
        return Vec::new();
    }
    let mut cola: Vec<Linea> = v.drain(i + 1..).collect();
    if let Linea::Texto(t, e) = &mut v[i]
        && n <= t.len()
        && t.is_char_boundary(n)
        && (n > 0 || i + 1 > 0)
    {
        let resto = t.split_off(n);
        let e2 = e.clone();
        if !resto.is_empty() {
            cola.insert(0, Linea::Texto(resto, e2));
        }
        if t.is_empty() {
            v.pop();
        }
    } else {
        cola.insert(0, v.remove(i));
    }
    cola
}
