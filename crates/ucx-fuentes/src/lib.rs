//! **Las letras del conversor**: un solo sitio que sabe medir texto (el [`Medidor`] que pide la
//! maquetación de `pixpin-office`) y dar los bytes de la cara exacta con que se pinta (para
//! incrustarla en un PDF o en una página web).
//!
//! Medir y pintar con la *misma* cara es lo que hace que un Word convertido parta los renglones
//! donde los parte Word: por eso, igual que PixPin en Android, las letras de Windows que no estén
//! instaladas se cambian por las que miden igual (Carlito ↔ Calibri, Caladea ↔ Cambria,
//! Liberation ↔ Arial / Times New Roman / Courier New / Arial Narrow), que van dentro del binario
//! con la característica `integradas`.
//!
//! Las del sistema se indexan la primera vez que se pide una familia que no está entre las
//! integradas, y se *mapean* (no se leen): una colección CJK son decenas de megas y solo se tocan
//! las páginas que se usan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub use pixpin_office::medidor::{Medidor, Metricas};
pub use pixpin_office::pagina::Letra;
pub use ttf_parser::OutlineBuilder as Contorno;

/// Los bytes de una cara: integrados (`'static`) o mapeados del disco (también `'static`: el
/// mapa vive lo que el proceso).
pub type Datos = &'static [u8];

/// Una cara de letra conocida (aún sin abrir).
pub struct Cara {
    pub datos: Datos,
    pub indice: u32,
    /// Familia en minúsculas, tal como la escribe la tabla `name`.
    pub familia: String,
    /// Nombre PostScript (para el PDF y el CSS).
    pub nombre_ps: String,
    pub negrita: bool,
    pub cursiva: bool,
    pub integrada: bool,
    abierta: OnceLock<Option<Abierta>>,
}

/// Una cara ya analizada.
pub struct Abierta {
    pub cara: ttf_parser::Face<'static>,
    pub em: f32,
    /// Ascenso, descenso, hueco (fracción de em), como DirectWrite (las del PC de PixPin).
    pub m: [f32; 3],
}

impl Cara {
    fn nueva(datos: Datos, indice: u32, integrada: bool) -> Option<Cara> {
        let cara = ttf_parser::Face::parse(datos, indice).ok()?;
        let mut familia = String::new();
        let mut tipografica = String::new();
        let mut nombre_ps = String::new();
        for n in cara.names() {
            let Some(s) = n.to_string() else { continue };
            match n.name_id {
                ttf_parser::name_id::FAMILY if familia.is_empty() => familia = s,
                ttf_parser::name_id::TYPOGRAPHIC_FAMILY if tipografica.is_empty() => tipografica = s,
                ttf_parser::name_id::POST_SCRIPT_NAME if nombre_ps.is_empty() => nombre_ps = s,
                _ => {}
            }
        }
        let familia = if tipografica.is_empty() { familia } else { tipografica };
        if familia.is_empty() {
            return None;
        }
        Some(Cara {
            datos,
            indice,
            familia: familia.trim().to_lowercase(),
            nombre_ps: if nombre_ps.is_empty() { familia.replace(' ', "") } else { nombre_ps },
            negrita: cara.is_bold() || cara.weight().to_number() >= 600,
            cursiva: cara.is_italic() || cara.is_oblique(),
            integrada,
            abierta: OnceLock::new(),
        })
    }

    /// La cara analizada (se analiza una vez).
    pub fn abierta(&self) -> Option<&Abierta> {
        self.abierta
            .get_or_init(|| {
                let cara = ttf_parser::Face::parse(self.datos, self.indice).ok()?;
                let em = cara.units_per_em().max(1) as f32;
                let hhea = cara.tables().hhea;
                let (mut asc, mut desc, mut hueco) =
                    (hhea.ascender as f32, (hhea.descender as f32).abs(), hhea.line_gap.max(0) as f32);
                if let Some(os2) = cara.tables().os2 {
                    if os2.use_typographic_metrics() {
                        asc = os2.typographic_ascender() as f32;
                        desc = (os2.typographic_descender() as f32).abs();
                        hueco = os2.typographic_line_gap().max(0) as f32;
                    } else if os2.windows_ascender() != 0 || os2.windows_descender() != 0 {
                        let (wa, wd) = (os2.windows_ascender() as f32, (os2.windows_descender() as f32).abs());
                        hueco = (asc + desc + hueco - wa - wd).max(0.0);
                        asc = wa;
                        desc = wd;
                    }
                }
                Some(Abierta { cara, em, m: [asc / em, desc / em, hueco / em] })
            })
            .as_ref()
    }

    /// Glifo y avance (en em) de un carácter; `None` si la cara no lo tiene.
    pub fn glifo(&self, c: char) -> Option<(u16, f32)> {
        let a = self.abierta()?;
        let g = a.cara.glyph_index(c)?;
        if g.0 == 0 {
            return None;
        }
        Some((g.0, a.cara.glyph_hor_advance(g).unwrap_or(0) as f32 / a.em))
    }

    pub fn tiene(&self, c: char) -> bool {
        self.abierta().and_then(|a| a.cara.glyph_index(c)).is_some_and(|g| g.0 != 0)
    }
}

/// Qué cara se usa para una letra pedida y qué hay que fingir (negrita o cursiva que el archivo
/// no trae).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Eleccion {
    pub cara: usize,
    pub negrita_falsa: bool,
    pub cursiva_falsa: bool,
}

