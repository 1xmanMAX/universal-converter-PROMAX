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

pub mod bidi;

use std::sync::Arc;

pub use pixpin_office::pagina::{
    self, Campo, Color, Discontinuo, Efecto, Elemento, Figura, Letra, Pagina, Rect, Recursos, Relleno, Sombra, Subrayado,
    Texto, Tramo as TramoTrayecto, Trazo,
};

/// Con esto empieza el nombre (en [`Recursos`]) de las imágenes que no estaban en el original: dibujos
/// que un lector tuvo que pintar porque no caben en los elementos de la hoja (degradados, tramas…).
pub const PREFIJO_PINTADO: &str = "pintado";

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

impl Hojas {
    /// Cambia los textos de todas las hojas (también los de los grupos): `f` da el nuevo o `None`.
    pub fn cambiar_textos(&mut self, f: impl Fn(&str) -> Option<String>) {
        fn recorrer(v: &mut [Elemento], f: &impl Fn(&str) -> Option<String>) {
            for e in v {
                match e {
                    Elemento::Texto(t) => {
                        if let Some(n) = f(&t.texto) {
                            t.texto = n;
                        }
                    }
                    Elemento::Grupo { elementos, .. } | Elemento::Efecto { elementos, .. } => recorrer(elementos, f),
                    _ => {}
                }
            }
        }
        for p in &mut self.paginas {
            recorrer(&mut Arc::make_mut(p).elementos, &f);
        }
    }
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
    /// Si el tramo es una fórmula en línea (`d_k`, `1/√d_k`): su árbol. `texto` lleva entonces
    /// su forma lineal (UnicodeMath) para quien no sepa escribir fórmulas, y `x`/`ancho` lo que
    /// ocupaba toda la fórmula en el original.
    pub formula: Option<Arc<Formula>>,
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
    /// El color del rótulo si se sabe (una viñeta dibujada de color, la de un texto).
    pub color: Option<Color>,
    /// El tamaño de letra del rótulo si no es el del texto (una viñeta dibujada: el que hace que
    /// `●` mida lo que medía la figura) y cuánto sube sobre la línea base (puntos).
    pub tam: Option<f32>,
    pub sube: f32,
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

/// Una fórmula aparte (`display`): centrada o en su sitio, con su número de ecuación.
#[derive(Debug, Clone, PartialEq)]
pub struct Ecuacion {
    /// Lo que ocupa la tinta de la fórmula (sin el número).
    pub caja: Rect,
    pub formula: Arc<Formula>,
    /// El número de la ecuación tal como se ve («(1)»), a la derecha.
    pub numero: Option<String>,
    /// Dónde acaba el número (su borde derecho), en la hoja.
    pub derecha_numero: f32,
    /// Centrada en su columna (si no, va a la izquierda, en su x).
    pub centrada: bool,
    /// El tamaño de la letra principal de la fórmula.
    pub tam: f32,
    /// La línea base principal (la del signo igual), en la hoja.
    pub base: f32,
    /// La letra del texto de la fórmula (para el número y las salidas que no saben de fórmulas).
    pub letra: Letra,
    /// Lo que se pintaba en el original (textos y rayas), para las salidas fijas.
    pub elementos: Vec<Elemento>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bloque {
    Parrafo(Parrafo),
    Tabla(Tabla),
    Imagen(ImagenBloque),
    Dibujo(Dibujo),
    Formula(Ecuacion),
}

impl Bloque {
    pub fn caja(&self) -> Rect {
        match self {
            Bloque::Parrafo(p) => p.caja,
            Bloque::Tabla(t) => t.caja,
            Bloque::Imagen(i) => i.caja,
            Bloque::Dibujo(d) => d.caja,
            Bloque::Formula(e) => e.caja,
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
                    Bloque::Formula(e) => {
                        s.push_str(&e.formula.texto());
                        if let Some(n) = &e.numero {
                            s.push('\t');
                            s.push_str(n);
                        }
                        s.push('\n');
                    }
                    _ => {}
                }
            }
            s.push('\u{c}');
        }
        s
    }
}

// ───────────────────────────── fórmulas ─────────────────────────────

