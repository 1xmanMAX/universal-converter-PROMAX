//! **EPUB → una sola página**, como `motor/EpubAHtml.kt` de PixPin: los capítulos en el orden
//! del lomo (`spine`) cosidos en una página, saneados (sin guiones, sin `on…`, sin el CSS del
//! libro), con las imágenes dentro como `data:` y un índice (el `nav` del EPUB 3, el `toc.ncx`
//! del EPUB 2 o, si no hay, los títulos de los capítulos).

use std::collections::HashMap;
use std::fmt::Write;
use std::io::{Cursor, Read};

use pixpin_docs::xml::{self, Nodo};

use crate::comun::{a_texto, base64, enlace_seguro, escapar, mime_imagen, pagina_web};
use crate::sanear::sanear;

/// Nada suelto mayor que esto sale del ZIP.
const TOPE: u64 = 25 * 1024 * 1024;

pub(crate) struct Zip {
    z: zip::ZipArchive<Cursor<Vec<u8>>>,
}

impl Zip {
    pub(crate) fn abrir(b: &[u8]) -> Result<Zip, String> {
        zip::ZipArchive::new(Cursor::new(b.to_vec())).map(|z| Zip { z }).map_err(|e| format!("no es un ZIP: {e}"))
    }
    pub(crate) fn leer(&mut self, ruta: &str) -> Option<Vec<u8>> {
        let nombre = if self.z.index_for_name(ruta).is_some() {
            ruta.to_string()
        } else {
            // Sin distinguir mayúsculas (hay libros hechos a mano así).
            self.z.file_names().find(|n| n.eq_ignore_ascii_case(ruta))?.to_string()
        };
        let mut f = self.z.by_name(&nombre).ok()?;
        if f.size() > TOPE {
            return None;
        }
        let mut v = Vec::with_capacity(f.size() as usize);
        f.by_ref().take(TOPE).read_to_end(&mut v).ok()?;
        Some(v)
    }
    pub(crate) fn nombres(&self) -> Vec<String> {
        self.z.file_names().map(|s| s.to_string()).collect()
    }
}

/// `dir` + `rel`, con los `..` resueltos y los `%20` descodificados.
fn resolver(dir: &str, rel: &str) -> Option<String> {
    let rel = porcentajes(rel);
    let mut partes: Vec<&str> = if rel.starts_with('/') { Vec::new() } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                partes.pop()?;
            }
            otro => partes.push(otro),
        }
    }
    Some(partes.join("/"))
}

fn porcentajes(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn dir_de(ruta: &str) -> &str {
    ruta.rfind('/').map(|i| &ruta[..i]).unwrap_or("")
}

fn id_seguro(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// Lo de dentro del `<body>` (o todo, si no hay).
fn cuerpo(x: &str) -> &str {
    let bajo = x.to_ascii_lowercase();
    match bajo.find("<body") {
        Some(i) => {
            let ini = bajo[i..].find('>').map(|f| i + f + 1).unwrap_or(x.len());
            let fin = bajo.rfind("</body").filter(|&f| f >= ini).unwrap_or(x.len());
            &x[ini..fin]
        }
        None => bajo.find("</head>").map(|i| &x[i + 7..]).unwrap_or(x),
    }
}

struct Libro {
    zip: Zip,
    /// Ruta → número de capítulo.
    capitulos: HashMap<String, usize>,
    imagenes: HashMap<String, Option<String>>,
}

impl Libro {
    fn imagen(&mut self, ruta: &str) -> Option<String> {
        if let Some(i) = self.imagenes.get(ruta) {
            return i.clone();
        }
        let r = self.zip.leer(ruta).and_then(|b| {
            let m = mime_imagen(&b);
            (!m.is_empty() && m != "image/svg+xml").then(|| format!("data:{m};base64,{}", base64(&b)))
        });
        self.imagenes.insert(ruta.to_string(), r.clone());
        r
    }

    /// Adónde lleva un enlace del libro ahora que todo es una página.
    fn enlace(&self, v: &str, dir: &str, n: usize) -> String {
        let u = v.trim();
        if let Some(a) = u.strip_prefix('#') {
            return format!("#c{n}-{}", id_seguro(a));
        }
        if u.starts_with("//") {
            return "#".into();
        }
        if u.split_once(':').is_some_and(|(e, _)| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))) {
            return if enlace_seguro(u) { u.to_string() } else { "#".into() };
        }
        let (ruta, ancla) = u.split_once('#').unwrap_or((u, ""));
        let Some(r) = resolver(dir, ruta.split('?').next().unwrap_or("")) else { return "#".into() };
        match self.capitulos.get(&r) {
            Some(c) if ancla.is_empty() => format!("#cap-{c}"),
            Some(c) => format!("#c{c}-{}", id_seguro(ancla)),
            None => "#".into(),
        }
    }

    fn capitulo(&mut self, ruta: &str, n: usize) -> String {
        let Some(b) = self.zip.leer(ruta) else { return String::new() };
        let texto = a_texto(&b);
        let dentro = cuerpo(&texto).to_string();
        let dir = dir_de(ruta).to_string();
        let mut pendientes: Vec<(String, String)> = Vec::new();
        let yo = &*self;
        let html = sanear(&dentro, &mut |etiqueta, atr, v| match atr {
            "id" => Some(format!("c{n}-{}", id_seguro(v))),
            "src" => {
                let u = v.trim();
                if u.to_ascii_lowercase().starts_with("data:image/") && !u.to_ascii_lowercase().starts_with("data:image/svg") {
                    return Some(u.to_string());
                }
                let r = resolver(&dir, u.split(['#', '?']).next().unwrap_or(""))?;
                let marca = format!("ucx-imagen-pendiente-{}-", pendientes.len());
                pendientes.push((marca.clone(), r));
                Some(marca)
            }
            _ => {
                if etiqueta == "image" {
                    let r = resolver(&dir, v.trim())?;
                    let marca = format!("ucx-imagen-pendiente-{}-", pendientes.len());
                    pendientes.push((marca.clone(), r));
                    return Some(marca);
                }
                Some(yo.enlace(v, &dir, n))
            }
        });
        let mut html = html;
        for (marca, r) in pendientes {
            let uri = self.imagen(&r).unwrap_or_default();
            html = html.replace(&marca, &uri);
        }
        html
    }
}

