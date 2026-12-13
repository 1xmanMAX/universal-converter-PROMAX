//! **Office Open XML** escrito a mano (sin plantillas): Word, Excel y PowerPoint a partir de los
//! modelos del conversor. El XML se escribe directamente en cadenas (lo más rápido) y se empaqueta
//! en un ZIP con `deflate`.

pub mod docx;
pub(crate) mod formas;
pub mod omml;
pub mod paquete;
pub mod pptx;
pub mod xlsx;

pub use docx::{OpcionesDocx, documento_a_docx};
pub use pptx::{documento_a_pptx, hojas_a_pptx};
pub use xlsx::{CeldaXlsx, EstiloBorde, EstiloXlsx, HojaXlsx, HorizontalXlsx, LineaXlsx, Libro, ValorXlsx, VerticalXlsx, ancho_de_puntos, documento_a_libro, documento_a_xlsx, libro_a_xlsx, puntos_de_ancho};

/// Escapa texto para XML (y quita los caracteres de control que XML 1.0 no admite).
pub fn esc(s: &str) -> String {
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

/// Puntos a veinteavos de punto (twips), la unidad de Word.
pub fn tw(pt: f32) -> i64 {
    (pt * 20.0).round() as i64
}

/// Puntos a EMU (la unidad de DrawingML).
pub fn emu(pt: f32) -> i64 {
    (pt * 12700.0).round() as i64
}