/// Una fórmula matemática como árbol (lo que se escribe como OMML en Word, MathML en HTML y
/// LaTeX en Markdown).
#[derive(Debug, Clone, PartialEq)]
pub enum Formula {
    /// Una sucesión de piezas.
    Fila(Vec<Formula>),
    /// Letras, números u operadores; `italica` = variable (las palabras rectas como «softmax»
    /// van con `italica` falso).
    Texto { s: String, italica: bool },
    Sub { base: Box<Formula>, sub: Box<Formula> },
    Sup { base: Box<Formula>, sup: Box<Formula> },
    SubSup { base: Box<Formula>, sub: Box<Formula>, sup: Box<Formula> },
    Fraccion { num: Box<Formula>, den: Box<Formula> },
    Raiz { radicando: Box<Formula>, indice: Option<Box<Formula>> },
    /// Entre delimitadores que crecen con lo de dentro.
    Delimitado { abre: String, cierra: String, contenido: Box<Formula> },
    /// Un operador grande (∑ ∫ ∏) con sus límites y lo que abarca.
    Operador { op: String, bajo: Option<Box<Formula>>, sobre: Option<Box<Formula>>, cuerpo: Box<Formula> },
    /// Filas de celdas.
    Matriz { filas: Vec<Vec<Formula>> },
}

impl Formula {
    pub fn texto_recto(s: &str) -> Formula {
        Formula::Texto { s: s.to_string(), italica: false }
    }
    pub fn variable(s: &str) -> Formula {
        Formula::Texto { s: s.to_string(), italica: true }
    }

    /// Si es una sola pieza (no hace falta agruparla entre paréntesis en forma lineal).
    fn simple(&self) -> bool {
        match self {
            Formula::Texto { s, .. } => s.chars().count() <= 1 || s.chars().all(|c| c.is_alphanumeric()),
            Formula::Fila(v) => v.len() == 1 && v[0].simple(),
            Formula::Delimitado { .. } | Formula::Raiz { .. } => true,
            Formula::Sub { .. } | Formula::Sup { .. } | Formula::SubSup { .. } => true,
            _ => false,
        }
    }

    /// La forma lineal (UnicodeMath, la que entiende Word al teclear): `d_k`, `(QK^T)/√(d_k)`.
    pub fn texto(&self) -> String {
        let mut o = String::new();
        self.lineal(&mut o);
        o
    }

    fn lineal(&self, o: &mut String) {
        let grupo = |f: &Formula, o: &mut String| {
            if f.simple() {
                f.lineal(o);
            } else {
                o.push('(');
                f.lineal(o);
                o.push(')');
            }
        };
        match self {
            Formula::Fila(v) => v.iter().for_each(|f| f.lineal(o)),
            Formula::Texto { s, .. } => o.push_str(s),
            Formula::Sub { base, sub } => {
                base.lineal(o);
                o.push('_');
                grupo(sub, o);
            }
            Formula::Sup { base, sup } => {
                base.lineal(o);
                o.push('^');
                grupo(sup, o);
            }
            Formula::SubSup { base, sub, sup } => {
                base.lineal(o);
                o.push('_');
                grupo(sub, o);
                o.push('^');
                grupo(sup, o);
            }
            Formula::Fraccion { num, den } => {
                grupo(num, o);
                o.push('/');
                grupo(den, o);
            }
            Formula::Raiz { radicando, indice } => {
                match indice {
                    Some(i) => {
                        o.push_str("√(");
                        i.lineal(o);
                        o.push('&');
                        radicando.lineal(o);
                        o.push(')');
                        return;
                    }
                    None => o.push('√'),
                }
                grupo(radicando, o);
            }
            Formula::Delimitado { abre, cierra, contenido } => {
                o.push_str(abre);
                contenido.lineal(o);
                o.push_str(cierra);
            }
            Formula::Operador { op, bajo, sobre, cuerpo } => {
                o.push_str(op);
                if let Some(b) = bajo {
                    o.push('_');
                    grupo(b, o);
                }
                if let Some(s) = sobre {
                    o.push('^');
                    grupo(s, o);
                }
                o.push('▒');
                grupo(cuerpo, o);
            }
            Formula::Matriz { filas } => {
                o.push_str("■(");
                for (i, f) in filas.iter().enumerate() {
                    if i > 0 {
                        o.push('@');
                    }
                    for (j, c) in f.iter().enumerate() {
                        if j > 0 {
                            o.push('&');
                        }
                        c.lineal(o);
                    }
                }
                o.push(')');
            }
        }
    }

    /// La fórmula en LaTeX (sin los `$`).
    pub fn latex(&self) -> String {
        let mut o = String::new();
        self.tex(&mut o);
        o.trim().to_string()
    }

