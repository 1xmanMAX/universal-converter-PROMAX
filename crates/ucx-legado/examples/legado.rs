//! Prueba a mano: `cargo run -p ucx-legado --example legado -- entrada salida`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (e, s) = (&a[1], &a[2]);
    let b = std::fs::read(e).expect("leer");
    let ext = e.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let t = std::time::Instant::now();
    let r = match ext.as_str() {
        "html" | "htm" => ucx_legado::html_a_docx(&b),
        "md" => ucx_legado::markdown_a_docx(&String::from_utf8_lossy(&b)),
        "odt" | "fodt" => ucx_legado::odt_a_docx(&b),
        "rtf" => ucx_legado::rtf_a_docx(&b),
        #[cfg(feature = "xlsx")]
        "ods" | "fods" => ucx_legado::ods_a_xlsx(&b),
        "odp" | "fodp" => ucx_legado::odp_a_pptx(&b),
        "doc" => ucx_legado::doc_a_docx(&b),
        "ppt" => ucx_legado::ppt_a_pptx(&b),
        _ => panic!("extensión desconocida"),
    };
    match r {
        Ok(v) => {
            std::fs::write(s, v).expect("escribir");
            eprintln!("{e} -> {s} en {:?}", t.elapsed());
        }
        Err(x) => {
            eprintln!("error: {x}");
            std::process::exit(1);
        }
    }
}
