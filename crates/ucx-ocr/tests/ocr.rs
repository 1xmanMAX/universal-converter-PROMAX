//! Pruebas del OCR con imágenes generadas por `tools/ocr/generar_pruebas.py` (se generan solas si
//! hay `python3` con Pillow). Si faltan los modelos (`tools/ocr/obtener.sh`), se saltan avisando.
//!
//! `cargo test --release -p ucx-ocr -- --nocapture` imprime la tasa de error (CER) y el tiempo.

use std::path::PathBuf;
use std::time::Instant;

use ucx_ocr::medida::{tasa_error_caracteres, tasa_error_sin_tildes};
use ucx_ocr::{Capa, OpcionesOcr};

fn carpeta() -> Option<PathBuf> {
    let raiz = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let d = raiz.join("target/agente-ocr/pruebas-ocr");
    if !d.join("escaneo.pdf").exists() {
        let ok = std::process::Command::new("python3").arg(raiz.join("tools/ocr/generar_pruebas.py")).arg(&d).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("AVISO: no se pudieron generar las imágenes de prueba (python3 + Pillow); prueba saltada");
            return None;
        }
    }
    Some(d)
}

fn preparado() -> Option<PathBuf> {
    if let Err(e) = ucx_ocr::buscar_modelos() {
        eprintln!("AVISO: prueba de OCR saltada.\n{e}");
        return None;
    }
    carpeta()
}

fn texto(lineas: &[ucx_ocr::LineaOcr]) -> String {
    lineas.iter().map(|l| l.texto.as_str()).collect::<Vec<_>>().join("\n")
}

/// Reconoce una imagen y devuelve (CER crudo, CER tras restaurar tildes, CER sin tildes).
fn medir(nombre: &str) -> Option<(f32, f32, f32)> {
    let d = preparado()?;
    let b = std::fs::read(d.join(nombre)).unwrap();
    let verdad = std::fs::read_to_string(d.join(nombre).with_extension("txt")).unwrap();
    ucx_ocr::modelos::motor().unwrap();
    let t = Instant::now();
    let lineas = ucx_ocr::reconocer_imagen(&b).unwrap();
    let ms = t.elapsed().as_millis();
    let crudo = texto(&lineas);
    let restaurado = if ucx_ocr::espanol::parece_espanol(&crudo) { ucx_ocr::espanol::restaurar(&crudo) } else { crudo.clone() };
    let (a, b2, c) = (tasa_error_caracteres(&verdad, &crudo), tasa_error_caracteres(&verdad, &restaurado), tasa_error_sin_tildes(&verdad, &crudo));
    eprintln!("── {nombre}: {} renglones en {ms} ms · CER crudo {:.2} % · con tildes restauradas {:.2} % · sin contar tildes {:.2} %", lineas.len(), a * 100.0, b2 * 100.0, c * 100.0);
    eprintln!("{restaurado}");
    for l in lineas.iter().take(2) {
        eprintln!("   caja {:?} base {:.0} tinta {:.0} conf {:.2} ángulo {:.2}°", l.caja, l.base, l.altura_tinta, l.confianza, l.angulo);
    }
    Some((a, b2, c))
}

#[test]
fn espanol_300_ppp() {
    if let Some((_, restaurado, sin)) = medir("es_300.png") {
        assert!(sin < 0.03, "CER sin tildes {sin}");
        assert!(restaurado < 0.06, "CER con tildes restauradas {restaurado}");
    }
}

#[test]
fn ingles_300_ppp() {
    if let Some((crudo, _, _)) = medir("en_300.png") {
        assert!(crudo < 0.03, "CER {crudo}");
    }
}

#[test]
fn espanol_girado_y_con_ruido() {
    if let Some((_, restaurado, sin)) = medir("es_ruido.jpg") {
        assert!(sin < 0.06, "CER sin tildes {sin}");
        assert!(restaurado < 0.10, "CER {restaurado}");
    }
}

#[test]
fn espanol_150_ppp() {
    if let Some((_, _, sin)) = medir("es_150.png") {
        assert!(sin < 0.08, "CER sin tildes {sin}");
    }
}

