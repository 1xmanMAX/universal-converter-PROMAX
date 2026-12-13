//! `cargo run --release -p ucx-ocr --example maqueta -- imagen.png` : renglones reconocidos y lo
//! que no es texto (rayas, recuadros, viñetas, figuras) y la tinta de cada renglón.
fn main() {
    for ruta in std::env::args().skip(1) {
        let img = image::open(&ruta).expect("leer").into_luma8();
        let t = std::time::Instant::now();
        let pag = ucx_ocr::reconocer_pagina(&img, true).expect("ocr");
        let base = pag.enderezada.as_ref().unwrap_or(&img);
        let t2 = std::time::Instant::now();
        let m = ucx_ocr::maqueta::analizar(base, &pag.lineas);
        eprintln!("{ruta}: {} renglones en {:?}, ángulo {:.2}°, maqueta en {:?}", pag.lineas.len(), t2 - t, pag.angulo, t2.elapsed());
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
