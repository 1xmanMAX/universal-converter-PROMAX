//! **El plano como página web de un solo archivo** (la idea de `PaginaDelPlano` de PixPin): se
//! abre sin internet y se maneja como un visor de CAD: rueda o pellizco para acercar, arrastrar
//! para mover, doble clic para verlo todo, capas que se encienden y se apagan, fondo claro u
//! oscuro (el color 7 cambia con él), grosores de línea y una regla para medir.
//!
//! **Ligera aunque el plano sea grande**: la geometría no va como SVG sino como números de 4
//! bytes (órdenes de camino: mover, recta, Bézier, cerrar) comprimidos con gzip y en base64; el
//! navegador los descomprime (`DecompressionStream`) y los pinta en un `<canvas>`. Cada capa va
//! en lotes por color y grosor, y cada lote en trozos con su caja y el tamaño de su cosa más
//! grande: solo se pinta lo que cae en la ventana y mide al menos medio píxel, y cada trozo se
//! vuelve un `Path2D` la primera vez que se ve.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

use base64::Engine as _;

use crate::Dibujo;
use crate::escena::{ColorCad, Forma, Primitiva};
use crate::geom::Orden;

/// Lo que va en un trozo como mucho (en números).
const TROZO: usize = 16_384;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Clase {
    Trazo,
    Relleno,
    Letras,
}

