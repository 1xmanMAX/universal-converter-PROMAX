//! Lo que comparten todas las salidas web: escapar, números cortos, colores, imágenes como
//! `data:` y **el esqueleto de la página** (una sola cabecera, un solo diseño para todo lo que
//! sale del conversor).

use base64::Engine;
use std::fmt::Write;

use ucx_modelo::Color;

/// Texto para dentro de un elemento (`<`, `>`, `&`).
pub fn escapar(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    escapar_en(&mut o, s);
    o
}

/// Como [`escapar`], escribiendo en `o` (sin cadenas intermedias).
pub fn escapar_en(o: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            // Los de control no valen en XML (el SVG suelto no se abriría).
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' && c != '\r' => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
}

/// Un número corto para SVG/CSS: dos decimales como mucho, sin ceros de sobra.
pub fn num(v: f32) -> String {
    let mut s = String::new();
    num_en(&mut s, v);
    s
}

pub fn num_en(o: &mut String, v: f32) {
    let v = if v.is_finite() { v } else { 0.0 };
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() && r.abs() < 1e9 {
        let _ = write!(o, "{}", r as i64);
    } else {
        let _ = write!(o, "{:.2}", r);
        while o.ends_with('0') {
            o.pop();
        }
        if o.ends_with('.') {
            o.pop();
        }
    }
}

/// `#rrggbb` del color (sin alfa: el alfa va en su `*-opacity`).
pub fn color_css(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// El tipo MIME de una imagen por sus primeros bytes (vacío si no es una que pinte un navegador).
pub fn mime_imagen(b: &[u8]) -> &'static str {
    match ucx_pdf::escribir::tipo_imagen(b) {
        "png" => "image/png",
        "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => {
            if b.len() > 12 && &b[4..8] == b"ftyp" && (&b[8..12] == b"avif" || &b[8..12] == b"avis") {
                "image/avif"
            } else {
                ""
            }
        }
    }
}

pub fn base64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// `data:<mime>;base64,…`, o `None` si los bytes no son una imagen que se vea en un navegador.
pub fn data_uri_imagen(b: &[u8]) -> Option<String> {
    let m = mime_imagen(b);
    if m.is_empty() {
        // Un TIFF (o lo que `image` sepa leer) se pasa a PNG para que se vea.
        return None;
    }
    Some(format!("data:{m};base64,{}", base64(b)))
}

/// Si un enlace es de los que se pueden seguir sin peligro (nada de `javascript:`).
pub fn enlace_seguro(u: &str) -> bool {
    let t: String = u.trim().chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match t.split_once(':') {
        Some((esq, _)) if !esq.contains('/') && !esq.contains('#') && !esq.contains('?') => {
            matches!(esq, "http" | "https" | "mailto" | "tel" | "ftp")
        }
        _ => true,
    }
}

