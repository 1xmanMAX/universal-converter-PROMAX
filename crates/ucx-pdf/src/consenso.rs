//! **Segunda opinión al leer un PDF**: el lector propio de PinDesk (`vendor/lector-pdf`, lib `pixpinpdf`) junto a
//! hayro.
//!
//! hayro sigue siendo el lector principal (dibuja todo: glifos con su letra y color, caminos, imágenes). El propio solo
//! interpreta el texto (posición, tamaño, Unicode, nombre de la fuente), es barato y tiene su propio manejo de fuentes,
//! CMaps, codificaciones, cifrado y reconstrucción del índice. Se consulta **solo cuando hace falta**:
//!
//! 1. **Rescate del documento**: hayro no lo abre (error, cifrado que no sabe, índice roto) → las hojas salen del
//!    propio, solo con su texto.
//! 2. **Rescate de la página**: hayro entra en pánico al pintarla o no saca ni un glifo y el propio sí encuentra texto
//!    (al menos [`MIN_LETRAS`] letras o cifras) → los glifos de esa página salen del propio (los caminos e imágenes de
//!    hayro se quedan).
//! 3. **Reparación del Unicode**: la página tiene glifos **malos** según hayro ([`calidad`]: vacíos, U+FFFD, de uso
//!    privado o de control). Para cada uno se busca el glifo del propio en el mismo sitio ([`Indice::buscar`]: origen a
//!    menos de [`TOLERANCIA`] pt y tamaño a menos de un 15 %) y se decide con [`elegir`]: si el del propio es bueno
//!    (y no es una palabra entera de `/ActualText`), el del propio; si no, el de hayro.
//!
//! **Por qué solo los malos** (medido en el corpus con `UCX_PDF_CONSENSO=siempre`): cuando los dos dan un carácter
//! imprimible y discrepan (≈ 360 glifos en bert, ieee, llama, lora y paper), **acierta hayro en todos**: son fuentes
//! TeX (CMMI, CMSY) sin `ToUnicode` cuya codificación propia está en el programa de la fuente, que hayro lee y el
//! propio no (da «;» por «,», «2» por «∈», «j» por «|»). Por lo mismo, cuando hayro no tiene Unicode y toma el código
//! como WinAnsi ([`Calidad::Adivinada`]), el propio no sabe más (usa la misma tabla o ninguna): manda hayro.
//!
//! Los espacios entre palabras y el orden de lectura siguen siendo los de hayro + `analisis`: medidos contra
//! `pdftotext`, las palabras pegadas o partidas por el lector son ≤ 0,15 % en los dos (bert: 15 frente a 10 de 9842;
//! llama: 6 frente a 0 de 14041), así que mezclarlos no se nota y no se hace.
//!
//! Variables de entorno (para medir; no hacen falta en uso normal):
//! * `UCX_PDF_CONSENSO=no` apaga la segunda opinión; `=siempre` la consulta en todas las páginas (repara también los
//!   glifos «buenos» de hayro en los que discrepan, solo para medir: [`Modo::Siempre`]).
//! * `UCX_PDF_CONSENSO_INFORME=1` escribe en stderr cuántas páginas se consultaron y cuántos glifos se repararon.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use pixpinpdf::Documento;
use pixpinpdf::texto::interprete::{GlifoEnPagina, glifos_de_pagina};

/// Distancia máxima (pt) entre los orígenes de dos glifos para tenerlos por el mismo.
pub const TOLERANCIA: f32 = 0.6;
/// Letras o cifras que debe tener el propio en una página sin glifos de hayro para rescatarla.
pub const MIN_LETRAS: usize = 3;

/// Cuándo consultar al segundo lector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// Nunca (como antes).
    No,
    /// Solo si hayro falla o hay glifos dudosos (lo normal).
    Auto,
    /// En todas las páginas (para medir cuánto discrepan).
    Siempre,
}

pub fn modo() -> Modo {
    static M: OnceLock<Modo> = OnceLock::new();
    *M.get_or_init(|| match std::env::var("UCX_PDF_CONSENSO").as_deref() {
        Ok("no") | Ok("0") => Modo::No,
        Ok("siempre") | Ok("todo") => Modo::Siempre,
        _ => Modo::Auto,
    })
}

/// Lo bien que sabe hayro el carácter de un glifo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Calidad {
    /// Viene de `ToUnicode`, de la codificación o del nombre del glifo, y es imprimible.
    Buena,
    /// Sin `ToUnicode` ni nombre: el código tomado como WinAnsi (acierta en muchas fuentes simples, no en todas).
    Adivinada,
    /// Vacío, U+FFFD, de uso privado o de control: seguro que no es el texto.
    Mala,
}

