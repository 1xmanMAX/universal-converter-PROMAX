//! **Los dos modelos intermedios** por los que pasa toda conversión.
//!
//! ```text
//!   PDF ─┐                       ┌─► PDF (vectorial, letras incrustadas)
//!  DOCX ─┤                       ├─► SVG / HTML exacto (una capa por hoja)
//!  PPTX ─┼─► Hoja (fija) ────────┤
//!  XLSX ─┤        │              └─► PNG
//!   MPP ─┘        ▼ análisis de maquetación (ucx-pdf::analisis)
//!             Documento (flujo) ─┬─► DOCX (párrafos, tablas, columnas)
//!                                ├─► XLSX (tablas a celdas)
//!                                ├─► PPTX (cuadros de texto en su sitio)
//!                                └─► HTML que refluye, Markdown, texto
//! ```
//!
//! * **La hoja** es el modelo de pintar de `pixpin-office` ([`Pagina`]): todo ya colocado en
//!   puntos (textos con su línea base y su ancho medido, rectángulos, trayectos, imágenes). Lo
//!   producen los maquetadores de Word/PowerPoint/Excel, el lector de PDF y el de cronogramas.
//! * **El documento** ([`Documento`]) es lo que se puede editar: párrafos con sus renglones y
//!   tramos, tablas con su rejilla, imágenes, columnas. Lo produce el análisis de maquetación a
//!   partir de las hojas y conserva las medidas exactas (márgenes, sangrías, espacios, tabulaciones)
//!   para que el resultado editable se vea igual que el original.

use std::sync::Arc;

pub use pixpin_office::pagina::{
    self, Campo, Color, Discontinuo, Efecto, Elemento, Figura, Letra, Pagina, Rect, Recursos, Relleno, Sombra, Subrayado,
    Texto, Tramo as TramoTrayecto, Trazo,
};

/// Lo que se sabe del documento.
#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub titulo: Option<String>,
    pub autor: Option<String>,
    pub asunto: Option<String>,
    pub creador: Option<String>,
    pub idioma: Option<String>,
}

/// Un conjunto de hojas ya maquetadas, con sus imágenes.
#[derive(Debug, Clone)]
pub struct Hojas {
    pub paginas: Vec<Arc<Pagina>>,
    pub recursos: Arc<Recursos>,
    pub meta: Meta,
    /// De qué se maquetaron (para elegir cómo analizarlas: una diapositiva no se reflujará como
    /// un Word).
    pub origen: Origen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origen {
    #[default]
    Pdf,
    Word,
    Diapositivas,
    Hoja,
    Cronograma,
    Otro,
}

/// Alineación de un párrafo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alineacion {
    #[default]
    Izquierda,
    Centro,
    Derecha,
    Justificada,
}

/// Un trozo de texto con un solo formato, en su sitio.
#[derive(Debug, Clone, PartialEq)]
pub struct Tramo {
    pub texto: String,
    pub letra: Letra,
    pub color: Color,
    /// Izquierda y ancho (puntos, en la hoja).
    pub x: f32,
    pub ancho: f32,
    pub subrayado: bool,
    pub tachado: bool,
    /// Desplazamiento de la línea base: positivo = superíndice.
    pub sube: f32,
    pub enlace: Option<Arc<str>>,
    pub resaltado: Option<Color>,
}

/// Un renglón: tramos sobre una misma línea base.
#[derive(Debug, Clone, PartialEq)]
pub struct Renglon {
    pub base: f32,
    pub caja: Rect,
    pub tramos: Vec<Tramo>,
}

impl Renglon {
    /// El texto del renglón; los tramos separados por un hueco grande (tabulación) van con un
    /// tabulador entre ellos.
    pub fn texto(&self) -> String {
        let mut s = String::new();
        for (i, t) in self.tramos.iter().enumerate() {
            if i > 0 {
                let p = &self.tramos[i - 1];
                let hueco = t.x - (p.x + p.ancho);
                if hueco > 1.5 * t.letra.tam.max(p.letra.tam) && !s.ends_with(char::is_whitespace) && !t.texto.starts_with(char::is_whitespace) {
                    s.push('\t');
                }
            }
            s.push_str(&t.texto);
        }
        s
    }
}

/// Cómo es una lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Lista {
    /// `true` = numerada.
    pub numerada: bool,
    pub nivel: u8,
    /// El rótulo tal como se ve («•», «1.», «a)»).
    pub rotulo: String,
}

/// Un párrafo, con las medidas que lo colocan como en el original.
#[derive(Debug, Clone, PartialEq)]
pub struct Parrafo {
    pub caja: Rect,
    pub renglones: Vec<Renglon>,
    pub alineacion: Alineacion,
    /// Sangría izquierda respecto al margen (o a la celda), y de la primera línea respecto a la
    /// izquierda (negativa = francesa).
    pub sangria: f32,
    pub sangria_primera: f32,
    pub sangria_derecha: f32,
    /// Espacio antes (desde lo anterior) en puntos.
    pub antes: f32,
    /// Distancia entre líneas base (interlineado exacto), en puntos.
    pub interlineado: f32,
    /// 1..=6 si es un título.
    pub titulo: Option<u8>,
    pub lista: Option<Lista>,
    /// Tabulaciones (x respecto al margen), si los tramos de un renglón van separados.
    pub tabulaciones: Vec<f32>,
    /// Fondo del párrafo (sombreado).
    pub fondo: Option<Color>,
}

