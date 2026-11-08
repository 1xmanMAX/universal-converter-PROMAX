//! El ZIP de un documento de Office: partes, tipos de contenido y relaciones.

use std::io::Write;

use zip::write::SimpleFileOptions;

pub struct Paquete {
    partes: Vec<(String, Vec<u8>)>,
    tipos: Vec<(String, String)>,
    extensiones: Vec<(String, String)>,
}

impl Default for Paquete {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Paquete {
    pub fn nuevo() -> Paquete {
        Paquete {
            partes: Vec::new(),
            tipos: Vec::new(),
            extensiones: vec![
                ("rels".into(), "application/vnd.openxmlformats-package.relationships+xml".into()),
                ("xml".into(), "application/xml".into()),
                ("png".into(), "image/png".into()),
                ("jpeg".into(), "image/jpeg".into()),
                ("jpg".into(), "image/jpeg".into()),
                ("gif".into(), "image/gif".into()),
                ("bmp".into(), "image/bmp".into()),
                ("tiff".into(), "image/tiff".into()),
                ("emf".into(), "image/x-emf".into()),
                ("wmf".into(), "image/x-wmf".into()),
                ("svg".into(), "image/svg+xml".into()),
            ],
        }
    }

    /// Añade una parte con su tipo de contenido (o `None` si lo da su extensión).
    pub fn parte(&mut self, ruta: &str, tipo: Option<&str>, datos: impl Into<Vec<u8>>) {
        if let Some(t) = tipo {
            self.tipos.push((format!("/{ruta}"), t.to_string()));
        }
        self.partes.push((ruta.to_string(), datos.into()));
    }

    pub fn terminar(self) -> Result<Vec<u8>, String> {
        let mut ct = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
        for (e, t) in &self.extensiones {
            ct.push_str(&format!(r#"<Default Extension="{e}" ContentType="{t}"/>"#));
        }
        for (p, t) in &self.tipos {
            ct.push_str(&format!(r#"<Override PartName="{p}" ContentType="{t}"/>"#));
        }
        ct.push_str("</Types>");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let comp = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let guardar = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("[Content_Types].xml", comp).map_err(|e| e.to_string())?;
            z.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;
            for (r, d) in &self.partes {
                // Las imágenes ya van comprimidas: guardarlas tal cual es más rápido.
                let ya = r.ends_with(".png") || r.ends_with(".jpeg") || r.ends_with(".jpg") || r.ends_with(".gif");
                z.start_file(r.as_str(), if ya { guardar } else { comp }).map_err(|e| e.to_string())?;
                z.write_all(d).map_err(|e| e.to_string())?;
            }
            z.finish().map_err(|e| e.to_string())?;
        }
        Ok(buf.into_inner())
    }
}

/// Un archivo de relaciones.
#[derive(Default)]
pub struct Relaciones {
    v: Vec<(String, String, String, bool)>,
}

impl Relaciones {
    /// Añade una relación y devuelve su id (`rIdN`).
    pub fn nueva(&mut self, tipo: &str, destino: &str, externa: bool) -> String {
        if let Some(r) = self.v.iter().find(|r| r.1 == tipo && r.2 == destino) {
            return r.0.clone();
        }
        let id = format!("rId{}", self.v.len() + 1);
        self.v.push((id.clone(), tipo.to_string(), destino.to_string(), externa));
        id
    }

    pub fn xml(&self) -> String {
        let mut s = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
        for (id, t, d, e) in &self.v {
            s.push_str(&format!(
                r#"<Relationship Id="{id}" Type="{t}" Target="{}"{}/>"#,
                crate::esc(d),
                if *e { r#" TargetMode="External""# } else { "" }
            ));
        }
        s.push_str("</Relationships>");
        s
    }
}

pub const R_DOC: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
pub const R_IMAGEN: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
pub const R_ENLACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
pub const R_ESTILOS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
pub const R_CORE: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
pub const R_APP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";

/// `docProps/core.xml` y `docProps/app.xml`.
pub fn propiedades(p: &mut Paquete, rels: &mut Relaciones, titulo: Option<&str>, autor: Option<&str>) {
    let core = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>"#,
        crate::esc(titulo.unwrap_or("")),
        crate::esc(autor.unwrap_or(""))
    );
    p.parte("docProps/core.xml", Some("application/vnd.openxmlformats-package.core-properties+xml"), core);
    let app = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Universal Converter PROMAX</Application></Properties>"#;
    p.parte("docProps/app.xml", Some("application/vnd.openxmlformats-officedocument.extended-properties+xml"), app);
    rels.nueva(R_CORE, "docProps/core.xml", false);
    rels.nueva(R_APP, "docProps/app.xml", false);
}

/// La extensión de una imagen por sus bytes.
pub fn ext_imagen(b: &[u8]) -> &'static str {
    match ucx_pdf::escribir::tipo_imagen(b) {
        "jpeg" => "jpeg",
        "gif" => "gif",
        "bmp" => "bmp",
        "tiff" => "tiff",
        "emf" => "emf",
        "wmf" => "wmf",
        "svg" => "svg",
        _ => "png",
    }
}