#[test]
fn imagen_a_hojas_y_pdf_buscable() {
    let Some(d) = preparado() else { return };
    let b = std::fs::read(d.join("es_300.png")).unwrap();
    let mut h = ucx_ocr::imagen_a_hojas(&b).unwrap();
    // A 300 ppp declarados, la hoja es A4.
    assert!((h.paginas[0].ancho - 595.0).abs() < 2.0, "{}", h.paginas[0].ancho);
    assert_eq!(ucx_ocr::ocr_hojas(&mut h, 300.0).unwrap(), 1);
    let textos: Vec<_> = h.paginas[0].elementos.iter().filter_map(|e| if let ucx_modelo::Elemento::Texto(t) = e { Some(t) } else { None }).collect();
    assert!(textos.len() >= 8);
    assert!(textos.iter().all(|t| t.color.a == 0));
    // El título va a 16 pt y a 1 pulgada (72 pt) del borde; el cuerpo a 11 pt.
    // (La capa invisible va palabra a palabra.)
    let titulo = textos[0];
    let cuerpo = textos.iter().find(|t| t.y > titulo.y + 10.0).unwrap();
    eprintln!("título: {:?} en x {:.1} base {:.1} {:.1} pt; cuerpo {:?} base {:.1} {:.1} pt", titulo.texto, titulo.x, titulo.y, titulo.letra.tam, cuerpo.texto, cuerpo.y, cuerpo.letra.tam);
    assert!((titulo.x - 72.0).abs() < 3.0);
    // La línea base del título: 72 pt + la subida de Liberation Sans Bold a 16 pt (0,905 · 16).
    assert!((titulo.y - (72.0 + 0.905 * 16.0)).abs() < 2.0, "{}", titulo.y);
    assert!((titulo.letra.tam - 16.0).abs() <= 1.0, "{}", titulo.letra.tam);
    assert!((cuerpo.letra.tam - 11.0).abs() <= 1.0, "{}", cuerpo.letra.tam);
    // El PDF buscable se escribe y se vuelve a leer con su texto.
    let pdf = ucx_pdf::hojas_a_pdf(&h, ucx_fuentes::Libreria::global()).unwrap();
    let _ = std::fs::write(d.join("buscable.pdf"), &pdf);
    let h2 = ucx_pdf::pdf_a_hojas(&pdf, &Default::default()).unwrap();
    let leido: String = h2.paginas[0].elementos.iter().filter_map(|e| if let ucx_modelo::Elemento::Texto(t) = e { Some(t.texto.clone()) } else { None }).collect::<Vec<_>>().join(" ");
    eprintln!("releído del PDF buscable: {leido}");
    assert!(leido.contains("puente"), "{leido}");
    // Una segunda pasada no repite el OCR (la hoja ya tiene texto).
    assert_eq!(ucx_ocr::ocr_hojas(&mut h, 300.0).unwrap(), 0);
}

#[test]
fn pdf_escaneado_a_texto_editable() {
    let Some(d) = preparado() else { return };
    let pdf = std::fs::read(d.join("escaneo.pdf")).unwrap();
    let verdad = std::fs::read_to_string(d.join("escaneo.txt")).unwrap();
    let mut h = ucx_pdf::pdf_a_hojas(&pdf, &Default::default()).unwrap();
    let op = OpcionesOcr { capa: Capa::Visible, ..Default::default() };
    assert_eq!(ucx_ocr::hojas_escaneadas(&h, &op), vec![0, 1]);
    let t = Instant::now();
    let n = ucx_ocr::ocr_hojas_con(&mut h, &op).unwrap();
    let ms = t.elapsed().as_millis();
    assert_eq!(n, 2);
    // Con la capa visible la imagen del escaneo se quita y el texto se ve (lo que no es texto,
    // como rayas o figuras recortadas, puede quedar).
    let mut textos = 0;
    for p in &h.paginas {
        for e in &p.elementos {
            match e {
                ucx_modelo::Elemento::Texto(t) => {
                    assert_eq!(t.color.a, 255);
                    textos += 1;
                }
                ucx_modelo::Elemento::Imagen { rect, .. } => assert!(rect.ancho * rect.alto < p.ancho * p.alto * 0.25, "el escaneo de fondo se quita"),
                _ => {}
            }
        }
    }
    assert!(textos >= 10);
    let doc = ucx_pdf::analizar(&h);
    let leido = doc.texto();
    let cer = tasa_error_caracteres(&verdad, &leido);
    eprintln!("── escaneo.pdf (2 páginas, 200 ppp): {ms} ms · CER tras el análisis {:.2} % · sin tildes {:.2} %\n{leido}", cer * 100.0, tasa_error_sin_tildes(&verdad, &leido) * 100.0);
    assert!(cer < 0.08, "CER {cer}");
    // Y a Word: el texto es texto de verdad en document.xml.
    let docx = ucx_ooxml::documento_a_docx(&doc, &ucx_ooxml::OpcionesDocx { exacto: false }, ucx_fuentes::Libreria::global()).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
    assert!(xml.contains("Quarterly Engineering Report") && xml.contains("construcción"), "{}", &xml[..xml.len().min(3000)]);
    assert!(!xml.contains("<w:drawing"), "la imagen del escaneo no debe ir en el Word editable");
}

