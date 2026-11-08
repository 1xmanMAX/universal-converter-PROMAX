//! Prueba a mano: `cargo run -p ucx-html --example a_html -- entrada salida_dir`.
//! Un PDF sale como `<nombre>.exacto.html`, `<nombre>.flujo.html`, `.md`, `.txt` y la primera
//! hoja como `.svg`; un `.pindesk`/`.pixpin`, `.epub`, `.md`, `.csv`, `.json`, `.excalidraw` o
//! `.txt`, como su página.

use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (ent, sal) = (Path::new(&a[1]), Path::new(&a[2]));
    let b = std::fs::read(ent).expect("leer");
    let nombre = ent.file_stem().unwrap().to_string_lossy().to_string();
    let ext = ent.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let poner = |sufijo: &str, s: &str| {
        let r = sal.join(format!("{nombre}{sufijo}"));
        std::fs::write(&r, s).unwrap();
        println!("{} ({} KB)", r.display(), s.len() / 1024);
    };
    let t = std::time::Instant::now();
    match ext.as_str() {
        "pdf" => {
            let mut h = ucx_pdf::pdf_a_hojas(&b, &Default::default()).expect("pdf");
            // UCX_REPETIR=n: las hojas n veces (para medir con documentos largos).
            if let Some(n) = std::env::var("UCX_REPETIR").ok().and_then(|v| v.parse::<usize>().ok()) {
                h.paginas = h.paginas.iter().cycle().take(h.paginas.len() * n).cloned().collect();
            }
            let lib = ucx_fuentes::Libreria::global();
            poner(".exacto.html", &ucx_html::hojas_a_html(&h, lib, &nombre));
            poner(".svg", &ucx_html::hojas_a_svg(&h, 0, lib));
            let d = ucx_pdf::analizar(&h);
            poner(".flujo.html", &ucx_html::documento_a_html(&d, &nombre));
            poner(".md", &ucx_html::documento_a_markdown(&d));
            poner(".txt", &ucx_html::documento_a_texto(&d));
        }
        "pindesk" | "pixpin" => poner(".html", &ucx_html::pixpin_a_html(&b).expect("pixpin")),
        "epub" => poner(".html", &ucx_html::epub_a_html(&b).expect("epub")),
        "md" | "markdown" => poner(".html", &ucx_html::markdown_a_html(&String::from_utf8_lossy(&b), "")),
        "csv" | "tsv" => poner(".html", &ucx_html::csv_a_html(&b, &nombre)),
        "json" => poner(".html", &ucx_html::json_a_html(&b)),
        "excalidraw" => poner(".svg", &ucx_html::excalidraw_a_svg(&b).expect("excalidraw")),
        _ => poner(".html", &ucx_html::texto_a_html(&String::from_utf8_lossy(&b), &nombre)),
    }
    println!("{:?}", t.elapsed());
}