/// El diseño común: variables, letra del sistema y modo oscuro.
pub const ESTILO_BASE: &str = r#":root{color-scheme:light dark;--fondo:#f3f4f6;--papel:#ffffff;--tinta:#1c1c1e;--suave:#6b7280;--filete:rgba(0,0,0,.12);--acento:#2563eb;--vidrio:rgba(255,255,255,.86);--codigo:rgba(0,0,0,.05);--sombra:0 2px 12px rgba(0,0,0,.18)}
@media (prefers-color-scheme:dark){:root{--fondo:#1b1c1f;--papel:#26272b;--tinta:#ececf0;--suave:#9ca3af;--filete:rgba(255,255,255,.14);--acento:#60a5fa;--vidrio:rgba(34,35,39,.86);--codigo:rgba(255,255,255,.07);--sombra:0 2px 16px rgba(0,0,0,.6)}}
*{box-sizing:border-box}
html{-webkit-text-size-adjust:100%;text-size-adjust:100%}
body{margin:0;background:var(--fondo);color:var(--tinta);font:16px/1.6 system-ui,-apple-system,"Segoe UI",Roboto,"Noto Sans","Helvetica Neue",Arial,sans-serif}
a{color:var(--acento)}
code,pre,kbd,samp{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,"Liberation Mono",monospace}
.lectura{max-width:46rem;margin:0 auto;padding:28px 18px 80px;overflow-wrap:break-word}
.lectura h1,.lectura h2,.lectura h3,.lectura h4,.lectura h5,.lectura h6{line-height:1.25;margin:1.4em 0 .5em}
.lectura h1{font-size:1.8em}.lectura h2{font-size:1.45em}.lectura h3{font-size:1.2em}
.lectura img{max-width:100%;height:auto}
.lectura pre{background:var(--codigo);padding:12px 14px;border-radius:8px;overflow:auto;line-height:1.45}
.lectura code{font-size:.92em}
.lectura :not(pre)>code{background:var(--codigo);padding:.1em .35em;border-radius:4px}
.lectura blockquote{margin:1em 0;padding:.2em 0 .2em 1em;border-left:3px solid var(--filete);color:var(--suave)}
.lectura hr{border:none;border-top:1px solid var(--filete);margin:2em 0}
.tabla-caja{overflow-x:auto;margin:1em 0}
.lectura table{border-collapse:collapse;min-width:50%}
.lectura th,.lectura td{border:1px solid var(--filete);padding:6px 10px;vertical-align:top;text-align:left}
.lectura th{background:var(--codigo)}
.lectura li.tarea{list-style:none;margin-left:-1.3em}
.lectura li.tarea input{margin-right:.5em}
.pie-gen{color:var(--suave);font-size:12px;text-align:center;padding:24px 0}
@media print{body{background:#fff;color:#000}.no-imprimir{display:none!important}a{color:inherit}}
"#;

/// **El esqueleto de toda página del conversor.** `estilo` se añade tras el común y `guion`, si
/// no está vacío, va al final del cuerpo.
pub fn pagina_web(titulo: &str, idioma: &str, estilo: &str, cuerpo: &str, guion: &str) -> String {
    let mut o = String::with_capacity(cuerpo.len() + estilo.len() + ESTILO_BASE.len() + guion.len() + 512);
    o.push_str("<!DOCTYPE html>\n<html lang=\"");
    escapar_en(&mut o, if idioma.is_empty() { "es" } else { idioma });
    o.push_str("\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<meta name=\"generator\" content=\"Universal Converter PROMAX\">\n<title>");
    escapar_en(&mut o, if titulo.trim().is_empty() { "Documento" } else { titulo.trim() });
    o.push_str("</title>\n<style>\n");
    o.push_str(ESTILO_BASE);
    o.push_str(estilo);
    o.push_str("\n</style>\n</head>\n<body>\n");
    o.push_str(cuerpo);
    if !guion.is_empty() {
        o.push_str("\n<script>\n");
        o.push_str(guion);
        o.push_str("\n</script>\n");
    }
    o.push_str("\n</body>\n</html>\n");
    o
}

/// Un identificador de ancla a partir de un título («Hola, mundo» → `hola-mundo`).
pub fn ancla(s: &str) -> String {
    let mut o = String::new();
    let mut guion = false;
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() {
            o.push(c);
            guion = false;
        } else if !o.is_empty() && !guion {
            o.push('-');
            guion = true;
        }
    }
    while o.ends_with('-') {
        o.pop();
    }
    if o.is_empty() { "seccion".into() } else { o }
}

/// Bytes a texto: UTF-8 (con o sin BOM), UTF-16 con BOM, o Latin-1 si no es UTF-8 válido.
pub fn a_texto(b: &[u8]) -> String {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    if b.len() >= 2 && (b[0] == 0xFF && b[1] == 0xFE || b[0] == 0xFE && b[1] == 0xFF) {
        let le = b[0] == 0xFF;
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&u);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_escapa_lo_peligroso() {
        assert_eq!(escapar("<a href=\"x\">&'"), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
        assert_eq!(escapar("a\u{1}b"), "ab");
    }

    #[test]
    fn numeros_cortos() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.256), "1.26");
        assert_eq!(num(-0.5), "-0.5");
        assert_eq!(num(f32::NAN), "0");
    }

    #[test]
    fn enlaces_peligrosos() {
        assert!(!enlace_seguro("javascript:alert(1)"));
        assert!(!enlace_seguro(" JaVa\tScript:alert(1)"));
        assert!(!enlace_seguro("data:text/html,x"));
        assert!(enlace_seguro("https://ejemplo.com"));
        assert!(enlace_seguro("#arriba"));
        assert!(enlace_seguro("capitulo.html"));
    }

    #[test]
    fn la_pagina_lleva_el_generador() {
        let p = pagina_web("<T>", "", "", "<p>x</p>", "");
        assert!(p.contains("<meta name=\"generator\" content=\"Universal Converter PROMAX\">"));
        assert!(p.contains("<title>&lt;T&gt;</title>"));
        assert!(p.contains("prefers-color-scheme:dark"));
    }

    #[test]
    fn anclas() {
        assert_eq!(ancla("Hola, Mundo!"), "hola-mundo");
        assert_eq!(ancla("Año 2026"), "año-2026");
        assert_eq!(ancla("!!"), "seccion");
    }
}
