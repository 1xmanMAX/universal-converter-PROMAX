//! **Planos de AutoCAD**: DWG y DXF (ASCII y binario) a hojas vectoriales (→ PDF, SVG, PNG), a
//! un visor web de un solo archivo y a DXF.
//!
//! ```text
//!   DWG ─┐  acadrust            escena (vectores: Bézier,          ┌─► Hojas → PDF / SVG / PNG
//!        ├──────────► documento ─► rellenos con agujeros, textos) ─┼─► visor HTML (capas, medir)
//!   DXF ─┘  (ASCII y binario)                                      └─► DXF (de un DWG)
//! ```
//!
//! Reutiliza la lectura de planos de **PixPin Android** (`herramientas/pixpin-cad-android`):
//! el recorrido de bloques con su OCS, MINSERT y colores por capa y por bloque, los textos (TEXT,
//! MTEXT con su formato, atributos) con las fuentes SHX de Hershey, el dibujo de reserva de los
//! objetos de otras aplicaciones (proxy) y la idea de su página del plano. Lo que allí se trocea
//! en triángulos para OpenGL aquí se queda en vectores: arcos, círculos, elipses y *bulges* como
//! curvas de Bézier, sombreados lisos como rellenos con sus islas y con patrón como rayas
//! recortadas, tipos de línea con sus rayas y grosores de línea en puntos.
//!
//! La lectura es de `acadrust` (crates.io), el mismo código que el `opencadcodec` que usa PixPin, y de
//! `lector-cad` (vendor/lector-cad, el lector propio de PinDesk) para los sólidos ACIS y para los planos
//! que `acadrust` no abre ([`lcad`]).

pub mod escena;
pub mod geom;
mod hojas;
pub mod lcad;
mod leer;
mod proxy;
pub mod shx;
mod sombreado;
pub mod texto;
mod visor;

pub use acadrust;
pub use lector_cad;
pub use escena::{CapaCad, ColorCad, Escena, Forma, Presentacion, Primitiva, TextoCad, Ventana};
pub use hojas::a_hojas;
pub use leer::{es_dwg, es_dxf};
pub use visor::a_html;

use acadrust::CadDocument;

/// Qué lector abrió el plano.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lector {
    #[default]
    /// `acadrust` (y, si el plano tiene sólidos ACIS, estos de `lector-cad`).
    Acadrust,
    /// `lector-cad` entero (lo que `acadrust` no pudo abrir).
    LectorCad,
}

/// Un plano leído: el documento (para volver a escribirlo) y lo que se pinta de él.
pub struct Dibujo {
    /// El documento de `acadrust`, si lo abrió él.
    pub doc: Option<CadDocument>,
    /// El plano de `lector-cad`, si se leyó con él (todo el plano, o solo para los sólidos ACIS).
    pub lc: Option<lector_cad::Dibujo>,
    pub lector: Lector,
    /// El nombre del fichero (sin carpeta), si se sabe.
    pub nombre: Option<String>,
    pub capas: Vec<CapaCad>,
    /// El espacio modelo.
    pub modelo: Escena,
    /// Las presentaciones (espacio papel) que tienen algo, en el orden de sus pestañas.
    pub presentaciones: Vec<Presentacion>,
    /// `$INSUNITS` (0 sin unidades, 1 pulgadas, 2 pies, 4 mm, 5 cm, 6 m…).
    pub unidades: i16,
    /// Lo que no se pudo dibujar (tipo → cuántos).
    pub sin_dibujar: std::collections::BTreeMap<String, usize>,
}

impl Dibujo {
    /// Milímetros por unidad del plano, si las unidades se conocen.
    pub fn mm_por_unidad(&self) -> Option<f64> {
        mm_por_unidad(self.unidades)
    }

    /// Si una capa se ve (encendida y sin congelar).
    pub fn capa_visible(&self, i: u32) -> bool {
        self.capas.get(i as usize).is_none_or(|c| c.visible)
    }
}

/// Milímetros de una unidad de `$INSUNITS`.
pub fn mm_por_unidad(u: i16) -> Option<f64> {
    Some(match u {
        1 => 25.4,
        2 => 304.8,
        3 => 1_609_344.0,
        4 => 1.0,
        5 => 10.0,
        6 => 1000.0,
        7 => 1_000_000.0,
        8 => 25.4e-6,
        9 => 25.4e-3,
        10 => 914.4,
        14 => 100.0,
        _ => return None,
    })
}

