//! **PDF → PNG** con el rasterizador de `hayro` (vistas previas, comprobaciones, y para llevar a
//! Word o PowerPoint como imagen lo vectorial que no tiene equivalente editable).

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::{TRANSPARENT, WHITE};
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use ucx_fuentes::Libreria;
use ucx_modelo::{Elemento, Hojas, Meta, Origen, Pagina, Rect, Recursos};

/// Las páginas pedidas (desde 0; vacío = todas) a PNG, a `ppp` puntos por pulgada.
pub fn pdf_a_png(bytes: &[u8], paginas: &[usize], ppp: f32, transparente: bool) -> Result<Vec<Vec<u8>>, String> {
    let pdf = Pdf::new(Arc::new(bytes.to_vec())).map_err(|e| format!("PDF no válido: {e:?}"))?;
    let cache = RenderCache::new();
    let escala = ppp / 72.0;
    let ajustes = PixmapSettings { x_scale: escala, y_scale: escala, bg_color: if transparente { TRANSPARENT } else { WHITE } };
    let mut out = Vec::new();
    for (i, p) in pdf.pages().iter().enumerate() {
        if !paginas.is_empty() && !paginas.contains(&i) {
            continue;
        }
        let px = render(p, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &ajustes);
        out.push(px.into_png().map_err(|e| format!("{e:?}"))?);
    }
    Ok(out)
}

/// Unos elementos (de la hoja, en sus coordenadas) recortados a `caja`, como PNG transparente.
pub fn elementos_a_png(els: &[Elemento], caja: Rect, recursos: &Arc<Recursos>, lib: &Libreria, ppp: f32) -> Option<Vec<u8>> {
    let mut p = Pagina { ancho: caja.ancho.max(1.0), alto: caja.alto.max(1.0), numero: 1, ..Default::default() };
    for e in els {
        let mut e = e.clone();
        e.trasladar(-caja.x, -caja.y);
        p.elementos.push(e);
    }
    let h = Hojas { paginas: vec![Arc::new(p)], recursos: recursos.clone(), meta: Meta::default(), origen: Origen::Otro };
    let pdf = crate::hojas_a_pdf(&h, lib).ok()?;
    pdf_a_png(&pdf, &[0], ppp, true).ok()?.into_iter().next()
}