/// La calidad de un texto de glifo (ya normalizado: ligaduras abiertas, los de Symbol de uso privado traducidos).
pub fn calidad(s: &str) -> Calidad {
    if s.is_empty() || s.chars().any(caracter_malo) { Calidad::Mala } else { Calidad::Buena }
}

fn caracter_malo(c: char) -> bool {
    matches!(c as u32, 0xFFFD | 0xFFFE | 0xFFFF | 0xE000..=0xF8FF | 0xF0000..=0x10FFFF) || (c.is_control() && c != ' ')
}

/// Qué texto se queda un glifo de hayro (`h`, de calidad `ch`) si el propio da `p` en el mismo sitio. `None`: el de
/// hayro. Con `siempre` (solo para medir) se cuentan las discrepancias entre dos caracteres buenos.
pub fn elegir(h: &str, ch: Calidad, p: &str, siempre: bool) -> Option<String> {
    // El propio con `/ActualText` pone la palabra entera en el primer glifo y deja vacíos los demás: eso no se mezcla
    // glifo a glifo. Una ligadura abierta («ffi») sí cabe.
    if calidad(p) != Calidad::Buena || p.chars().count() > 3 || p.trim().is_empty() {
        return None;
    }
    if detallar() && ch == Calidad::Mala && p != h {
        eprintln!("consenso: reparado hayro={h:?} propio={p:?}");
    }
    match ch {
        Calidad::Mala => Some(p.to_string()),
        // Los dos con un carácter de verdad: solo se mide (en modo «siempre»); hayro se queda.
        Calidad::Buena | Calidad::Adivinada if siempre && p != h => {
            DISCREPAN.fetch_add(1, Ordering::Relaxed);
            if detallar() {
                eprintln!("consenso: discrepan hayro={h:?} propio={p:?}");
            }
            None
        }
        _ => None,
    }
}

/// `/ActualText` (14.9.4): si el glifo del propio en el sitio de uno de hayro lleva texto de un `/ActualText`, ese
/// texto manda (hayro no lee las marcas de contenido). El primer glifo del tramo lleva todo el texto y los demás quedan
/// vacíos, así que la palabra sale una vez. `None`: nada que cambiar.
pub fn texto_actual(h: &str, a: &GlifoAjeno) -> Option<String> {
    if !a.actual || a.texto == h || a.texto.chars().any(caracter_malo) {
        return None;
    }
    Some(a.texto.clone())
}

/// Un glifo del segundo lector, ya en el espacio de la hoja (puntos desde arriba a la izquierda).
#[derive(Debug, Clone)]
pub struct GlifoAjeno {
    pub texto: String,
    pub x: f32,
    pub y: f32,
    pub tam: f32,
    /// Avance a lo largo de la línea base.
    pub ancho: f32,
    /// Ángulo de la línea base (radianes).
    pub angulo: f32,
    pub fuente: Arc<str>,
    pub negrita: bool,
    pub invisible: bool,
    /// Su texto sale de un `/ActualText` (ver [`texto_actual`]).
    pub actual: bool,
}

impl From<&GlifoEnPagina> for GlifoAjeno {
    fn from(g: &GlifoEnPagina) -> Self {
        let (dx, dy) = (g.fx - g.ox, g.fy - g.oy);
        GlifoAjeno {
            texto: g.texto.clone(),
            x: g.ox as f32,
            y: g.oy as f32,
            tam: g.tam as f32,
            ancho: (dx * dx + dy * dy).sqrt() as f32,
            angulo: dy.atan2(dx) as f32,
            fuente: g.fuente.clone(),
            negrita: g.negrita,
            invisible: g.invisible,
            actual: g.actual,
        }
    }
}

/// Los glifos de una página del segundo lector, ordenados por `y` para buscar por posición.
pub struct Indice {
    glifos: Vec<GlifoAjeno>,
    /// Índices en `glifos`, por `y` creciente.
    por_y: Vec<usize>,
}

impl Indice {
    pub fn nuevo(glifos: Vec<GlifoAjeno>) -> Indice {
        let mut por_y: Vec<usize> = (0..glifos.len()).collect();
        por_y.sort_by(|&a, &b| glifos[a].y.total_cmp(&glifos[b].y));
        Indice { glifos, por_y }
    }

    pub fn glifos(&self) -> &[GlifoAjeno] {
        &self.glifos
    }

    /// Si algún glifo lleva texto de un `/ActualText`.
    pub fn con_actual(&self) -> bool {
        self.glifos.iter().any(|g| g.actual)
    }

