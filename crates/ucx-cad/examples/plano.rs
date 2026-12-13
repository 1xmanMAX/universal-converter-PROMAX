//! `cargo run -p ucx-cad --example plano -- plano.dxf salida/ [--mono] [--shx-texto]`: el plano a
//! PDF (con el camino del conversor), a la página web y a DXF, con lo que tardó cada cosa. Con
//! `--lector-cad`, todo el plano con `lector-cad` (para comparar con el camino de `acadrust`).
use std::path::Path;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let entrada = Path::new(&a[1]);
    let salida = Path::new(a.get(2).map(String::as_str).unwrap_or("."));
    std::fs::create_dir_all(salida).unwrap();
    let base = entrada.file_stem().unwrap().to_string_lossy().to_string();
    let bytes = std::fs::read(entrada).unwrap();
    let t = Instant::now();
    let op_l = ucx_cad::OpcionesLectura {
        shx_como_texto: a.iter().any(|x| x == "--shx-texto"),
        forzar: a.iter().any(|x| x == "--lector-cad").then_some(ucx_cad::Lector::LectorCad),
    };
    let d = ucx_cad::leer_con(&bytes, entrada.file_name().and_then(|n| n.to_str()), &op_l).unwrap();
    println!(
        "leído con {:?} en {:?}: {} primitivas, {} capas, {} presentaciones, sin dibujar {:?}",
        d.lector,
        t.elapsed(),
        d.modelo.prims.len(),
        d.capas.len(),
        d.presentaciones.len(),
        d.sin_dibujar
    );
    if std::env::var_os("VER_CAJAS").is_some() {
        for p in &d.modelo.prims {
            println!(
                "{:?} {:?}",
                p.caja,
                match &p.forma {
                    ucx_cad::Forma::Texto(t) => t.texto.clone(),
                    _ => String::new(),
                }
            );
        }
        println!("caja {:?}", d.modelo.caja);
    }
    for p in &d.presentaciones {
        println!(
            "presentación {:?} papel {:?}: {} cosas, ventanas {:?}",
            p.nombre,
            p.papel,
            p.escena.prims.len(),
            p.ventanas
                .iter()
                .map(|v| (v.centro, v.ancho, v.alto, v.vista_centro, v.vista_alto))
                .collect::<Vec<_>>()
        );
    }
    let op = ucx_cad::OpcionesPlano {
        monocromo: a.iter().any(|x| x == "--mono"),
        ..Default::default()
    };
    let t = Instant::now();
    let h = ucx_cad::a_hojas(&d, &op);
    let pdf = ucx_pdf::hojas_a_pdf(&h, ucx_fuentes::Libreria::global()).unwrap();
    println!(
        "PDF en {:?}: {} hojas, {} KB",
        t.elapsed(),
        h.paginas.len(),
        pdf.len() / 1024
    );
    std::fs::write(salida.join(format!("{base}.pdf")), pdf).unwrap();
    let t = Instant::now();
    let html = ucx_cad::a_html(&d);
    println!("HTML en {:?}: {} KB", t.elapsed(), html.len() / 1024);
    std::fs::write(salida.join(format!("{base}.html")), html).unwrap();
    if a.iter().any(|x| x == "--dxf") {
        let dxf = ucx_cad::a_dxf(&d).unwrap();
        std::fs::write(salida.join(format!("{base}-salida.dxf")), dxf).unwrap();
    }
}
