//! **ECW** (ortofotos y mapas ráster de ER Mapper / Hexagon), con el lector propio de PinDesk (`vendor/lector-ecw`,
//! versiones 1 y 2; la 3 da un error claro).
//!
//! Un ECW suele medir decenas de miles de píxeles por lado: no se decodifica entero, sino el nivel de su pirámide cuyo
//! lado mayor cabe en [`MAX_LADO`] (la imagen completa si es más pequeña). De ahí:
//!
//! * **PNG** y **TIFF**: esa vista.
//! * **PDF**: una página con la imagen, a una **escala de mapa** normalizada (1:500, 1:1000, 1:2500…) si el archivo
//!   está georreferenciado en metros o pies y cabe en un A0; si no, a 150 ppp como cualquier imagen.
//! * **HTML**: un visor (la imagen con zoom y arrastre) y lo que dice la cabecera: tamaño, bandas, georreferencia, EPSG.

use std::io::Cursor;
use std::sync::Arc;

use lector_ecw::{Ecw, Georreferencia, Info, Opciones as OpcionesEcw, Unidades};
use ucx_modelo::{Elemento, Hojas, Meta, Origen, Pagina, Rect, Recursos};

use crate::Error;

/// El lado mayor de lo que se decodifica para convertir.
pub const MAX_LADO: u32 = 4096;

/// Lo que se saca de un ECW para convertirlo: la vista reducida en RGBA y la cabecera.
pub struct Vista {
    pub ancho: u32,
    pub alto: u32,
    pub rgba: Vec<u8>,
    pub info: Info,
    /// La georreferencia a la escala de la vista (celda más grande si se redujo).
    pub geo: Georreferencia,
}

/// Si los bytes empiezan como un ECW (versión 1, 2 o 3; formato de bloques 1; color 0…3).
pub fn es_ecw(b: &[u8]) -> bool {
    b.len() >= 22 && b[0] == 0x65 && (1..=3).contains(&b[1]) && b[2] == 1 && b[3] <= 3
}

fn error(e: lector_ecw::Error) -> Error {
    Error::Lectura(e.to_string())
}

/// Decodifica la vista de un ECW (el nivel de la pirámide que cabe en `max_lado`).
pub fn vista(bytes: &[u8], max_lado: u32) -> Result<Vista, Error> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Vista, Error> {
        let mut e = Ecw::desde(Cursor::new(bytes)).map_err(error)?;
        let r = e.resolucion_hasta(max_lado.max(1));
        let info = e.info().clone();
        let (ancho, alto) = info.tam_resolucion(r);
        let rgba = e.leer_rgba(r, 0, 0, ancho, alto, &OpcionesEcw::default()).map_err(error)?;
        Ok(Vista { ancho, alto, rgba, geo: info.georreferencia_de(r), info })
    }));
    r.unwrap_or_else(|_| Err(Error::Lectura("ECW dañado (el lector se detuvo)".into())))
}

fn imagen(v: &Vista) -> Result<image::RgbaImage, Error> {
    image::RgbaImage::from_raw(v.ancho, v.alto, v.rgba.clone()).ok_or_else(|| Error::Lectura("ECW: tamaño de la vista incoherente".into()))
}

/// La vista como PNG (o TIFF), sin canal alfa (un ECW no tiene transparencia).
pub fn a_imagen(bytes: &[u8], formato: image::ImageFormat) -> Result<Vec<u8>, Error> {
    let v = vista(bytes, MAX_LADO)?;
    codificar(&v, formato)
}

fn codificar(v: &Vista, formato: image::ImageFormat) -> Result<Vec<u8>, Error> {
    let img = image::DynamicImage::ImageRgba8(imagen(v)?).to_rgb8();
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), formato).map_err(|e| Error::Escritura(e.to_string()))?;
    Ok(out)
}

/// Las escalas de mapa normalizadas que se prueban (de la más grande a la más pequeña).
const ESCALAS: [u32; 15] = [100, 200, 250, 500, 1000, 2000, 2500, 5000, 10_000, 20_000, 25_000, 50_000, 100_000, 250_000, 500_000];
/// El lado mayor de la hoja que se acepta con escala de mapa: un A0 (1189 mm).
const MAX_HOJA_M: f64 = 1.189;

/// La resolución mínima de la imagen en la hoja con escala de mapa (por debajo, mejor sin escala a 150 ppp).
const MIN_PPP: f32 = 50.0;

