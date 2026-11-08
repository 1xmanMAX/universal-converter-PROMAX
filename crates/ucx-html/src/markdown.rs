//! **Markdown → HTML** (el de GitHub: tablas, listas de tareas, tachado, notas al pie), con
//! `pulldown-cmark`. Lo que llega es de fuera, así que el HTML crudo que traiga **no pasa**: se
//! enseña como texto. Los enlaces solo a sitios seguros (nada de `javascript:`) y los títulos
//! con su `id`, para poder enlazarlos.

use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::comun::{ancla, enlace_seguro, pagina_web};

/// El Markdown como trozo de HTML (sin página), y sus títulos `(nivel, id, texto)`.
pub fn fragmento(md: &str) -> (String, Vec<(u8, String, String)>) {
    let mut op = Options::empty();
    op.insert(Options::ENABLE_TABLES);
    op.insert(Options::ENABLE_TASKLISTS);
    op.insert(Options::ENABLE_STRIKETHROUGH);
    op.insert(Options::ENABLE_FOOTNOTES);
    let eventos: Vec<Event> = Parser::new_ext(md, op).collect();
    let mut salida: Vec<Event> = Vec::with_capacity(eventos.len() + 16);
    let mut titulos = Vec::new();
    let mut usados: Vec<String> = Vec::new();
    let mut i = 0;
    while i < eventos.len() {
        let e = eventos[i].clone();
        match e {
            Event::Start(Tag::Heading { level, id, classes, attrs }) => {
                let mut texto = String::new();
                let mut j = i + 1;
                while j < eventos.len() && !matches!(eventos[j], Event::End(TagEnd::Heading(_))) {
                    if let Event::Text(t) | Event::Code(t) = &eventos[j] {
                        texto.push_str(t);
                    }
                    j += 1;
                }
                let base = id.map(|x| ancla(&x)).unwrap_or_else(|| ancla(&texto));
                let mut id = base.clone();
                let mut n = 1;
                while usados.contains(&id) {
                    n += 1;
                    id = format!("{base}-{n}");
                }
                usados.push(id.clone());
                titulos.push((nivel(level), id.clone(), texto));
                salida.push(Event::Start(Tag::Heading { level, id: Some(CowStr::from(id)), classes, attrs }));
            }
            Event::Html(h) | Event::InlineHtml(h) => salida.push(Event::Text(h)),
            Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock) => {}
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                let dest = if enlace_seguro(&dest_url) { dest_url } else { CowStr::from("#") };
                salida.push(Event::Start(Tag::Link { link_type, dest_url: dest, title, id }));
            }
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                let u = dest_url.trim().to_ascii_lowercase();
                let vale = if u.starts_with("data:") { u.starts_with("data:image/") && !u.starts_with("data:image/svg") } else { enlace_seguro(&dest_url) };
                let dest = if vale { dest_url } else { CowStr::from("") };
                salida.push(Event::Start(Tag::Image { link_type, dest_url: dest, title, id }));
            }
            Event::Start(Tag::Table(a)) => {
                salida.push(Event::Html(CowStr::from("<div class=\"tabla-caja\">")));
                salida.push(Event::Start(Tag::Table(a)));
            }
            Event::End(TagEnd::Table) => {
                salida.push(Event::End(TagEnd::Table));
                salida.push(Event::Html(CowStr::from("</div>")));
            }
            otro => salida.push(otro),
        }
        i += 1;
    }
    let mut html = String::with_capacity(md.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut html, salida.into_iter());
    (html, titulos)
}

fn nivel(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

const ESTILO_MD: &str = r#"
.lectura li:has(>input[type=checkbox]){list-style:none;margin-left:-1.3em}
.lectura input[type=checkbox]{margin-right:.5em}
.lectura .footnote-definition{font-size:.9em;color:var(--suave)}
.lectura h1 a.ancla,.lectura h2 a.ancla{visibility:hidden}
"#;

/// Un Markdown como página entera.
pub fn markdown_a_html(md: &str, titulo: &str) -> String {
    let (html, titulos) = fragmento(md);
    let titulo = if titulo.trim().is_empty() { titulos.iter().find(|t| t.0 == 1).map(|t| t.2.clone()).unwrap_or_else(|| "Documento".into()) } else { titulo.to_string() };
    let cuerpo = format!("<article class=\"lectura\">\n{html}</article>\n<div class=\"pie-gen no-imprimir\">Universal Converter PROMAX</div>");
    pagina_web(&titulo, "", ESTILO_MD, &cuerpo, "")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tablas_tareas_y_titulos() {
        let md = "# Hola mundo\n\n| a | b |\n|---|:-:|\n| 1 | **2** |\n\n- [x] hecho\n- [ ] por hacer\n\n## Hola mundo\n\n~~no~~ `x<y`\n";
        let h = markdown_a_html(md, "");
        assert!(h.contains("<title>Hola mundo</title>"));
        assert!(h.contains("<h1 id=\"hola-mundo\">"));
        assert!(h.contains("<h2 id=\"hola-mundo-2\">"));
        assert!(h.contains("<div class=\"tabla-caja\"><table>"));
        assert!(h.contains("<td style=\"text-align: center\"><strong>2</strong></td>"), "{h}");
        assert!(h.contains("checked=\"\""));
        assert!(h.contains("<del>no</del>"));
        assert!(h.contains("<code>x&lt;y</code>"));
    }

    #[test]
    fn nada_de_guiones() {
        let md = "<script>alert(1)</script>\n\n[x](javascript:alert(1)) <img src=x onerror=alert(1)>\n\n![a](data:text/html,hola)";
        let h = markdown_a_html(md, "t");
        assert!(!h.contains("<script>alert"));
        assert!(!h.contains("<img src=x"));
        assert!(!h.contains("javascript:"));
        assert!(!h.contains("data:text/html"));
        assert!(h.contains("&lt;script&gt;"));
    }
}