/// **El plano como página web**.
pub fn a_html(d: &Dibujo) -> String {
    let escena = &d.modelo;
    let caja = escena
        .caja_util(|_| true)
        .or(escena.caja)
        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let (ox, oy) = (caja[0], caja[1]);
    let mut numeros: Vec<f32> = Vec::new();
    let mut colores: Vec<ColorCad> = Vec::new();
    let mut indice_color: HashMap<ColorCad, usize> = HashMap::new();
    let mut color = |c: ColorCad| {
        *indice_color.entry(c).or_insert_with(|| {
            colores.push(c);
            colores.len() - 1
        })
    };
    // Los lotes: (capa, clase, color, grosor en centésimas, ancho del plano) → primitivas.
    let mut lotes: Vec<((u32, Clase, usize, i32, u64), Vec<&Primitiva>)> = Vec::new();
    let mut donde: HashMap<(u32, Clase, usize, i32, u64), usize> = HashMap::new();
    let mut textos = String::new();
    let mut n_textos = 0usize;
    for p in &escena.prims {
        let clase = match &p.forma {
            Forma::Trazo(_) | Forma::Punto(_) => Clase::Trazo,
            Forma::Relleno(_) => Clase::Relleno,
            Forma::Letras(_) => Clase::Letras,
            Forma::Texto(t) => {
                let m = &t.m;
                let _ = write!(
                    textos,
                    "{}[{},{},{},{},{},{},{},{},{},{},{},{},{}]",
                    if n_textos > 0 { "," } else { "" },
                    p.capa,
                    color(p.color),
                    num(m[0]),
                    num(m[1]),
                    num(m[2]),
                    num(m[3]),
                    num(m[4] - ox),
                    num(m[5] - oy),
                    json(&t.texto),
                    json(&t.familia),
                    t.negrita as u8 + 2 * t.cursiva as u8,
                    num(t.ancho),
                    caja_json(&p.caja, ox, oy)
                );
                n_textos += 1;
                continue;
            }
        };
        let grosor = if p.grosor > 0.0 {
            (p.grosor * 100.0).round() as i32
        } else {
            -1
        };
        let clave = (
            p.capa,
            clase,
            color(p.color),
            grosor,
            if clase == Clase::Trazo {
                p.ancho.to_bits()
            } else {
                0
            },
        );
        let i = *donde.entry(clave).or_insert_with(|| {
            lotes.push((clave, Vec::new()));
            lotes.len() - 1
        });
        lotes[i].1.push(p);
    }
    // Primero los rellenos, después los trazos y las letras (en cada capa).
    lotes.sort_by_key(|((capa, clase, ..), _)| (*clase != Clase::Relleno, *capa));
    let mut fichas = String::new();
    for (k, ((capa, clase, col, grosor, ancho), mut prims)) in lotes.into_iter().enumerate() {
        // Por sitio, para que cada trozo sea una zona del plano.
        let lado = ((caja[2] - caja[0]).max(caja[3] - caja[1]) / 64.0).max(1e-9);
        prims.sort_by_key(|p| {
            let (cx, cy) = (
                ((p.caja[0] + p.caja[2]) / 2.0 - caja[0]) / lado,
                ((p.caja[1] + p.caja[3]) / 2.0 - caja[1]) / lado,
            );
            morton(cx.clamp(0.0, 65535.0) as u32, cy.clamp(0.0, 65535.0) as u32)
        });
        let mut trozos = String::new();
        let mut desde = numeros.len();
        let mut c = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut mayor = 0.0f64;
        let cerrar = |numeros: &Vec<f32>,
                      desde: &mut usize,
                      c: &mut [f64; 4],
                      mayor: &mut f64,
                      trozos: &mut String| {
            if numeros.len() > *desde {
                let _ = write!(
                    trozos,
                    "{}[{},{},{},{},{},{},{}]",
                    if trozos.is_empty() { "" } else { "," },
                    num(c[0] - ox),
                    num(c[1] - oy),
                    num(c[2] - ox),
                    num(c[3] - oy),
                    num(*mayor),
                    *desde,
                    numeros.len() - *desde
                );
            }
            *desde = numeros.len();
            *c = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            *mayor = 0.0;
        };
        for p in prims {
            match &p.forma {
                Forma::Trazo(cam) | Forma::Relleno(cam) | Forma::Letras(cam) => {
                    for o in &cam.o {
                        match *o {
                            Orden::Mover(q) => {
                                numeros.extend([0.0, (q[0] - ox) as f32, (q[1] - oy) as f32])
                            }
                            Orden::Linea(q) => {
                                numeros.extend([1.0, (q[0] - ox) as f32, (q[1] - oy) as f32])
                            }
                            Orden::Curva(a, b, q) => numeros.extend([
                                2.0,
                                (a[0] - ox) as f32,
                                (a[1] - oy) as f32,
                                (b[0] - ox) as f32,
                                (b[1] - oy) as f32,
                                (q[0] - ox) as f32,
                                (q[1] - oy) as f32,
                            ]),
                            Orden::Cerrar => numeros.push(3.0),
                        }
                    }
                }
                Forma::Punto(q) => numeros.extend([4.0, (q[0] - ox) as f32, (q[1] - oy) as f32]),
                Forma::Texto(_) => {}
            }
            c = [
                c[0].min(p.caja[0]),
                c[1].min(p.caja[1]),
                c[2].max(p.caja[2]),
                c[3].max(p.caja[3]),
            ];
            mayor = mayor.max((p.caja[2] - p.caja[0]).max(p.caja[3] - p.caja[1]));
            if numeros.len() - desde >= TROZO {
                cerrar(&numeros, &mut desde, &mut c, &mut mayor, &mut trozos);
            }
        }
        cerrar(&numeros, &mut desde, &mut c, &mut mayor, &mut trozos);
        let clase = match clase {
            Clase::Trazo => 0,
            Clase::Relleno => 1,
            Clase::Letras => 2,
        };
        let _ = write!(
            fichas,
            "{}[{},{},{},{},{},[{}]]",
            if k > 0 { "," } else { "" },
            capa,
            clase,
            col,
            grosor,
            num(f64::from_bits(ancho)),
            trozos
        );
    }
    let capas: Vec<String> = d
        .capas
        .iter()
        .map(|c| {
            let (r, g, b) = c.color.rgb(false);
            format!(
                "[{},\"#{:02x}{:02x}{:02x}\",{}]",
                json(&c.nombre),
                r,
                g,
                b,
                c.visible as u8
            )
        })
        .collect();
    let cols: Vec<String> = colores
        .iter()
        .map(|c| match c {
            ColorCad::Rgb(r, g, b) => format!("\"#{r:02x}{g:02x}{b:02x}\""),
            ColorCad::Tinta => "1".into(),
            ColorCad::Fondo => "2".into(),
        })
        .collect();
    let unidades = match d.unidades {
        1 => "in",
        2 => "ft",
        4 => "mm",
        5 => "cm",
        6 => "m",
        _ => "",
    };
    let titulo = d.nombre.clone().unwrap_or_else(|| "Plano".into());
    let meta = format!(
        "{{\"titulo\":{},\"unidades\":{},\"origen\":[{},{}],\"caja\":[0,0,{},{}],\"capas\":[{}],\"colores\":[{}],\"lotes\":[{}],\"textos\":[{}]}}",
        json(&titulo),
        json(unidades),
        num(ox),
        num(oy),
        num(caja[2] - caja[0]),
        num(caja[3] - caja[1]),
        capas.join(","),
        cols.join(","),
        fichas,
        textos
    )
    .replace("</", "<\\/");
    // Los números, comprimidos.
    let mut bytes = Vec::with_capacity(numeros.len() * 4);
    for v in &numeros {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    let _ = gz.write_all(&bytes);
    let gz = gz.finish().unwrap_or_default();
    let datos = base64::engine::general_purpose::STANDARD.encode(gz);
    PAGINA
        .replace("{{TITULO}}", &html(&titulo))
        .replace("{{META}}", &meta)
        .replace("{{DATOS}}", &datos)
}

fn morton(x: u32, y: u32) -> u64 {
    let s = |mut v: u64| {
        v &= 0xffff;
        v = (v | (v << 8)) & 0x00ff00ff;
        v = (v | (v << 4)) & 0x0f0f0f0f;
        v = (v | (v << 2)) & 0x33333333;
        (v | (v << 1)) & 0x55555555
    };
    s(x as u64) | (s(y as u64) << 1)
}

fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

fn caja_json(c: &[f64; 4], ox: f64, oy: f64) -> String {
    format!(
        "[{},{},{},{}]",
        num(c[0] - ox),
        num(c[1] - oy),
        num(c[2] - ox),
        num(c[3] - oy)
    )
}

fn json(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '<' => o.push_str("\\u003c"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const PAGINA: &str = include_str!("visor.html");
