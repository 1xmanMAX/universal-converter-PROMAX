//! Pinta las páginas de un PDF con **un** motor y las deja en PNG, para compararlas con `pdftoppm`/`mutool`:
//!
//!   cargo run --release -p ucx-pdf --example motores -- hayro|propio|auto archivo.pdf salida_prefijo [ppp=100] [max_paginas=4]
//!
//! Saca `salida_prefijo-N.png` (N desde 1) sobre blanco y, por línea, `pagina ms` en la salida. Un motor por proceso,
//! para medir su memoria máxima y cortarlo por tiempo desde fuera.

use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let motor = a[0].as_str();
    let bytes = std::fs::read(&a[1]).expect("leer");
    let pref = &a[2];
    let ppp: f32 = a.get(3).and_then(|x| x.parse().ok()).unwrap_or(100.0);
    let maxp: usize = a.get(4).and_then(|x| x.parse().ok()).unwrap_or(4);
    let motor = match motor {
        "hayro" => ucx_pdf::rasterizar::Motor::Hayro,
        "propio" => ucx_pdf::rasterizar::Motor::Propio,
        _ => ucx_pdf::rasterizar::Motor::Auto,
    };
    let paginas: Vec<usize> = (0..maxp).collect();
    for i in paginas {
        let t = Instant::now();
        match ucx_pdf::rasterizar::pdf_a_png_motor(&bytes, &[i], ppp, false, None, motor) {
            Ok(v) if v.is_empty() => break,
            Ok(v) => {
                std::fs::write(format!("{pref}-{}.png", i + 1), &v[0]).unwrap();
                println!("{} {:.1}", i + 1, t.elapsed().as_secs_f64() * 1000.0);
            }
            Err(e) => {
                println!("{} ERR {e}", i + 1);
                if e.contains("no existe") {
                    break;
                }
            }
        }
    }
}
