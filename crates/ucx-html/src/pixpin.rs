//! **Un proyecto de PixPin (`.pindesk` / `.pixpin`) como una sola página**, como el documento
//! web que exporta la aplicación (`motor/ExportarHtml.kt`): un índice al lado y, en orden, cada
//! hoja del proyecto —los lienzos como SVG, las notas en Markdown ya compuestas, las tablas ya
//! calculadas, los croquis del espacio con su resumen—, el PDF del proyecto (sus páginas
//! dibujadas con el renderizador exacto y el archivo para descargar) y la conversación del chat.
//!
//! El paquete se lee como dice `docs/formato-pixpin.md`: un ZIP con `manifest.json`,
//! `proyecto.json`, `lienzos/<id>.excalidraw`, `imagenes/<id>`, `croquis/<id>.json`,
//! `notas/<hoja>.md`, `tablas/<id>.json`, `documento.pdf` y `chat/mensajes.jsonl`. Las claves que
//! no se conocen se ignoran.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::calculo::{Hoja, direccion, nombre_columna};
use crate::comun::{a_texto, base64, escapar, escapar_en, mime_imagen, pagina_web};
use crate::epub::Zip;
use crate::excalidraw::{data_url_de, escena_a_svg};
use crate::json::{self, Valor};

/// El PDF se dibuja hasta este número de páginas (las demás quedan en el archivo).
const PAGINAS_DEL_PDF: usize = 40;
/// Un adjunto mayor no se mete en la página.
const TOPE_ADJUNTO: usize = 30 * 1024 * 1024;

fn fecha(ms: f64) -> String {
    if !ms.is_finite() || ms <= 0.0 {
        return String::new();
    }
    let s = (ms / 1000.0) as i64;
    let (dias, resto) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // De días desde 1970 a año-mes-día (Howard Hinnant).
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", resto / 3600, resto / 60 % 60)
}

fn mime_de_nombre(n: &str) -> &'static str {
    match n.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" | "md" | "csv" => "text/plain",
        _ => "application/octet-stream",
    }
}

struct Seccion {
    id: String,
    titulo: String,
    tipo: &'static str,
    html: String,
}

