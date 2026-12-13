//! `ucx`: el conversor universal en la línea de órdenes.
//!
//! ```text
//! ucx informe.pdf informe.docx            # de un archivo a otro (el formato por la extensión)
//! ucx *.pdf -a docx -o salida/            # muchos a la vez, en paralelo
//! ucx plano.pdf -a html --paginas 1-3
//! ucx formatos                            # qué se puede convertir a qué
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use ucx::{Formato, ModoDocx, Opciones};

const AYUDA: &str = "Universal Converter PROMAX — convierte documentos con la máxima fidelidad.

USO:
  ucx ENTRADA SALIDA                 Convierte un archivo (el formato sale de la extensión de SALIDA)
  ucx ENTRADAS... -a FORMATO [-o DIR] Convierte varios archivos en paralelo
  ucx formatos                       Lista los formatos y sus destinos
  ucx detectar ARCHIVO               Dice qué formato tiene un archivo

OPCIONES:
  -a, --a FORMATO        Formato de destino (docx, xlsx, pptx, pdf, html, md, txt, png, csv, xml...)
  -o, --salida DIR       Carpeta de salida (por defecto, junto a cada entrada)
  -p, --paginas LISTA    Páginas a convertir: 1,3,5-8
      --exacto           Word idéntico: cada párrafo en su sitio (marcos) en vez de en flujo
      --reflujo          HTML que refluye (semántico) en vez de hojas exactas
      --ppp N            Resolución de las imágenes PNG (por defecto 150)
      --contrasena C     Contraseña de un PDF cifrado
  -h, --ayuda            Esta ayuda
  -V, --version          Versión";

fn paginas(s: &str) -> Result<Vec<usize>, String> {
    let mut v = Vec::new();
    for parte in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some((a, b)) = parte.split_once('-') {
            let (a, b): (usize, usize) = (a.trim().parse().map_err(|_| format!("página no válida: {parte}"))?, b.trim().parse().map_err(|_| format!("página no válida: {parte}"))?);
            v.extend(a.min(b)..=a.max(b));
        } else {
            v.push(parte.parse().map_err(|_| format!("página no válida: {parte}"))?);
        }
    }
    Ok(v)
}

fn salir(msg: &str) -> ! {
    eprintln!("ucx: {msg}");
    std::process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--ayuda" || a == "--help") {
        println!("{AYUDA}");
        return;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("ucx {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args[0] == "formatos" {
        use Formato::*;
        for f in [Pdf, Docx, Pptx, Xlsx, Xls, Mpp, Mpx, Mspdi, Xer, Bc3, Markdown, Html, Epub, Csv, Texto, Json, Pixpin, Excalidraw, Dwg, Dxf, Ecw, Doc, Ppt, Odt, Ods, Odp, Rtf] {
            let d: Vec<&str> = ucx::destinos_de(f).iter().map(|x| x.extension()).collect();
            if !d.is_empty() {
                println!("{:>10} → {}", f.extension(), d.join(", "));
            }
        }
        return;
    }
    if args[0] == "detectar" {
        for a in &args[1..] {
            let b = std::fs::read(a).unwrap_or_else(|e| salir(&format!("{a}: {e}")));
            match Formato::detectar(&b, Some(a)) {
                Some(f) => println!("{a}: {} ({})", f.extension(), f.mime()),
                None => println!("{a}: desconocido"),
            }
        }
        return;
    }

    let mut op = Opciones::default();
    let mut entradas: Vec<String> = Vec::new();
    let mut destino: Option<Formato> = None;
    let mut carpeta: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut valor = || -> String {
            i += 1;
            args.get(i).cloned().unwrap_or_else(|| salir(&format!("falta el valor de {a}")))
        };
        match a.as_str() {
            "-a" | "--a" | "--to" => {
                let v = valor();
                destino = Some(Formato::de_extension(&v).unwrap_or_else(|| salir(&format!("formato desconocido: {v}"))));
            }
            "-o" | "--salida" => carpeta = Some(PathBuf::from(valor())),
            "-p" | "--paginas" => op.paginas = paginas(&valor()).unwrap_or_else(|e| salir(&e)),
            "--exacto" => op.modo_docx = ModoDocx::Exacto,
            "--reflujo" => op.html_exacto = false,
            "--ppp" => op.ppp = valor().parse().unwrap_or_else(|_| salir("--ppp necesita un número")),
            "--contrasena" => op.contrasena = Some(valor()),
            otro if otro.starts_with('-') && otro.len() > 1 => salir(&format!("opción desconocida: {otro}")),
            _ => entradas.push(a.clone()),
        }
        i += 1;
    }

    // `ucx entrada salida.ext`: dos argumentos, el segundo con una extensión conocida y sin -a.
    let mut trabajos: Vec<(PathBuf, PathBuf, Formato)> = Vec::new();
    if destino.is_none() && entradas.len() == 2 {
        let s = PathBuf::from(&entradas[1]);
        let f = s.extension().and_then(|e| e.to_str()).and_then(Formato::de_extension).unwrap_or_else(|| salir("no sé a qué formato convertir: usa una extensión conocida o -a FORMATO"));
        trabajos.push((PathBuf::from(&entradas[0]), s, f));
    } else {
        let d = destino.unwrap_or_else(|| salir("falta el formato de destino (-a FORMATO)"));
        for e in &entradas {
            let p = PathBuf::from(e);
            let nombre = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "salida".into());
            let dir = carpeta.clone().unwrap_or_else(|| p.parent().map(Path::to_path_buf).unwrap_or_default());
            let mut s = dir.join(format!("{nombre}.{}", d.extension()));
            if s == p {
                s = dir.join(format!("{nombre}.convertido.{}", d.extension()));
            }
            trabajos.push((p, s, d));
        }
    }
    if let Some(c) = &carpeta {
        let _ = std::fs::create_dir_all(c);
    }
    let t0 = Instant::now();
    let fallos: usize = trabajos
        .par_iter()
        .map(|(e, s, f)| {
            let t = Instant::now();
            let r = std::fs::read(e).map_err(|x| x.to_string()).and_then(|b| {
                ucx::convertir(&b, e.to_str(), *f, &op).map_err(|x| x.to_string()).and_then(|out| {
                    // Varias páginas a imagen llegan en un ZIP: que se llame .zip.
                    let s = if out.starts_with(b"PK\x03\x04") && *f == Formato::Png { s.with_extension("zip") } else { s.clone() };
                    std::fs::write(&s, out).map_err(|x| x.to_string())
                })
            });
            match r {
                Ok(()) => {
                    eprintln!("✔ {} → {} ({} ms)", e.display(), s.display(), t.elapsed().as_millis());
                    0
                }
                Err(x) => {
                    eprintln!("✘ {}: {x}", e.display());
                    1
                }
            }
        })
        .sum();
    if trabajos.len() > 1 {
        eprintln!("{} de {} convertidos en {} ms", trabajos.len() - fallos, trabajos.len(), t0.elapsed().as_millis());
    }
    if fallos > 0 {
        std::process::exit(1);
    }
}
