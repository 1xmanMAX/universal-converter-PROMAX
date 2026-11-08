//! Cada lector con un archivo real (generado con LibreOffice) y con versiones cortadas o
//! estropeadas de ese archivo: nunca un pánico.

use std::io::Read;

fn archivo(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/pruebas/{n}", env!("CARGO_MANIFEST_DIR"))).expect("archivo de prueba")
}

fn ppt() -> Vec<u8> {
    let gz = archivo("pequena.ppt.gz");
    let mut v = Vec::new();
    flate2::read::GzDecoder::new(&gz[..])
        .read_to_end(&mut v)
        .unwrap();
    v
}

/// El texto de una parte de un ZIP.
fn parte(zip: &[u8], nombre: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let mut s = String::new();
    z.by_name(nombre).unwrap().read_to_string(&mut s).unwrap();
    s
}

/// Recortes y bytes cambiados de `b`, pasados por `f` sin que entre en pánico.
fn estropear(b: &[u8], f: impl Fn(&[u8])) {
    let n = b.len();
    for k in 1..24 {
        f(&b[..n * k / 24]);
    }
    let mut semilla = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..40 {
        let mut c = b.to_vec();
        for _ in 0..16 {
            semilla ^= semilla << 13;
            semilla ^= semilla >> 7;
            semilla ^= semilla << 17;
            let i = (semilla as usize) % n;
            c[i] = (semilla >> 32) as u8;
        }
        f(&c);
    }
}

#[test]
fn odt() {
    let b = archivo("rico.odt");
    let d = ucx_legado::odt_a_docx(&b).unwrap();
    let x = parte(&d, "word/document.xml");
    assert!(
        x.contains("Combinada horizontal") && x.contains("w:vMerge") && x.contains("w:gridSpan")
    );
    assert!(parte(&d, "word/footer1.xml").contains("PAGE"));
    estropear(&b, |c| {
        let _ = ucx_legado::odt::odt_a_doc(c);
    });
}

#[test]
fn rtf() {
    let b = archivo("rico.rtf");
    let d = ucx_legado::rtf_a_docx(&b).unwrap();
    let x = parte(&d, "word/document.xml");
    assert!(
        x.contains("Documento rico de prueba")
            && x.contains("w:hyperlink")
            && x.contains("w:vMerge")
    );
    estropear(&b, |c| {
        let _ = ucx_legado::rtf::rtf_a_doc(c);
    });
}

#[test]
fn doc() {
    let b = archivo("rico.doc");
    let d = ucx_legado::doc_a_docx(&b).unwrap();
    let x = parte(&d, "word/document.xml");
    assert!(
        x.contains("Documento rico de prueba")
            && x.contains("Renglón 25")
            && x.contains("w:tbl")
            && x.contains("w:hyperlink")
    );
    assert!(parte(&d, "word/header1.xml").contains("Cabecera del informe"));
    estropear(&b, |c| {
        let _ = ucx_legado::doc::doc_a_doc(c);
    });
}

#[test]
fn odp() {
    let b = archivo("avance.odp");
    let p = ucx_legado::odp_a_pptx(&b).unwrap();
    assert!(parte(&p, "ppt/slides/slide2.xml").contains("Cimentación terminada"));
    estropear(&b, |c| {
        let _ = ucx_legado::odp::odp_a_presentacion(c);
    });
}

#[test]
fn ppt_binario() {
    let b = ppt();
    let p = ucx_legado::ppt_a_pptx(&b).unwrap();
    let s = parte(&p, "ppt/slides/slide1.xml");
    assert!(s.contains("Título ppt") && s.contains("Punto dos") && s.contains("Caja"));
    estropear(&b, |c| {
        let _ = ucx_legado::ppt::ppt_a_presentacion(c);
    });
}

#[cfg(feature = "xlsx")]
#[test]
fn ods() {
    let b = archivo("presupuesto.ods");
    let x = ucx_legado::ods_a_xlsx(&b).unwrap();
    let h = parte(&x, "xl/worksheets/sheet1.xml");
    assert!(h.contains("<mergeCell") || h.contains("<c "));
    assert!(parte(&x, "xl/sharedStrings.xml").contains("Excavación"));
    estropear(&b, |c| {
        let _ = ucx_legado::ods::ods_a_libro(c);
    });
}

#[test]
fn html_y_markdown() {
    let b = archivo("muestra.html");
    let d = ucx_legado::html_a_docx(&b).unwrap();
    let x = parte(&d, "word/document.xml");
    assert!(
        x.contains("Informe de muestra") && x.contains("w:drawing") && x.contains("w:gridSpan")
    );
    estropear(&b, |c| {
        let _ = ucx_legado::html::html_a_doc(c);
    });
    let m = String::from_utf8(archivo("muestra.md")).unwrap();
    let d = ucx_legado::markdown_a_docx(&m).unwrap();
    assert!(parte(&d, "word/document.xml").contains("Heading1"));
}
