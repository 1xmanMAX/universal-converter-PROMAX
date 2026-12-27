//! Lo que no se puede llevar a las hojas como dibujo (degradados, tramas, máscaras, recortes con
//! forma, fusiones, imágenes giradas) sale como imagen de su zona, no se pierde.

use ucx_modelo::{Elemento, Hojas, PREFIJO_PINTADO, Rect, Relleno};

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

fn flujo(dic: &str, c: &str) -> String {
    format!("<< {dic} /Length {} >>\nstream\n{c}\nendstream", c.len())
}

/// Una hoja de 200 × 200 con ese contenido y esos recursos; los objetos de más van del 5 en adelante.
fn hoja(contenido: &str, recursos: &str, mas: &[String]) -> Hojas {
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << {recursos} >> >>"),
        flujo("", contenido),
    ];
    objs.extend_from_slice(mas);
    let bytes = pdf(&objs);
    if let Some(d) = std::env::var_os("UCX_GUARDAR_FIJOS") {
        // (Para mirarlos con otro visor.)
        let n = format!("pintado-{:?}.pdf", std::thread::current().name().unwrap_or("x")).replace(['"', ':'], "");
        let _ = std::fs::write(std::path::Path::new(&d).join(n), &bytes);
    }
    ucx_pdf::pdf_a_hojas(&bytes, &Default::default()).expect("se lee")
}

/// Las imágenes de la hoja: `(id, sitio, píxeles)`.
fn imagenes(h: &Hojas) -> Vec<(String, Rect, image::RgbaImage)> {
    h.paginas[0]
        .elementos
        .iter()
        .filter_map(|e| if let Elemento::Imagen { id, rect, .. } = e { Some((id.to_string(), *rect, image::load_from_memory(&h.recursos.bytes(id).unwrap()).unwrap().to_rgba8())) } else { None })
        .collect()
}

/// El color de la única imagen en el punto (x, y) de la hoja.
fn color(im: &(String, Rect, image::RgbaImage), x: f32, y: f32) -> [u8; 4] {
    let (r, px) = (&im.1, &im.2);
    let (u, v) = (((x - r.x) / r.ancho * px.width() as f32) as i64, ((y - r.y) / r.alto * px.height() as f32) as i64);
    if u < 0 || v < 0 || u >= px.width() as i64 || v >= px.height() as i64 { [0; 4] } else { px.get_pixel(u as u32, v as u32).0 }
}

fn cerca(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
}

const ROJO_A_AZUL: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>";

/// Datos de una malla en hexadecimal: coordenadas de 8 bits (0–200 con `Decode`) y colores de 8.
fn malla(tipo: u8, dic: &str, bytes: &[u8]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() + ">";
    flujo(&format!("/ShadingType {tipo} /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 {dic} /Filter /ASCIIHexDecode"), &hex)
}

