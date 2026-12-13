//! **PDF → PNG** (vistas previas, comprobaciones, PDF → PNG, y para llevar a Word o PowerPoint como imagen lo
//! vectorial que no tiene equivalente editable).
//!
//! Dos motores, elegidos página a página (medidos en dic-2026 contra `pdftoppm` (poppler) y MuPDF en 91 PDFs a 100 ppp:
//! diferencia media por píxel frente a poppler 3,7 hayro y 4,3 el propio; frente a MuPDF 2,5 y 3,3; sin cuelgues ni
//! pánicos en ninguno; hayro algo más rápido y con menos memoria):
//!
//! * **hayro**: el principal. Se parece algo más a poppler y a MuPDF en lo normal (texto, imágenes, transparencias), y
//!   el propio tiene fallos que hayro no (una máscara de imagen rellena con un patrón sale gris, las máscaras ampliadas
//!   salen pixeladas, las líneas de grosor 0 casi no se ven).
//! * **El propio de PinDesk** (`pixpinpdf::dibujo`, de `vendor/lector-pdf`): para las páginas con **anotaciones o campos
//!   de formulario sin apariencia** (sin `/AP`, o con `/NeedAppearances`), que poppler pinta generándola y hayro deja en
//!   blanco (un formulario relleno salía vacío); y de red si hayro falla, entra en pánico o le sale la página en blanco.
//!   Si el propio avisa de que algo no lo supo pintar (una imagen, una fuente, un límite), se vuelve a hayro.
//!
use std::cell::OnceCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::{TRANSPARENT, WHITE};
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use pixpinpdf::Documento;
use pixpinpdf::dibujo::lista::aviso;

use ucx_fuentes::Libreria;
use ucx_modelo::{Elemento, Hojas, Meta, Origen, Pagina, Rect, Recursos};

/// Qué motor pinta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Motor {
    /// Página a página, el que mejor la pinta (lo normal; ver arriba).
    #[default]
    Auto,
    /// Solo el propio de PinDesk.
    Propio,
    /// Solo hayro.
    Hayro,
}

/// Las páginas pedidas (desde 0; vacío = todas) a PNG, a `ppp` puntos por pulgada.
pub fn pdf_a_png(bytes: &[u8], paginas: &[usize], ppp: f32, transparente: bool) -> Result<Vec<Vec<u8>>, String> {
    pdf_a_png_con(bytes, paginas, ppp, transparente, None)
}

/// Lo más grande que se pinta una página: una hoja de 5 m a 150 ppp serían gigas de memoria. Una página enorme se
/// pinta reducida.
const MAX_LADO_PX: f32 = 12_000.0;
const MAX_PIXELES: f32 = 60_000_000.0;

/// Como [`pdf_a_png`], con la contraseña de un PDF cifrado.
pub fn pdf_a_png_con(bytes: &[u8], paginas: &[usize], ppp: f32, transparente: bool, contrasena: Option<&str>) -> Result<Vec<Vec<u8>>, String> {
    pdf_a_png_motor(bytes, paginas, ppp, transparente, contrasena, Motor::Auto)
}

/// Los dos motores, abiertos la primera vez que hacen falta.
struct Motores<'a> {
    bytes: &'a [u8],
    contrasena: Option<&'a str>,
    propio: OnceCell<Option<Documento>>,
    hayro: OnceCell<Result<Pdf, String>>,
}

impl<'a> Motores<'a> {
    fn propio(&self) -> Option<&Documento> {
        self.propio
            .get_or_init(|| {
                let (b, c) = (self.bytes.to_vec(), self.contrasena.map(str::as_bytes));
                catch_unwind(AssertUnwindSafe(|| {
                    let d = Documento::desde_bytes(b, c).ok()?;
                    // Cifrado sin la contraseña buena: no hay nada que pintar (hayro dirá por qué).
                    (!d.necesita_clave && d.num_paginas() > 0).then_some(d)
                }))
                .ok()
                .flatten()
            })
            .as_ref()
    }

    fn hayro(&self) -> Result<&Pdf, String> {
        self.hayro
            .get_or_init(|| {
                let datos = Arc::new(self.bytes.to_vec());
                let c = self.contrasena;
                catch_unwind(AssertUnwindSafe(|| match c {
                    Some(c) => Pdf::new_with_password(datos, c),
                    None => Pdf::new(datos),
                }))
                .map_err(|_| "PDF no válido".to_string())
                .and_then(|r| r.map_err(|e| format!("PDF no válido o cifrado: {e:?}")))
            })
            .as_ref()
            .map_err(|e| e.clone())
    }
}