#[test]
fn faltan_modelos_da_un_error_claro() {
    // Sin tocar el entorno global: el mensaje de error se construye con las carpetas probadas.
    if ucx_ocr::hay_modelos() {
        return;
    }
    let e = ucx_ocr::buscar_modelos().unwrap_err();
    assert!(e.contains("obtener.sh") && e.contains("UCX_OCR_MODELOS"));
}

/// F1 de palabras (bolsa de palabras, sin mayúsculas) entre la verdad y lo leído.
fn f1_palabras(verdad: &str, leido: &str) -> f32 {
    use std::collections::HashMap;
    let bolsa = |t: &str| {
        let mut m: HashMap<String, usize> = HashMap::new();
        for p in t.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()) {
            *m.entry(p.to_lowercase()).or_default() += 1;
        }
        m
    };
    let (r, l) = (bolsa(verdad), bolsa(leido));
    let comun: usize = r.iter().map(|(k, n)| (*n).min(*l.get(k).unwrap_or(&0))).sum();
    let (nr, nl) = (r.values().sum::<usize>().max(1) as f32, l.values().sum::<usize>().max(1) as f32);
    if comun == 0 { 0.0 } else { 2.0 * comun as f32 / (nr + nl) }
}

/// El escaneo fijo (`tests/fijos/escaneo_informe.pdf`: una página A4 a 200 ppp en blanco y negro,
/// girada 0,9° y con ruido, de un informe con título y apartados en negrita, una lista con viñetas
/// y una tabla con rejilla; lo genera `tools/ocr/generar_escaneo_fijo.py`) a Word: el texto se lee,
/// la tabla sale como tabla, la lista con sus viñetas y no queda el escaneo de fondo.
#[test]
fn escaneo_fijo_a_word_editable() {
    if let Err(e) = ucx_ocr::buscar_modelos() {
        eprintln!("AVISO: prueba de OCR saltada.\n{e}");
        return;
    }
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fijos");
    let pdf = std::fs::read(d.join("escaneo_informe.pdf")).unwrap();
    let verdad = std::fs::read_to_string(d.join("escaneo_informe.txt")).unwrap();
    let mut h = ucx_pdf::pdf_a_hojas(&pdf, &Default::default()).unwrap();
    let op = OpcionesOcr { capa: Capa::Visible, ..Default::default() };
    let t = Instant::now();
    assert_eq!(ucx_ocr::ocr_hojas_con(&mut h, &op).unwrap(), 1);
    let ms = t.elapsed().as_millis();
    let p = &h.paginas[0];
    // Ninguna imagen que cubra la hoja; sí rayas (la rejilla) y la figura de cada viñeta.
    let area = p.ancho * p.alto;
    assert!(!p.elementos.iter().any(|e| matches!(e, ucx_modelo::Elemento::Imagen { rect, .. } if rect.ancho * rect.alto > area * 0.25)));
    let rayas = p.elementos.iter().filter(|e| matches!(e, ucx_modelo::Elemento::Linea { .. })).count();
    assert!(rayas >= 8, "rayas de la tabla: {rayas}");
    // Los apartados en negrita, el cuerpo no.
    let textos: Vec<&ucx_modelo::Texto> = p.elementos.iter().filter_map(|e| if let ucx_modelo::Elemento::Texto(t) = e { Some(t) } else { None }).collect();
    let negrita = |s: &str| textos.iter().find(|t| t.texto.contains(s)).map(|t| t.letra.negrita);
    assert_eq!(negrita("Objetivos"), Some(true));
    assert_eq!(negrita("Durante el ejercicio"), Some(false));
    // El título (18 pt) y el cuerpo (11 pt).
    let tam = |s: &str| textos.iter().find(|t| t.texto.contains(s)).map(|t| t.letra.tam).unwrap_or(0.0);
    assert!((tam("Informe anual") - 18.0).abs() <= 1.5, "título {}", tam("Informe anual"));
    assert!((tam("Durante el ejercicio") - 11.0).abs() <= 1.0, "cuerpo {}", tam("Durante el ejercicio"));
    let doc = ucx_pdf::analizar(&h);
    let docx = ucx_ooxml::documento_a_docx(&doc, &ucx_ooxml::OpcionesDocx { exacto: false }, ucx_fuentes::Libreria::global()).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
    // El texto de los <w:t> (no <w:tbl>, <w:tab>...).
    let leido: String = xml
        .split("<w:t")
        .skip(1)
        .filter(|s| s.starts_with('>') || s.starts_with(' '))
        .filter_map(|s| s.split_once('>').map(|(_, r)| r.split("</w:t>").next().unwrap_or("")))
        .collect::<Vec<_>>()
        .join(" ");
    let f1 = f1_palabras(&verdad, &leido);
    eprintln!("── escaneo_informe.pdf: OCR en {ms} ms · F1 de palabras del DOCX {:.3}", f1);
    assert!(f1 >= 0.90, "F1 {f1}\n{leido}");
    assert!(xml.contains("<w:tbl>"), "la tabla del escaneo sale como tabla de Word");
    assert!(xml.contains("Donaciones") && xml.contains("182.400"));
    // Ningún dibujo del tamaño de la hoja (el escaneo de fondo no se queda en el Word).
    for (cx, cy) in xml.match_indices("<wp:extent cx=\"").filter_map(|(i, _)| {
        let r = &xml[i + 15..];
        let cx: u64 = r.split('"').next()?.parse().ok()?;
        let cy: u64 = r.split("cy=\"").nth(1)?.split('"').next()?.parse().ok()?;
        Some((cx, cy))
    }) {
        assert!((cx as f64) * (cy as f64) < 0.25 * (595.0 * 12700.0) * (842.0 * 12700.0), "dibujo de {cx}×{cy} EMU");
    }
}

