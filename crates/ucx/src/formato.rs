//! **Qué es un archivo**: por su contenido primero (la firma de sus primeros bytes y, en un ZIP o
//! un contenedor OLE, por lo que hay dentro) y por su extensión solo si el contenido no lo dice.
//! Así un `.docx` renombrado a `.zip`, o un PDF sin extensión, se convierten igual.

use std::io::Read;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Formato {
    Pdf,
    Docx,
    Pptx,
    Xlsx,
    /// Excel 97-2003 (BIFF8, contenedor OLE).
    Xls,
    /// Word 97-2003 (contenedor OLE).
    Doc,
    /// PowerPoint 97-2003.
    Ppt,
    /// MS Project (contenedor OLE).
    Mpp,
    /// MS Project en texto (MPX).
    Mpx,
    /// MS Project XML (MSPDI).
    Mspdi,
    /// Primavera P6.
    Xer,
    /// Presupuestos FIEBDC-3.
    Bc3,
    Odt,
    Ods,
    Odp,
    Epub,
    Html,
    Markdown,
    Texto,
    Csv,
    Json,
    Svg,
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Tiff,
    /// Proyecto de PixPin / PinDesk.
    Pixpin,
    /// Escena de Excalidraw (los lienzos de PixPin).
    Excalidraw,
    Rtf,
    /// AutoCAD (binario).
    Dwg,
    /// Intercambio de AutoCAD (texto o binario).
    Dxf,
    /// Ráster ECW (ortofotos de ER Mapper / Hexagon).
    Ecw,
}

impl Formato {
    pub fn extension(self) -> &'static str {
        use Formato::*;
        match self {
            Pdf => "pdf",
            Docx => "docx",
            Pptx => "pptx",
            Xlsx => "xlsx",
            Xls => "xls",
            Doc => "doc",
            Ppt => "ppt",
            Mpp => "mpp",
            Mpx => "mpx",
            Mspdi => "xml",
            Xer => "xer",
            Bc3 => "bc3",
            Odt => "odt",
            Ods => "ods",
            Odp => "odp",
            Epub => "epub",
            Html => "html",
            Markdown => "md",
            Texto => "txt",
            Csv => "csv",
            Json => "json",
            Svg => "svg",
            Png => "png",
            Jpeg => "jpg",
            Gif => "gif",
            Webp => "webp",
            Bmp => "bmp",
            Tiff => "tiff",
            Pixpin => "pixpin",
            Excalidraw => "excalidraw",
            Rtf => "rtf",
            Dwg => "dwg",
            Dxf => "dxf",
            Ecw => "ecw",
        }
    }

    pub fn mime(self) -> &'static str {
        use Formato::*;
        match self {
            Pdf => "application/pdf",
            Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Pptx => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Xls => "application/vnd.ms-excel",
            Doc => "application/msword",
            Ppt => "application/vnd.ms-powerpoint",
            Mpp => "application/vnd.ms-project",
            Html => "text/html",
            Markdown => "text/markdown",
            Texto => "text/plain",
            Csv => "text/csv",
            Json | Excalidraw => "application/json",
            Svg => "image/svg+xml",
            Png => "image/png",
            Jpeg => "image/jpeg",
            Gif => "image/gif",
            Webp => "image/webp",
            Bmp => "image/bmp",
            Tiff => "image/tiff",
            Ecw => "image/x-ecw",
            Epub => "application/epub+zip",
            _ => "application/octet-stream",
        }
    }

    /// Por la extensión (sin punto, da igual mayúsculas).
    pub fn de_extension(ext: &str) -> Option<Formato> {
        use Formato::*;
        Some(match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "pdf" => Pdf,
            "docx" | "docm" | "dotx" | "dotm" | "word" => Docx,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "powerpoint" => Pptx,
            "xlsx" | "xlsm" | "xltx" | "xltm" | "excel" => Xlsx,
            "xls" | "xlt" => Xls,
            "doc" | "dot" => Doc,
            "ppt" | "pps" | "pot" => Ppt,
            "mpp" | "mpt" | "project" => Mpp,
            "mpx" => Mpx,
            "mspdi" => Mspdi,
            "xer" => Xer,
            "bc3" => Bc3,
            "odt" => Odt,
            "ods" => Ods,
            "odp" => Odp,
            "epub" => Epub,
            "html" | "htm" | "xhtml" | "web" => Html,
            "md" | "markdown" => Markdown,
            "txt" | "text" | "log" => Texto,
            "csv" | "tsv" => Csv,
            "json" => Json,
            "svg" => Svg,
            "png" => Png,
            "jpg" | "jpeg" => Jpeg,
            "gif" => Gif,
            "webp" => Webp,
            "bmp" => Bmp,
            "tif" | "tiff" => Tiff,
            "pixpin" | "pindesk" => Pixpin,
            "excalidraw" => Excalidraw,
            "rtf" => Rtf,
            "dwg" => Dwg,
            "dxf" => Dxf,
            "ecw" => Ecw,
            _ => return None,
        })
    }

    /// Por el contenido; `nombre` desempata (un `.xml` de Project, un `.csv`...).
    pub fn detectar(bytes: &[u8], nombre: Option<&str>) -> Option<Formato> {
        let por_ext = nombre.and_then(|n| n.rsplit_once('.')).and_then(|(_, e)| Formato::de_extension(e));
        let cabeza = &bytes[..bytes.len().min(2048)];
        if cabeza.windows(5).position(|w| w == b"%PDF-").is_some_and(|p| p < 1024) {
            return Some(Formato::Pdf);
        }
        if bytes.starts_with(b"PK\x03\x04") {
            return Some(dentro_del_zip(bytes).or(por_ext).unwrap_or(Formato::Docx));
        }
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            return Some(dentro_de_ole(bytes).or(por_ext).unwrap_or(Formato::Doc));
        }
        if bytes.len() > 6 && bytes.starts_with(b"AC10") && bytes[4..6].iter().all(u8::is_ascii_digit) {
            return Some(Formato::Dwg);
        }
        if bytes.starts_with(b"AutoCAD Binary DXF") {
            return Some(Formato::Dxf);
        }
        if crate::ecw::es_ecw(bytes) {
            return Some(Formato::Ecw);
        }
        let img = ucx_pdf::escribir::tipo_imagen(bytes);
        match img {
            "png" => return Some(Formato::Png),
            "jpeg" => return Some(Formato::Jpeg),
            "gif" => return Some(Formato::Gif),
            "webp" => return Some(Formato::Webp),
            "bmp" => return Some(Formato::Bmp),
            "tiff" => return Some(Formato::Tiff),
            _ => {}
        }
        let texto = String::from_utf8_lossy(cabeza);
        let t = texto.trim_start_matches('\u{feff}').trim_start();
        if t.starts_with("{\\rtf") {
            return Some(Formato::Rtf);
        }
        {
            let mut l = t.lines().map(str::trim);
            if l.next() == Some("0") && l.next().is_some_and(|x| x == "SECTION") {
                return Some(Formato::Dxf);
            }
        }
        if t.starts_with("MPX,") {
            return Some(Formato::Mpx);
        }
        if t.starts_with("ERMHDR") {
            return Some(Formato::Xer);
        }
        if t.starts_with("~V|") || t.starts_with("~V ") {
            return Some(Formato::Bc3);
        }
        if texto.contains("schemas.microsoft.com/project") {
            return Some(Formato::Mspdi);
        }
        if t.starts_with('{') && texto.contains("\"type\"") && texto.contains("excalidraw") {
            return Some(Formato::Excalidraw);
        }
        let bajo = t.to_ascii_lowercase();
        if bajo.starts_with("<svg") || (bajo.starts_with("<?xml") && bajo.contains("<svg")) {
            return Some(Formato::Svg);
        }
        if bajo.starts_with("<!doctype html") || bajo.starts_with("<html") || bajo.contains("<body") {
            return Some(Formato::Html);
        }
        por_ext.or_else(|| std::str::from_utf8(cabeza).ok().map(|_| Formato::Texto))
    }
}