/// Una tabla con fórmulas, ya calculada.
fn tabla_html(t: &Valor) -> String {
    let mut celdas: HashMap<(usize, usize), String> = HashMap::new();
    for (k, v) in t.get("celdas").objeto() {
        if let (Some(d), Some(s)) = (direccion(k), v.texto().map(|s| s.to_string()).or_else(|| v.num().map(crate::calculo::formatear))) {
            celdas.insert(d, s);
        }
    }
    if celdas.is_empty() {
        return "<p class=\"vacio\">Tabla vacía</p>".into();
    }
    let (nc, nf) = celdas.keys().fold((0, 0), |a, k| (a.0.max(k.0 + 1), a.1.max(k.1 + 1)));
    let (nc, nf) = (nc.min(200), nf.min(5000));
    let mut h = Hoja::nueva(&celdas);
    let mut o = String::from("<div class=\"tabla-caja\"><table class=\"calculo\"><thead><tr><th></th>");
    for c in 0..nc {
        let col = nombre_columna(c);
        match t.get("anchos").get(&col).num() {
            Some(w) => {
                let _ = write!(o, "<th style=\"min-width:{}px\">{col}</th>", w as i64);
            }
            None => {
                let _ = write!(o, "<th>{col}</th>");
            }
        }
    }
    o.push_str("</tr></thead><tbody>\n");
    for f in 0..nf {
        let _ = write!(o, "<tr><th>{}</th>", f + 1);
        for c in 0..nc {
            let clave = format!("{}{}", nombre_columna(c), f + 1);
            let e = t.get("estilos").get(&clave);
            let (texto, es_num) = h.texto((c, f));
            let mut estilo = String::new();
            let alin = match e.get("a").str_o("") {
                "c" => "center",
                "d" => "right",
                "i" => "left",
                _ if es_num => "right",
                _ => "",
            };
            if !alin.is_empty() {
                let _ = write!(estilo, "text-align:{alin};");
            }
            for (k, css) in [("n", "font-weight:700;"), ("k", "font-style:italic;")] {
                if e.get(k).bool() == Some(true) {
                    estilo.push_str(css);
                }
            }
            match (e.get("s").bool() == Some(true), e.get("t").bool() == Some(true)) {
                (true, true) => estilo.push_str("text-decoration:underline line-through;"),
                (true, false) => estilo.push_str("text-decoration:underline;"),
                (false, true) => estilo.push_str("text-decoration:line-through;"),
                _ => {}
            }
            for (k, prop) in [("f", "background"), ("c", "color")] {
                if let Some(col) = e.get(k).texto().filter(|s| s.starts_with('#') && s.len() <= 9 && s[1..].chars().all(|c| c.is_ascii_hexdigit())) {
                    let _ = write!(estilo, "{prop}:{col};");
                    if k == "f" && e.get("c").es_nulo() {
                        estilo.push_str("color:#111;");
                    }
                }
            }
            if e.get("nf").str_o("") == "porcentaje"
                && let Ok(n) = texto.parse::<f64>()
            {
                let t2 = format!("{}%", crate::calculo::formatear((n * 10000.0).round() / 100.0));
                let _ = write!(o, "<td style=\"{estilo}\">{}</td>", escapar(&t2));
                continue;
            }
            if estilo.is_empty() {
                o.push_str("<td>");
            } else {
                let _ = write!(o, "<td style=\"{estilo}\">");
            }
            escapar_en(&mut o, &texto);
            o.push_str("</td>");
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</tbody></table></div>");
    o
}

/// El resumen de un croquis del espacio (su geometría 3D no se dibuja aquí).
fn croquis_html(v: &Valor, vista: &str) -> String {
    let mut o = String::from("<div class=\"croquis\"><p>Croquis del espacio (3D).");
    if !vista.is_empty() {
        let _ = write!(o, " Vista: <b>{}</b>.", escapar(vista));
    }
    o.push_str("</p><ul>");
    for (k, x) in v.objeto() {
        if let Valor::Lista(l) = x
            && !l.is_empty()
        {
            let _ = write!(o, "<li>{}: {}</li>", escapar(k), l.len());
        }
    }
    o.push_str("</ul></div>");
    o
}

/// Un `.pindesk` / `.pixpin` como una sola página.
pub fn pixpin_a_html(bytes: &[u8]) -> Result<String, String> {
    let mut zip = Zip::abrir(bytes).map_err(|_| "El archivo no es un proyecto de PixPin (no es un ZIP)".to_string())?;
    let nombres = zip.nombres();
    let manifiesto = zip.leer("manifest.json").and_then(|b| json::leer(&b).ok()).unwrap_or(Valor::Nulo);
    let proyecto = zip.leer("proyecto.json").and_then(|b| json::leer(&b).ok());
    let formato = manifiesto.get("formato").str_o("");
    if proyecto.is_none() && !matches!(formato, "pixpin" | "pindesk") {
        return Err("El archivo no es un proyecto de PixPin (le falta proyecto.json)".into());
    }
    let proyecto = proyecto.unwrap_or(Valor::Nulo);
    let nombre = proyecto.get("nombre").texto().or(manifiesto.get("proyecto").texto()).unwrap_or("Proyecto").to_string();

    // Las imágenes del paquete, para los lienzos.
    let mut imagenes: HashMap<String, String> = HashMap::new();
    for n in nombres.iter().filter(|n| n.starts_with("imagenes/")) {
        if let Some(b) = zip.leer(n) {
            let m = mime_imagen(&b);
            if !m.is_empty() && m != "image/svg+xml" {
                imagenes.insert(n.clone(), format!("data:{m};base64,{}", base64(&b)));
            }
        }
    }
    let resolver = |id: &str, f: &Valor| -> Option<String> {
        if let Some(u) = data_url_de(f) {
            return Some(u);
        }
        let ruta = f.get("path").texto().map(|s| s.trim_start_matches("./").to_string()).unwrap_or_else(|| format!("imagenes/{id}"));
        imagenes.get(&ruta).or_else(|| imagenes.get(&format!("imagenes/{id}"))).cloned()
    };

    let mut secciones: Vec<Seccion> = Vec::new();
    let mut usados: HashSet<String> = HashSet::new();
    let mut pdf_paginas: Vec<usize> = Vec::new();
    let mut n = 0usize;
    let lienzo = |zip: &mut Zip, id: &str, n: usize| -> Option<String> {
        let b = zip.leer(&format!("lienzos/{id}.excalidraw"))?;
        let v = json::leer(&b).ok()?;
        Some(escena_a_svg(&v, &resolver, &format!("l{n}")))
    };
    for h in proyecto.get("hojas").lista() {
        n += 1;
        let id = h.get("id").str_o("").to_string();
        let titulo = h.get("nombre").texto().filter(|s| !s.trim().is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("Hoja {n}"));
        let mut html = String::new();
        let mut tipo = "nota";
        if let Some(p) = h.get("pagina").num() {
            let p = p.max(0.0) as usize;
            pdf_paginas.push(p);
            let _ = write!(html, "<p class=\"meta\">Sobre la página {} de <a href=\"#documento\">documento.pdf</a></p>", p + 1);
        }
        if let Some(d) = h.get("dibujo").texto() {
            tipo = "lienzo";
            usados.insert(format!("lienzos/{d}.excalidraw"));
            match lienzo(&mut zip, d, n) {
                Some(svg) => {
                    let _ = write!(html, "<div class=\"lienzo\">{svg}</div>");
                }
                None => html.push_str("<p class=\"vacio\">El lienzo no está en el paquete.</p>"),
            }
        }
        let nota = h.get("nota").texto().map(|s| s.to_string()).or_else(|| zip.leer(&format!("notas/{id}.md")).map(|b| a_texto(&b)));
        if !id.is_empty() {
            usados.insert(format!("notas/{id}.md"));
        }
        if let Some(md) = nota.filter(|s| !s.trim().is_empty()) {
            let (frag, _) = crate::markdown::fragmento(&md);
            let _ = write!(html, "<div class=\"nota\">{frag}</div>");
        }
        if let Some(t) = h.get("tabla").texto() {
            tipo = "tabla";
            usados.insert(format!("tablas/{t}.json"));
            match zip.leer(&format!("tablas/{t}.json")).and_then(|b| json::leer(&b).ok()) {
                Some(v) => html.push_str(&tabla_html(&v)),
                None => html.push_str("<p class=\"vacio\">La tabla no está en el paquete.</p>"),
            }
        }
        if let Some(c) = h.get("croquis").texto() {
            tipo = "croquis";
            usados.insert(format!("croquis/{c}.json"));
            let v = zip.leer(&format!("croquis/{c}.json")).and_then(|b| json::leer(&b).ok()).unwrap_or(Valor::Nulo);
            html.push_str(&croquis_html(&v, h.get("vista").str_o("")));
        }
        if html.is_empty() {
            html.push_str("<p class=\"vacio\">Hoja vacía</p>");
        }
        secciones.push(Seccion { id: format!("hoja-{n}"), titulo, tipo, html });
    }
    // Lo del paquete que no cuelga de ninguna hoja.
    let mut sueltos: Vec<&String> = nombres.iter().filter(|x| !usados.contains(*x)).collect();
    sueltos.sort();
    for ruta in sueltos {
        let (tipo, html, titulo) = if let Some(id) = ruta.strip_prefix("lienzos/").and_then(|r| r.strip_suffix(".excalidraw")) {
            n += 1;
            match lienzo(&mut zip, id, n) {
                Some(svg) => ("lienzo", format!("<div class=\"lienzo\">{svg}</div>"), format!("Lienzo {id}")),
                None => continue,
            }
        } else if let Some(id) = ruta.strip_prefix("notas/").and_then(|r| r.strip_suffix(".md")) {
            let Some(b) = zip.leer(ruta) else { continue };
            ("nota", format!("<div class=\"nota\">{}</div>", crate::markdown::fragmento(&a_texto(&b)).0), format!("Nota {id}"))
        } else if let Some(id) = ruta.strip_prefix("tablas/").and_then(|r| r.strip_suffix(".json")) {
            let Some(v) = zip.leer(ruta).and_then(|b| json::leer(&b).ok()) else { continue };
            let t = v.get("nombre").texto().filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| format!("Tabla {id}"));
            ("tabla", tabla_html(&v), t)
        } else {
            continue;
        };
        n += 1;
        secciones.push(Seccion { id: format!("hoja-{n}"), titulo, tipo, html });
    }

    // El PDF del proyecto.
    if let Some(pdf) = zip.leer("documento.pdf") {
        let mut html = String::new();
        let _ = write!(
            html,
            "<p><a class=\"boton\" download=\"documento.pdf\" href=\"data:application/pdf;base64,{}\">Descargar documento.pdf</a> <span class=\"meta\">{} KB</span></p>",
            base64(&pdf),
            pdf.len() / 1024
        );
        match ucx_pdf::pdf_a_hojas(&pdf, &Default::default()) {
            Ok(hojas) => {
                let lib = ucx_fuentes::Libreria::global();
                let mut cuales: Vec<usize> = if pdf_paginas.is_empty() { (0..hojas.paginas.len()).collect() } else { pdf_paginas.clone() };
                cuales.sort_unstable();
                cuales.dedup();
                cuales.retain(|&p| p < hojas.paginas.len());
                let total = hojas.paginas.len();
                let _ = write!(html, "<p class=\"meta\">{total} página{}</p>", if total == 1 { "" } else { "s" });
                for p in cuales.into_iter().take(PAGINAS_DEL_PDF) {
                    let svg = crate::exacto::hojas_a_svg(&hojas, p, lib);
                    let svg = svg.trim_start_matches("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
                    let _ = write!(html, "<figure class=\"pagina-pdf\" id=\"pdf-{}\">{svg}<figcaption>Página {}</figcaption></figure>", p + 1, p + 1);
                }
            }
            Err(e) => {
                let _ = write!(html, "<p class=\"vacio\">No se pudo leer el PDF: {}</p>", escapar(&e));
            }
        }
        secciones.push(Seccion { id: "documento".into(), titulo: "documento.pdf".into(), tipo: "pdf", html });
    }

    // El chat.
    let chat = zip.leer("chat/mensajes.jsonl").map(|b| json::leer_lineas(&b)).unwrap_or_default();
    if !chat.is_empty() {
        let mut html = String::from("<ol class=\"conversacion\">");
        let mut mensajes: Vec<&Valor> = chat.iter().collect();
        mensajes.sort_by(|a, b| a.get("cuando").f(0.0).total_cmp(&b.get("cuando").f(0.0)));
        for m in mensajes {
            let clase = m.get("clase").str_o("NOTA").to_ascii_uppercase();
            let _ = write!(html, "<li class=\"msj {}\"><div class=\"cuando\">{}", escapar(&clase.to_ascii_lowercase()), escapar(&fecha(m.get("cuando").f(0.0))));
            if let Some(e) = m.get("emoji").texto() {
                let _ = write!(html, " {}", escapar(e));
            }
            if m.get("fijado").bool() == Some(true) {
                html.push_str(" · fijado");
            }
            html.push_str("</div>");
            let texto = m.get("texto").str_o("");
            if !texto.trim().is_empty() && clase != "MINIAPP" {
                let mut t = String::new();
                crate::otros::con_enlaces(&mut t, texto);
                let _ = write!(html, "<div class=\"texto\">{t}</div>");
            }
            if let Some(ruta) = m.get("ruta").texto() {
                let clave = ruta.strip_prefix("adjunto:").map(|c| format!("chat/adjuntos/{c}"));
                let nombre_adj = m.get("nombre").texto().filter(|s| !s.is_empty()).unwrap_or_else(|| ruta.rsplit(['/', ':']).next().unwrap_or("adjunto"));
                if ruta.starts_with("documento:") {
                    let _ = write!(html, "<a href=\"#documento\">{}</a>", escapar(nombre_adj));
                } else if let Some(b) = clave.and_then(|c| zip.leer(&c)).filter(|b| b.len() <= TOPE_ADJUNTO) {
                    let m_img = mime_imagen(&b);
                    if !m_img.is_empty() && m_img != "image/svg+xml" {
                        let _ = write!(html, "<img src=\"data:{m_img};base64,{}\" alt=\"{}\" loading=\"lazy\">", base64(&b), escapar(nombre_adj));
                    } else {
                        let mime = mime_de_nombre(nombre_adj);
                        if mime.starts_with("audio/") {
                            let _ = write!(html, "<audio controls src=\"data:{mime};base64,{}\"></audio>", base64(&b));
                        }
                        let _ = write!(
                            html,
                            "<a class=\"adjunto\" download=\"{}\" href=\"data:{mime};base64,{}\">{} · {} KB</a>",
                            escapar(nombre_adj),
                            base64(&b),
                            escapar(nombre_adj),
                            b.len() / 1024
                        );
                    }
                } else if !nombre_adj.is_empty() {
                    let _ = write!(html, "<div class=\"adjunto\">{}</div>", escapar(nombre_adj));
                }
            }
            if let Some(t) = m.get("transcripcion").texto().filter(|s| !s.trim().is_empty()) {
                let _ = write!(html, "<details><summary>Transcripción</summary><p>{}</p></details>", escapar(t));
            }
            html.push_str("</li>");
        }
        html.push_str("</ol>");
        secciones.push(Seccion { id: "chat".into(), titulo: "Chat".into(), tipo: "chat", html });
    }

    // La página: índice al lado y las hojas.
    let mut c = String::with_capacity(secciones.iter().map(|s| s.html.len()).sum::<usize>() + 8192);
    c.push_str("<div class=\"proyecto\">\n<nav class=\"indice-pp no-imprimir\"><details open><summary>");
    escapar_en(&mut c, &nombre);
    let _ = write!(c, " <span class=\"cuenta\">{}</span></summary><ol>\n", secciones.len());
    for (i, s) in secciones.iter().enumerate() {
        let _ = write!(c, "<li><a href=\"#{}\" class=\"t-{}\"><b>{}</b>{}</a></li>\n", s.id, s.tipo, i + 1, escapar(&s.titulo));
    }
    c.push_str("</ol></details></nav>\n<main class=\"hojas-pp\">\n<header class=\"cabecera-pp\"><h1>");
    escapar_en(&mut c, &nombre);
    c.push_str("</h1>");
    let escrito = manifiesto.get("escrito").f(0.0);
    if escrito > 0.0 {
        let _ = write!(c, "<p class=\"meta\">Exportado {}</p>", escapar(&fecha(escrito)));
    }
    c.push_str("</header>\n");
    for s in &secciones {
        let _ = write!(c, "<section class=\"hoja-pp t-{}\" id=\"{}\"><h2>", s.tipo, s.id);
        escapar_en(&mut c, &s.titulo);
        let _ = write!(c, "</h2>\n{}\n</section>\n", s.html);
    }
    c.push_str("</main>\n</div>");
    Ok(pagina_web(&nombre, "es", ESTILO_PP, &c, GUION_PP))
}

const ESTILO_PP: &str = r#"
.proyecto{display:flex;align-items:flex-start}
.indice-pp{position:sticky;top:0;width:15.5rem;flex:none;max-height:100vh;overflow:auto;padding:14px 10px;border-right:1px solid var(--filete);background:var(--vidrio);font-size:14px}
.indice-pp summary{font-weight:600;cursor:pointer;padding:6px 8px;list-style:none;display:flex;gap:8px;align-items:center}
.indice-pp summary::-webkit-details-marker{display:none}
.indice-pp .cuenta{opacity:.55;font-size:12px;font-weight:500}
.indice-pp ol{list-style:none;margin:4px 0;padding:0}
.indice-pp a{display:block;padding:6px 8px;border-radius:9px;color:inherit;text-decoration:none;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.indice-pp a b{opacity:.5;font-weight:600;margin-right:6px}
.indice-pp a:hover{background:var(--filete)}
.indice-pp a.activo{background:#e03131;color:#fff}
.hojas-pp{flex:1;min-width:0;padding:20px 22px 80px;max-width:72rem;margin:0 auto}
.cabecera-pp h1{margin:.2em 0}
.meta{color:var(--suave);font-size:13px}
.hoja-pp{background:var(--papel);border-radius:12px;box-shadow:var(--sombra);padding:16px 20px 20px;margin:0 0 22px;overflow:hidden}
.hoja-pp h2{margin:.1em 0 .6em;font-size:1.2em}
.lienzo{overflow:auto;border-radius:8px;background:#fff}
.lienzo svg{display:block;max-width:100%;height:auto;margin:0 auto}
.nota{line-height:1.65;overflow-wrap:break-word}
.nota img{max-width:100%}
.nota pre{background:var(--codigo);padding:12px 14px;border-radius:8px;overflow:auto}
.nota table,.calculo{border-collapse:collapse}
.nota th,.nota td{border:1px solid var(--filete);padding:6px 10px}
.calculo th,.calculo td{border:1px solid var(--filete);padding:4px 8px;white-space:pre-wrap;font-variant-numeric:tabular-nums;min-width:3em}
.calculo thead th,.calculo tbody th{background:var(--codigo);color:var(--suave);font-weight:500;font-size:12px;text-align:center}
.pagina-pdf{margin:12px auto;text-align:center}
.pagina-pdf svg{max-width:100%;height:auto;background:#fff;box-shadow:0 1px 4px rgba(0,0,0,.3)}
.pagina-pdf figcaption{color:var(--suave);font-size:12px}
.boton,.adjunto{display:inline-block;padding:7px 12px;border:1px solid var(--acento);border-radius:10px;color:var(--acento);text-decoration:none;margin:4px 0}
.conversacion{list-style:none;padding:0;margin:0;display:flex;flex-direction:column;gap:10px}
.msj{max-width:36rem;background:var(--codigo);border-radius:14px;padding:8px 12px}
.msj .cuando{font-size:11px;color:var(--suave)}
.msj .texto{white-space:pre-wrap;overflow-wrap:anywhere}
.msj img{max-width:100%;border-radius:8px;margin-top:6px;display:block}
.msj audio{width:100%;margin-top:6px}
.vacio{color:var(--suave);font-style:italic}
@media (max-width:820px){.proyecto{display:block}.indice-pp{position:sticky;width:auto;max-height:50vh;border-right:0;border-bottom:1px solid var(--filete);z-index:2;-webkit-backdrop-filter:blur(10px);backdrop-filter:blur(10px)}.indice-pp details:not([open]) ol{display:none}.hojas-pp{padding:14px 10px 60px}.hoja-pp{padding:12px}}
@media print{.hoja-pp{box-shadow:none;break-inside:avoid-page;border:1px solid #ddd}.proyecto{display:block}}
"#;

const GUION_PP: &str = r#"(function(){
var as=[].slice.call(document.querySelectorAll('.indice-pp a'));
if(!('IntersectionObserver' in window))return;
var o=new IntersectionObserver(function(es){es.forEach(function(e){if(e.isIntersecting){as.forEach(function(a){a.classList.toggle('activo',a.getAttribute('href')=='#'+e.target.id)})}})},{rootMargin:'-20% 0px -70% 0px'});
document.querySelectorAll('.hoja-pp').forEach(function(s){o.observe(s)});
if(window.innerWidth<820){var d=document.querySelector('.indice-pp details');if(d)d.open=false;}
})();"#;

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use std::io::{Cursor, Write as _};

    pub(crate) fn paquete_de_ejemplo() -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let op = zip::write::SimpleFileOptions::default();
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
            0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00,
            0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let entradas: Vec<(&str, Vec<u8>)> = vec![
            ("manifest.json", br#"{"formato":"pindesk","version":1,"aplicacion":"pindesk-android","formato_de_antes":"pixpin","escrito":1762570000000,"proyecto":"Casa Rosales"}"#.to_vec()),
            (
                "proyecto.json",
                r##"{"id":"pr-1","nombre":"Casa Rosales","hojas":[{"id":"h1","nombre":"Planta baja","dibujo":"dib-1"},{"id":"h2","nombre":"Notas de obra","nota":"# Obra\n\nRevisar **cimientos** y:\n\n- [x] replanteo\n- [ ] zapatas\n\n| Partida | € |\n|---|--:|\n| Hormigón | 1200 |\n\n<script>alert(1)</script>"},{"id":"h3","nombre":"Presupuesto","tabla":"tb-1"},{"id":"h4","nombre":"Maqueta","croquis":"cr-1","vista":"Alzado"}],"archivado":false,"tocado":1762570000000,"pdfOrigen":null,"pdfLimpio":null,"croquis":["cr-1"]}"##.as_bytes().to_vec(),
            ),
            (
                "lienzos/dib-1.excalidraw",
                r##"{"type":"excalidraw","version":2,"source":"pixpin","elements":[
                 {"id":"a","type":"rectangle","x":40,"y":40,"width":320,"height":200,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"#ffec99","fillStyle":"hachure","strokeWidth":2,"strokeStyle":"solid","opacity":100,"roundness":null},
                 {"id":"b","type":"rectangle","x":60,"y":60,"width":120,"height":80,"angle":0,"strokeColor":"#1971c2","backgroundColor":"#a5d8ff","fillStyle":"solid","strokeWidth":2,"opacity":100,"roundness":{"type":3}},
                 {"id":"c","type":"ellipse","x":220,"y":70,"width":110,"height":70,"angle":0.3,"strokeColor":"#2f9e44","backgroundColor":"transparent","strokeWidth":2,"opacity":100},
                 {"id":"d","type":"arrow","x":120,"y":170,"width":200,"height":40,"points":[[0,0],[100,30],[200,40]],"strokeColor":"#e03131","strokeWidth":2,"roundness":{"type":2},"startArrowhead":null,"endArrowhead":"arrow"},
                 {"id":"e","type":"text","x":70,"y":250,"width":260,"height":25,"text":"Salón 4,20 × 3,80 m","fontSize":20,"fontFamily":1,"textAlign":"left","strokeColor":"#1e1e1e"},
                 {"id":"f","type":"freedraw","x":250,"y":200,"points":[[0,0],[10,-6],[25,-4],[40,8],[55,2]],"strokeColor":"#9c36b5","strokeWidth":2},
                 {"id":"g","type":"image","x":300,"y":250,"width":40,"height":40,"fileId":"foto1"},
                 {"id":"h","type":"diamond","x":380,"y":60,"width":60,"height":80,"strokeColor":"#f08c00","backgroundColor":"#ffd8a8","fillStyle":"cross-hatch","strokeWidth":1}
                ],"appState":{"viewBackgroundColor":"#ffffff"},"files":{"foto1":{"mimeType":"image/png","id":"foto1","path":"imagenes/foto1"}}}"##.as_bytes().to_vec(),
            ),
            ("imagenes/foto1", png.to_vec()),
            ("notas/h2.md", b"# Obra (en archivo)".to_vec()),
            (
                "tablas/tb-1.json",
                r##"{"nombre":"Presupuesto","celdas":{"A1":"Partida","B1":"Importe","A2":"Hormigón","B2":"1200","A3":"Acero","B3":"850.5","A4":"Total","B4":"=SUMA(B2:B3)","C4":"=B4*1.21"},"anchos":{"A":140},"estilos":{"A1":{"n":true,"f":"#fff3bf"},"B1":{"n":true,"a":"c","f":"#fff3bf"},"A4":{"n":true}}}"##.as_bytes().to_vec(),
            ),
            ("croquis/cr-1.json", br#"{"id":"cr-1","nombre":"Maqueta","muros":[1,2,3],"huecos":[1]}"#.to_vec()),
            (
                "chat/mensajes.jsonl",
                "{\"id\":\"m1\",\"cuando\":1762570000000,\"clase\":\"NOTA\",\"texto\":\"Mira https://ejemplo.com <b>\"}\n{\"id\":\"m2\",\"cuando\":1762570060000,\"clase\":\"IMAGEN\",\"ruta\":\"adjunto:k1\",\"nombre\":\"foto.png\"}\n".as_bytes().to_vec(),
            ),
            ("chat/adjuntos/k1", png.to_vec()),
        ];
        for (n, b) in entradas {
            w.start_file(n, op).unwrap();
            w.write_all(&b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn el_paquete_entero() {
        let h = pixpin_a_html(&paquete_de_ejemplo()).unwrap();
        assert!(h.contains("<title>Casa Rosales</title>"));
        assert!(h.contains("<nav class=\"indice-pp"));
        assert!(h.contains("Planta baja"));
        assert!(h.contains("<div class=\"lienzo\"><svg"));
        assert!(h.contains("data:image/png;base64,iVBOR"), "la foto del lienzo va dentro");
        assert!(h.contains("<h1 id=\"obra\">Obra</h1>"));
        assert!(h.contains("checked=\"\""));
        assert!(!h.contains("<script>alert(1)"));
        assert!(h.contains(">2050.5</td>"), "la fórmula se calcula");
        assert!(h.contains(">2481.105</td>"));
        assert!(h.contains("background:#fff3bf"));
        assert!(h.contains("Vista: <b>Alzado</b>"));
        assert!(h.contains("muros: 3"));
        assert!(h.contains("<a href=\"https://ejemplo.com\" rel=\"noopener\">https://ejemplo.com</a> &lt;b&gt;"));
        assert!(h.contains("2025-11-08"));
        assert!(pixpin_a_html(b"nada").is_err());
    }

    /// `UCX_MUESTRA=/ruta/proyecto.pindesk cargo test -p ucx-html -- --ignored escribir_muestra`
    #[test]
    #[ignore]
    fn escribir_muestra() {
        if let Ok(r) = std::env::var("UCX_MUESTRA") {
            std::fs::write(r, paquete_de_ejemplo()).unwrap();
        }
    }

    #[test]
    fn fechas() {
        assert_eq!(fecha(0.0), "");
        assert_eq!(fecha(86_400_000.0 * 365.0), "1971-01-01 00:00 UTC");
    }
}
