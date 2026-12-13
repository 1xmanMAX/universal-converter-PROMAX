//! PDF → PNG (`rasterizar.rs`): la elección de motor (hayro o el propio de PinDesk) con PDFs hechos aquí mismo.

use ucx_pdf::rasterizar::{Motor, pdf_a_png_motor};

/// Un PDF a partir de sus objetos (el 1 es el catálogo), con su índice.
fn pdf(objs: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut ofs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        ofs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in ofs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn flujo(c: &str) -> String {
    format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len())
}

/// Un formulario **relleno sin apariencias** (`/V` sin `/AP`, con `/NeedAppearances`), como los que deja un programa
/// sencillo: el visor tiene que generar la apariencia (poppler lo hace; hayro no).
fn formulario() -> Vec<u8> {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /NeedAppearances true /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 6 0 R >> >> >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R /Annots [5 0 R] /Resources << /Font << /F1 6 0 R >> >> >>".into(),
        flujo("BT /F1 12 Tf 20 170 Td (Nombre:) Tj ET"),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (nombre) /V (Juan Perez Garcia) /Rect [20 100 380 140] /F 4 /DA (/Helv 20 Tf 0 0 1 rg) >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ])
}

fn rgba(png: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap().to_rgba8()
}

/// Píxeles azules (el color del `/DA` del campo) dentro del campo (Rect [20 100 380 140] en una página de 200 pt).
fn azules_en_el_campo(img: &image::RgbaImage, escala: f32) -> usize {
    let (x0, x1) = ((20.0 * escala) as u32, (380.0 * escala) as u32);
    let (y0, y1) = (((200.0 - 140.0) * escala) as u32, ((200.0 - 100.0) * escala) as u32);
    let mut n = 0;
    for y in y0..y1.min(img.height()) {
        for x in x0..x1.min(img.width()) {
            let p = img.get_pixel(x, y);
            if p[3] > 128 && p[2] > 128 && p[0] < 100 && p[1] < 100 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn un_formulario_relleno_sin_apariencias_se_ve_como_en_poppler() {
    let b = formulario();
    let auto = rgba(&pdf_a_png_motor(&b, &[0], 72.0, false, None, Motor::Auto).unwrap()[0]);
    assert_eq!((auto.width(), auto.height()), (400, 200));
    assert!(azules_en_el_campo(&auto, 1.0) > 100, "el valor del campo no se pintó");
    // hayro solo no genera la apariencia: por eso esta página la pinta el propio.
    let hayro = rgba(&pdf_a_png_motor(&b, &[0], 72.0, false, None, Motor::Hayro).unwrap()[0]);
    assert_eq!(azules_en_el_campo(&hayro, 1.0), 0);
}

#[test]
fn los_dos_motores_dan_el_mismo_tamano_redondeado() {
    // 612 × 792 pt (carta) a 100 ppp: 850 × 1100 px exactos (hayro truncaba a 849).
    let b = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".into(),
        flujo("1 0 0 rg 100 100 200 200 re f"),
    ]);
    for m in [Motor::Auto, Motor::Hayro, Motor::Propio] {
        let img = rgba(&pdf_a_png_motor(&b, &[], 100.0, false, None, m).unwrap()[0]);
        assert_eq!((img.width(), img.height()), (850, 1100), "{m:?}");
        // El cuadrado rojo: de (100, 100) a (300, 300) pt desde abajo → píxeles 139..417 a lo ancho.
        let p = img.get_pixel(250, 1100 - 250);
        assert!(p[0] > 240 && p[1] < 15 && p[2] < 15, "{m:?}: {p:?}");
        assert_eq!(img.get_pixel(20, 20).0, [255, 255, 255, 255], "{m:?}");
    }
}

#[test]
fn transparente_deja_el_fondo_sin_pintar() {
    let b = formulario();
    for m in [Motor::Auto, Motor::Hayro, Motor::Propio] {
        let img = rgba(&pdf_a_png_motor(&b, &[0], 72.0, true, None, m).unwrap()[0]);
        assert_eq!(img.get_pixel(395, 5)[3], 0, "{m:?}");
    }
    let img = rgba(&pdf_a_png_motor(&b, &[0], 72.0, true, None, Motor::Auto).unwrap()[0]);
    assert!(azules_en_el_campo(&img, 1.0) > 100);
}

#[test]
fn una_pagina_enorme_se_pinta_reducida_y_las_que_no_existen_se_saltan() {
    // Una tira de 200 × 1 pulgadas a 300 ppp serían 60 000 px de ancho: se queda en el tope (12 000 × 60).
    let b = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 14400 72] /Contents 4 0 R >>".into(),
        flujo("0 0 1 rg 0 0 7200 72 re f"),
    ]);
    let v = pdf_a_png_motor(&b, &[0, 7], 300.0, false, None, Motor::Auto).unwrap();
    assert_eq!(v.len(), 1);
    let img = rgba(&v[0]);
    assert_eq!((img.width(), img.height()), (12_000, 60));
    assert_eq!(img.get_pixel(100, 30).0, [0, 0, 255, 255]);
    assert_eq!(img.get_pixel(11_900, 30).0, [255, 255, 255, 255]);
}

#[test]
fn lo_que_no_es_un_pdf_da_error_sin_panico() {
    for m in [Motor::Auto, Motor::Hayro, Motor::Propio] {
        assert!(pdf_a_png_motor(b"no soy un pdf", &[], 72.0, false, None, m).is_err(), "{m:?}");
        let mut medio = formulario();
        medio.truncate(medio.len() / 3);
        let _ = pdf_a_png_motor(&medio, &[], 72.0, false, None, m);
    }
}