/// Como [`pdf_a_png_con`], eligiendo el motor.
pub fn pdf_a_png_motor(bytes: &[u8], paginas: &[usize], ppp: f32, transparente: bool, contrasena: Option<&str>, motor: Motor) -> Result<Vec<Vec<u8>>, String> {
    let m = Motores { bytes, contrasena, propio: OnceCell::new(), hayro: OnceCell::new() };
    let n = match motor {
        Motor::Hayro => m.hayro()?.pages().len(),
        _ => match m.propio().map(|d| d.num_paginas()) {
            Some(n) => n,
            None if motor == Motor::Propio => return Err("PDF no válido o cifrado (motor propio)".into()),
            None => m.hayro()?.pages().len(),
        },
    };
    let lista: Vec<usize> = if paginas.is_empty() { (0..n).collect() } else { paginas.iter().copied().filter(|&i| i < n).collect() };
    // La caché de hayro (fuentes, glifos) se comparte entre las páginas del documento.
    let cache = RenderCache::new();
    let mut out = Vec::with_capacity(lista.len());
    for i in lista {
        out.push(pintar_pagina(&m, &cache, i, ppp, transparente, motor)?);
    }
    Ok(out)
}

fn pintar_pagina<'p>(m: &'p Motores, cache: &RenderCache<'p>, i: usize, ppp: f32, transparente: bool, motor: Motor) -> Result<Vec<u8>, String> {
    let hayro = || pintar_hayro(m.hayro()?, cache, i, ppp, transparente);
    let propio = || match m.propio() {
        Some(d) => pintar_propio(d, i, ppp, transparente),
        None => Err("PDF no válido o cifrado".into()),
    };
    match motor {
        Motor::Hayro => return hayro().map(|h| h.png),
        Motor::Propio => return propio().map(|p| p.png),
        Motor::Auto => {}
    }
    // Anotaciones sin apariencia: solo el propio las genera (como poppler).
    if m.propio().is_some_and(|d| catch_unwind(AssertUnwindSafe(|| sin_apariencia(d, i))).unwrap_or(false)) {
        match propio() {
            Ok(p) if p.avisos & AVISOS_RED == 0 && !p.en_blanco => return Ok(p.png),
            Ok(p) => return Ok(match hayro() {
                Ok(h) if !h.en_blanco => h.png,
                _ => p.png,
            }),
            Err(_) => {}
        }
    }
    match hayro() {
        Ok(h) if !h.en_blanco => Ok(h.png),
        // En blanco: si el propio pinta algo, el suyo.
        Ok(h) => Ok(match propio() {
            Ok(p) if !p.en_blanco => p.png,
            _ => h.png,
        }),
        Err(e) => propio().map(|p| p.png).map_err(|_| e),
    }
}

/// Los avisos del motor propio que mandan a probar con hayro: algo de la página no se pudo pintar.
const AVISOS_RED: u32 = aviso::IMAGEN | aviso::FUENTE | aviso::LIMITE | aviso::JPX | aviso::JBIG2;

/// Si la página `i` tiene alguna anotación visible cuya apariencia hay que generar (sin `/AP`, o un campo con
/// `/NeedAppearances`), y el propio sabe generarla. Lo mismo que mira su intérprete al pintar las anotaciones.
fn sin_apariencia(doc: &Documento, i: usize) -> bool {
    let Some(p) = doc.pagina(i) else { return false };
    let Some(annots) = doc.get(p.diccionario(), b"Annots") else { return false };
    let lista: Vec<pixpinpdf::Obj> = annots.como_lista().map(|l| l.to_vec()).unwrap_or_default();
    if lista.is_empty() {
        return false;
    }
    let acroform = doc.catalogo().and_then(|c| c.como_dicc().and_then(|c| doc.get(c, b"AcroForm")).and_then(|a| a.como_dicc().cloned()));
    let necesita = acroform.as_ref().and_then(|a| doc.get(a, b"NeedAppearances")).and_then(|o| o.como_bool()).unwrap_or(false);
    lista.iter().take(5000).any(|a| {
        let v = doc.resolver(a);
        let Some(d) = v.como_dicc() else { return false };
        let flags = doc.get(d, b"F").and_then(|o| o.como_entero()).unwrap_or(0);
        if flags & 2 != 0 || flags & 32 != 0 || matches!(d.nombre(b"Subtype"), Some(b"Popup" | b"Link")) {
            return false;
        }
        let sin_ap = doc.get(d, b"AP").and_then(|o| o.como_dicc().cloned()).is_none();
        let rehacer = d.nombre(b"Subtype") == Some(b"Widget") && necesita && !matches!(d.nombre(b"FT"), Some(b"Btn"));
        (sin_ap || rehacer) && pixpinpdf::dibujo::apariencias::generar(doc, d, acroform.as_ref()).is_some()
    })
}