/// Las letras que miden como las de Windows: su familia integrada por el nombre pedido.
pub fn equivalente_metrico(familia: &str) -> Option<&'static str> {
    Some(match familia.trim().to_lowercase().as_str() {
        "calibri" | "calibri light" | "carlito" | "aptos" | "aptos display" | "aptos narrow" | "aptos light" | "segoe ui" | "candara" | "corbel" => {
            "carlito"
        }
        "cambria" | "cambria math" | "caladea" | "georgia" | "constantia" => "caladea",
        "arial" | "helvetica" | "liberation sans" | "arimo" | "arial unicode ms" | "helvetica neue" | "verdana" | "tahoma" | "sans-serif" | "sans" => {
            "liberation sans"
        }
        "arial narrow" | "liberation sans narrow" => "liberation sans narrow",
        "times new roman" | "times" | "liberation serif" | "tinos" | "serif" | "book antiqua" | "garamond" | "palatino linotype" => "liberation serif",
        "courier new" | "courier" | "liberation mono" | "cousine" | "consolas" | "lucida console" | "monospace" => "liberation mono",
        _ => return None,
    })
}

/// Las letras de Office que aquí se miden con otra que no mide igual (Verdana con Liberation Sans,
/// Georgia con Caladea): en Word están, así que un texto de un PDF con ellas mide en Word lo que
/// medía en el PDF, no lo que dé esta librería.
pub fn metrica_aproximada(familia: &str) -> bool {
    let f = familia.trim().to_lowercase();
    matches!(
        f.as_str(),
        "aptos" | "aptos display" | "aptos narrow" | "aptos light" | "segoe ui" | "candara" | "corbel" | "georgia" | "constantia" | "verdana" | "tahoma" | "book antiqua" | "garamond" | "palatino linotype" | "consolas" | "lucida console"
    ) && !Libreria::global().existe(&f)
}

/// El nombre con que Office conoce una familia: las sustitutas libres vuelven a su original
/// (un PDF hecho con LibreOffice trae «Carlito», pero en Word debe decir «Calibri»).
pub fn nombre_office(familia: &str) -> String {
    match familia.trim().to_lowercase().as_str() {
        "carlito" => "Calibri".into(),
        "caladea" => "Cambria".into(),
        "liberation sans" | "arimo" | "helvetica" | "nimbus sans" | "nimbus sans l" => "Arial".into(),
        // Arial Unicode MS mide como Arial en latín, pero ya no viene con Windows ni con Office, y
        // LibreOffice la cambia por otra más ancha: los renglones se parten antes y las hojas se
        // desbordan. Lo mismo con los nombres genéricos de CSS.
        "arial unicode ms" | "arialunicodems" | "helvetica neue" | "sans-serif" | "sans" => "Arial".into(),
        "serif" => "Times New Roman".into(),
        "monospace" => "Courier New".into(),
        "liberation sans narrow" | "nimbus sans narrow" => "Arial Narrow".into(),
        "liberation serif" | "tinos" | "times" | "nimbus roman" | "nimbus roman no9 l" => "Times New Roman".into(),
        "liberation mono" | "cousine" | "courier" | "nimbus mono" | "nimbus mono ps" => "Courier New".into(),
        "symbol" | "zapf dingbats" | "zapfdingbats" => "Symbol".into(),
        _ => familia.trim().to_string(),
    }
}

/// De qué clase es una familia: de remates, de palo seco o de ancho fijo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clase {
    Remates,
    PaloSeco,
    Fija,
}

/// La clase de las familias cuyo nombre no la dice («AdvOT483a8203», «Minion»), aprendida del
/// dibujo de sus letras al leer el PDF.
static CLASES: RwLock<Option<HashMap<String, Clase>>> = RwLock::new(None);

/// Apunta la clase de una familia (medida en el documento) para [`es_serif`] y [`es_fija`].
pub fn anotar_clase(familia: &str, clase: Clase) {
    CLASES.write().unwrap().get_or_insert_with(HashMap::new).insert(familia.trim().to_lowercase(), clase);
}

fn clase_anotada(f: &str) -> Option<Clase> {
    CLASES.read().unwrap().as_ref()?.get(f.trim()).copied()
}

/// Si una familia desconocida es de las de remates (la heurística del PC de PixPin).
pub fn es_serif(familia: &str) -> bool {
    let f = familia.to_ascii_lowercase();
    if let Some(c) = clase_anotada(&f) {
        return c == Clase::Remates;
    }
    ["times", "serif", "georgia", "garamond", "cambria", "book", "roman", "palatino", "bodoni", "minion", "century", "baskerville", "mincho", "song"]
        .iter()
        .any(|k| f.contains(k))
        && !f.contains("sans")
}

/// Si una familia desconocida es de ancho fijo.
pub fn es_fija(familia: &str) -> bool {
    let f = familia.to_ascii_lowercase();
    if let Some(c) = clase_anotada(&f) {
        return c == Clase::Fija;
    }
    ["mono", "consolas", "courier", "code", "lucida console", "fixed"].iter().any(|k| f.contains(k))
}

