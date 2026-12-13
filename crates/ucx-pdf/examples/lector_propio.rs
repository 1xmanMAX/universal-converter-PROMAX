//! El texto de un PDF según el segundo lector (`lector-pdf`), en orden de lectura, para compararlo con el de
//! `ucx` y el de `pdftotext`:
//!
//!   cargo run -p ucx-pdf --example lector_propio -- archivo.pdf [contraseña] > salida.txt

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let bytes = std::fs::read(&a[0]).expect("leer");
    let d = pixpinpdf::Documento::desde_bytes(bytes, a.get(1).map(|s| s.as_bytes())).expect("abrir");
    let t0 = std::time::Instant::now();
    for i in 0..d.num_paginas() {
        match d.extraer_propia(i) {
            Ok(t) => println!("{}\n", t.texto_corrido()),
            Err(e) => eprintln!("página {}: {e}", i + 1),
        }
    }
    eprintln!("{} páginas en {:?}", d.num_paginas(), t0.elapsed());
}