/// Los siete tipos de sombreado, pintados con `sh` (dentro de un recorte) y como patrón de relleno.
#[test]
fn los_siete_sombreados_salen() {
    const D: &str = "/Decode [0 255 0 255 0 1 0 1 0 1]";
    // Una celda de 50 a 150, de rojo (abajo) a azul (arriba).
    let (r, a) = ([255u8, 0, 0], [0u8, 0, 255]);
    let vertice = |f: Option<u8>, x: u8, y: u8, c: [u8; 3]| -> Vec<u8> { f.into_iter().chain([x, y]).chain(c).collect() };
    let mut m4 = Vec::new();
    for (x, y, c) in [(50, 50, r), (150, 50, r), (50, 150, a), (150, 50, r), (50, 150, a), (150, 150, a)] {
        m4.extend(vertice(Some(0), x, y, c));
    }
    let mut m5 = Vec::new();
    for (x, y, c) in [(50, 50, r), (150, 50, r), (50, 150, a), (150, 150, a)] {
        m5.extend(vertice(None, x, y, c));
    }
    // Un parche: los 12 puntos del borde (y los 4 de dentro en el tipo 7) y los 4 colores.
    let borde = [(50, 50), (50, 83), (50, 117), (50, 150), (83, 150), (117, 150), (150, 150), (150, 117), (150, 83), (150, 50), (117, 50), (83, 50)];
    let dentro = [(83, 83), (83, 117), (117, 117), (117, 83)];
    let colores = [r, a, a, r].concat();
    let puntos = |ps: &[(u8, u8)]| ps.iter().flat_map(|p| [p.0, p.1]).collect::<Vec<u8>>();
    let m6 = [vec![0], puntos(&borde), colores.clone()].concat();
    let m7 = [vec![0], puntos(&borde), puntos(&dentro), colores].concat();
    // El 7 con función: un solo valor por esquina (el caso de `tensor` de pdf.js).
    let m7f = [vec![0], puntos(&borde), puntos(&dentro), vec![0, 255, 255, 0]].concat();
    let casos: Vec<(&str, String)> = vec![
        ("1", format!("<< /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 1 0 1] /Matrix [100 0 0 100 50 50] /Function 6 0 R >>")),
        ("2", format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 50 0 150] /Function {ROJO_A_AZUL} >>")),
        ("3", format!("<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [100 50 0 100 50 100] /Extend [true true] /Function {ROJO_A_AZUL} >>")),
        ("4", malla(4, &format!("/BitsPerFlag 8 {D}"), &m4)),
        ("5", malla(5, &format!("/VerticesPerRow 2 {D}"), &m5)),
        ("6", malla(6, &format!("/BitsPerFlag 8 {D}"), &m6)),
        ("7", malla(7, &format!("/BitsPerFlag 8 {D}"), &m7)),
        ("7 con función", malla(7, &format!("/BitsPerFlag 8 /Decode [0 255 0 255 0 1] /Function {ROJO_A_AZUL}"), &m7f)),
    ];
    let f1 = flujo("/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1]", "{ exch pop dup 1 exch sub exch 0 exch }");
    let mut rectos = 0;
    for (nombre, sombra) in casos {
        let mas = [sombra, f1.clone()];
        for (contenido, recursos) in [
            ("q 50 50 100 100 re W n /S sh Q", "/Shading << /S 5 0 R >>"),
            ("/Pattern cs /P scn 50 50 100 100 re f", "/Pattern << /P << /PatternType 2 /Shading 5 0 R >> >>"),
        ] {
            let h = hoja(contenido, recursos, &mas);
            // Un degradado recto en un rectángulo sigue siendo un dibujo.
            if let [Elemento::Trayecto { figuras, relleno: Some(Relleno::Lineal { paradas, angulo }), .. }] = h.paginas[0].elementos.as_slice() {
                assert_eq!((figuras[0].inicio, *angulo), ((50.0, 50.0), 90.0));
                let c = |k: usize| [paradas[k].1.r, paradas[k].1.g, paradas[k].1.b, paradas[k].1.a];
                assert!(cerca(c(0), [0, 0, 255, 255], 4) && cerca(c(paradas.len() - 1), [255, 0, 0, 255], 4), "tipo {nombre}: {paradas:?}");
                rectos += 1;
                continue;
            }
            let im = imagenes(&h);
            assert_eq!(im.len(), 1, "tipo {nombre}: {:?}", h.paginas[0].elementos);
            assert!(im[0].0.starts_with(PREFIJO_PINTADO));
            let rect = im[0].1;
            assert!((rect.x - 50.0).abs() < 1.0 && (rect.y - 50.0).abs() < 1.0 && (rect.ancho - 100.0).abs() < 1.5 && (rect.alto - 100.0).abs() < 1.5, "tipo {nombre}: {rect:?}");
            // Abajo, rojo; arriba, azul (la hoja tiene el origen arriba).
            let (abajo, arriba) = (color(&im[0], 100.0, 146.0), color(&im[0], 100.0, 54.0));
            assert!(cerca(abajo, [245, 0, 10, 255], 22), "tipo {nombre}: abajo {abajo:?}");
            assert!(cerca(arriba, [10, 0, 245, 255], 22), "tipo {nombre}: arriba {arriba:?}");
        }
    }
    assert!(rectos >= 2, "el axial, al menos, es un degradado del modelo");
}

#[test]
fn una_trama_sale_como_imagen_y_el_texto_sigue_siendo_texto() {
    let trama = flujo("/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << >>", "0 0.5 0 rg 0 0 5 10 re f");
    let h = hoja(
        "/Pattern cs /P scn 20 20 100 60 re f BT /F1 20 Tf 0 g 30 40 Td (Hola) Tj ET",
        "/Pattern << /P 5 0 R >> /Font << /F1 6 0 R >>",
        &[trama, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()],
    );
    let im = imagenes(&h);
    assert_eq!(im.len(), 1);
    assert!(cerca(color(&im[0], 22.5, 150.0), [0, 128, 0, 255], 10));
    assert_eq!(color(&im[0], 27.5, 150.0)[3], 0);
    assert!(h.paginas[0].elementos.iter().any(|e| matches!(e, Elemento::Texto(t) if t.texto == "Hola")));
}

