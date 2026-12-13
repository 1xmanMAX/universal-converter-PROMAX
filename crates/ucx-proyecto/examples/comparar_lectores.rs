//! Compara los lectores propios de este crate (MSPDI, XER, MPX) con `lector-project` en los archivos
//! dados: cuántas tareas, y en qué difieren (fechas, duración, avance, resumen, crítica, predecesoras).
//!
//! ```sh
//! cargo run --release -p ucx-proyecto --example comparar_lectores -- archivo.xml carpeta/ ...
//! ```

use std::path::{Path, PathBuf};

use ucx_proyecto::{Proyecto, Tipo, lector, mpx, mspdi, tipo, xer};

fn archivos(p: &Path, v: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut l: Vec<_> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.path()).collect();
        l.sort();
        for e in l {
            archivos(&e, v);
        }
    } else {
        v.push(p.to_path_buf());
    }
}

fn propio(b: &[u8], n: &str) -> Option<Result<Proyecto, String>> {
    Some(match tipo(b, Some(n)) {
        Tipo::Mspdi => mspdi::leer(b, Some(n)),
        Tipo::Xer => xer::leer(b, Some(n)),
        Tipo::Mpx => mpx::leer(b, Some(n)),
        _ => return None,
    })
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
        let mut nuevo = lector::leer(&b, Some(&n));
        if let Ok(p) = nuevo.as_mut() {
            p.completar();
        }
        // Con PAR=<otro archivo>: «propio» es lo que da el lector propio de ese otro archivo (p. ej. el
        // MSPDI del mismo proyecto que un .mpp).
        let par = std::env::var("PAR").ok().map(|p| {
            let pb = std::fs::read(&p).unwrap();
            let pn = Path::new(&p).file_name().unwrap().to_string_lossy().to_string();
            propio(&pb, &pn).unwrap()
        });
        let viejo = par.or_else(|| propio(&b, &n)).map(|r| {
            r.map(|mut p| {
                p.completar();
                p
            })
        });
        let cuenta = |r: &Result<Proyecto, String>| match r {
            Ok(p) => format!("{} tareas ({} crít., {} res.)", p.tareas.len(), p.criticas(), p.tareas.iter().filter(|t| t.resumen).count()),
            Err(e) => format!("ERROR {}", e.chars().take(70).collect::<String>()),
        };
        let v_txt = viejo.as_ref().map(cuenta).unwrap_or_else(|| "-".into());
        let mut dif = String::new();
        if let (Some(Ok(a)), Ok(b)) = (&viejo, &nuevo) {
            let mut d = [0usize; 7];
            for x in &a.tareas {
                let Some(y) = b.tareas.iter().find(|y| y.nombre == x.nombre && y.nivel == x.nivel) else {
                    d[0] += 1;
                    continue;
                };
                let dia = |f: Option<ucx_proyecto::Fecha>| f.map(|f| f.ymd());
                if dia(x.inicio) != dia(y.inicio) || dia(x.fin) != dia(y.fin) {
                    d[1] += 1;
                    if detalle {
                        eprintln!("  fechas {}: {:?}-{:?} / {:?}-{:?}", x.nombre, x.inicio.map(|f| f.dma_hora()), x.fin.map(|f| f.dma_hora()), y.inicio.map(|f| f.dma_hora()), y.fin.map(|f| f.dma_hora()));
                    }
                }
                if (x.duracion_dias.unwrap_or(0.0) - y.duracion_dias.unwrap_or(0.0)).abs() > 0.01 {
                    d[2] += 1;
                    if detalle {
                        eprintln!("  duración {}: {:?} / {:?}", x.nombre, x.duracion_dias, y.duracion_dias);
                    }
                }
                if (x.avance - y.avance).abs() > 0.01 {
                    d[3] += 1;
                }
                if x.resumen != y.resumen || x.hito != y.hito {
                    d[4] += 1;
                }
                if x.critica != y.critica {
                    d[5] += 1;
                    if detalle {
                        eprintln!("  crítica {}: {} / {}", x.nombre, x.critica, y.critica);
                    }
                }
                if a.texto_predecesoras(x) != b.texto_predecesoras(y) {
                    d[6] += 1;
                    if detalle {
                        eprintln!("  pred {}: {} / {}", x.nombre, a.texto_predecesoras(x), b.texto_predecesoras(y));
                    }
                }
            }
            dif = format!(
                " | difieren: sin par {} fechas {} dur {} avance {} res/hito {} crít {} pred {}",
                d[0], d[1], d[2], d[3], d[4], d[5], d[6]
            );
        }
        if std::env::var_os("ARBOL").is_some() {
            for (q, r) in [("propio", viejo.as_ref().and_then(|r| r.as_ref().ok())), ("lector-project", nuevo.as_ref().ok())] {
                let Some(r) = r else { continue };
                println!("== {q}: «{}» {} {:?}-{:?}", r.titulo, r.origen, r.inicio.map(|f| f.dma_hora()), r.fin.map(|f| f.dma_hora()));
                for t in &r.tareas {
                    println!(
                        "{}{} [{}|{}] {} → {} {:?}d {}% {}{}{} pred «{}» rec «{}» holg {:?}",
                        "  ".repeat(t.nivel as usize), t.nombre, t.id, t.wbs,
                        t.inicio.map(|f| f.dma_hora()).unwrap_or_default(), t.fin.map(|f| f.dma_hora()).unwrap_or_default(),
                        t.duracion_dias.map(|d| (d * 100.0).round() / 100.0), t.avance,
                        if t.resumen { "R" } else { "" }, if t.hito { "H" } else { "" }, if t.critica { "C" } else { "" },
                        r.texto_predecesoras(t), t.recursos, t.holgura_dias.map(|d| (d * 100.0).round() / 100.0)
                    );
                }
            }
        }
        println!("{n}: propio {v_txt} | lector-project {}{dif}", cuenta(&nuevo));
    }
}
