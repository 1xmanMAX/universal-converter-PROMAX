//! **Fallos conocidos** (docs/calidad.md): una prueba por fallo, marcada `#[ignore]` mientras no
//! se arregle. Quien lo arregle quita el `#[ignore]` y la prueba queda como regresión.
//!
//! ```text
//! CARGO_TARGET_DIR=target/agente-qa cargo test --release -p ucx --test conocidos -- --ignored
//! ```
//!
//! Los cuelgues y los abortos (B1, B3) no se prueban aquí en el mismo proceso: un cuelgue en un
//! hilo no se puede parar y un aborto por memoria tumba el proceso entero. Se prueban con la CLI.

mod comun;

use std::time::Duration;

use comun::*;
use ucx::{Formato, Opciones};

fn fijo(n: &str) -> Vec<u8> {
    std::fs::read(raiz().join("pruebas/corpus/fijos").join(n)).unwrap_or_else(|e| panic!("{n}: {e} (pruebas/corpus/hacer_fijos.sh)"))
}

fn palabras(b: &[u8]) -> usize {
    String::from_utf8_lossy(b).split_whitespace().count()
}

/// B1: una hoja con una celda en XFD1 y otra en A1048576 tiene que convertirse en segundos, no
/// paginar la hoja entera (34 millones de páginas). Con la CLI, para poder matarla.
#[test]
fn b1_hoja_con_celdas_en_las_esquinas() {
    let bin = cli();
    assert!(bin.exists(), "falta la CLI en {}", bin.display());
    let tmp = std::env::temp_dir().join(format!("ucx-b1-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for d in ["pdf", "csv", "html", "txt"] {
        let r = cli_con_limite(&bin, &raiz().join("pruebas/corpus/fijos/hoja_esquinas.xlsx"), &tmp.join(format!("s.{d}")), None, Duration::from_secs(20));
        // El CSV de una hoja de 1 048 576 × 16 384 celdas sería de gigas: un error claro vale.
        let bien = r.estado == "BIEN" || (d == "csv" && r.estado == "FALLO");
        assert!(bien, "xlsx → {d}: {} {} ({} ms, {:?} kB)", r.estado, r.mensaje, r.ms, r.vmhwm);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// B2: un PDF con una página muy ancha no puede entrar en pánico al pasar a PNG.
#[test]
fn b2_pagina_muy_ancha_a_png() {
    let (e, _, _) = convertir_con_limite(fijo("mediabox_ancho.pdf"), "mediabox_ancho.pdf".into(), Formato::Png, Opciones::default(), Duration::from_secs(30));
    assert!(!e.es_grave(), "{e:?}");
}

/// B3: w:gridSpan enorme no puede reservar 400 GB. Con la CLI (el aborto tumba el proceso).
#[test]
fn b3_gridspan_enorme() {
    let bin = cli();
    assert!(bin.exists(), "falta la CLI en {}", bin.display());
    let salida = std::env::temp_dir().join(format!("ucx-b3-{}.pdf", std::process::id()));
    let r = cli_con_limite(&bin, &raiz().join("pruebas/corpus/fijos/gridspan_enorme.docx"), &salida, None, Duration::from_secs(20));
    let _ = std::fs::remove_file(&salida);
    assert!(r.estado == "BIEN" || r.estado == "FALLO", "{}: {}", r.estado, r.mensaje);
}

/// B4: la contraseña tiene que servir también para PDF → PNG.
#[test]
fn b4_png_de_pdf_cifrado_con_contrasena() {
    let mut op = Opciones::default();
    op.contrasena = Some("qa".into());
    let r = ucx::convertir(&fijo("cifrado_aes256_usuario_qa.pdf"), Some("c.pdf"), Formato::Png, &op);
    assert!(r.is_ok(), "{:?}", r.err());
}

/// B5: el texto de una página con /Rotate (90, 180, 270) no se puede perder al pasar a texto,
/// Markdown o Word: `rotado_mixto.pdf` tiene la misma prosa en 4 páginas giradas 0/90/180/270.
#[test]
fn b5_texto_de_paginas_giradas() {
    let pdf = fijo("rotado_mixto.pdf");
    let txt = ucx::convertir(&pdf, Some("r.pdf"), Formato::Texto, &Opciones::default()).unwrap();
    // La página sin girar sola ya da ~25 % de las palabras; las cuatro tienen que salir.
    let mut op = Opciones::default();
    op.paginas = vec![1];
    let una = ucx::convertir(&pdf, Some("r.pdf"), Formato::Texto, &op).unwrap();
    assert!(palabras(&txt) >= 3 * palabras(&una), "texto: {} palabras; solo la página 1: {}", palabras(&txt), palabras(&una));
}

/// B6: `destinos_de` no puede anunciar un destino sin camino en `convertir`.
#[test]
fn b6_destinos_anunciados_tienen_camino() {
    let bc3 = fijo("presupuesto.bc3");
    for d in ucx::destinos_de(Formato::Bc3) {
        let r = ucx::convertir(&bc3, Some("p.bc3"), d, &Opciones::default());
        assert!(!matches!(r, Err(ucx::Error::SinCamino(..))), "bc3 → {}: sin camino", d.extension());
    }
}

/// B7: una página de ancho negativo no puede hacer entrar en pánico al análisis de maquetación.
#[test]
fn b7_pagina_de_ancho_negativo() {
    for d in [Formato::Texto, Formato::Markdown, Formato::Xlsx] {
        let (e, _, _) = convertir_con_limite(fijo("pgsz_negativo.docx"), "pgsz_negativo.docx".into(), d, Opciones::default(), Duration::from_secs(30));
        assert!(!e.es_grave(), "docx → {}: {e:?}", d.extension());
    }
}
