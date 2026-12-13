//! **Árabe y hebreo (de derecha a izquierda)**: un PDF de LibreOffice pinta sus glifos en orden
//! visual; en Word, HTML, PowerPoint y Excel el texto tiene que ir en orden lógico (el de lectura),
//! con los párrafos marcados de derecha a izquierda (`w:bidi`, `dir="rtl"`, `rtl="1"`), los
//! números y el latín de dentro en su orden, y las formas de presentación árabes como letras de
//! base (para que el programa les dé forma).
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test rtl
//! ```

mod comun;

use std::io::Read;

use comun::*;
use ucx::{Formato, Opciones};

fn parte(z: &[u8], nombre: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(z)).unwrap();
    let mut s = String::new();
    z.by_name(nombre).unwrap_or_else(|_| panic!("falta {nombre}")).read_to_string(&mut s).unwrap();
    s
}

fn pdf() -> Vec<u8> {
    std::fs::read(raiz().join("pruebas/corpus/fijos/rtl_arabe_hebreo.pdf")).expect("pruebas/corpus/hacer_rtl.py")
}

/// Los párrafos de un `document.xml`: (¿lleva `w:bidi`?, su texto).
fn parrafos(doc: &str) -> Vec<(bool, String)> {
    doc.split("<w:p>")
        .skip(1)
        .map(|p| {
            let p = p.split("</w:p>").next().unwrap_or("");
            let texto: String = p.split("<w:t").skip(1).filter_map(|t| t.split_once('>').and_then(|(_, r)| r.split_once("</w:t>")).map(|(t, _)| t)).collect();
            (p.contains("<w:bidi/>"), texto.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .filter(|(_, t)| !t.is_empty())
        .collect()
}

#[test]
fn el_arabe_y_el_hebreo_van_en_orden_logico_y_de_derecha_a_izquierda() {
    let docx = ucx::convertir(&pdf(), Some("rtl.pdf"), Formato::Docx, &Opciones::default()).expect("pdf → docx");
    let doc = parte(&docx, "word/document.xml");
    let ps = parrafos(&doc);
    let buscar = |aguja: &str| ps.iter().find(|(_, t)| t.contains(aguja)).unwrap_or_else(|| panic!("falta «{aguja}» en {ps:#?}"));
    // El título y el párrafo árabe: orden lógico, con los números en su orden, y `w:bidi`.
    let (bidi, _) = buscar("تقرير المبيعات السنوي");
    assert!(bidi, "el título árabe lleva w:bidi");
    let (bidi, t) = buscar("بلغت المبيعات في عام 2024 حوالي 125 مليون دينار");
    assert!(bidi, "el párrafo árabe lleva w:bidi");
    // (Las formas de presentación, a letras de base: «الإسكندرية» con su hamza, no «اإل».)
    assert!(t.contains("والإسكندرية"), "ligadura lam-alif en orden lógico: {t}");
    assert!(!t.chars().any(|c| ('\u{FB50}'..='\u{FEFF}').contains(&c)), "sin formas de presentación: {t}");
    // El hebreo.
    let (bidi, _) = buscar("שלום עולם");
    assert!(bidi, "el párrafo hebreo lleva w:bidi");
    // El renglón latino con una palabra árabe: de izquierda a derecha, la palabra en su orden.
    let (bidi, _) = buscar("Texto latino con la palabra مرحبا dentro y el número 7.");
    assert!(!bidi, "el párrafo latino no es de derecha a izquierda");
    // Los tramos árabes y hebreos, marcados.
    assert!(doc.contains("<w:rtl/>"), "w:rtl en los tramos");
    assert!(doc.contains(r#"w:bidi="he-IL""#) && doc.contains(r#"w:bidi="ar-SA""#), "idioma de los tramos");
}

#[test]
fn en_html_pptx_y_xlsx_tambien() {
    let op = Opciones { html_exacto: false, ..Opciones::default() };
    let html = String::from_utf8(ucx::convertir(&pdf(), Some("rtl.pdf"), Formato::Html, &op).expect("pdf → html")).unwrap();
    assert!(html.contains(r#"dir="rtl""#), "dir=rtl en el HTML");
    assert!(html.contains("تقرير المبيعات السنوي"), "orden lógico en el HTML");
    let pptx = ucx::convertir(&pdf(), Some("rtl.pdf"), Formato::Pptx, &Opciones::default()).expect("pdf → pptx");
    let diapo = parte(&pptx, "ppt/slides/slide1.xml");
    assert!(diapo.contains(r#"rtl="1""#), "rtl=1 en PowerPoint");
    let textos: String = diapo.split("<a:t>").skip(1).filter_map(|t| t.split_once("</a:t>").map(|(t, _)| t)).collect::<Vec<_>>().join("");
    assert!(textos.contains("שלום עולם"), "orden lógico en PowerPoint: {textos}");
    let xlsx = ucx::convertir(&pdf(), Some("rtl.pdf"), Formato::Xlsx, &Opciones::default()).expect("pdf → xlsx");
    let todo = parte(&xlsx, "xl/sharedStrings.xml") + &parte(&xlsx, "xl/worksheets/sheet1.xml");
    assert!(todo.contains("تقرير المبيعات السنوي"), "orden lógico en Excel");
    assert!(todo.contains(r#"rightToLeft="1""#), "hoja de derecha a izquierda");
}