/// Quita el prefijo de subconjunto de un PDF (`ABCDEF+Arial-BoldMT`) y separa familia y estilo de
/// un nombre PostScript: `("Arial", negrita, cursiva)`.
pub fn familia_de_nombre_ps(ps: &str) -> (String, bool, bool) {
    let mut s = ps;
    if s.len() > 7 && s.as_bytes()[6] == b'+' && s[..6].bytes().all(|b| b.is_ascii_uppercase()) {
        s = &s[7..];
    }
    // Las letras con que las revistas reescriben las suyas («AdvOT483a8203.I+22»): el trozo de la
    // fuente («+22») no es otra letra, y el estilo va tras un punto.
    let mut adv = "";
    if s.starts_with("Adv") {
        s = s.split('+').next().unwrap_or(s);
        if let Some((base, e @ ("B" | "I" | "BI"))) = s.split_once('.') {
            s = base;
            adv = e;
        }
    }
    let bajo = s.to_ascii_lowercase();
    // (Abreviado tras el guion, como en las de Linotype y Adobe: «FranklinGothicLTPro-Dm».)
    let estilo = bajo.split('-').skip(1).any(|e| {
        let e = e.trim_end_matches("it").trim_end_matches("ob").trim_end_matches("cn");
        matches!(e, "dm" | "db" | "hv" | "blk" | "bd" | "xbd" | "eb" | "ub")
    });
    let negrita = estilo || adv.contains('B') || ["bold", "black", "heavy", "semibold", "demi", "extrabold"].iter().any(|k| bajo.contains(k));
    let cursiva = adv.contains('I') || ["italic", "oblique", "ital", "-it", "slanted"].iter().any(|k| bajo.contains(k));
    let base = s.split([',', '-']).next().unwrap_or(s);
    // «TimesNewRomanPSMT» → «Times New Roman»; «ArialMT» → «Arial».
    let base = base.trim_end_matches("MT").trim_end_matches("PS").trim_end_matches("PSMT");
    let mut fam = String::new();
    let cs: Vec<char> = base.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        if i > 0 && c.is_uppercase() && cs[i - 1].is_lowercase() {
            fam.push(' ');
        }
        fam.push(c);
    }
    let fam = fam
        .replace("Bold", "")
        .replace("Italic", "")
        .replace("Regular", "")
        // (Las familias que se escriben con mayúsculas dentro: «DejaVuSans» es «DejaVu Sans».)
        .replace("Deja Vu", "DejaVu")
        .trim()
        .to_string();
    let mut fam = if fam.is_empty() { s.to_string() } else { fam };
    // El peso intermedio o fino es otra familia («Franklin Gothic Medium», «Roboto Light», como
    // las nombra Windows): no mide ni pesa como la normal.
    for e in bajo.split('-').skip(1) {
        let e = e.trim_end_matches("italic").trim_end_matches("it");
        let peso = match e {
            "md" | "medium" | "med" => " Medium",
            "lt" | "light" | "lg" => " Light",
            _ => continue,
        };
        fam.push_str(peso);
    }
    (fam, negrita, cursiva)
}

/// Los caracteres de las letras de símbolos de Windows (Symbol, Wingdings), que Word escribe en
/// la zona de uso privado (U+F020–U+F0FF), a su equivalente Unicode. Los que no se conocen se
/// dejan como están.
pub fn simbolo(c: char) -> char {
    match c as u32 {
        0xF0B7 | 0xF09F | 0xF06C => '•',
        0xF0A7 | 0xF06E => '▪',
        0xF0A8 | 0xF075 => '◆',
        0xF0D8 | 0xF0E0 | 0xF0E8 => '➢',
        0xF0FC => '✓',
        0xF0FB => '✗',
        0xF0FE => '☑',
        0xF06F | 0xF071 => '□',
        0xF076 => '❖',
        0xF0AE => '→',
        0xF0B0 => '°',
        0xF0B1 => '±',
        0xF0B4 => '×',
        0xF0B8 => '÷',
        0xF0A3 => '≤',
        0xF0B3 => '≥',
        0xF0B9 => '≠',
        0xF0A5 => '∞',
        0xF0E5 => '∑',
        0xF0D6 => '√',
        0xF06D => 'μ',
        0xF061 => 'α',
        0xF062 => 'β',
        0xF067 => 'γ',
        0xF064 => 'δ',
        0xF070 => 'π',
        0xF057 => 'Ω',
        0xF02D => '−',
        _ => c,
    }
}

/// La codificación de Symbol (la de Adobe, la misma de Windows), de 0x21 a 0x7E y de 0xA0 a 0xFE.
const SYMBOL_BAJA: &str = "!∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
const SYMBOL_ALTA: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{F0F0}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// El carácter Unicode del código `b` de una letra de símbolos de Windows por su nombre
/// PostScript: la misma casilla es «≤» en Symbol y un círculo en Wingdings, así que sin mirar la
/// letra se confunden. `None`: no es una de esas letras, o el código no se conoce.
pub fn simbolo_de(ps: &str, b: u8) -> Option<char> {
    let n: String = ps.rsplit('+').next().unwrap_or(ps).chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    if n == "symbol" || n == "symbolmt" || n.starts_with("symbolmt") || n.starts_with("symbolbold") || n.starts_with("symbolitalic") {
        let c = match b {
            0x21..=0x7E => SYMBOL_BAJA.chars().nth(b as usize - 0x21),
            0xA0..=0xFE => SYMBOL_ALTA.chars().nth(b as usize - 0xA0),
            _ => None,
        };
        return c.filter(|c| *c != '\u{F0F0}');
    }
    if n.starts_with("wingdings2") {
        return Some(match b {
            0x4F => '✗',
            0x50 => '✓',
            0x51 | 0x53 | 0x54 => '☒',
            0x52 => '☑',
            0x97 => '•',
            0x98 => '●',
            0xA2 => '■',
            0xA3 => '□',
            _ => return None,
        });
    }
    if n.starts_with("wingdings3") {
        return Some(match b {
            0x66 => '←',
            0x67 => '→',
            0x68 => '↑',
            0x69 => '↓',
            0x70 => '▲',
            0x71 => '▼',
            0x74 | 0x77 => '◀',
            0x75 | 0x7D => '▶',
            _ => return None,
        });
    }
    if n.starts_with("webdings") {
        return Some(match b {
            0x33 => '◀',
            0x34 => '▶',
            0x35 => '▲',
            0x36 => '▼',
            0x61 => '✓',
            0x63 => '□',
            0x67 => '■',
            0x6E => '●',
            0x72 => '✗',
            _ => return None,
        });
    }
    if !n.starts_with("wingdings") {
        return None;
    }
    let desde = |ini: u32, b0: u8| char::from_u32(ini + (b - b0) as u32);
    Some(match b {
        0x22 => '✂',
        0x23 => '✁',
        0x28 => '☎',
        0x29 => '✆',
        0x2A | 0x2B => '✉',
        0x36 => '⌛',
        0x3E => '✇',
        0x3F | 0x40 => '✍',
        0x41 => '✌',
        0x45 => '☜',
        0x46 => '☞',
        0x47 => '☝',
        0x48 => '☟',
        0x4A => '☺',
        0x4C => '☹',
        0x4F => '⚐',
        0x51 => '✈',
        0x52 => '☼',
        0x54 => '❄',
        0x56 => '✞',
        0x58 => '✠',
        0x59 => '✡',
        0x5A => '☪',
        0x5B => '☯',
        0x5D => '☸',
        0x5E..=0x69 => return desde(0x2648, 0x5E),
        0x6C => '●',
        0x6D => '❍',
        0x6E => '■',
        0x6F | 0x70 => '□',
        0x71 => '❑',
        0x72 => '❒',
        0x73 => '⬧',
        0x74 | 0x75 => '◆',
        0x76 => '❖',
        0x77 => '⬥',
        0x78 => '☒',
        0x7A => '⌘',
        0x80 => '⓪',
        0x81..=0x8A => return desde(0x2460, 0x81),
        0x8B => '⓿',
        0x8C..=0x95 => return desde(0x2776, 0x8C),
        0x9E => '·',
        0x9F => '•',
        0xA0 | 0xA7 => '▪',
        0xA1 | 0xA2 | 0xA6 => '○',
        0xA3 => '◯',
        0xA4 => '◉',
        0xA5 => '◎',
        0xA8 => '◻',
        0xAA => '✦',
        0xAB => '★',
        0xAC => '✶',
        0xAD => '✴',
        0xAE => '✹',
        0xAF => '✵',
        0xB1 => '⌖',
        0xB2 => '⟡',
        0xB5 => '✪',
        0xB6 => '✰',
        0xD5 => '⌫',
        0xD6 => '⌦',
        0xD8 => '➢',
        0xDF | 0xE7 => '←',
        0xE0 => '→',
        0xE1 | 0xE9 => '↑',
        0xE2 | 0xEA => '↓',
        0xE3 => '↖',
        0xE4 => '↗',
        0xE5 => '↙',
        0xE6 => '↘',
        0xE8 => '➔',
        0xEF => '⇦',
        0xF0 => '⇨',
        0xF1 => '⇧',
        0xF2 => '⇩',
        0xF3 => '⬄',
        0xF4 => '⇳',
        0xFB => '✗',
        0xFC => '✓',
        0xFD => '☒',
        0xFE => '☑',
        _ => return None,
    })
}

