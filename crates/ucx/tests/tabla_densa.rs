//! **Tablas de datos densas → tablas de Word en flujo**: una tabla como las de retenciones de
//! Hacienda (50 filas × 9 columnas de números pequeños, una raya cada cinco filas, rayas
//! verticales solo entre grupos de columnas, columnas sombreadas) sale como una `w:tbl` con una
//! fila por fila de datos y una columna por columna, con las filas de alto exacto, sin marcos
//! (`w:framePr`) y sin hojas de más; y en Excel, como celdas con sus números.
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test tabla_densa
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

fn cuenta(s: &str, aguja: &str) -> usize {
    s.matches(aguja).count()
}

fn pdf() -> Vec<u8> {
    std::fs::read(raiz().join("pruebas/corpus/fijos/tabla_densa.pdf")).expect("pruebas/corpus/hacer_tabla_densa.py")
}

#[test]
fn tabla_densa_es_una_tabla_de_word_en_flujo() {
    let docx = ucx::convertir(&pdf(), Some("tabla_densa.pdf"), Formato::Docx, &Opciones::default()).expect("pdf → docx");
    let doc = parte(&docx, "word/document.xml");
    // Una tabla por hoja, en flujo (sin tablas flotantes).
    assert_eq!(cuenta(&doc, "<w:tbl>"), 2, "una tabla por hoja");
    // (El único marco es el del pie, uno por hoja.)
    assert_eq!(cuenta(&doc, "<w:framePr"), 2, "la hoja no va en modo exacto");
    assert_eq!(cuenta(&doc, "<w:tblpPr"), 0, "la tabla no es flotante");
    // 2 filas de cabecera + 50 de datos por hoja; 9 columnas.
    let filas = cuenta(&doc, "<w:tr>");
    assert_eq!(filas, 2 * 52, "filas de Word: {filas}");
    let tabla = &doc[doc.find("<w:tbl>").unwrap()..doc.find("</w:tbl>").unwrap()];
    assert_eq!(cuenta(tabla, "<w:gridCol "), 9, "columnas de la rejilla");
    // Cada número en su celda: ninguna celda con dos importes.
    for celda in tabla.split("<w:tc>").skip(1) {
        let textos: String = celda.split("<w:t").skip(1).filter_map(|t| t.split_once('>').and_then(|(_, r)| r.split_once("</w:t>")).map(|(t, _)| t)).collect();
        assert!(textos.matches('$').count() <= 1, "celda con varios importes: {textos}");
    }
    // Las filas de datos con alto exacto (no crecen en Word ni en LibreOffice).
    assert!(cuenta(tabla, r#"w:hRule="exact""#) >= 50, "filas exactas");
    // Las columnas sombreadas, en sus celdas.
    assert!(cuenta(tabla, r#"w:fill="E6E7E7""#) >= 150, "sombreado de las celdas");
    // Dos hojas: un solo salto de página (o de sección a hoja nueva).
    let saltos = cuenta(&doc, r#"<w:br w:type="page"/>"#) + cuenta(&doc, r#"<w:type w:val="nextPage"/>"#);
    assert_eq!(saltos, 1, "hojas del original conservadas");
}

#[test]
fn tabla_densa_en_excel_son_celdas_con_numeros() {
    let xlsx = ucx::convertir(&pdf(), Some("tabla_densa.pdf"), Formato::Xlsx, &Opciones::default()).expect("pdf → xlsx");
    let hoja = parte(&xlsx, "xl/worksheets/sheet1.xml");
    let numeros = hoja.split("<c ").skip(1).filter(|c| !c.contains(r#"t="s""#) && !c.contains(r#"t="inlineStr""#) && c.contains("<v>")).count();
    assert!(numeros >= 50 * 9, "celdas con número: {numeros}");
}
