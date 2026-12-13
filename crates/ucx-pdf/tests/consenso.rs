//! La segunda opinión al leer PDF (`consenso.rs`): PDFs hechos aquí mismo donde hayro solo no basta.

use ucx_modelo::Elemento;

/// Un PDF de una página con la fuente `fuente` (objeto 5, y los que siga) y el contenido dado.
fn pdf(fuentes: &[&str], contenido: &str, con_indice: bool) -> Vec<u8> {
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{contenido}\nendstream", contenido.len()),
    ];
    objs.extend(fuentes.iter().map(|s| s.to_string()));
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut ofs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        ofs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    if con_indice {
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in ofs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    }
    out
}

fn texto(h: &ucx_modelo::Hojas) -> String {
    fn de(e: &Elemento, s: &mut String) {
        match e {
            Elemento::Texto(t) => {
                s.push_str(&t.texto);
                s.push(' ');
            }
            Elemento::Grupo { elementos, .. } => elementos.iter().for_each(|e| de(e, s)),
            _ => {}
        }
    }
    let mut s = String::new();
    for p in &h.paginas {
        p.elementos.iter().for_each(|e| de(e, &mut s));
    }
    s
}

/// Fuente simple sin `/ToUnicode` con un nombre de glifo que no dice su carácter (`/g12`): hayro da U+FFFD. Un
/// `/ActualText` dice que es «é»; el segundo lector lo lee y el carácter se repara.
#[test]
fn sin_tounicode_con_actualtext_se_repara() {
    let fuente = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 1 /LastChar 10 \
                  /Widths [600 600 600 600 600 600 600 600 600 600] \
                  /Encoding << /Type /Encoding /Differences [1 /c /a /f /g12] >> >>";
    let contenido = "BT /F1 14 Tf 20 150 Td (\\001\\002\\003) Tj /Span << /ActualText (\\351) >> BDC (\\004) Tj EMC ET";
    let b = pdf(&[fuente], contenido, true);
    let h = ucx_pdf::pdf_a_hojas(&b, &Default::default()).unwrap();
    let t = texto(&h);
    assert!(t.contains("café"), "{t:?}");
    assert!(!t.contains('\u{FFFD}'), "{t:?}");
}

/// PDF cortado antes del índice y del final (`trailer`): hayro no le ve páginas; el segundo lector reconstruye el
/// índice recorriendo el archivo y saca el texto.
#[test]
fn pdf_sin_indice_se_rescata() {
    let fuente = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let b = pdf(&[fuente], "BT /F1 14 Tf 20 150 Td (Hormigon armado) Tj ET", false);
    let h = ucx_pdf::pdf_a_hojas(&b, &Default::default()).expect("rescatado por el segundo lector");
    assert_eq!(h.paginas.len(), 1);
    let t = texto(&h);
    assert!(t.contains("Hormigon armado"), "{t:?}");
}

/// Un PDF normal: el segundo lector no cambia nada (ni se consulta: no hay glifos malos).
#[test]
fn pdf_normal_igual() {
    let fuente = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let b = pdf(&[fuente], "BT /F1 14 Tf 20 150 Td (Hola mundo) Tj ET", true);
    let h = ucx_pdf::pdf_a_hojas(&b, &Default::default()).unwrap();
    assert_eq!(texto(&h).trim(), "Hola mundo");
}
