//! Vuelca lo que se lee de un PDF y lo que sale del análisis (para depurar).
//! cargo run -p ucx-pdf --example volcar -- archivo.pdf [página]
use ucx_modelo::{Bloque, Elemento};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("archivo");
    let pag: usize = a.get(2).and_then(|p| p.parse().ok()).unwrap_or(1);
    let op = ucx_pdf::OpcionesLectura { paginas: vec![pag - 1], ..Default::default() };
    let h = ucx_pdf::pdf_a_hojas(&bytes, &op).unwrap();
    let p = &h.paginas[0];
    println!("== hoja {}×{} con {} elementos", p.ancho, p.alto, p.elementos.len());
    for e in &p.elementos {
        match e {
            Elemento::Texto(t) => println!("T  ({:.1},{:.1}) {:.1}pt {} {:?} «{}» ancho {:.1}", t.x, t.y, t.letra.tam, t.letra.familia, (t.letra.negrita, t.letra.cursiva), t.texto, t.ancho),
            Elemento::Rect { rect, relleno, borde } => println!("R  {rect:?} {:?} {:?}", relleno.as_ref().map(|r| r.color_medio()), borde),
            Elemento::Linea { desde, hasta, trazo } => println!("L  {desde:?}→{hasta:?} {trazo:?}"),
            Elemento::Imagen { id, rect, .. } => println!("I  {id} {rect:?}"),
            Elemento::Trayecto { figuras, .. } => println!("P  {} figuras", figuras.len()),
            Elemento::Grupo { transformada, elementos, .. } => println!("G  {transformada:?} con {} elementos", elementos.len()),
            otro => println!("·  {:?}", std::mem::discriminant(otro)),
        }
    }
    let d = ucx_pdf::analizar(&h);
    let hf = &d.hojas[0];
    println!("== márgenes {:?}, {} flotantes", hf.margenes, hf.flotantes.len());
    for f in &hf.franjas {
        println!("-- franja {:.1}..{:.1} columnas {:?}", f.y0, f.y1, f.columnas);
        for (i, c) in f.bloques.iter().enumerate() {
            for b in c {
                match b {
                    Bloque::Parrafo(p) => println!("  [{i}] P t{:?} l{:?} {:?} sang {:.1}/{:.1} int {:.1} «{}»", p.titulo, p.lista.as_ref().map(|l| &l.rotulo), p.alineacion, p.sangria, p.sangria_primera, p.interlineado, p.texto().chars().take(60).collect::<String>()),
                    Bloque::Tabla(t) => println!("  [{i}] TABLA {}×{} líneas:{} {:?}", t.filas(), t.cols(), t.con_lineas, t.caja),
                    Bloque::Imagen(im) => println!("  [{i}] IMAGEN {:?}", im.caja),
                    Bloque::Dibujo(d) => println!("  [{i}] DIBUJO {:?}", d.caja),
                }
            }
        }
    }
    for b in &hf.flotantes {
        println!("  flotante {:?}", b.caja());
    }
}
