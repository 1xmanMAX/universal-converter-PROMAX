//! Tablas con filas de color y pies de diapositiva, con PDF hechos aquí mismo: los fondos van a
//! sus celdas y ningún número se junta con el de la columna de al lado.

use ucx_modelo::{Bloque, Color, Documento, Elemento, Tabla};
use ucx_pdf::{OpcionesLectura, analizar, pdf_a_hojas};

/// Un PDF de una hoja de `ancho` × `alto` con ese contenido (F1 = Helvetica).
fn documento(ancho: f32, alto: f32, contenido: &str) -> Documento {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {ancho} {alto}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>"),
        format!("<< /Length {} >>\nstream\n{contenido}\nendstream", contenido.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding /WinAnsiEncoding >>".into(),
    ];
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
    analizar(&pdf_a_hojas(&out, &OpcionesLectura::default()).unwrap())
}

fn tablas(d: &Documento) -> Vec<&Tabla> {
    d.hojas.iter().flat_map(|h| h.bloques()).filter_map(|b| if let Bloque::Tabla(t) = b { Some(t) } else { None }).collect()
}

fn celda(t: &Tabla, fila: usize, col: usize) -> (String, Option<Color>) {
    let c = t.celdas.iter().find(|c| c.fila == fila && c.col == col).unwrap_or_else(|| panic!("sin celda {fila},{col}"));
    (c.parrafos.iter().map(|p| p.texto()).collect::<Vec<_>>().join(" ").trim().to_string(), c.fondo)
}

/// Una tabla como las que exporta Word: cabecera blanca sobre color, una fila sí y otra no con el
/// fondo pintado a trozos (los márgenes de cada celda, el renglón y el sobrante de abajo), solo
/// rayas horizontales y los lados, y cada celda acabada en un espacio.
#[test]
fn una_tabla_a_bandas_conserva_sus_columnas_y_sus_fondos() {
    let xs = [40.0f32, 160.0, 230.0, 300.0, 370.0];
    let alto = 20.0f32;
    let y0 = 700.0f32; // borde de arriba de la cabecera (y de PDF)
    let nombres = ["Region", "Norte", "Centro", "Sur", "Este", "Oeste", "Costa", "Sierra"];
    let mut s = String::new();
    let trozos = |s: &mut String, color: &str, arriba: f32| {
        *s += &format!("{color} rg\n");
        for w in xs.windows(2) {
            let (a, b) = (w[0], w[1]);
            for (x, y, an, al) in [(a, arriba - 13.0, 5.0, 13.0), (b - 5.0, arriba - 13.0, 5.0, 13.0), (a, arriba - alto, b - a, 7.0), (a + 5.0, arriba - 13.0, b - a - 10.0, 13.0)] {
                *s += &format!("{x} {y} {an} {al} re f\n");
            }
        }
    };
    for (f, n) in nombres.iter().enumerate() {
        let arriba = y0 - alto * f as f32;
        let base = arriba - 11.0;
        if f == 0 {
            trozos(&mut s, "0 0.4 0.5", arriba);
        } else if f % 2 == 1 {
            trozos(&mut s, "0.8 0.9 0.95", arriba);
        }
        s += if f == 0 { "1 g\n" } else { "0 g\n" };
        s += &format!("BT /F1 10 Tf 1 0 0 1 45 {base} Tm ({n} ) Tj ET\n");
        for c in 0..3 {
            let v = if f == 0 { format!("Total {c}") } else { format!("{},{:03}", f * 7 + c, 100 + f * 31 + c) };
            // Alineado a la derecha, con el espacio del final de la celda.
            let ancho = v.chars().map(|k| if k == ',' { 2.78 } else { 5.56 }).sum::<f32>();
            s += &format!("BT /F1 10 Tf 1 0 0 1 {} {base} Tm ({v} ) Tj ET\n", xs[c + 2] - 6.0 - ancho);
        }
        s += &format!("0.4 0.7 0.8 rg 39.5 {} 330.5 0.9 re f\n", arriba - 0.45);
    }
    let fin = y0 - alto * nombres.len() as f32;
    s += &format!("39.5 {fin} 330.5 0.9 re f 39.5 {fin} 0.9 {h} re f 369.6 {fin} 0.9 {h} re f\n", h = y0 - fin);
    let d = documento(612.0, 792.0, &s);
    let ts = tablas(&d);
    assert_eq!(ts.len(), 1, "{}", d.texto());
    let t = ts[0];
    assert_eq!((t.filas(), t.cols()), (8, 4), "{}", d.texto());
    for f in 1..8 {
        assert_eq!(celda(t, f, 0).0, nombres[f]);
        for c in 0..3 {
            let (texto, fondo) = celda(t, f, c + 1);
            assert_eq!(texto, format!("{},{:03}", f * 7 + c, 100 + f * 31 + c));
            assert_eq!(fondo.is_some(), f % 2 == 1, "fondo de la celda {f},{c}");
        }
    }
    let cab = celda(t, 0, 0).1.expect("la cabecera pierde su color");
    assert!(cab.r < 10 && cab.g > 90 && cab.g < 115);
}