fn hijos_con<'a>(n: &'a Nodo, nombre: &str) -> Vec<&'a Nodo> {
    n.descendientes(nombre)
}

/// Un EPUB como una sola página.
pub fn epub_a_html(bytes: &[u8]) -> Result<String, String> {
    let mut zip = Zip::abrir(bytes).map_err(|_| "El archivo no es un libro EPUB".to_string())?;
    let contenedor = zip.leer("META-INF/container.xml").ok_or("El archivo no es un libro EPUB: le falta META-INF/container.xml")?;
    let contenedor = xml::leer(&a_texto(&contenedor)).ok_or("container.xml no se lee")?;
    let ruta_opf = hijos_con(&contenedor, "rootfile").iter().map(|r| r.atributo("full-path").trim_start_matches('/').to_string()).find(|s| !s.is_empty()).ok_or("el EPUB no dice dónde está su .opf")?;
    if let Some(cifrado) = zip.leer("META-INF/encryption.xml") {
        let t = a_texto(&cifrado);
        // Las letras ofuscadas (IDPF/Adobe) no impiden leer; un capítulo cifrado sí.
        if t.contains("CipherReference") && t.split("CipherReference").skip(1).any(|c| {
            let c = c.to_ascii_lowercase();
            c.contains(".htm") || c.contains(".xhtml")
        }) {
            return Err("El libro está protegido con DRM y no se puede leer".into());
        }
    }
    let opf = zip.leer(&ruta_opf).ok_or("falta el .opf del libro")?;
    let opf = xml::leer(&a_texto(&opf)).ok_or("el .opf no se lee")?;
    let dir_opf = dir_de(&ruta_opf).to_string();
    let titulo = hijos_con(&opf, "title").first().map(|t| t.texto().trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Libro".into());
    let autor = hijos_con(&opf, "creator").first().map(|t| t.texto().trim().to_string()).unwrap_or_default();
    let idioma = hijos_con(&opf, "language").first().map(|t| t.texto().trim().to_string()).unwrap_or_default();
    // El manifiesto: id → (ruta, tipo, propiedades).
    let mut manifiesto: HashMap<String, (String, String, String)> = HashMap::new();
    for it in hijos_con(&opf, "item") {
        let Some(r) = resolver(&dir_opf, it.atributo("href")) else { continue };
        manifiesto.insert(it.atributo("id").to_string(), (r, it.atributo("media-type").to_string(), it.atributo("properties").to_string()));
    }
    let lomo = hijos_con(&opf, "spine");
    let toc_ncx = lomo.first().map(|s| s.atributo("toc").to_string()).unwrap_or_default();
    let mut orden: Vec<String> = Vec::new();
    for r in hijos_con(&opf, "itemref") {
        if let Some((ruta, tipo, _)) = manifiesto.get(r.atributo("idref"))
            && (tipo.contains("html") || tipo.contains("xml") || tipo.is_empty())
            && !orden.contains(ruta)
        {
            orden.push(ruta.clone());
        }
    }
    if orden.is_empty() {
        return Err("el libro no tiene capítulos".into());
    }
    let mut libro = Libro { zip, capitulos: orden.iter().enumerate().map(|(i, r)| (r.clone(), i + 1)).collect(), imagenes: HashMap::new() };

    // El índice: nav (EPUB 3) o NCX (EPUB 2).
    let mut indice: Vec<(usize, String, String)> = Vec::new();
    if let Some((ruta_nav, _, _)) = manifiesto.values().find(|(_, _, p)| p.split_whitespace().any(|x| x == "nav"))
        && let Some(b) = libro.zip.leer(ruta_nav)
        && let Some(nav) = xml::leer(&a_texto(&b))
    {
        let dir = dir_de(ruta_nav).to_string();
        let navs = hijos_con(&nav, "nav");
        let toc = navs.iter().find(|n| n.atributo("type") == "toc").or(navs.first());
        if let Some(toc) = toc {
            fn bajar(n: &Nodo, nivel: usize, dir: &str, libro: &Libro, v: &mut Vec<(usize, String, String)>) {
                for e in n.elementos() {
                    match e.nombre.as_str() {
                        "a" => v.push((nivel, e.texto().split_whitespace().collect::<Vec<_>>().join(" "), libro.enlace(e.atributo("href"), dir, 0))),
                        "ol" | "ul" => bajar(e, nivel + 1, dir, libro, v),
                        _ => bajar(e, nivel, dir, libro, v),
                    }
                }
            }
            bajar(toc, 0, &dir, &libro, &mut indice);
        }
    }
    if indice.is_empty()
        && let Some((ruta_ncx, _, _)) = manifiesto.get(&toc_ncx).or_else(|| manifiesto.values().find(|(_, t, _)| t.contains("dtbncx")))
        && let Some(b) = libro.zip.leer(ruta_ncx)
        && let Some(ncx) = xml::leer(&a_texto(&b))
    {
        let dir = dir_de(ruta_ncx).to_string();
        fn bajar(n: &Nodo, nivel: usize, dir: &str, libro: &Libro, v: &mut Vec<(usize, String, String)>) {
            for e in n.elementos().filter(|e| e.nombre == "navPoint") {
                let texto = e.hijo("navLabel").map(|l| l.texto().trim().to_string()).unwrap_or_default();
                let src = e.hijo("content").map(|c| c.atributo("src").to_string()).unwrap_or_default();
                v.push((nivel, texto, libro.enlace(&src, dir, 0)));
                bajar(e, nivel + 1, dir, libro, v);
            }
        }
        if let Some(mapa) = hijos_con(&ncx, "navMap").first() {
            bajar(mapa, 0, &dir, &libro, &mut indice);
        }
    }
    indice.retain(|(_, t, h)| !t.is_empty() && h != "#");
    // `#c0-…` es un ancla de un capítulo sin número aún: el enlace ya dice el capítulo.
    let portada = manifiesto.values().find(|(_, _, p)| p.split_whitespace().any(|x| x == "cover-image")).map(|x| x.0.clone());

    let mut capitulos = String::new();
    if let Some(p) = portada
        && let Some(uri) = libro.imagen(&p)
    {
        let _ = write!(capitulos, "<figure class=\"portada\"><img src=\"{uri}\" alt=\"Portada\"></figure>\n");
    }
    for (i, ruta) in orden.iter().enumerate() {
        let html = libro.capitulo(ruta, i + 1);
        if html.trim().is_empty() {
            continue;
        }
        let _ = write!(capitulos, "<section class=\"capitulo\" id=\"cap-{}\">\n{}\n</section>\n", i + 1, html.trim());
    }
    if indice.is_empty() {
        // Sin índice: el primer título de cada capítulo.
        for (i, _) in orden.iter().enumerate() {
            let marca = format!("id=\"cap-{}\"", i + 1);
            if let Some(p) = capitulos.find(&marca) {
                let trozo = &capitulos[p..];
                let fin = trozo[1..].find("<section").map(|f| f + 1).unwrap_or(trozo.len());
                let trozo = &trozo[..fin];
                if let Some(h) = ["<h1", "<h2", "<h3"].iter().filter_map(|h| trozo.find(h)).min() {
                    let t = &trozo[h..];
                    let ini = t.find('>').map(|x| x + 1).unwrap_or(0);
                    let fin = t.find("</h").unwrap_or(t.len());
                    let texto = quitar_etiquetas(&t[ini..fin.max(ini)]);
                    if !texto.trim().is_empty() {
                        indice.push((0, texto.trim().to_string(), format!("#cap-{}", i + 1)));
                    }
                }
            }
        }
    }
    let mut c = String::with_capacity(capitulos.len() + 8192);
    c.push_str("<div class=\"libro\">\n");
    if !indice.is_empty() {
        c.push_str("<nav class=\"indice-libro no-imprimir\"><details open><summary>Índice</summary><ol>\n");
        for (nivel, t, h) in &indice {
            let _ = write!(c, "<li style=\"padding-left:{}em\"><a href=\"{}\">{}</a></li>\n", nivel, escapar(h), escapar(t));
        }
        c.push_str("</ol></details></nav>\n");
    }
    let _ = write!(c, "<article class=\"lectura\">\n<header class=\"cabecera-libro\"><h1>{}</h1>", escapar(&titulo));
    if !autor.is_empty() {
        let _ = write!(c, "<p>{}</p>", escapar(&autor));
    }
    c.push_str("</header>\n");
    c.push_str(&capitulos);
    c.push_str("</article>\n</div>");
    Ok(pagina_web(&titulo, &idioma, ESTILO_LIBRO, &c, ""))
}

fn quitar_etiquetas(s: &str) -> String {
    let mut o = String::new();
    let mut dentro = false;
    for c in s.chars() {
        match c {
            '<' => dentro = true,
            '>' => dentro = false,
            c if !dentro => o.push(c),
            _ => {}
        }
    }
    o.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ")
}

const ESTILO_LIBRO: &str = r#"
.libro{display:flex;align-items:flex-start;gap:0}
.indice-libro{position:sticky;top:0;max-height:100vh;overflow:auto;width:17rem;flex:none;padding:20px 12px;border-right:1px solid var(--filete);font-size:14px;line-height:1.4}
.indice-libro summary{font-weight:600;cursor:pointer;margin-bottom:6px}
.indice-libro ol{list-style:none;padding:0;margin:0}
.indice-libro li{margin:2px 0}
.indice-libro a{color:inherit;text-decoration:none;display:block;padding:3px 6px;border-radius:6px}
.indice-libro a:hover{background:var(--filete)}
.libro .lectura{flex:1;min-width:0;font-family:Georgia,"Iowan Old Style","Palatino Linotype","Liberation Serif",serif;font-size:18px;line-height:1.7}
.cabecera-libro{text-align:center;margin-bottom:2em}
.cabecera-libro h1{margin-bottom:.2em}
.cabecera-libro p{color:var(--suave);margin:0}
.capitulo{padding-top:1em}
.capitulo+.capitulo{border-top:1px solid var(--filete);margin-top:2.5em}
.portada{text-align:center;margin:0 0 2em}
.portada img{max-height:80vh}
@media (max-width:820px){.libro{display:block}.indice-libro{position:static;width:auto;max-height:none;border-right:0;border-bottom:1px solid var(--filete)}.indice-libro details:not([open]){margin:0}}
@media print{.capitulo{break-before:page}.capitulo+.capitulo{border:0}}
"#;

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write as _;

    pub(crate) fn zip_de(entradas: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let op = zip::write::SimpleFileOptions::default();
        for (n, b) in entradas {
            w.start_file(*n, op).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn un_libro_pequeno() {
        let png: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];
        let b = zip_de(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#),
            (
                "OEBPS/content.opf",
                br#"<package><metadata><dc:title>Mi libro</dc:title><dc:creator>Ana</dc:creator><dc:language>es</dc:language></metadata>
                <manifest><item id="c1" href="cap%201.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="texto/c2.xhtml" media-type="application/xhtml+xml"/>
                <item id="im" href="img/a.png" media-type="image/png"/><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest>
                <spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
            ),
            ("OEBPS/cap 1.xhtml", br#"<html><head><title>x</title><style>p{color:red}</style></head><body><h1 id="i">Uno</h1><p onclick="x()">Hola <a href="texto/c2.xhtml#n">sigue</a></p><script>alert(1)</script></body></html>"#),
            ("OEBPS/texto/c2.xhtml", br#"<html><body><h1>Dos</h1><p id="n">Nota <img src="../img/a.png" alt="a"/></p></body></html>"#),
            ("OEBPS/img/a.png", png),
            ("OEBPS/nav.xhtml", r#"<html><body><nav epub:type="toc"><ol><li><a href="cap%201.xhtml">Capítulo uno</a></li><li><a href="texto/c2.xhtml">Capítulo dos</a></li></ol></nav></body></html>"#.as_bytes()),
        ]);
        let h = epub_a_html(&b).unwrap();
        assert!(h.contains("<title>Mi libro</title>"));
        assert!(h.contains("lang=\"es\""));
        assert!(h.contains("<h1 id=\"c1-i\">Uno</h1>"));
        assert!(h.contains("<a href=\"#c2-n\">sigue</a>"), "{h}");
        assert!(h.contains("<p id=\"c2-n\">"));
        assert!(h.contains("src=\"data:image/png;base64,"));
        assert!(!h.contains("alert(1)"));
        assert!(!h.contains("color:red"));
        assert!(h.contains("<a href=\"#cap-1\">Capítulo uno</a>"));
        assert!(epub_a_html(b"no").is_err());
    }
}
