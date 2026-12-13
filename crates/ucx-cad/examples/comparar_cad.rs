//! Compara `acadrust` (lo que usa la escena) con `lector-cad` en los planos dados: si los abre, qué
//! versión, cuántas entidades del modelo de cada tipo, presentaciones, lo que no se dibuja y el tiempo.
//!
//! ```sh
//! cargo run --release -p ucx-cad --example comparar_cad -- plano.dwg carpeta/ ...
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn archivos(p: &Path, v: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut l: Vec<_> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.path()).collect();
        l.sort();
        for e in l {
            archivos(&e, v);
        }
    } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dwg") || e.eq_ignore_ascii_case("dxf")) {
        v.push(p.to_path_buf());
    }
}

fn main() {
    let mut v = Vec::new();
    for a in std::env::args().skip(1) {
        archivos(Path::new(&a), &mut v);
    }
    let detalle = std::env::var_os("DETALLE").is_some();
    for f in v {
        let b = std::fs::read(&f).unwrap();
        let n = f.file_name().unwrap().to_string_lossy().to_string();
        let ver: String = String::from_utf8_lossy(&b[..b.len().min(6)]).chars().map(|c| if c.is_ascii_graphic() { c } else { '.' }).collect();
        // acadrust, por la escena de ucx-cad.
        let t0 = Instant::now();
        let ar = std::panic::catch_unwind(|| ucx_cad::leer(&b, Some(&n))).unwrap_or_else(|_| Err("pánico".into()));
        let t_ar = t0.elapsed().as_millis();
        let mut tipos_ar: BTreeMap<String, usize> = BTreeMap::new();
        let ar_txt = match &ar {
            Ok(d) => {
                for e in d.doc.iter().flat_map(|doc| doc.model_space_entities()) {
                    let nombre = e.as_entity().entity_type().to_string();
                    *tipos_ar.entry(nombre).or_default() += 1;
                }
                format!(
                    "{:?}: {} ent, {} prims, {} pres., sin dibujar {:?}",
                    d.lector,
                    tipos_ar.values().sum::<usize>(),
                    d.modelo.prims.len(),
                    d.presentaciones.len(),
                    d.sin_dibujar
                )
            }
            Err(e) => format!("ERROR {}", e.chars().take(60).collect::<String>()),
        };
        // lector-cad.
        let t0 = Instant::now();
        let lc = lector_cad::leer(&b, &lector_cad::Opciones::default());
        let t_lc = t0.elapsed().as_millis();
        let lc_txt = match &lc {
            Ok(d) => {
                let tes = lector_cad::teselar::teselar(d, &Default::default());
                let acis = d.modelo().iter().filter(|e| matches!(e.tres_d.as_deref(), Some(lector_cad::Geom3d::Acis(_)))).count();
                let mut sd: BTreeMap<&str, usize> = BTreeMap::new();
                for s in &tes.sin_dibujar {
                    *sd.entry(s.as_str()).or_default() += 1;
                }
                format!(
                    "{} {} ent ({} ACIS), {} trazos, {} textos, {} pres., avisos {}, sin dibujar {:?}",
                    d.version.codigo(),
                    d.modelo().len(),
                    acis,
                    tes.trazos.len(),
                    tes.textos.len(),
                    d.presentaciones.iter().filter(|p| !p.bloque.eq_ignore_ascii_case("*Model_Space")).count(),
                    d.avisos.len(),
                    sd
                )
            }
            Err(e) => format!("ERROR {e}"),
        };
        println!("{n} [{ver}] | acadrust {t_ar} ms: {ar_txt} | lector-cad {t_lc} ms: {lc_txt}");
        if detalle {
            if let Ok(d) = &lc {
                println!("   lector-cad tipos: {:?}", d.cuenta_por_tipo());
            }
            println!("   acadrust tipos:   {tipos_ar:?}");
        }
    }
}
