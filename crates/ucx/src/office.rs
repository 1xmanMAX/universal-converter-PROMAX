//! **Word y PowerPoint maquetados** con el motor de PixPin (`pixpin-office`) y medidos con las
//! letras del conversor: el resultado son las hojas tal como las imprime Word o las proyecta
//! PowerPoint.

use std::sync::Arc;

use pixpin_office::{Documento, Tipo};
use ucx_fuentes::Libreria;
use ucx_modelo::{Hojas, Meta, Origen};

use crate::Error;

/// Lo más que se maqueta de un documento: un valor absurdo en un estilo (un tamaño de letra o
/// un espacio de kilómetros) no debe convertir unas pocas KB en cientos de miles de hojas.
const MAX_PAGINAS: usize = 10_000;

pub fn maquetar(bytes: &[u8], tipo: Tipo, lib: &Libreria) -> Result<Hojas, Error> {
    let mut d = Documento::de_bytes(Arc::from(bytes), Some(tipo)).map_err(|e| Error::Lectura(e.to_string()))?;
    // Se maqueta en orden y perezosamente hasta el tope de páginas (no `maquetar_todo`).
    let mut paginas = Vec::new();
    let mut n = 0;
    while let Some(p) = d.pagina(n, lib) {
        paginas.push(p);
        n += 1;
        if n >= MAX_PAGINAS {
            break;
        }
    }
    let meta = Meta { titulo: titulo_de(bytes), ..Default::default() };
    Ok(Hojas {
        paginas,
        recursos: d.recursos(),
        meta,
        origen: if tipo == Tipo::Word { Origen::Word } else { Origen::Diapositivas },
    })
}

/// El título de `docProps/core.xml`.
fn titulo_de(bytes: &[u8]) -> Option<String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut s = String::new();
    z.by_name("docProps/core.xml").ok()?.read_to_string(&mut s).ok()?;
    let i = s.find("<dc:title>")? + 10;
    let f = s[i..].find("</dc:title>")? + i;
    let t = s[i..f].trim();
    (!t.is_empty()).then(|| t.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">"))
}