/// Cómo se pone el plano en hojas.
#[derive(Debug, Clone)]
pub struct OpcionesPlano {
    /// Tamaño de la hoja del modelo en mm (ancho, alto). Por defecto A3 apaisado.
    pub hoja_mm: (f64, f64),
    /// Margen en mm.
    pub margen_mm: f64,
    /// Con cajetín (nombre del fichero, escala, unidades) abajo.
    pub cajetin: bool,
    /// Escala 1:N fija para el modelo (si no, la normalizada que quepa).
    pub escala: Option<f64>,
    /// Todo en negro (como `monochrome.ctb`).
    pub monocromo: bool,
    /// Grosor en mm de lo que tiene el grosor «por defecto».
    pub grosor_defecto_mm: f32,
    /// Con los grosores de línea del plano (si no, todo con el de por defecto).
    pub grosores: bool,
    /// Una hoja por presentación con ventanas (además del modelo).
    pub presentaciones: bool,
    /// El modelo aunque haya presentaciones.
    pub modelo: bool,
    /// Los textos SHX como texto (Arial Narrow, se puede buscar y copiar) en vez de trazos.
    pub shx_como_texto: bool,
}

impl Default for OpcionesPlano {
    fn default() -> Self {
        Self {
            hoja_mm: (420.0, 297.0),
            margen_mm: 10.0,
            cajetin: true,
            escala: None,
            monocromo: false,
            grosor_defecto_mm: 0.18,
            grosores: true,
            presentaciones: true,
            modelo: true,
            shx_como_texto: false,
        }
    }
}

/// Opciones de lectura.
#[derive(Debug, Clone, Default)]
pub struct OpcionesLectura {
    /// Los textos SHX como texto TrueType en vez de trazos.
    pub shx_como_texto: bool,
    /// Leer con un lector en concreto (para comparar); `None` = el orden de [`leer_con`].
    pub forzar: Option<Lector>,
}

/// **Lee un DWG o un DXF** (ASCII o binario; se reconoce por el contenido).
pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Dibujo, String> {
    leer_con(bytes, nombre, &OpcionesLectura::default())
}

/// [`leer`] con opciones.
///
/// Primero `acadrust` (su escena tiene curvas de verdad, MTEXT con su formato, tipos de línea y
/// sombreados como en AutoCAD); si el plano tiene sólidos o superficies ACIS, que `acadrust` no
/// dibuja, se añaden desde `lector-cad` ([`lcad::acis`]). Si `acadrust` no lo abre o se cae, el plano
/// entero sale de `lector-cad` ([`lcad::dibujo`]). Ver la comparación en `docs/formatos-de-pixpin.md`.
pub fn leer_con(
    bytes: &[u8],
    nombre: Option<&str>,
    op: &OpcionesLectura,
) -> Result<Dibujo, String> {
    let nombre = nombre.map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).to_string());
    if op.forzar == Some(Lector::LectorCad) {
        return Ok(desde_lector_cad(lcad::abrir(bytes)?, nombre, op));
    }
    let por_acadrust = leer::documento(bytes).and_then(|doc| {
        // Que un plano roto no tumbe al que llama: el recorrido va protegido.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            construir(doc, nombre.clone(), op)
        }))
        .map_err(|e| {
            e.downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "el plano no se pudo recorrer".into())
        })
    });
    match por_acadrust {
        Ok(mut d) => {
            // Abierto pero vacío (algún DXF R14 que `acadrust` no entiende): si `lector-cad` ve algo, ese.
            if op.forzar.is_none()
                && d.modelo.prims.is_empty()
                && d.presentaciones.is_empty()
                && let Ok(lc) = lcad::abrir(bytes)
                && !lc.modelo().is_empty()
            {
                return Ok(desde_lector_cad(lc, nombre, op));
            }
            if op.forzar.is_none() && d.sin_dibujar.keys().any(|k| es_acis(k)) {
                anadir_acis(&mut d, bytes);
            }
            Ok(d)
        }
        Err(e) => {
            let lc = lcad::abrir(bytes).map_err(|e2| {
                if es_dwg(bytes) || es_dxf(bytes) {
                    format!("{e2} (acadrust tampoco: {e})")
                } else {
                    e
                }
            })?;
            Ok(desde_lector_cad(lc, nombre, op))
        }
    }
}

/// Los tipos de entidad con un modelo ACIS (que `acadrust` no dibuja).
fn es_acis(tipo: &str) -> bool {
    let t = tipo.to_ascii_uppercase();
    matches!(t.as_str(), "3DSOLID" | "REGION" | "BODY" | "SOLID3D") || t.ends_with("SURFACE")
}