/// Las mayúsculas de las fuentes matemáticas de TeX cuyos nombres de glifo son letras corrientes
/// pero cuyo dibujo es otro carácter: la pizarra de `msbm` (ℝ), la caligráfica de `cmsy` (𝒩) y
/// la gótica de `eufm` (𝔤). Sin esto, `\mathcal{N}` y `\mathbb{N}` salían iguales («ℕ» o «N»).
pub fn letra_de_tex(ps: &str, c: char) -> Option<char> {
    let b = ps.rsplit('+').next().unwrap_or(ps).to_ascii_lowercase();
    let sin = |p: &[&str]| p.iter().any(|x| b.starts_with(x));
    let n = c as u32;
    let en = |may: u32, min: Option<u32>| match c {
        'A'..='Z' => char::from_u32(may + n - 'A' as u32),
        'a'..='z' => min.and_then(|m| char::from_u32(m + n - 'a' as u32)),
        _ => None,
    };
    if sin(&["msbm", "txsyb", "pxsyb", "bbm", "bbold", "dsrom", "dsss"]) {
        return match c {
            'C' => Some('ℂ'),
            'H' => Some('ℍ'),
            'N' => Some('ℕ'),
            'P' => Some('ℙ'),
            'Q' => Some('ℚ'),
            'R' => Some('ℝ'),
            'Z' => Some('ℤ'),
            // (En msbm solo hay mayúsculas y la k.)
            _ => en(0x1D538, Some(0x1D552)),
        };
    }
    if sin(&["cmsy", "cmbsy", "lmsy", "lmmathsymbols", "rsfs", "eusm", "txsy", "pxsy", "tex_cm_maths_symbols"]) {
        return match c {
            'B' => Some('ℬ'),
            'E' => Some('ℰ'),
            'F' => Some('ℱ'),
            'H' => Some('ℋ'),
            'I' => Some('ℐ'),
            'L' => Some('ℒ'),
            'M' => Some('ℳ'),
            'R' => Some('ℛ'),
            _ => en(0x1D49C, None),
        };
    }
    if sin(&["eufm", "eufb"]) {
        return match c {
            'C' => Some('ℭ'),
            'H' => Some('ℌ'),
            'I' => Some('ℑ'),
            'R' => Some('ℜ'),
            'Z' => Some('ℨ'),
            _ => en(0x1D504, Some(0x1D51E)),
        };
    }
    None
}