    /// Letras y cifras visibles (para saber si una página tiene texto de verdad).
    pub fn letras(&self) -> usize {
        self.glifos.iter().map(|g| g.texto.chars().filter(|c| c.is_alphanumeric()).count()).sum()
    }

    /// El glifo del segundo lector en el origen (`x`, `y`) con tamaño `tam`: el más cercano a menos de [`TOLERANCIA`]
    /// y con un tamaño que no difiera más de un 15 %.
    pub fn buscar(&self, x: f32, y: f32, tam: f32) -> Option<&GlifoAjeno> {
        self.buscar_indice(x, y, tam).map(|i| &self.glifos[i])
    }

    /// Como [`Indice::buscar`], pero su posición en [`Indice::glifos`].
    pub fn buscar_indice(&self, x: f32, y: f32, tam: f32) -> Option<usize> {
        let desde = self.por_y.partition_point(|&i| self.glifos[i].y < y - TOLERANCIA);
        let mut mejor: Option<(f32, usize)> = None;
        for &i in &self.por_y[desde..] {
            let g = &self.glifos[i];
            if g.y > y + TOLERANCIA {
                break;
            }
            let d = (g.x - x).abs().max((g.y - y).abs());
            if d <= TOLERANCIA && (g.tam - tam).abs() <= 0.15 * tam.max(g.tam) && mejor.is_none_or(|(m, _)| d < m) {
                mejor = Some((d, i));
            }
        }
        mejor.map(|(_, i)| i)
    }
}

/// El segundo lector de un documento: se abre la primera vez que alguien lo pide (y nunca si nadie lo pide).
pub struct Segundo {
    bytes: Arc<Vec<u8>>,
    clave: Option<String>,
    doc: OnceLock<Option<Documento>>,
}

impl Segundo {
    pub fn nuevo(bytes: Arc<Vec<u8>>, clave: Option<String>) -> Segundo {
        Segundo { bytes, clave, doc: OnceLock::new() }
    }

    pub fn documento(&self) -> Option<&Documento> {
        self.doc
            .get_or_init(|| {
                let b = self.bytes.to_vec();
                let clave = self.clave.as_deref().map(str::as_bytes);
                let d = catch_unwind(AssertUnwindSafe(|| Documento::desde_bytes(b, clave))).ok()?.ok()?;
                let _ = catch_unwind(AssertUnwindSafe(|| d.paginas().len())).ok()?;
                Some(d)
            })
            .as_ref()
    }

    pub fn num_paginas(&self) -> usize {
        self.documento().map(|d| d.num_paginas()).unwrap_or(0)
    }

    /// Ancho y alto (ya girados) de la página `i`.
    pub fn tamano(&self, i: usize) -> Option<(f32, f32)> {
        let (w, h) = self.documento()?.pagina(i)?.tamano();
        Some((w as f32, h as f32))
    }

    /// Los glifos de la página `i` (desde 0). `None` si no se pudo (sin clave, pánico, página que no existe).
    pub fn glifos(&self, i: usize) -> Option<Indice> {
        let d = self.documento()?;
        CONSULTADAS.fetch_add(1, Ordering::Relaxed);
        let v = catch_unwind(AssertUnwindSafe(|| {
            let p = d.pagina(i)?;
            glifos_de_pagina(d, p).ok()
        }))
        .ok()??;
        Some(Indice::nuevo(v.iter().filter(|g| !g.texto.is_empty() || g.actual).map(GlifoAjeno::from).collect()))
    }
}

// Contadores para el informe (`UCX_PDF_CONSENSO_INFORME=1`).
pub static CONSULTADAS: AtomicUsize = AtomicUsize::new(0);
pub static DUDOSOS: AtomicUsize = AtomicUsize::new(0);
pub static REPARADOS: AtomicUsize = AtomicUsize::new(0);
pub static DISCREPAN: AtomicUsize = AtomicUsize::new(0);
pub static PAGINAS_RESCATADAS: AtomicUsize = AtomicUsize::new(0);
pub static DOCUMENTOS_RESCATADOS: AtomicUsize = AtomicUsize::new(0);

/// `UCX_PDF_CONSENSO_INFORME=2`: también cada discrepancia y cada reparación.
pub fn detallar() -> bool {
    static D: OnceLock<bool> = OnceLock::new();
    *D.get_or_init(|| std::env::var("UCX_PDF_CONSENSO_INFORME").as_deref() == Ok("2"))
}

