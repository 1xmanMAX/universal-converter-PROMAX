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
    pdf_a_png_con(bytes, paginas, ppp, transparente, None)
}

/// Lo más grande que se pinta una página: el rasterizador trabaja con teselas de 16 bits, y una
/// hoja de 5 m a 150 ppp serían gigas de memoria. Una página enorme se pinta reducida.
const MAX_LADO_PX: f32 = 12_000.0;
const MAX_PIXELES: f32 = 60_000_000.0;

/// Como [`pdf_a_png`], con la contraseña de un PDF cifrado.
pub fn pdf_a_png_con(bytes: &[u8], paginas: &[usize], ppp: f32, transparente: bool, contrasena: Option<&str>) -> Result<Vec<Vec<u8>>, String> {
    let datos = Arc::new(bytes.to_vec());
    let pdf = match contrasena {
        Some(c) => Pdf::new_with_password(datos, c),
        None => Pdf::new(datos),
    }
    .map_err(|e| format!("PDF no válido o cifrado: {e:?}"))?;
    let cache = RenderCache::new();
    let mut out = Vec::new();
    for (i, p) in pdf.pages().iter().enumerate() {
        if !paginas.is_empty() && !paginas.contains(&i) {
            continue;
        }
        let (w, h) = p.render_dimensions();
        let (w, h) = (w.max(1.0), h.max(1.0));
        let mut escala = ppp.clamp(1.0, 2400.0) / 72.0;
        escala = escala.min(MAX_LADO_PX / w).min(MAX_LADO_PX / h).min((MAX_PIXELES / (w * h)).sqrt());
        // Al menos un píxel por lado.
        escala = escala.max((1.0 / w).max(1.0 / h));
        if w * escala > 65_000.0 || h * escala > 65_000.0 {
            return Err(format!("la página {} es demasiado desproporcionada para pintarla ({w:.0} × {h:.0} pt)", i + 1));
        }
        // hayro trunca el tamaño en píxeles (612 pt a 100 ppp daban 849 px en vez de 850): cada eje
        // se lleva a su número entero de píxeles redondeado, con un pelo de margen para el truncado.
        let (ex, ey) = (((w * escala).round().max(1.0) + 1e-3) / w, ((h * escala).round().max(1.0) + 1e-3) / h);
        let ajustes = PixmapSettings { x_scale: ex, y_scale: ey, bg_color: if transparente { TRANSPARENT } else { WHITE } };
        let px = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(p, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &ajustes)))
            .map_err(|_| format!("no se pudo pintar la página {}", i + 1))?;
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