/// Una página escaneada de lado o boca abajo se pone derecha antes de leerla.
#[test]
fn paginas_de_lado_y_boca_abajo() {
    let Some(d) = preparado() else { return };
    let derecha = image::open(d.join("es_300.png")).unwrap().into_luma8();
    let verdad = std::fs::read_to_string(d.join("es_300.txt")).unwrap();
    for (girada, cuartos) in [(derecha.clone(), 0), (image::imageops::rotate270(&derecha), 1), (image::imageops::rotate180(&derecha), 2), (image::imageops::rotate90(&derecha), 3)] {
        let p = ucx_ocr::reconocer_pagina(&girada, true).unwrap();
        assert_eq!(p.cuartos, cuartos);
        assert_eq!(p.enderezada.as_ref().map_or(girada.dimensions(), |i| i.dimensions()), derecha.dimensions());
        let error = tasa_error_sin_tildes(&verdad, &texto(&p.lineas));
        assert!(error < 0.03, "{cuartos} cuartos: {error}");
        // Y en el marco de la imagen dada, las cajas caen dentro de ella.
        let (w, h) = girada.dimensions();
        for l in p.al_marco_original(w, h) {
            let (x, y) = (l.caja.x + l.caja.ancho / 2.0, l.caja.y + l.caja.alto / 2.0);
            assert!(x > 0.0 && y > 0.0 && x < w as f32 && y < h as f32, "{:?}", l.caja);
        }
    }
}