pub fn informar() {
    if std::env::var_os("UCX_PDF_CONSENSO_INFORME").is_none() {
        return;
    }
    let c = |a: &AtomicUsize| a.load(Ordering::Relaxed);
    eprintln!(
        "consenso: modo={:?} páginas consultadas={} glifos malos={} reparados={} (discrepan con hayro bueno={}) páginas rescatadas={} documentos rescatados={}",
        modo(),
        c(&CONSULTADAS),
        c(&DUDOSOS),
        c(&REPARADOS),
        c(&DISCREPAN),
        c(&PAGINAS_RESCATADAS),
        c(&DOCUMENTOS_RESCATADOS)
    );
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn g(t: &str, x: f32, y: f32, tam: f32) -> GlifoAjeno {
        GlifoAjeno { texto: t.into(), x, y, tam, ancho: tam * 0.5, angulo: 0.0, fuente: Arc::from("F"), negrita: false, invisible: false, actual: false }
    }

    #[test]
    fn calidad_de_los_textos() {
        assert_eq!(calidad("a"), Calidad::Buena);
        assert_eq!(calidad("fi"), Calidad::Buena);
        assert_eq!(calidad(""), Calidad::Mala);
        assert_eq!(calidad("\u{FFFD}"), Calidad::Mala);
        assert_eq!(calidad("\u{E01F}"), Calidad::Mala);
        assert_eq!(calidad("\u{0003}"), Calidad::Mala);
        assert_eq!(calidad(" "), Calidad::Buena);
    }

    #[test]
    fn reglas_de_eleccion() {
        // hayro malo, el propio bueno: el propio.
        assert_eq!(elegir("\u{FFFD}", Calidad::Mala, "é", false).as_deref(), Some("é"));
        // hayro adivinado (código como WinAnsi): el propio no sabe más, manda hayro.
        assert_eq!(elegir("\u{00B1}", Calidad::Adivinada, "−", false), None);
        assert_eq!(elegir("a", Calidad::Adivinada, "a", false), None);
        // El propio también malo, o una palabra entera de /ActualText: hayro.
        assert_eq!(elegir("\u{FFFD}", Calidad::Mala, "\u{FFFD}", false), None);
        assert_eq!(elegir("\u{FFFD}", Calidad::Mala, "palabra", false), None);
        assert_eq!(elegir("\u{FFFD}", Calidad::Mala, " ", false), None);
        // Ligadura abierta: cabe.
        assert_eq!(elegir("\u{FFFD}", Calidad::Mala, "ffi", false).as_deref(), Some("ffi"));
        // hayro bueno: siempre hayro (las fuentes TeX sin ToUnicode: el propio da «;» por «,»).
        assert_eq!(elegir(",", Calidad::Buena, ";", true), None);
        assert_eq!(elegir("a", Calidad::Buena, "b", false), None);
        assert_eq!(elegir("a", Calidad::Buena, "b", true), None);
    }

    #[test]
    fn actual_text_manda() {
        let mut a = g("Z", 0.0, 0.0, 10.0);
        assert_eq!(texto_actual("Į", &a), None); // sin /ActualText: nada
        a.actual = true;
        assert_eq!(texto_actual("Į", &a).as_deref(), Some("Z"));
        assert_eq!(texto_actual("Z", &a), None);
        // Los glifos siguientes del tramo quedan vacíos (la palabra sale una vez).
        let mut b = g("", 5.0, 0.0, 10.0);
        b.actual = true;
        assert_eq!(texto_actual("x", &b).as_deref(), Some(""));
        a.texto = "\u{FFFD}".into();
        assert_eq!(texto_actual("x", &a), None);
    }

    #[test]
    fn busqueda_por_posicion() {
        let ix = Indice::nuevo(vec![g("a", 10.0, 100.0, 10.0), g("b", 15.0, 100.0, 10.0), g("c", 10.0, 112.0, 10.0), g("X", 15.2, 100.3, 20.0)]);
        assert_eq!(ix.buscar(10.2, 100.1, 10.0).map(|g| g.texto.as_str()), Some("a"));
        assert_eq!(ix.buscar(15.0, 100.0, 10.0).map(|g| g.texto.as_str()), Some("b"));
        // Otro tamaño en el mismo sitio: no es el mismo glifo.
        assert_eq!(ix.buscar(15.2, 100.3, 20.0).map(|g| g.texto.as_str()), Some("X"));
        assert!(ix.buscar(12.5, 100.0, 10.0).is_none());
        assert!(ix.buscar(10.0, 106.0, 10.0).is_none());
        assert_eq!(ix.letras(), 4);
    }
}