/// Los signos de las fuentes matemáticas de TeX por su código, para lo que el nombre del glifo no
/// da o da mal: `c` es el carácter que se había leído.
///
/// * Las tres letras griegas con dos dibujos (`\epsilon` ϵ y `\varepsilon` ε, `\phi` ϕ y
///   `\varphi` φ): la lista de glifos de Adobe pone `phi` y `phi1` al revés que TeX.
/// * Copias de CMSY sin nombres de glifo («TeX_CM_Maths_Symbols»), que quedaban sin carácter.
pub fn signo_de_tex(ps: &str, codigo: u32, c: char) -> Option<char> {
    let b = ps.rsplit('+').next().unwrap_or(ps).to_ascii_lowercase();
    let sin = |p: &[&str]| p.iter().any(|x| b.starts_with(x));
    if sin(&["cmmi", "cmmib"]) {
        return match (codigo, c) {
            (15, 'ε' | 'ϵ') => Some('ϵ'),
            (30, 'φ' | 'ϕ') => Some('ϕ'),
            (39, 'φ' | 'ϕ') => Some('φ'),
            _ => None,
        };
    }
    // (3B2, el programa de muchas revistas.)
    if c == '\u{FFFD}' && sin(&["advp4c4e74", "advp4c4e46"]) {
        return match codigo {
            1 => Some('['),
            2 | 3 => Some(']'),
            _ => None,
        };
    }
    // (CMEX sin nombres: el código de los operadores grandes es el de una mayúscula.)
    if sin(&["tex_cm_maths_extension"]) {
        return "PQRSTUVWXYZ[".chars().position(|x| x as u32 == codigo).filter(|_| c as u32 == codigo).and_then(|i| "∑∏∫⋃⋂⨄⋀⋁∑∏∫⋃".chars().nth(i));
    }
    // Las letras de estas son las griegas, en el orden de Symbol.
    if sin(&["pi_chars", "universalgreek"]) && c.is_ascii_alphabetic() {
        return SYMBOL_BAJA.chars().nth(c as usize - 0x21);
    }
    // Las fórmulas de LibreOffice: paréntesis y griegas en su zona de uso privado.
    if sin(&["opensymbol", "starsymbol"]) {
        return match c as u32 {
            0xE085 => Some('>'),
            0xE09E => Some('('),
            0xE09F => Some(')'),
            n @ 0xE0AC..=0xE0B6 => "ΓΔΘΛΞΠΣΥΦΨΩ".chars().nth((n - 0xE0AC) as usize),
            n @ 0xE0B7..=0xE0CE => "αβγδεζηθικλμνξοπρστυφχψω".chars().nth((n - 0xE0B7) as usize),
            _ => None,
        };
    }
    let desconocido = c == '\u{FFFD}' || (c as u32) < 0x20;
    if sin(&["cmsy", "cmbsy", "tex_cm_maths_symbols"]) {
        if matches!(c, '〈' | '〉') {
            return Some(if c == '〈' { '⟨' } else { '⟩' });
        }
        const OMS: &str = "−·×∗÷⋄±∓⊕⊖⊗⊘⊙◯∘•≍≡⊆⊇≤≥≼≽∼≈⊂⊃≪≫≺≻←→↑↓↔↗↘≃⇐⇒⇑⇓⇔↖↙∝′∞∈∋△▽̸";
        return if desconocido { OMS.chars().nth(codigo as usize) } else { None };
    }
    None
}

/// [`simbolo`] sobre un texto entero (sin copiar si no hay nada que cambiar).
pub fn sin_pua(s: &str) -> std::borrow::Cow<'_, str> {
    if s.chars().any(|c| ('\u{F020}'..='\u{F0FF}').contains(&c)) {
        s.chars().map(simbolo).collect::<String>().into()
    } else {
        s.into()
    }
}

/// Familia, negrita y cursiva de una fuente de PDF por su nombre PostScript y su descriptor
/// (`/Flags`, `/FontWeight`, `/ItalicAngle`). Reconoce las familias que más aparecen en PDF que
/// no son de Office: las 14 estándar, las Nimbus/URW de Ghostscript y las Computer Modern de
/// LaTeX, y las lleva a su equivalente de Office.
pub fn interpretar_fuente_pdf(ps: &str, flags: u32, peso: Option<u32>, angulo: f32) -> (String, bool, bool) {
    let (fam, mut negrita, mut cursiva) = familia_de_nombre_ps(ps);
    let base = ps.rsplit('+').next().unwrap_or(ps);
    let b = base.to_ascii_lowercase();
    let sin = |p: &str| b.starts_with(p);
    // Sufijos de estilo de las URW / Computer Modern.
    if b.contains("medi") || b.contains("-bd") || b.ends_with("bd") || sin("cmbx") || sin("cmb") && !sin("cmbr") || b.contains("-b-") {
        negrita = true;
    }
    if b.contains("ital") || b.contains("obli") || sin("cmti") || sin("cmmi") || sin("cmsl") || b.ends_with("-it") || b.contains("-reguita") || b.contains("-mediita") {
        cursiva = true;
    }
    if peso.is_some_and(|w| w >= 600) || flags & (1 << 18) != 0 {
        negrita = true;
    }
    if flags & 64 != 0 || angulo.abs() > 3.0 {
        cursiva = true;
    }
    let fija = flags & 1 != 0;
    let serif = flags & 2 != 0;
    let familia = if sin("times") || sin("nimbusrom") || sin("nimbus roman") || sin("ptmr") || sin("dutch") || sin("tex gyre termes") || sin("texgyretermes") {
        "Times New Roman".to_string()
    } else if (sin("helvetica") || sin("nimbussan") || sin("arial") || sin("swiss")) && ["narrow", "cond", "-cn", "compressed"].iter().any(|k| b.contains(k)) {
        // (Las estrechas de la familia, que no miden como Arial.)
        "Arial Narrow".to_string()
    } else if sin("helvetica") || sin("nimbussan") || sin("nimbus sans") || sin("phvr") || sin("swiss") || sin("texgyreheros") || sin("arialmt") {
        "Arial".to_string()
    } else if sin("courier") || sin("nimbusmon") || sin("pcrr") || sin("texgyrecursor") {
        "Courier New".to_string()
    } else if sin("cmtt") || sin("sftt") || sin("sfmono") || sin("lmmono") {
        "Courier New".to_string()
    } else if sin("cmss") || sin("lmsans") {
        "Arial".to_string()
    } else if sin("cm") && b.len() <= 8 || sin("lmroman") || sin("sfrm") || sin("sfbx") || sin("sfti") {
        "Times New Roman".to_string()
    } else if sin("symbol") || sin("cmsy") || sin("msbm") || sin("msam") || sin("cmex") {
        "Symbol".to_string()
    } else if fam.trim().is_empty() || fam.chars().all(|c| c.is_ascii_digit()) || fam.starts_with("F") && fam.len() <= 4 {
        (if fija { "Courier New" } else if serif { "Times New Roman" } else { "Arial" }).to_string()
    } else {
        fam
    };
    (familia, negrita, cursiva)
}

