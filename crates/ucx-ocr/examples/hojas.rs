//! `cargo run --release -p ucx-ocr --example hojas -- doc.pdf` : qué hay en cada hoja (para ver
//! si es un escaneo, si trae capa de OCR invisible, etc.).
use ucx_modelo::Elemento;

fn contar(els: &[Elemento], prof: usize, out: &mut Vec<String>) {
    for e in els {
        match e {
            Elemento::Texto(t) => out.push(format!("{}texto a={} {:.0},{:.0} tam {:.1} «{}»", " ".repeat(prof), t.color.a, t.x, t.y, t.letra.tam, t.texto.chars().take(30).collect::<String>())),
            Elemento::Imagen { rect, .. } => out.push(format!("{}imagen {:?}", " ".repeat(prof), rect)),
            Elemento::Grupo { transformada, elementos, .. } => {
                out.push(format!("{}grupo {:?}", " ".repeat(prof), transformada));
                contar(elementos, prof + 1, out);
            }
            Elemento::Efecto { elementos, .. } => contar(elementos, prof + 1, out),
            Elemento::Rect { .. } => out.push(format!("{}rect", " ".repeat(prof))),
            Elemento::Linea { .. } => out.push(format!("{}linea", " ".repeat(prof))),
            Elemento::Trayecto { .. } => out.push(format!("{}trayecto", " ".repeat(prof))),
        }
    }
}

fn main() {
    let ruta = std::env::args().nth(1).expect("pdf");
    let h = ucx_pdf::pdf_a_hojas(&std::fs::read(&ruta).unwrap(), &Default::default()).unwrap();
    let op = ucx_ocr::OpcionesOcr::default();
    println!("escaneadas {:?} · con capa invisible {:?}", ucx_ocr::hojas_escaneadas(&h, &op), ucx_ocr::hojas_con_capa_invisible(&h, &op));
    for (i, p) in h.paginas.iter().enumerate() {
        let mut v = Vec::new();
        contar(&p.elementos, 1, &mut v);
        println!("── hoja {} ({:.0}×{:.0}): {} elementos", i + 1, p.ancho, p.alto, v.len());
        for l in v.iter().filter(|l| !l.contains("texto")).take(12) {
            println!("{l}");
        }
    }
}
