//! Mide un texto con la librería de letras (para comparar con Word/LibreOffice).
//! cargo run -p ucx-pdf --example medir -- "Times New Roman" 10 "texto"
use ucx_fuentes::{Libreria, Medidor};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let lib = Libreria::global();
    let mut l = ucx_modelo::Letra::nueva(&a[1], a[2].parse().unwrap());
    l.negrita = a.get(4).is_some_and(|x| x.contains('b'));
    l.cursiva = a.get(4).is_some_and(|x| x.contains('i'));
    let e = lib.elegir(&l);
    println!("{:.3} pt (cara {})", lib.ancho(&a[3], &l), e.cara);
}