/// El tamaño en píxeles de una página de `w`×`h` puntos a `ppp`, con los topes (redondeado, al menos 1 px por lado).
fn tamano_px(w: f32, h: f32, ppp: f32, pagina: usize) -> Result<(u32, u32), String> {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let mut escala = ppp.clamp(1.0, 2400.0) / 72.0;
    escala = escala.min(MAX_LADO_PX / w).min(MAX_LADO_PX / h).min((MAX_PIXELES / (w * h)).sqrt());
    escala = escala.max((1.0 / w).max(1.0 / h));
    if w * escala > 65_000.0 || h * escala > 65_000.0 {
        return Err(format!("la página {} es demasiado desproporcionada para pintarla ({w:.0} × {h:.0} pt)", pagina + 1));
    }
    Ok(((w * escala).round().max(1.0) as u32, (h * escala).round().max(1.0) as u32))
}

struct Pintada {
    png: Vec<u8>,
    avisos: u32,
    en_blanco: bool,
}

fn pintar_propio(doc: &Documento, i: usize, ppp: f32, transparente: bool) -> Result<Pintada, String> {
    let p = doc.pagina(i).ok_or_else(|| format!("no existe la página {}", i + 1))?;
    let (w, h) = p.tamano();
    let (ancho, alto) = tamano_px(w as f32, h as f32, ppp, i)?;
    let disp = [ancho as f64 / w.max(1e-6), 0.0, 0.0, alto as f64 / h.max(1e-6), 0.0, 0.0];
    let mut v = vec![0u8; ancho as usize * alto as usize * 4];
    let fondo = if transparente { None } else { Some([255, 255, 255, 255]) };
    let inf = catch_unwind(AssertUnwindSafe(|| pixpinpdf::dibujo::dibujar(doc, i, disp, ancho, alto, &mut v, fondo, None)))
        .map_err(|_| format!("no se pudo pintar la página {}", i + 1))?
        .map_err(|e| format!("no se pudo pintar la página {}: {e:?}", i + 1))?;
    let en_blanco = if transparente { v.chunks_exact(4).all(|px| px[3] == 0) } else { v.iter().all(|&b| b == 255) };
    let png = if transparente {
        // De premultiplicado (tiny-skia) a RGBA normal.
        for px in v.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        codificar_png(&v, ancho, alto, png::ColorType::Rgba)?
    } else {
        let rgb: Vec<u8> = v.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
        codificar_png(&rgb, ancho, alto, png::ColorType::Rgb)?
    };
    Ok(Pintada { png, avisos: inf.avisos, en_blanco })
}

fn codificar_png(datos: &[u8], ancho: u32, alto: u32, color: png::ColorType) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, ancho, alto);
        e.set_color(color);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(datos).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn pintar_hayro<'p>(pdf: &'p Pdf, cache: &RenderCache<'p>, i: usize, ppp: f32, transparente: bool) -> Result<Pintada, String> {
    let p = pdf.pages().get(i).ok_or_else(|| format!("no existe la página {}", i + 1))?;
    let (w, h) = p.render_dimensions();
    let (w, h) = (w.max(1.0), h.max(1.0));
    let (ancho, alto) = tamano_px(w, h, ppp, i)?;
    // hayro trunca el tamaño en píxeles (612 pt a 100 ppp daban 849 px en vez de 850): cada eje se lleva a su número
    // entero de píxeles redondeado, con un pelo de margen para el truncado.
    let (ex, ey) = ((ancho as f32 + 1e-3) / w, (alto as f32 + 1e-3) / h);
    let ajustes = PixmapSettings { x_scale: ex, y_scale: ey, bg_color: if transparente { TRANSPARENT } else { WHITE } };
    let px = catch_unwind(AssertUnwindSafe(|| render(p, cache, &InterpreterSettings::default(), &RenderSettings::default(), &ajustes)))
        .map_err(|_| format!("no se pudo pintar la página {}", i + 1))?;
    let datos = px.data_as_u8_slice();
    let en_blanco = if transparente { datos.chunks_exact(4).all(|p| p[3] == 0) } else { datos.iter().all(|&b| b == 255) };
    Ok(Pintada { png: px.into_png().map_err(|e| format!("{e:?}"))?, avisos: 0, en_blanco })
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
