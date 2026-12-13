//! **ECW** (ortofotos): detección por la firma y conversiones a PNG, TIFF, PDF y HTML, con los ECW sintéticos de las
//! pruebas del propio lector (`vendor/lector-ecw/tests`: escritos por su codificador de pruebas, sin muestras reales).

mod comun;

#[path = "../../../vendor/lector-ecw/tests/comun/mod.rs"]
mod ecw_comun;

use ucx::{Formato, Opciones};

/// El vector de la especificación: 10 × 7 px, YUV, georreferenciado en WGS84 / UTM 30 N.
fn sintetico() -> Vec<u8> {
    ecw_comun::hex(include_str!("../../../vendor/lector-ecw/tests/sintetico.hex"))
}

/// Uno más grande, con cuatro niveles en la pirámide (300 × 200 px, RGB).
fn piramide() -> Vec<u8> {
    let mut a = ecw_comun::Azar(0x5eed);
    ecw_comun::Sintetico::azar(&mut a, 300, 200, 4, 3, 2, (64, 64)).escribir(|_| ecw_comun::Cod::Rango)
}

#[test]
fn se_reconoce_por_la_firma_con_cualquier_nombre() {
    let b = sintetico();
    assert_eq!(Formato::detectar(&b, None), Some(Formato::Ecw));
    assert_eq!(Formato::detectar(&b, Some("orto.bin")), Some(Formato::Ecw));
    assert_eq!(Formato::detectar(&piramide(), Some("x.ecw")), Some(Formato::Ecw));
    assert_eq!(Formato::de_extension("ECW"), Some(Formato::Ecw));
    // Un texto que empieza por «e» no es un ECW.
    assert_ne!(Formato::detectar(b"eso no es un ecw, es un texto cualquiera", None), Some(Formato::Ecw));
    assert_eq!(ucx::destinos_de(Formato::Ecw), vec![Formato::Png, Formato::Pdf, Formato::Html, Formato::Tiff]);
}

#[test]
fn a_png_y_tiff_con_su_tamano() {
    for (b, w, h) in [(sintetico(), 10, 7), (piramide(), 300, 200)] {
        let png = ucx::convertir(&b, Some("orto.ecw"), Formato::Png, &Opciones::default()).unwrap();
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        assert_eq!((img.width(), img.height()), (w, h));
        let tif = ucx::convertir(&b, Some("orto.ecw"), Formato::Tiff, &Opciones::default()).unwrap();
        let t = image::load_from_memory_with_format(&tif, image::ImageFormat::Tiff).unwrap();
        assert_eq!((t.width(), t.height()), (w, h));
        assert_eq!(t.to_rgb8().as_raw(), img.to_rgb8().as_raw(), "PNG y TIFF con los mismos píxeles");
    }
}

#[test]
fn la_vista_es_un_nivel_de_la_piramide_que_cabe() {
    let v = ucx::ecw::vista(&piramide(), 100).unwrap();
    assert!(v.ancho.max(v.alto) <= 100 && v.ancho.max(v.alto) > 50, "{}×{}", v.ancho, v.alto);
    assert_eq!(v.rgba.len(), (v.ancho * v.alto * 4) as usize);
    // La celda de la vista reducida, a su escala.
    assert!((v.geo.celda_x - v.info.georreferencia.celda_x * 300.0 / v.ancho as f64).abs() < 1e-9);
}

#[test]
fn a_pdf_con_una_pagina_de_imagen() {
    let pdf = ucx::convertir(&piramide(), Some("orto.ecw"), Formato::Pdf, &Opciones::default()).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    // La página mide lo que dice `tamano_de_pagina` (escala de mapa o 150 ppp), con la imagen entera.
    let (w, h, escala) = ucx::ecw::tamano_de_pagina(&ucx::ecw::vista(&piramide(), ucx::ecw::MAX_LADO).unwrap());
    // 300 px de 0,25 m (UTM 31 N) = 75 m: a 1:250 la imagen quedaría a 25 ppp; a 1:500, 15 cm de hoja a 51 ppp.
    assert_eq!(escala, Some(500));
    let png = ucx_pdf::pdf_a_png(&pdf, &[0], 72.0, false).unwrap();
    let img = image::load_from_memory(&png[0]).unwrap();
    assert_eq!((img.width(), img.height()), (w.round() as u32, h.round() as u32));
    assert!((w / h - 1.5).abs() < 0.01, "300 × 200 px: {w} × {h} pt");
    // Georreferenciado en metros: a una escala de mapa normalizada.
    let v = ucx::ecw::vista(&sintetico(), ucx::ecw::MAX_LADO).unwrap();
    let (_, _, escala) = ucx::ecw::tamano_de_pagina(&v);
    let pdf = ucx::convertir(&sintetico(), Some("orto.ecw"), Formato::Pdf, &Opciones::default()).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    if let Some(n) = escala {
        assert!(n >= 100, "1:{n}");
    }
}

#[test]
fn a_html_con_el_visor_y_la_ficha() {
    let html = String::from_utf8(ucx::convertir(&sintetico(), Some("orto.ecw"), Formato::Html, &Opciones::default()).unwrap()).unwrap();
    assert!(html.contains("data:image/png;base64,"));
    assert!(html.contains("10 × 7 px"));
    assert!(html.contains("WGS84") && html.contains("NUTM30") && html.contains("32630"), "la georreferencia y su EPSG");
    assert!(html.contains("<title>orto</title>"));
}

#[test]
fn un_ecw_roto_da_error_sin_panico() {
    let b = sintetico();
    for corte in [10, 30, b.len() / 2, b.len() - 3] {
        let r = ucx::convertir(&b[..corte], Some("orto.ecw"), Formato::Png, &Opciones::default());
        assert!(r.is_err() || corte > b.len() / 2, "corte {corte}");
    }
    // Versión 3 (la del SDK 5): error claro.
    let mut v3 = b.clone();
    v3[1] = 3;
    let e = ucx::convertir(&v3, None, Formato::Png, &Opciones::default()).unwrap_err().to_string();
    assert!(e.contains("versión 3"), "{e}");
}

#[test]
fn la_cli_lista_ecw_en_formatos() {
    let bin = comun::cli();
    if !bin.exists() {
        eprintln!("sin CLI en {} (UCX_BIN): se salta", bin.display());
        return;
    }
    let s = std::process::Command::new(&bin).arg("formatos").output().unwrap();
    let t = String::from_utf8_lossy(&s.stdout);
    assert!(t.lines().any(|l| l.trim_start().starts_with("ecw →") && l.contains("png") && l.contains("pdf") && l.contains("html")), "{t}");
}