/// Todas las letras que conoce el conversor.
pub struct Libreria {
    caras: RwLock<Vec<Arc<Cara>>>,
    sistema_indexado: OnceLock<()>,
    carpetas_sistema: Vec<PathBuf>,
    /// (familia pedida, negrita, cursiva) → elección: se resuelve una vez.
    elecciones: Mutex<HashMap<(String, bool, bool), Eleccion>>,
    /// carácter → cara de reserva que lo tiene.
    reserva: Mutex<HashMap<char, Option<usize>>>,
}

#[cfg(feature = "integradas")]
const INTEGRADAS: &[&[u8]] = &[
    include_bytes!("../../../assets/fuentes/Carlito-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/Carlito-Bold.ttf"),
    include_bytes!("../../../assets/fuentes/Caladea-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/Caladea-Bold.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSans-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSans-Bold.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSans-Italic.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSansNarrow-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSansNarrow-Bold.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSerif-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSerif-Bold.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationMono-Regular.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationMono-Bold.ttf"),
    // Las cursivas: sin ellas un renglón en cursiva se medía con la redonda (en Times es un 3 %
    // más ancha o más estrecha según las letras) y en Word se partía donde no debía.
    include_bytes!("../../../assets/fuentes/LiberationSerif-Italic.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSerif-BoldItalic.ttf"),
    include_bytes!("../../../assets/fuentes/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../../../assets/fuentes/Caladea-Italic.ttf"),
    include_bytes!("../../../assets/fuentes/Caladea-BoldItalic.ttf"),
    include_bytes!("../../../assets/fuentes/Carlito-Italic.ttf"),
    include_bytes!("../../../assets/fuentes/Carlito-BoldItalic.ttf"),
];
#[cfg(not(feature = "integradas"))]
const INTEGRADAS: &[&[u8]] = &[];

/// Las carpetas de letras del sistema de cada plataforma.
pub fn carpetas_del_sistema() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(target_os = "windows") {
        let raiz = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        v.push(Path::new(&raiz).join("Fonts"));
        if let Ok(l) = std::env::var("LOCALAPPDATA") {
            v.push(Path::new(&l).join("Microsoft\\Windows\\Fonts"));
        }
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        v.extend(["/System/Library/Fonts", "/Library/Fonts", "/System/Library/Fonts/Supplemental"].map(PathBuf::from));
        if let Ok(h) = std::env::var("HOME") {
            v.push(Path::new(&h).join("Library/Fonts"));
        }
    } else if cfg!(target_os = "android") {
        v.push(PathBuf::from("/system/fonts"));
    } else {
        v.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        if let Ok(h) = std::env::var("HOME") {
            v.push(Path::new(&h).join(".local/share/fonts"));
            v.push(Path::new(&h).join(".fonts"));
        }
    }
    if let Ok(extra) = std::env::var("UCX_FUENTES") {
        v.extend(std::env::split_paths(&extra));
    }
    v
}

fn mapear(ruta: &Path) -> Option<Datos> {
    let f = std::fs::File::open(ruta).ok()?;
    // SAFETY: archivos de letra de solo lectura; el mapa se filtra a propósito y vive lo que el
    // proceso (hay uno por archivo y solo se mapean los que se usan al indexar).
    let mapa = unsafe { memmap2::Mmap::map(&f) }.ok()?;
    let mapa: &'static memmap2::Mmap = Box::leak(Box::new(mapa));
    Some(&mapa[..])
}

fn archivos_de(carpeta: &Path, salida: &mut Vec<PathBuf>, prof: u32) {
    let Ok(d) = std::fs::read_dir(carpeta) else { return };
    let mut v: Vec<PathBuf> = d.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            if prof < 4 {
                archivos_de(&p, salida, prof + 1);
            }
        } else if matches!(
            p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
            Some("ttf" | "otf" | "ttc" | "otc")
        ) {
            salida.push(p);
        }
    }
}

impl Libreria {
    /// Una librería con las letras integradas; las del sistema (`sistema`) se indexan cuando
    /// haga falta una familia que no está.
    pub fn nueva(sistema: bool) -> Libreria {
        let mut caras = Vec::new();
        for d in INTEGRADAS {
            if let Some(c) = Cara::nueva(d, 0, true) {
                caras.push(Arc::new(c));
            }
        }
        Libreria {
            caras: RwLock::new(caras),
            sistema_indexado: OnceLock::new(),
            carpetas_sistema: if sistema { carpetas_del_sistema() } else { Vec::new() },
            elecciones: Mutex::new(HashMap::new()),
            reserva: Mutex::new(HashMap::new()),
        }
    }