#[test]
fn una_mascara_de_transparencia_se_aplica() {
    // Un cuadro negro con una máscara de luminosidad que solo deja ver su mitad izquierda.
    let mascara = flujo("/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Group << /S /Transparency /CS /DeviceGray >>", "1 g 0 0 100 200 re f");
    let h = hoja("/G gs 0 g 50 50 100 100 re f", "/ExtGState << /G << /SMask << /S /Luminosity /G 5 0 R >> >> >>", &[mascara]);
    let im = imagenes(&h);
    assert_eq!(im.len(), 1);
    let r = im[0].1;
    assert!((r.x - 50.0).abs() < 1.0 && (r.ancho - 50.0).abs() < 1.5, "{r:?}");
}

#[test]
fn el_recorte_redondo_recorta() {
    let circulo = "150 100 m 150 127.6 127.6 150 100 150 c 72.4 150 50 127.6 50 100 c 50 72.4 72.4 50 100 50 c 127.6 50 150 72.4 150 100 c h W n";
    // Un relleno que tapa el recorte entero es la forma del recorte: sigue siendo dibujo.
    let h = hoja(&format!("q {circulo} 1 0 0 rg 0 0 200 200 re f Q"), "", &[]);
    assert!(matches!(h.paginas[0].elementos.as_slice(), [Elemento::Trayecto { .. }]), "{:?}", h.paginas[0].elementos);
    // Una imagen recortada en redondo tiene las esquinas transparentes.
    let foto = flujo("/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /ASCIIHexDecode", "00ff00>");
    let h = hoja(&format!("q {circulo} 100 0 0 100 50 50 cm /I Do Q"), "/XObject << /I 5 0 R >>", &[foto]);
    let im = imagenes(&h);
    assert_eq!(im.len(), 1);
    assert!(!im[0].0.starts_with(PREFIJO_PINTADO));
    assert_eq!(color(&im[0], 54.0, 54.0)[3], 0);
    assert!(cerca(color(&im[0], 100.0, 100.0), [0, 255, 0, 255], 3));
    // Lo que cae entero dentro del recorte no se toca.
    let h = hoja(&format!("q {circulo} 1 0 0 rg 90 90 20 20 re f Q"), "", &[]);
    assert!(matches!(h.paginas[0].elementos.as_slice(), [Elemento::Rect { .. }]));
}

#[test]
fn multiplicar_sobre_algo_pintado() {
    let gs = "/ExtGState << /M << /BM /Multiply >> >>";
    let h = hoja("1 1 0 rg 20 20 100 100 re f /M gs 0 1 1 rg 70 70 100 100 re f", gs, &[]);
    let im = imagenes(&h);
    assert_eq!(im.len(), 1);
    // Amarillo × cian = verde donde se pisan; cian fuera.
    assert!(cerca(color(&im[0], 100.0, 100.0), [0, 255, 0, 255], 3), "{:?}", color(&im[0], 100.0, 100.0));
    assert!(cerca(color(&im[0], 160.0, 40.0), [0, 255, 255, 255], 3));
    // Sobre el papel, multiplicar no cambia nada: sigue siendo un dibujo.
    let h = hoja("/M gs 0 1 1 rg 70 70 100 100 re f", gs, &[]);
    assert!(imagenes(&h).is_empty());
}

#[test]
fn una_imagen_de_lado_sale_girada() {
    // 2 × 1 píxeles, rojo y azul, puesta con un cuarto de vuelta: el rojo queda abajo.
    let foto = flujo("/Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /ASCIIHexDecode", "ff00000000ff>");
    for (m, arriba) in [("0 100 -50 0 100 50 cm", [0, 0, 255, 255]), ("0 -100 50 0 50 150 cm", [255, 0, 0, 255])] {
        let h = hoja(&format!("q {m} /I Do Q"), "/XObject << /I 5 0 R >>", std::slice::from_ref(&foto));
        let im = imagenes(&h);
        assert_eq!(im.len(), 1);
        assert_eq!(im[0].2.dimensions(), (1, 2));
        assert_eq!(color(&im[0], 75.0, 60.0), arriba);
    }
    // Inclinada: se pinta en su caja, con las esquinas transparentes.
    let h = hoja("q 70 70 -70 70 100 30 cm /I Do Q", "/XObject << /I 5 0 R >>", &[foto]);
    let im = imagenes(&h);
    assert_eq!(im.len(), 1);
    assert_eq!(color(&im[0], 35.0, 35.0)[3], 0);
}
