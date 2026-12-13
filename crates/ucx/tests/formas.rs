//! **Formas vectoriales sencillas → Word**: las bandas, cajas (también redondeadas), flechas y
//! rayas de un PDF salen como formas de Word (`wps:wsp`) y no como imágenes; las viñetas dibujadas
//! (círculos, cuadrados, rombos de color) salen como listas de Word con su color.
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test formas
//! ```

mod comun;

use std::io::Read;

use comun::*;
use ucx::{Formato, Opciones};

fn parte(docx: &[u8], nombre: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut s = String::new();
    z.by_name(nombre).unwrap_or_else(|_| panic!("falta {nombre}")).read_to_string(&mut s).unwrap();
    s
}

fn cuenta(s: &str, aguja: &str) -> usize {
    s.matches(aguja).count()
}

/// Lo que queda quitando los `mc:Fallback` (las imágenes de reserva de las formas).
fn sin_reservas(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut resto = s;
    while let Some(i) = resto.find("<mc:Fallback>") {
        o.push_str(&resto[..i]);
        let j = resto[i..].find("</mc:Fallback>").expect("mc:Fallback sin cerrar");
        resto = &resto[i + j + "</mc:Fallback>".len()..];
    }
    o.push_str(resto);
    o
}

#[test]
fn formas_sencillas_nativas_y_vinetas_dibujadas_como_lista() {
    let pdf = std::fs::read(raiz().join("pruebas/corpus/fijos/formas_vectoriales.pdf")).expect("pruebas/corpus/hacer_formas.py");
    let docx = ucx::convertir(&pdf, Some("formas_vectoriales.pdf"), Formato::Docx, &Opciones::default()).expect("pdf → docx");
    let doc = parte(&docx, "word/document.xml");
    // Los espacios de nombres de las formas, declarados e ignorables como los escribe Word.
    assert!(doc.contains(r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape""#));
    assert!(doc.contains(r#"mc:Ignorable="w14 wp14""#));
    // Ninguna imagen fuera de las reservas: todo es sencillo.
    let visible = sin_reservas(&doc);
    assert_eq!(cuenta(&visible, "<pic:pic"), 0, "imágenes fuera de mc:Fallback");
    let formas = cuenta(&doc, "<wps:wsp>");
    assert!(formas >= 15, "formas de Word: {formas}");
    assert_eq!(cuenta(&doc, "<mc:AlternateContent>"), formas, "cada forma con su reserva");
    // Las cajas redondeadas, las flechas (rellenas y abierta) y la raya discontinua.
    assert_eq!(cuenta(&doc, r#"prst="roundRect""#), 3);
    assert_eq!(cuenta(&doc, r#"<a:tailEnd type="triangle""#), 2, "flechas de punta rellena");
    assert_eq!(cuenta(&doc, r#"<a:tailEnd type="arrow""#), 1, "flecha de punta abierta");
    assert!(doc.contains(r#"<a:prstDash val="dash"/>"#), "raya discontinua");
    // La banda, detrás del texto, y el título en blanco.
    assert!(doc.contains(r#"behindDoc="1""#));
    assert!(doc.contains(r#"<w:color w:val="FFFFFF"/>"#), "el título sobre la banda sigue en blanco");
    // Las seis viñetas dibujadas: listas de Word con el color y la forma de la viñeta.
    assert_eq!(cuenta(&doc, "<w:numPr>"), 6, "párrafos de lista");
    let num = parte(&docx, "word/numbering.xml");
    for (c, color) in [("●", "E53935"), ("■", "1E88E5"), ("◆", "8E24AA")] {
        assert!(num.contains(&format!(r#"<w:lvlText w:val="{c}"/>"#)), "viñeta {c}");
        assert!(num.contains(&format!(r#"<w:color w:val="{color}"/>"#)), "color {color}");
    }
    // Dos hojas: un solo salto de página (o de sección a hoja nueva).
    let saltos = cuenta(&doc, r#"<w:br w:type="page"/>"#) + cuenta(&doc, r#"<w:type w:val="nextPage"/>"#);
    assert_eq!(saltos, 1, "hojas del original conservadas");
}