    /// La del proceso, con las del sistema.
    pub fn global() -> &'static Libreria {
        static L: OnceLock<Libreria> = OnceLock::new();
        L.get_or_init(|| Libreria::nueva(std::env::var_os("UCX_SIN_FUENTES_DEL_SISTEMA").is_none()))
    }

    /// Añade una letra desde memoria (las incrustadas en un PDF, las que trae el usuario).
    /// Devuelve los índices de las caras añadidas.
    pub fn agregar(&self, datos: Vec<u8>) -> Vec<usize> {
        let datos: Datos = Box::leak(datos.into_boxed_slice());
        let n = ttf_parser::fonts_in_collection(datos).unwrap_or(1);
        let mut w = self.caras.write().unwrap();
        let mut v = Vec::new();
        for i in 0..n.min(32) {
            if let Some(c) = Cara::nueva(datos, i, false) {
                v.push(w.len());
                w.push(Arc::new(c));
            }
        }
        drop(w);
        self.elecciones.lock().unwrap().clear();
        v
    }

    fn indexar_sistema(&self) {
        self.sistema_indexado.get_or_init(|| {
            let mut archivos = Vec::new();
            for c in &self.carpetas_sistema {
                archivos_de(c, &mut archivos, 0);
            }
            let mut nuevas = Vec::new();
            for a in archivos {
                let Some(d) = mapear(&a) else { continue };
                let n = ttf_parser::fonts_in_collection(d).unwrap_or(1);
                for i in 0..n.min(16) {
                    if let Some(c) = Cara::nueva(d, i, false) {
                        nuevas.push(Arc::new(c));
                    }
                }
            }
            self.caras.write().unwrap().extend(nuevas);
        });
    }

    pub fn cara(&self, i: usize) -> Arc<Cara> {
        self.caras.read().unwrap()[i].clone()
    }

    pub fn cuantas(&self) -> usize {
        self.caras.read().unwrap().len()
    }

    fn buscar(&self, familia: &str, negrita: bool, cursiva: bool, solo_integradas: bool) -> Option<Eleccion> {
        let caras = self.caras.read().unwrap();
        let mut mejor: Option<(i32, usize)> = None;
        for (i, c) in caras.iter().enumerate() {
            if c.familia != familia || (solo_integradas && !c.integrada) {
                continue;
            }
            let p = (c.negrita == negrita) as i32 * 2 + (c.cursiva == cursiva) as i32;
            if mejor.is_none_or(|(m, _)| p > m) {
                mejor = Some((p, i));
            }
        }
        mejor.map(|(_, i)| Eleccion { cara: i, negrita_falsa: negrita && !caras[i].negrita, cursiva_falsa: cursiva && !caras[i].cursiva })
    }

    /// Si hay alguna cara de esa familia (integrada, del sistema o añadida) o una integrada que
    /// mide como ella.
    pub fn familia_disponible(&self, familia: &str) -> bool {
        let f = familia.trim().to_lowercase();
        if equivalente_metrico(&f).is_some() || self.buscar(&f, false, false, false).is_some() {
            return true;
        }
        self.indexar_sistema();
        self.buscar(&f, false, false, false).is_some()
    }

    /// La cara que pinta una letra pedida. Orden: la familia tal cual (integradas y del
    /// usuario, luego las del sistema), su equivalente métrico, y por último palo seco, con
    /// remates o de ancho fijo según el nombre.
    pub fn elegir(&self, letra: &Letra) -> Eleccion {
        let clave = (letra.familia.trim().to_lowercase(), letra.negrita, letra.cursiva);
        if let Some(e) = self.elecciones.lock().unwrap().get(&clave) {
            return *e;
        }
        let (f, n, k) = (&clave.0, clave.1, clave.2);
        let e = self
            .buscar(f, n, k, false)
            .or_else(|| equivalente_metrico(f).and_then(|q| self.buscar(q, n, k, true)))
            .or_else(|| {
                self.indexar_sistema();
                self.buscar(f, n, k, false)
            })
            .or_else(|| {
                let q = if es_fija(f) { "liberation mono" } else if es_serif(f) { "liberation serif" } else { "liberation sans" };
                self.buscar(q, n, k, false)
            })
            .or_else(|| {
                // Sin integradas: la primera que haya.
                self.indexar_sistema();
                (self.cuantas() > 0).then_some(Eleccion { cara: 0, negrita_falsa: n, cursiva_falsa: k })
            })
            .unwrap_or(Eleccion { cara: usize::MAX, negrita_falsa: n, cursiva_falsa: k });
        self.elecciones.lock().unwrap().insert(clave, e);
        e
    }

    /// Una cara que tenga `c`, para lo que la elegida no trae (símbolos, CJK, emoji...).
    pub fn reserva_para(&self, c: char) -> Option<usize> {
        if let Some(r) = self.reserva.lock().unwrap().get(&c) {
            return *r;
        }
        let mirar = |l: &Libreria| {
            let caras = l.caras.read().unwrap();
            caras.iter().position(|cara| cara.tiene(c))
        };
        let mut r = mirar(self);
        if r.is_none() {
            self.indexar_sistema();
            r = mirar(self);
        }
        self.reserva.lock().unwrap().insert(c, r);
        r
    }

    /// Parte un texto en trozos que pinta una sola cara: `(cara, desde, hasta)` en bytes.
    pub fn trozos(&self, texto: &str, letra: &Letra) -> Vec<(usize, usize, usize)> {
        let e = self.elegir(letra);
        if e.cara == usize::MAX {
            return Vec::new();
        }
        let principal = self.cara(e.cara);
        let mut v: Vec<(usize, usize, usize)> = Vec::new();
        for (i, c) in texto.char_indices() {
            let cara = if c.is_whitespace() || c.is_control() || principal.tiene(c) { e.cara } else { self.reserva_para(c).unwrap_or(e.cara) };
            let fin = i + c.len_utf8();
            match v.last_mut() {
                Some(u) if u.0 == cara => u.2 = fin,
                _ => v.push((cara, i, fin)),
            }
        }
        v
    }
}

impl Medidor for Libreria {
    fn avances(&self, texto: &str, letra: &Letra, salida: &mut Vec<f32>) {
        let e = self.elegir(letra);
        if e.cara == usize::MAX {
            salida.extend(texto.chars().map(|_| letra.tam * 0.5));
            return;
        }
        let p = self.cara(e.cara);
        // La negrita fingida engorda cada letra un poco (como el trazo con que se pinta).
        let extra = if e.negrita_falsa { letra.tam * 0.02 } else { 0.0 };
        for c in texto.chars() {
            let c = simbolo(c);
            let a = match p.glifo(c) {
                Some((_, a)) => a,
                None if c == '\t' => p.glifo(' ').map(|g| g.1).unwrap_or(0.25),
                None if c.is_control() => 0.0,
                None => self.reserva_para(c).and_then(|r| self.cara(r).glifo(c)).map(|g| g.1).unwrap_or(0.5),
            };
            salida.push(a * letra.tam + extra);
        }
    }