    fn tex(&self, o: &mut String) {
        let llaves = |f: &Formula, o: &mut String| {
            o.push('{');
            f.tex(o);
            o.push('}');
        };
        match self {
            Formula::Fila(v) => v.iter().for_each(|f| f.tex(o)),
            Formula::Texto { s, italica } => tex_texto(s, *italica, o),
            Formula::Sub { base, sub } => {
                llaves(base, o);
                o.push('_');
                llaves(sub, o);
            }
            Formula::Sup { base, sup } => {
                llaves(base, o);
                o.push('^');
                llaves(sup, o);
            }
            Formula::SubSup { base, sub, sup } => {
                llaves(base, o);
                o.push('_');
                llaves(sub, o);
                o.push('^');
                llaves(sup, o);
            }
            Formula::Fraccion { num, den } => {
                o.push_str("\\frac");
                llaves(num, o);
                llaves(den, o);
            }
            Formula::Raiz { radicando, indice } => {
                o.push_str("\\sqrt");
                if let Some(i) = indice {
                    o.push('[');
                    i.tex(o);
                    o.push(']');
                }
                llaves(radicando, o);
            }
            Formula::Delimitado { abre, cierra, contenido } => {
                o.push_str("\\left");
                o.push_str(tex_delimitador(abre));
                o.push(' ');
                contenido.tex(o);
                o.push_str("\\right");
                o.push_str(tex_delimitador(cierra));
                o.push(' ');
            }
            Formula::Operador { op, bajo, sobre, cuerpo } => {
                let mut s = String::new();
                tex_texto(op, false, &mut s);
                o.push_str(s.trim_end());
                if let Some(b) = bajo {
                    o.push('_');
                    llaves(b, o);
                }
                if let Some(x) = sobre {
                    o.push('^');
                    llaves(x, o);
                }
                o.push(' ');
                cuerpo.tex(o);
            }
            Formula::Matriz { filas } => {
                o.push_str("\\begin{matrix}");
                for (i, f) in filas.iter().enumerate() {
                    if i > 0 {
                        o.push_str(" \\\\ ");
                    }
                    for (j, c) in f.iter().enumerate() {
                        if j > 0 {
                            o.push_str(" & ");
                        }
                        c.tex(o);
                    }
                }
                o.push_str("\\end{matrix}");
            }
        }
    }
}

fn tex_delimitador(d: &str) -> &str {
    match d {
        "" => ".",
        "{" => "\\{",
        "}" => "\\}",
        "‖" => "\\|",
        "⟨" => "\\langle",
        "⟩" => "\\rangle",
        "⌊" => "\\lfloor",
        "⌋" => "\\rfloor",
        "⌈" => "\\lceil",
        "⌉" => "\\rceil",
        otro => otro,
    }
}

/// Un carácter en LaTeX: su orden si la tiene (`\alpha`, `\sum`, `\le`).
pub fn tex_simbolo(c: char) -> Option<&'static str> {
    Some(match c {
        'α' => "\\alpha", 'β' => "\\beta", 'γ' => "\\gamma", 'δ' => "\\delta", 'ε' => "\\varepsilon", 'ϵ' => "\\epsilon", 'ζ' => "\\zeta",
        'η' => "\\eta", 'θ' => "\\theta", 'ι' => "\\iota", 'κ' => "\\kappa", 'λ' => "\\lambda", 'μ' => "\\mu", 'ν' => "\\nu",
        'ξ' => "\\xi", 'π' => "\\pi", 'ρ' => "\\rho", 'σ' => "\\sigma", 'τ' => "\\tau", 'υ' => "\\upsilon", 'φ' => "\\varphi",
        'ϕ' => "\\phi", 'χ' => "\\chi", 'ψ' => "\\psi", 'ω' => "\\omega", 'Γ' => "\\Gamma", 'Δ' => "\\Delta", 'Θ' => "\\Theta",
        'Λ' => "\\Lambda", 'Ξ' => "\\Xi", 'Π' => "\\Pi", 'Σ' => "\\Sigma", 'Φ' => "\\Phi", 'Ψ' => "\\Psi", 'Ω' => "\\Omega",
        '∑' => "\\sum", '∏' => "\\prod", '∫' => "\\int", '∮' => "\\oint", '⋃' => "\\bigcup", '⋂' => "\\bigcap",
        '≤' => "\\le", '≥' => "\\ge", '≠' => "\\neq", '≈' => "\\approx", '≡' => "\\equiv", '∼' => "\\sim", '∝' => "\\propto",
        '±' => "\\pm", '∓' => "\\mp", '×' => "\\times", '·' => "\\cdot", '⋅' => "\\cdot", '÷' => "\\div", '∗' => "\\ast",
        '∣' => "\\mid", '∈' => "\\in", '∉' => "\\notin", '⊂' => "\\subset", '⊆' => "\\subseteq", '∪' => "\\cup", '∩' => "\\cap",
        '∀' => "\\forall", '∃' => "\\exists", '∂' => "\\partial", '∇' => "\\nabla", '∞' => "\\infty", '∅' => "\\emptyset",
        '→' => "\\to", '←' => "\\leftarrow", '⇒' => "\\Rightarrow", '⇔' => "\\Leftrightarrow", '↦' => "\\mapsto",
        '…' => "\\ldots", '⋯' => "\\cdots", '√' => "\\surd", '−' => "-", '⊤' => "\\top", '′' => "'", '∘' => "\\circ",
        'ℝ' => "\\mathbb{R}", 'ℕ' => "\\mathbb{N}", 'ℤ' => "\\mathbb{Z}", 'ℚ' => "\\mathbb{Q}", 'ℂ' => "\\mathbb{C}",
        '{' => "\\{", '}' => "\\}", '%' => "\\%", '#' => "\\#", '&' => "\\&", '$' => "\\$", '_' => "\\_",
        _ => return None,
    })
}