/// Añade al modelo los sólidos ACIS de `lector-cad` (en alambre) y los quita de «sin dibujar».
fn anadir_acis(d: &mut Dibujo, bytes: &[u8]) {
    let Ok(lc) = lcad::abrir(bytes) else { return };
    let mut indice: std::collections::HashMap<String, u32> =
        d.capas.iter().enumerate().map(|(i, c)| (c.nombre.to_lowercase(), i as u32)).collect();
    let capas_lc = lcad::capas(&lc);
    let mut nuevas = Vec::new();
    let base = d.capas.len() as u32;
    let mut capa = |n: &str| -> u32 {
        if let Some(i) = indice.get(&n.to_lowercase()) {
            return *i;
        }
        let i = base + nuevas.len() as u32;
        if let Some(c) = capas_lc.iter().find(|c| c.nombre == n) {
            nuevas.push(c.clone());
        }
        indice.insert(n.to_lowercase(), i);
        i
    };
    let prims = lcad::acis(&lc, &mut capa);
    d.capas.extend(nuevas);
    if prims.is_empty() {
        return;
    }
    for p in &prims {
        d.modelo.caja = Some(geom::unir(d.modelo.caja, p.caja));
    }
    d.modelo.prims.extend(prims);
    d.sin_dibujar.retain(|k, _| !es_acis(k));
    d.lc = Some(lc);
}

/// El plano entero con `lector-cad`.
fn desde_lector_cad(lc: lector_cad::Dibujo, nombre: Option<String>, op: &OpcionesLectura) -> Dibujo {
    let mut fuentes = texto::Fuentes::nuevo();
    fuentes.shx_como_texto = op.shx_como_texto;
    let (capas, modelo, presentaciones, sin_dibujar) = lcad::dibujo(&lc, &mut fuentes);
    Dibujo {
        doc: None,
        unidades: lc.cabecera.insunits,
        lc: Some(lc),
        lector: Lector::LectorCad,
        nombre,
        capas,
        modelo,
        presentaciones,
        sin_dibujar,
    }
}

fn construir(doc: CadDocument, nombre: Option<String>, op: &OpcionesLectura) -> Dibujo {
    let mut fuentes = texto::Fuentes::nuevo();
    fuentes.shx_como_texto = op.shx_como_texto;
    let (capas, modelo, presentaciones, sin_dibujar) = {
        let mut c = escena::Convertidor::nuevo(&doc, fuentes);
        let modelo = c.modelo();
        let mut presentaciones = Vec::new();
        let mut lista: Vec<(i16, String, String, Option<[f64; 2]>)> = Vec::new();
        for o in doc.objects.values() {
            if let acadrust::objects::ObjectType::Layout(l) = o {
                if l.name.eq_ignore_ascii_case("model") {
                    continue;
                }
                let Some(br) = doc
                    .block_records
                    .iter()
                    .find(|b| b.handle == l.block_record)
                else {
                    continue;
                };
                if br.name.eq_ignore_ascii_case("*model_space") {
                    continue;
                }
                let papel = (l.paper_width > 0.0 && l.paper_height > 0.0).then(|| {
                    if l.plot_rotation % 2 == 1 {
                        [l.paper_height, l.paper_width]
                    } else {
                        [l.paper_width, l.paper_height]
                    }
                });
                lista.push((l.tab_order, l.name.clone(), br.name.clone(), papel));
            }
        }
        lista.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (orden, nombre, bloque, papel) in lista {
            let (escena, ventanas) = c.papel(&bloque);
            if escena.prims.is_empty() && ventanas.is_empty() {
                continue;
            }
            presentaciones.push(Presentacion {
                nombre,
                orden,
                papel,
                escena,
                ventanas,
            });
        }
        (c.capas, modelo, presentaciones, c.sin_dibujar)
    };
    let unidades = doc.header.insertion_units;
    Dibujo {
        doc: Some(doc),
        lc: None,
        lector: Lector::Acadrust,
        nombre,
        capas,
        modelo,
        presentaciones,
        unidades,
        sin_dibujar,
    }
}

/// **El plano como DXF ASCII** (R2013 o la versión del plano si es más nueva): sirve para pasar un
/// DWG a algo que abre cualquier programa de CAD. Lo escribe `acadrust`, como en PixPin; si el plano
/// lo abrió `lector-cad`, sale en DXF R12 (`lector_cad::escribir`).
pub fn a_dxf(d: &Dibujo) -> Result<String, String> {
    let Some(doc) = &d.doc else {
        let lc = d.lc.as_ref().ok_or("el plano no tiene documento")?;
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lector_cad::escribir::a_dxf_r12(lc)))
            .map_err(|_| "el escritor de DXF se cayó".to_string());
    };
    let b = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        acadrust::DxfWriter::new(doc).write_to_vec()
    }))
    .map_err(|_| "el escritor de DXF se cayó".to_string())?
    .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}