    fn metricas(&self, letra: &Letra) -> Metricas {
        let e = self.elegir(letra);
        let m = if e.cara == usize::MAX { None } else { self.cara(e.cara).abierta().map(|a| a.m) };
        let m = m.unwrap_or([0.905, 0.212, 0.033]);
        Metricas { ascenso: m[0] * letra.tam, descenso: m[1] * letra.tam, hueco: m[2] * letra.tam }
    }

    fn existe(&self, familia: &str) -> bool {
        let f = familia.trim().to_lowercase();
        if self.buscar(&f, false, false, false).is_some() {
            return true;
        }
        self.indexar_sistema();
        self.buscar(&f, false, false, false).is_some()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cada_letra_de_simbolos_tiene_su_tabla() {
        assert_eq!(SYMBOL_BAJA.chars().count(), 0x7E - 0x21 + 1);
        assert_eq!(SYMBOL_ALTA.chars().count(), 0xFE - 0xA0 + 1);
        for (b, s, w) in [(0xA3, '≤', '◯'), (0x6D, 'μ', '❍'), (0xB1, '±', '⌖'), (0xE0, '◊', '→'), (0xA7, '♣', '▪')] {
            assert_eq!(simbolo_de("ABCDEF+SymbolMT", b), Some(s));
            assert_eq!(simbolo_de("Wingdings-Regular", b), Some(w));
        }
        assert_eq!(simbolo_de("Symbol", 0x2A), Some('∗'));
        assert_eq!(simbolo_de("Symbol", 0xB9), Some('≠'));
        assert_eq!(simbolo_de("Symbol", 0xE5), Some('∑'));
        assert_eq!(simbolo_de("Symbol", 0xFE), Some('⎭'));
        assert_eq!(simbolo_de("SymbolGreekU-Italic", 0x61), None);
        assert_eq!(simbolo_de("ArialMT", 0xA3), None);
    }

    #[test]
    fn las_mayusculas_de_tex_son_las_de_su_dibujo() {
        assert_eq!(letra_de_tex("MSBM10", 'N'), Some('ℕ'));
        assert_eq!(letra_de_tex("CMSY10", 'N'), Some('𝒩'));
        assert_eq!(letra_de_tex("CMSY7", 'L'), Some('ℒ'));
        assert_eq!(letra_de_tex("EUFM10", 'g'), Some('𝔤'));
        assert_eq!(letra_de_tex("CMMI10", 'N'), None);
        assert_eq!(letra_de_tex("CMSY10", '∗'), None);
        assert_eq!(signo_de_tex("CMMI10", 39, 'ϕ'), Some('φ'));
        assert_eq!(signo_de_tex("CMMI10", 30, 'φ'), Some('ϕ'));
        for (n, c) in [(0, '−'), (2, '×'), (24, '∼'), (3, '∗'), (47, '∝'), (50, '∈'), (54, '\u{338}')] {
            assert_eq!(signo_de_tex("TeX_CM_Maths_Symbols", n, '\u{FFFD}'), Some(c), "{n}");
        }
        assert_eq!(signo_de_tex("CMSY10", 3, '∗'), None);
        assert_eq!(signo_de_tex("TeX_CM_Maths_Extension", 88, 'X'), Some('∑'));
        assert_eq!(signo_de_tex("PI_chars_2", 115, 's'), Some('σ'));
        assert_eq!(signo_de_tex("OpenSymbol", 9, '\u{E0C1}'), Some('λ'));
    }

    #[test]
    fn la_cursiva_se_mide_con_la_cursiva() {
        let l = Libreria::nueva(false);
        for f in ["Times New Roman", "Arial", "Calibri", "Cambria"] {
            for negrita in [false, true] {
                let mut letra = Letra::nueva(f, 10.0);
                letra.cursiva = true;
                letra.negrita = negrita;
                let e = l.elegir(&letra);
                assert!(!e.cursiva_falsa && !e.negrita_falsa, "{f} {negrita}");
            }
        }
    }

    #[test]
    fn los_pesos_abreviados_son_negrita() {
        assert!(familia_de_nombre_ps("YFHZRH+FranklinGothicLTPro-Dm").1);
        assert!(familia_de_nombre_ps("Avenir-Heavy").1);
        assert!(!familia_de_nombre_ps("FranklinGothicLTPro-Bk").1);
        assert!(!familia_de_nombre_ps("Gotham-Book").1);
        assert_eq!(familia_de_nombre_ps("Gotham-Medium"), ("Gotham Medium".into(), false, false));
        assert_eq!(familia_de_nombre_ps("CMCIMI+AdvOTb748f40a.I+20"), ("Adv OTb748f40a".into(), false, true));
        assert_eq!(familia_de_nombre_ps("CMCIGP+AdvOT19ee2aa8.B").1, true);
    }

    #[test]
    fn calibri_se_mide_con_carlito() {
        let l = Libreria::nueva(false);
        let e = l.elegir(&Letra::nueva("Calibri", 11.0));
        assert_eq!(l.cara(e.cara).familia, "carlito");
        let w = l.ancho("Hola mundo", &Letra::nueva("Calibri", 11.0));
        assert!(w > 40.0 && w < 60.0, "{w}");
    }

    #[test]
    fn la_negrita_elige_la_cara_negrita() {
        let l = Libreria::nueva(false);
        let mut letra = Letra::nueva("Arial", 12.0);
        letra.negrita = true;
        let e = l.elegir(&letra);
        assert!(l.cara(e.cara).negrita);
        assert!(!e.negrita_falsa);
    }

    #[test]
    fn nombres_postscript() {
        assert_eq!(familia_de_nombre_ps("ABCDEF+TimesNewRomanPS-BoldMT"), ("Times New Roman".into(), true, false));
        assert_eq!(familia_de_nombre_ps("ArialMT"), ("Arial".into(), false, false));
        assert_eq!(familia_de_nombre_ps("Calibri-Italic").2, true);
    }
}