/// El tamaño de la página (puntos) y la escala `1:N` si la georreferencia lo permite.
pub fn tamano_de_pagina(v: &Vista) -> (f32, f32, Option<u32>) {
    let metros = match v.geo.unidades {
        Unidades::Metros => Some(1.0),
        Unidades::PiesUs => Some(1200.0 / 3937.0),
        _ => None,
    };
    if let Some(m) = metros.filter(|_| v.geo.es_util()) {
        let (tw, th) = (v.ancho as f64 * v.geo.celda_x.abs() * m, v.alto as f64 * v.geo.celda_y.abs() * m);
        // La escala más grande con la que la hoja cabe en un A0 y la imagen no queda por debajo de [`MIN_PPP`].
        for &n in &ESCALAS {
            let a_pt = |metros: f64| (metros / n as f64 / 0.0254 * 72.0) as f32;
            let (w, h) = (a_pt(tw), a_pt(th));
            if tw.max(th) / n as f64 <= MAX_HOJA_M && v.ancho as f32 / (w / 72.0) >= MIN_PPP && w.min(h) >= 56.0 {
                return (w, h, Some(n));
            }
        }
    }
    let ppp = 150.0;
    (v.ancho as f32 * 72.0 / ppp, v.alto as f32 * 72.0 / ppp, None)
}

/// Una hoja con la imagen del ECW, para PDF (y lo demás que va por hojas).
pub fn a_hojas(bytes: &[u8], nombre: Option<&str>) -> Result<Hojas, Error> {
    let v = vista(bytes, MAX_LADO)?;
    let png = codificar(&v, image::ImageFormat::Png)?;
    let (ancho, alto, escala) = tamano_de_pagina(&v);
    let recursos = Recursos::nuevo();
    let id: Arc<str> = Arc::from("ecw1");
    recursos.poner(id.clone(), Arc::from(png));
    let p = Pagina {
        ancho,
        alto,
        fondo: None,
        elementos: vec![Elemento::Imagen { id, rect: Rect::nuevo(0.0, 0.0, ancho, alto), recorte: None, opacidad: 1.0 }],
        numero: 1,
    };
    let titulo = nombre.and_then(|n| std::path::Path::new(n).file_stem()).map(|s| s.to_string_lossy().into_owned());
    let meta = Meta { titulo, asunto: Some(resumen(&v.info, escala)), creador: Some("Universal Converter PROMAX (lector ECW de PinDesk)".into()), ..Default::default() };
    Ok(Hojas { paginas: vec![Arc::new(p)], recursos, meta, origen: Origen::Otro })
}

/// Una línea con lo esencial: tamaño, georreferencia y escala.
fn resumen(info: &Info, escala: Option<u32>) -> String {
    let g = &info.georreferencia;
    let mut s = format!("ECW v{} de {} × {} px", info.version, info.ancho, info.alto);
    if g.es_util() {
        s += &format!(", {} / {}", g.datum, g.proyeccion);
        if let Some(e) = g.epsg() {
            s += &format!(" (EPSG:{e})");
        }
        s += &format!(", celda {} × {} {}", g.celda_x, g.celda_y.abs(), g.unidades.nombre());
    }
    if let Some(n) = escala {
        s += &format!(", escala 1:{n}");
    }
    s
}

