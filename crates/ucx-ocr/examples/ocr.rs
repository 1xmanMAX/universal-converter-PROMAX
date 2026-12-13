//! `cargo run --release -p ucx-ocr --example ocr -- imagen.png…` : el texto reconocido, con cajas.
//! Con `UCX_OCR_CRUDO=1`, tal cual sale del modelo (sin devolver tildes); con `UCX_OCR_DEPURAR=1`,
//! los pasos y sus tiempos; con `UCX_OCR_PALABRAS=1`, también cada palabra con su caja; con
//! `UCX_OCR_EDITABLE=1`, los renglones como salen para Word (enderezados, con celdas releídas).
fn main() {
    let crudo = std::env::var_os("UCX_OCR_CRUDO").is_some();
    let palabras = std::env::var_os("UCX_OCR_PALABRAS").is_some();
    for ruta in std::env::args().skip(1) {
        let b = std::fs::read(&ruta).expect("leer");
        let t = std::time::Instant::now();
        let editable = std::env::var_os("UCX_OCR_EDITABLE").is_some();
        let r = image::load_from_memory(&b).map_err(|e| e.to_string()).and_then(|i| {
            if editable {
                ucx_ocr::reconocer_editable(i.into_luma8(), !crudo, 0.0).map(|(p, m)| {
                    if palabras {
                        for r in &m.rayas {
                            println!("raya {} pos {:.0} {:.0}..{:.0} grosor {:.1}", if r.horizontal { "h" } else { "v" }, r.pos, r.desde, r.hasta, r.grosor);
                        }
                        for f in &m.figuras {
                            println!("figura {:.0},{:.0} {:.0}x{:.0}", f.caja.x, f.caja.y, f.caja.ancho, f.caja.alto);
                        }
                    }
                    p.lineas
                })
            } else {
                ucx_ocr::reconocer_gris_con(&i.into_luma8(), !crudo)
            }
        });
        match r {
            Ok(ls) => {
                for l in &ls {
                    println!("[{:.0},{:.0} {:.0}x{:.0} base {:.0} tinta {:.0} conf {:.2} ang {:.2}] {}", l.caja.x, l.caja.y, l.caja.ancho, l.caja.alto, l.base, l.altura_tinta, l.confianza, l.angulo, l.texto);
                    if palabras {
                        for p in &l.palabras {
                            println!("    [{:.0}-{:.0}] {}", p.caja.x, p.caja.derecha(), p.texto);
                        }
                    }
                }
                eprintln!("{ruta}: {} renglones en {:?}", ls.len(), t.elapsed());
            }
            Err(e) => eprintln!("{ruta}: {e}"),
        }
    }
}
