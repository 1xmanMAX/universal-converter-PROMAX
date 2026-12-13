//! Las figuras que PDF → Word lleva como imagen (los `Bloque::Dibujo` del análisis), pintadas como lo hace
//! `elementos_a_png` con cada motor, para ver que la elección de motor no las cambia:
//!
//!   cargo run --release -p ucx-pdf --example figuras -- archivo.pdf carpeta_salida
//!
//! Saca `N-hayro.png` y `N-auto.png` por figura y, por línea, si salen iguales píxel a píxel.

use std::sync::Arc;

use ucx_modelo::{Bloque, Hojas, Meta, Origen, Pagina, Rect};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let bytes = std::fs::read(&a[0]).expect("leer");
    let dir = std::path::PathBuf::from(&a[1]);
    std::fs::create_dir_all(&dir).unwrap();
    let lib = ucx_fuentes::Libreria::global();
    let h = ucx_pdf::pdf_a_hojas(&bytes, &ucx_pdf::OpcionesLectura::default()).expect("pdf");
    let d = ucx_pdf::analizar(&h);
    let (mut n, mut iguales) = (0, 0);
    for hoja in &d.hojas {
        for b in hoja.bloques().chain(hoja.flotantes.iter()) {
            let Bloque::Dibujo(f) = b else { continue };
            if f.caja.ancho < 0.1 && f.caja.alto < 0.1 {
                continue;
            }
            let caja = Rect::nuevo(f.caja.x - 2.0, f.caja.y - 2.0, f.caja.ancho + 4.0, f.caja.alto + 4.0);
            let mut p = Pagina { ancho: caja.ancho.max(1.0), alto: caja.alto.max(1.0), numero: 1, ..Default::default() };
            for e in &f.elementos {
                let mut e = e.clone();
                e.trasladar(-caja.x, -caja.y);
                p.elementos.push(e);
            }
            let hj = Hojas { paginas: vec![Arc::new(p)], recursos: d.recursos.clone(), meta: Meta::default(), origen: Origen::Otro };
            let Ok(pdf) = ucx_pdf::hojas_a_pdf(&hj, lib) else { continue };
            n += 1;
            let mut px = Vec::new();
            for (m, nombre) in [(ucx_pdf::rasterizar::Motor::Hayro, "hayro"), (ucx_pdf::rasterizar::Motor::Auto, "auto"), (ucx_pdf::rasterizar::Motor::Propio, "propio")] {
                let png = ucx_pdf::rasterizar::pdf_a_png_motor(&pdf, &[0], 200.0, true, None, m).expect("png").remove(0);
                std::fs::write(dir.join(format!("{n}-{nombre}.png")), &png).unwrap();
                px.push(image::load_from_memory(&png).unwrap().to_rgba8().into_raw());
            }
            let igual = px[0] == px[1];
            iguales += igual as usize;
            println!("figura {n} ({:.0}×{:.0} pt): auto {} hayro", f.caja.ancho, f.caja.alto, if igual { "==" } else { "!=" });
        }
    }
    println!("{n} figuras, {iguales} iguales con hayro");
}