/// Un visor HTML de una sola página: la imagen (en PNG incrustado) con zoom y arrastre, y la ficha de la cabecera.
pub fn a_html(bytes: &[u8], titulo: &str) -> Result<String, Error> {
    use base64::Engine;
    let v = vista(bytes, MAX_LADO)?;
    let png = codificar(&v, image::ImageFormat::Png)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    let info = &v.info;
    let g = &info.georreferencia;
    let esc = ucx_html::escapar;
    let color = match info.color {
        lector_ecw::FormatoColor::Gris => "gris",
        lector_ecw::FormatoColor::Yuv => "RGB (YUV)",
        lector_ecw::FormatoColor::Multibanda => "multibanda",
        lector_ecw::FormatoColor::Ninguno => "sin interpretar",
    };
    let mut filas = vec![
        ("Tamaño", format!("{} × {} px", info.ancho, info.alto)),
        ("Versión", format!("ECW {}", info.version)),
        ("Bandas", format!("{} ({color})", info.bandas)),
        ("Niveles", format!("{} (vista de {} × {} px)", info.niveles.len() + 1, v.ancho, v.alto)),
    ];
    if g.es_util() {
        filas.push(("Datum / proyección", format!("{} / {}", g.datum, g.proyeccion)));
        if let Some(e) = g.epsg() {
            filas.push(("EPSG", e.to_string()));
        }
        filas.push(("Celda", format!("{} × {} {}", g.celda_x, g.celda_y.abs(), g.unidades.nombre())));
        filas.push(("Origen (sup. izq.)", format!("{}, {}", g.origen_x, g.origen_y)));
        let (x1, y1) = (g.origen_x + info.ancho as f64 * g.celda_x, g.origen_y + info.alto as f64 * g.celda_y);
        filas.push(("Extensión", format!("{} … {} × {} … {}", g.origen_x, x1, y1.min(g.origen_y), y1.max(g.origen_y))));
    } else {
        filas.push(("Georreferencia", "sin georreferencia".into()));
    }
    let tabla: String = filas.iter().map(|(k, v)| format!("<tr><th>{}</th><td>{}</td></tr>", esc(k), esc(v))).collect();
    Ok(format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{t}</title>
<style>
:root{{color-scheme:light dark}}*{{box-sizing:border-box}}body{{margin:0;font:14px system-ui,sans-serif;background:#1e1e1e;color:#eee;display:flex;flex-direction:column;height:100vh}}
header{{padding:8px 12px;display:flex;gap:12px;align-items:center;flex-wrap:wrap;background:#2b2b2b}}h1{{font-size:15px;margin:0;font-weight:600}}
button{{font:inherit;padding:2px 10px}}#vista{{flex:1;overflow:hidden;position:relative;cursor:grab;background:#111}}#vista:active{{cursor:grabbing}}
#img{{position:absolute;left:0;top:0;transform-origin:0 0;image-rendering:auto;user-select:none}}
details{{background:#2b2b2b;padding:6px 12px}}table{{border-collapse:collapse}}th{{text-align:left;padding:2px 12px 2px 0;font-weight:500;color:#aaa}}td{{padding:2px 0}}
</style></head><body>
<header><h1>{t}</h1><button id="mas" title="Acercar">+</button><button id="menos" title="Alejar">−</button><button id="ajustar">Ajustar</button><button id="real">1:1</button><span id="zoom"></span></header>
<div id="vista"><img id="img" alt="{t}" src="data:image/png;base64,{b64}" width="{w}" height="{h}" draggable="false"></div>
<details open><summary>Datos del ECW</summary><table>{tabla}</table></details>
<script>
(()=>{{const v=document.getElementById('vista'),i=document.getElementById('img'),z=document.getElementById('zoom');let s=1,x=0,y=0;
const pon=()=>{{i.style.transform=`translate(${{x}}px,${{y}}px) scale(${{s}})`;z.textContent=Math.round(s*100)+' %'}};
const ajustar=()=>{{s=Math.min(v.clientWidth/{w},v.clientHeight/{h});x=(v.clientWidth-{w}*s)/2;y=(v.clientHeight-{h}*s)/2;pon()}};
const zoom=(f,cx,cy)=>{{const n=Math.min(Math.max(s*f,0.02),32);x=cx-(cx-x)*n/s;y=cy-(cy-y)*n/s;s=n;pon()}};
v.addEventListener('wheel',e=>{{e.preventDefault();const r=v.getBoundingClientRect();zoom(e.deltaY<0?1.2:1/1.2,e.clientX-r.left,e.clientY-r.top)}},{{passive:false}});
let a=null;v.addEventListener('pointerdown',e=>{{a=[e.clientX-x,e.clientY-y];v.setPointerCapture(e.pointerId)}});
v.addEventListener('pointermove',e=>{{if(a){{x=e.clientX-a[0];y=e.clientY-a[1];pon()}}}});v.addEventListener('pointerup',()=>a=null);
document.getElementById('mas').onclick=()=>zoom(1.5,v.clientWidth/2,v.clientHeight/2);document.getElementById('menos').onclick=()=>zoom(1/1.5,v.clientWidth/2,v.clientHeight/2);
document.getElementById('ajustar').onclick=ajustar;document.getElementById('real').onclick=()=>{{zoom(1/s,v.clientWidth/2,v.clientHeight/2)}};
addEventListener('resize',ajustar);if(i.complete)ajustar();else i.onload=ajustar}})();
</script></body></html>"#,
        t = esc(titulo),
        w = v.ancho,
        h = v.alto,
    ))
}