/// Los puntos de guía de una entrada de índice («Título ........ 12»): dónde empiezan y dónde
/// acaban en el texto (en bytes; el título queda antes y el número de página, después).
pub fn puntos_de_guia(s: &str) -> Option<(usize, usize)> {
    let t = s.trim_end();
    let pagina = t.rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '–'))).map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8));
    let n = t[pagina..].chars().count();
    let titulo = t[..pagina].trim_end_matches(['.', '…', '·', ' ', '\t']);
    let guia = &t[titulo.len()..pagina];
    let puntos: usize = guia.chars().map(|c| match c { '.' | '·' => 1, '…' => 3, _ => 0 }).sum();
    let valido = (1..=8).contains(&n) && puntos >= 5 && titulo.chars().any(char::is_alphabetic);
    // (El espacio que sigue al título se queda con él.)
    valido.then_some((titulo.len(), pagina))
}

/// Una letra de pizarra, caligráfica o gótica: su orden de LaTeX (abierta) y la letra.
fn letra_matematica(c: char) -> Option<(&'static str, char)> {
    let suelta = |s: &str, l: &str| s.chars().position(|x| x == c).and_then(|i| l.chars().nth(i));
    if let Some(l) = suelta("ℂℍℕℙℚℝℤ", "CHNPQRZ") {
        return Some(("\\mathbb{", l));
    }
    if let Some(l) = suelta("ℬℰℱℋℐℒℳℛ", "BEFHILMR") {
        return Some(("\\mathcal{", l));
    }
    if let Some(l) = suelta("ℭℌℑℜℨ", "CHIRZ") {
        return Some(("\\mathfrak{", l));
    }
    let n = c as u32;
    let (orden, ini) = match n {
        0x1D49C..=0x1D4CF => ("\\mathcal{", 0x1D49C),
        0x1D504..=0x1D537 => ("\\mathfrak{", 0x1D504),
        0x1D538..=0x1D56B => ("\\mathbb{", 0x1D538),
        _ => return None,
    };
    let k = (n - ini) as u8;
    Some((orden, if k < 26 { b'A' + k } else { b'a' + k - 26 } as char))
}

fn tex_texto(s: &str, italica: bool, o: &mut String) {
    // Las palabras rectas de más de una letra (softmax, Attention) van en \mathrm.
    let mut palabra = String::new();
    let cerrar = |p: &mut String, o: &mut String| {
        if p.is_empty() {
            return;
        }
        if !italica && p.chars().count() > 1 {
            o.push_str("\\mathrm{");
            o.push_str(p);
            o.push('}');
        } else {
            o.push_str(p);
        }
        p.clear();
    };
    for c in s.chars() {
        if c.is_ascii_alphabetic() {
            palabra.push(c);
            continue;
        }
        cerrar(&mut palabra, o);
        // Negritas matemáticas (𝐀–𝐳): \mathbf.
        if ('\u{1D400}'..='\u{1D433}').contains(&c) {
            let n = c as u32 - 0x1D400;
            let l = if n < 26 { (b'A' + n as u8) as char } else { (b'a' + (n - 26) as u8) as char };
            o.push_str("\\mathbf{");
            o.push(l);
            o.push('}');
            continue;
        }
        if let Some((orden, l)) = letra_matematica(c) {
            o.push_str(orden);
            o.push(l);
            o.push('}');
            continue;
        }
        match tex_simbolo(c) {
            Some(t) => {
                o.push_str(t);
                if t.ends_with(|x: char| x.is_ascii_alphabetic()) {
                    o.push(' ');
                }
            }
            None if c == ' ' => o.push_str("\\ "),
            None => o.push(c),
        }
    }
    cerrar(&mut palabra, o);
}

/// Colores en texto.
pub fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}
