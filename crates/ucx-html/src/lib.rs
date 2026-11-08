//! **Salidas web del conversor**: todo acaba en *un solo archivo* que se abre en cualquier
//! navegador, sin conexión y sin instalar nada (como los documentos web de PixPin).
//!
//! * Exacto, al estilo de pdf2htmlEX: [`hojas_a_html`] y [`hojas_a_svg`] — cada hoja en su
//!   tamaño, vectorial, con el texto seleccionable en su sitio y las letras incrustadas.
//! * Que refluye: [`documento_a_html`] (semántico, legible en un teléfono),
//!   [`documento_a_markdown`] y [`documento_a_texto`].
//! * Otras entradas: [`pixpin_a_html`] (paquetes `.pindesk`/`.pixpin`), [`excalidraw_a_svg`],
//!   [`markdown_a_html`], [`epub_a_html`], [`csv_a_html`], [`texto_a_html`] y [`json_a_html`].
//! * El esqueleto común: [`pagina_web`].
//!
//! Todo lo que llega de fuera se escapa o se sanea: ningún texto de un documento puede meter
//! un `<script>` ni un `on…` en la página.

mod calculo;
mod comun;
mod epub;
mod exacto;
mod excalidraw;
mod flujo;
mod json;
mod markdown;
mod otros;
mod pixpin;
mod sanear;
mod subconjunto;

pub use comun::{ESTILO_BASE, escapar, pagina_web};
pub use epub::epub_a_html;
pub use exacto::{hojas_a_html, hojas_a_svg};
pub use excalidraw::excalidraw_a_svg;
pub use flujo::{documento_a_html, documento_a_markdown, documento_a_texto};
pub use markdown::markdown_a_html;
pub use otros::{csv_a_html, texto_a_html};
pub use pixpin::pixpin_a_html;

/// Un JSON como página con su árbol plegable (si no se lee, el texto y el error).
pub fn json_a_html(bytes: &[u8]) -> String {
    json::json_a_html(bytes, "JSON")
}

/// Como [`json_a_html`], con título.
pub fn json_a_html_con_titulo(bytes: &[u8], titulo: &str) -> String {
    json::json_a_html(bytes, titulo)
}

/// Un trozo de HTML de fuera, saneado (sin guiones, sin `on…`, sin `style`, solo enlaces
/// seguros). Útil para meter el HTML de otro documento dentro de una página nuestra.
pub fn sanear_html(html: &str) -> String {
    sanear::sanear(html, &mut |_, atr, v| {
        if atr == "id" {
            return Some(v.to_string());
        }
        let bajo = v.trim().to_ascii_lowercase();
        if bajo.starts_with("data:") {
            return (atr == "src" && bajo.starts_with("data:image/") && !bajo.starts_with("data:image/svg")).then(|| v.to_string());
        }
        comun::enlace_seguro(v).then(|| v.to_string())
    })
}