fn dentro_del_zip(bytes: &[u8]) -> Option<Formato> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let nombres: Vec<String> = z.file_names().map(String::from).collect();
    let hay = |p: &str| nombres.iter().any(|n| n.eq_ignore_ascii_case(p));
    if hay("word/document.xml") || nombres.iter().any(|n| n.starts_with("word/")) {
        return Some(Formato::Docx);
    }
    if hay("ppt/presentation.xml") {
        return Some(Formato::Pptx);
    }
    if hay("xl/workbook.xml") || hay("xl/workbook.bin") {
        return Some(Formato::Xlsx);
    }
    if hay("manifest.json") && (hay("proyecto.json") || nombres.iter().any(|n| n.starts_with("lienzos/"))) {
        return Some(Formato::Pixpin);
    }
    if hay("mimetype") {
        let mut s = String::new();
        z.by_name("mimetype").ok()?.read_to_string(&mut s).ok()?;
        return Some(match s.trim() {
            "application/epub+zip" => Formato::Epub,
            "application/vnd.oasis.opendocument.text" => Formato::Odt,
            "application/vnd.oasis.opendocument.spreadsheet" => Formato::Ods,
            "application/vnd.oasis.opendocument.presentation" => Formato::Odp,
            _ => return None,
        });
    }
    None
}

/// Mira los nombres del directorio de un contenedor OLE (Compound File Binary).
fn dentro_de_ole(bytes: &[u8]) -> Option<Formato> {
    // Buscar los nombres en UTF-16 sin montar el contenedor entero: basta con su directorio.
    let u16s = |s: &str| s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
    let tiene = |s: &str| {
        let n = u16s(s);
        bytes.windows(n.len()).any(|w| w == n.as_slice())
    };
    // Primero MS Project: un .mpp con vínculos de datos lleva dentro el nombre «Workbook» de Excel.
    if tiene("TBkndTask") {
        Some(Formato::Mpp)
    } else if tiene("WordDocument") {
        Some(Formato::Doc)
    } else if tiene("Workbook") || tiene("Book") {
        Some(Formato::Xls)
    } else if tiene("PowerPoint Document") {
        Some(Formato::Ppt)
    } else if tiene("Props") && tiene("CompObj") && tiene("114") {
        Some(Formato::Mpp)
    } else {
        None
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un `.mpp` con vínculos de datos a Excel lleva también el nombre «Workbook»: sigue siendo un `.mpp`.
    #[test]
    fn un_mpp_con_un_libro_dentro_es_mpp() {
        let u16s = |s: &str| s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
        let mut b = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        b.extend(u16s("Workbook"));
        b.extend(u16s("TBkndTask"));
        assert_eq!(Formato::detectar(&b, Some("obra.mpp")), Some(Formato::Mpp));
        let mut x = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        x.extend(u16s("Workbook"));
        assert_eq!(Formato::detectar(&x, None), Some(Formato::Xls));
    }
}