/// Una celda blanca pintada sobre una banda de color es blanca.
#[test]
fn una_celda_blanca_sobre_una_banda_es_blanca() {
    let mut s = String::from("0.7 0.8 0.9 rg 50 640 300 60 re f 1 g 150 640 100 60 re f 0 G 0.5 w\n");
    for y in [640, 660, 680, 700] {
        s += &format!("50 {y} m 350 {y} l S\n");
    }
    for x in [50, 150, 250, 350] {
        s += &format!("{x} 640 m {x} 700 l S\n");
    }
    s += "0 g\n";
    for f in 0..3 {
        for c in 0..3 {
            s += &format!("BT /F1 9 Tf 1 0 0 1 {} {} Tm (dato{f}{c}) Tj ET\n", 60 + 100 * c, 686 - 20 * f);
        }
    }
    let d = documento(612.0, 792.0, &s);
    let ts = tablas(&d);
    assert_eq!(ts.len(), 1);
    for f in 0..3 {
        assert!(celda(ts[0], f, 0).1.is_some() && celda(ts[0], f, 1).1.is_none() && celda(ts[0], f, 2).1.is_some());
    }
}

/// El pie de una diapositiva: tres cajas de texto de distinto tamaño, con la base a 2 pt una de
/// otra, sobre una banda de color a toda la hoja. Un solo renglón, y la banda detrás, entera.
#[test]
fn el_pie_de_una_diapositiva_es_un_renglon_sobre_su_banda() {
    let s = "0.55 0.08 0.08 rg 0 0 720 41 re f 0 g BT /F1 40 Tf 1 0 0 1 200 220 Tm (Tema cinco) Tj ET 1 g\n\
             BT /F1 18 Tf 1 0 0 1 12 17 Tm (Ana Gil y Luis Paz) Tj ET\n\
             BT /F1 20 Tf 1 0 0 1 582 15.6 Tm (Abril de 2017) Tj ET\n\
             BT /F1 20 Tf 1 0 0 1 426 14.8 Tm (Tema 5 - 1) Tj ET\n";
    let d = documento(720.0, 405.0, s);
    let pie: Vec<String> = d.hojas[0].bloques().filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p.texto()) } else { None }).filter(|t| !t.contains("cinco")).collect();
    assert_eq!(pie.len(), 1, "{pie:?}");
    let (a, b, c) = (pie[0].find("Ana").unwrap(), pie[0].find("Tema 5 - 1").unwrap(), pie[0].find("Abril").unwrap());
    assert!(a < b && b < c, "{pie:?}");
    let banda = d.hojas[0].flotantes.iter().any(|b| matches!(b, Bloque::Dibujo(x) if x.elementos.iter().any(|e| matches!(e, Elemento::Rect { rect, .. } if rect.ancho > 700.0 && rect.alto > 40.0))));
    assert!(banda, "la banda del pie debe ir entera detrás del texto");
}

/// Una nota en cursiva con un subíndice es texto, no una fórmula (que pegaría sus palabras).
#[test]
fn una_nota_en_cursiva_con_un_subindice_no_es_una_formula() {
    let mut s = String::new();
    for i in 0..6 {
        s += &format!("BT /F1 9 Tf 1 0 0 1 42 {} Tm (Texto corrido de la hoja, de lado a lado, para que se sepa el tama\\361o del cuerpo del documento.) Tj ET\n", 600 - 12 * i);
    }
    s += "BT /F2 8 Tf 1 0 0 1 99 400 Tm (1. ) Tj ET BT /F2 8 Tf 1 0 0 1 113 400 Tm (C) Tj /F2 6 Tf 1 0 0 1 119 398 Tm (ADJ) Tj /F2 8 Tf 1 0 0 1 133 400 Tm (is connected between adjust pin and ground.) Tj ET\n";
    let d = documento(595.0, 842.0, &s);
    assert!(!d.hojas[0].bloques().any(|b| matches!(b, Bloque::Formula(_))));
    assert!(d.texto().contains("connected between adjust pin and ground"), "{}", d.texto());
}

/// Un punto de una lista con un enlace subrayado es texto (el subrayado no es una fracción).
#[test]
fn una_lista_con_enlaces_subrayados_no_es_una_formula() {
    let mut s = String::from("BT /F1 12 Tf 1 0 0 1 72 700 Tm (Los tipos permitidos de autenticador son los que siguen, con su apartado:) Tj ET\n");
    for (i, n) in ["Memorized Secret", "Look-Up Secret", "Recovery Code"].iter().enumerate() {
        let y = 660 - 15 * i;
        s += &format!("BT /F1 12 Tf 1 0 0 1 90 {y} Tm (\\225) Tj 1 0 0 1 108 {y} Tm ({n} \\() Tj 0 0 1 rg 1 0 0 1 220 {y} Tm (Section 5.1.{i}) Tj 0 g 1 0 0 1 292 {y} Tm (\\)) Tj ET 0 0 1 rg 220 {} 71 0.7 re f 0 g\n", y as f32 - 1.5);
    }
    let d = documento(612.0, 792.0, &s);
    assert!(!d.hojas[0].bloques().any(|b| matches!(b, Bloque::Formula(_))));
    assert!(d.texto().contains("Memorized Secret"), "{}", d.texto());
}