impl Parrafo {
    pub fn texto(&self) -> String {
        let mut s = String::new();
        for (i, r) in self.renglones.iter().enumerate() {
            if i > 0 && !s.ends_with(' ') && !s.ends_with('-') {
                s.push(' ');
            }
            s.push_str(r.texto().trim_end());
        }
        s
    }
}

/// Un borde de celda.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Borde {
    pub color: Color,
    pub grosor: f32,
}

/// Una celda de tabla.
#[derive(Debug, Clone, PartialEq)]
pub struct Celda {
    pub fila: usize,
    pub col: usize,
    pub filas: usize,
    pub cols: usize,
    pub parrafos: Vec<Parrafo>,
    pub fondo: Option<Color>,
    /// Arriba, derecha, abajo, izquierda.
    pub bordes: [Option<Borde>; 4],
    pub alineacion_vertical: u8,
}

impl Celda {
    pub fn texto(&self) -> String {
        self.parrafos.iter().map(|p| p.texto()).collect::<Vec<_>>().join("\n")
    }
}

/// Una tabla con su rejilla.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabla {
    pub caja: Rect,
    /// Las x de las líneas de columna (n+1) y las y de las de fila (m+1), en la hoja.
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    pub celdas: Vec<Celda>,
    /// Si salió de líneas dibujadas (`true`) o de la alineación del texto.
    pub con_lineas: bool,
}

impl Tabla {
    pub fn filas(&self) -> usize {
        self.ys.len().saturating_sub(1)
    }
    pub fn cols(&self) -> usize {
        self.xs.len().saturating_sub(1)
    }
    pub fn celda(&self, f: usize, c: usize) -> Option<&Celda> {
        self.celdas.iter().find(|x| x.fila == f && x.col == c)
    }
}

/// Una imagen colocada.
#[derive(Debug, Clone, PartialEq)]
pub struct ImagenBloque {
    pub id: Arc<str>,
    pub caja: Rect,
    /// Detrás del texto o encima (flotante) en vez de en línea.
    pub flotante: bool,
}

/// Una figura vectorial que no es texto ni tabla (se lleva tal cual, en su sitio).
#[derive(Debug, Clone, PartialEq)]
pub struct Dibujo {
    pub caja: Rect,
    pub elementos: Vec<Elemento>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bloque {
    Parrafo(Parrafo),
    Tabla(Tabla),
    Imagen(ImagenBloque),
    Dibujo(Dibujo),
}

impl Bloque {
    pub fn caja(&self) -> Rect {
        match self {
            Bloque::Parrafo(p) => p.caja,
            Bloque::Tabla(t) => t.caja,
            Bloque::Imagen(i) => i.caja,
            Bloque::Dibujo(d) => d.caja,
        }
    }
}

/// Una franja horizontal de la hoja con su número de columnas (como las secciones de Word).
#[derive(Debug, Clone, PartialEq)]
pub struct Franja {
    pub y0: f32,
    pub y1: f32,
    /// Izquierda y derecha de cada columna.
    pub columnas: Vec<(f32, f32)>,
    /// Los bloques de cada columna, en orden de lectura.
    pub bloques: Vec<Vec<Bloque>>,
}

/// Una hoja en flujo.
#[derive(Debug, Clone, PartialEq)]
pub struct HojaFlujo {
    pub ancho: f32,
    pub alto: f32,
    /// Izquierdo, arriba, derecho, abajo.
    pub margenes: [f32; 4],
    pub franjas: Vec<Franja>,
    /// Imágenes y dibujos que no van en el flujo (detrás o encima del texto).
    pub flotantes: Vec<Bloque>,
    pub fondo: Option<Color>,
    /// La hoja original, para los modos exactos.
    pub original: Option<Arc<Pagina>>,
}

impl HojaFlujo {
    /// Todos los bloques en orden de lectura.
    pub fn bloques(&self) -> impl Iterator<Item = &Bloque> {
        self.franjas.iter().flat_map(|f| f.bloques.iter().flatten())
    }
}

/// El documento editable.
#[derive(Debug, Clone)]
pub struct Documento {
    pub hojas: Vec<HojaFlujo>,
    pub recursos: Arc<Recursos>,
    pub meta: Meta,
    pub origen: Origen,
}

impl Documento {
    /// Todo el texto, un párrafo por renglón y las tablas con tabuladores.
    pub fn texto(&self) -> String {
        let mut s = String::new();
        for h in &self.hojas {
            for b in h.bloques() {
                match b {
                    Bloque::Parrafo(p) => {
                        s.push_str(&p.texto());
                        s.push('\n');
                    }
                    Bloque::Tabla(t) => {
                        for f in 0..t.filas() {
                            let fila: Vec<String> = (0..t.cols()).map(|c| t.celda(f, c).map(|x| x.texto().replace('\n', " ")).unwrap_or_default()).collect();
                            s.push_str(&fila.join("\t"));
                            s.push('\n');
                        }
                    }
                    _ => {}
                }
            }
            s.push('\u{c}');
        }
        s
    }
}

/// Colores en texto.
pub fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}
