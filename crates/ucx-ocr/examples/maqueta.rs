//! `cargo run --release -p ucx-ocr --example maqueta -- imagen.png` : renglones reconocidos y lo
//! que no es texto (rayas, recuadros, viñetas, figuras) y la tinta de cada renglón.
fn main() {
    for ruta in std::env::args().skip(1) {
        let img = image::open(&ruta).expect("leer").into_luma8();
        let t = std::time::Instant::now();
        let (pag, m) = ucx_ocr::reconocer_editable(img, true, 0.0).expect("ocr");
        let base = pag.enderezada.as_ref().expect("imagen");
        if let Ok(d) = std::env::var("UCX_OCR_GUARDAR") {
            let _ = base.save(&d);
        }
        eprintln!("{ruta}: {} renglones en {:?}, ángulo {:.2}°", pag.lineas.len(), t.elapsed(), pag.angulo);
        for (l, ti) in pag.lineas.iter().zip(&m.tintas) {
            println!("[{:.0},{:.0} {:.0}x{:.0} base {:.0} tinta {:.0} trazo {:.3}{}{} gris {}] {}", l.caja.x, l.caja.y, l.caja.ancho, l.caja.alto, l.base, l.altura_tinta, ti.trazo, if ti.negrita { " NEGRITA" } else { "" }, if ti.claro_sobre_oscuro { " CLARO" } else { "" }, ti.gris, l.texto);
        }
        for r in &m.rayas {
            println!("raya {} pos {:.0} {:.0}..{:.0} grosor {:.1} gris {}", if r.horizontal { "H" } else { "V" }, r.pos, r.desde, r.hasta, r.grosor, r.gris);
        }
        for r in &m.recuadros {
            println!("recuadro {:?} radio {:.1}", r.caja, r.radio);
        }
        for v in &m.vinetas {
            println!("viñeta {:?} renglón {}", v.caja, v.linea);
        }
        for f in &m.figuras {
            println!("figura {:?}", f.caja);
        }
    }
}
