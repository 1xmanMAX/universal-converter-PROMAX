//! **Documento → Word (`.docx`)**.
//!
//! Dos modos, como recomiendan los que más saben de esto (pdf2docx frente a LibreOffice):
//!
//! * **Flujo** (por defecto, lo editable): párrafos de verdad que se reflujan, en secciones con
//!   las columnas del original; cada párrafo lleva su espacio antes y su interlineado *exactos*,
//!   su sangría (izquierda, primera línea o francesa, derecha), su alineación, sus tabulaciones y
//!   su sombreado; las listas son listas de Word (con su numeración), los títulos son estilos
//!   «Título N» (salen en el panel de navegación) sin perder el aspecto del original; las tablas
//!   son tablas de Word con su rejilla, celdas combinadas, bordes y fondos.
//! * **Exacto** (lo idéntico): cada párrafo en un marco anclado a su posición en la hoja y cada
//!   tabla flotante en su sitio. Se ve igual que el PDF y sigue siendo texto editable.
//!
//! Las imágenes van en línea si están en el flujo y ancladas a la hoja si pisan texto o son
//! fondo. Lo vectorial sencillo (bandas, cajas, rectángulos redondeados, círculos, rayas, flechas)
//! va como formas de Word (`wps:wsp`) ancladas en su sitio detrás del texto, con una imagen de
//! reserva para los lectores antiguos; lo complejo (gráficas, logotipos, lo que lleva imágenes,
//! degradados o recortes) va como una imagen anclada, pintada a 200 ppp con transparencia.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use ucx_fuentes::Libreria;
use ucx_modelo::{Alineacion, Bloque, Celda, Documento, Ecuacion, HojaFlujo, ImagenBloque, Parrafo, Rect, Renglon, Tabla, Tramo, hex};

use crate::formas::{Forma, formas_sencillas, holgura_forma, juntar_puntas, sppr_forma, vertical_girada};
use crate::paquete::{Paquete, R_DOC, R_ENLACE, R_ESTILOS, R_IMAGEN, Relaciones, ext_imagen, propiedades};
use crate::{emu, esc, tw};

#[derive(Debug, Clone, Copy, Default)]
pub struct OpcionesDocx {
    /// Cada párrafo en su sitio exacto (marcos) en vez de en flujo.
    pub exacto: bool,
}

const NS: &str = r#"xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" mc:Ignorable="w14 wp14""#;

/// Una sección de Word: hoja, márgenes y columnas.
#[derive(Debug, Clone, PartialEq)]
struct Seccion {
    ancho: f32,
    alto: f32,
    margenes: [f32; 4],
    /// (ancho, espacio tras ella) de cada columna; vacío = una.
    columnas: Vec<(f32, f32)>,
    pagina_nueva: bool,
}

impl Seccion {
    fn xml(&self) -> String {
        let mut s = format!(
            r#"<w:sectPr><w:type w:val="{}"/><w:pgSz w:w="{}" w:h="{}"{}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="0" w:footer="0" w:gutter="0"/>"#,
            if self.pagina_nueva { "nextPage" } else { "continuous" },
            tw(self.ancho),
            tw(self.alto),
            if self.ancho > self.alto { r#" w:orient="landscape""# } else { "" },
            tw(self.margenes[1]),
            tw(self.margenes[2]),
            tw(self.margenes[3]),
            tw(self.margenes[0]),
        );
        if self.columnas.len() > 1 {
            let _ = write!(s, r#"<w:cols w:num="{}" w:equalWidth="0">"#, self.columnas.len());
            for (i, (w, e)) in self.columnas.iter().enumerate() {
                if i + 1 < self.columnas.len() {
                    let _ = write!(s, r#"<w:col w:w="{}" w:space="{}"/>"#, tw(*w), tw(*e));
                } else {
                    let _ = write!(s, r#"<w:col w:w="{}"/>"#, tw(*w));
                }
            }
            s.push_str("</w:cols>");
        } else {
            s.push_str(r#"<w:cols w:space="720"/>"#);
        }
        s.push_str("</w:sectPr>");
        s
    }

    fn igual_salvo_tipo(&self, o: &Seccion) -> bool {
        (self.ancho - o.ancho).abs() < 1.0 && (self.alto - o.alto).abs() < 1.0 && self.columnas.len() <= 1 && o.columnas.len() <= 1 && self.margenes.iter().zip(&o.margenes).all(|(a, b)| (a - b).abs() < 1.0)
    }
}

/// Un formato de numeración de lista.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FormatoLista {
    formato: &'static str,
    texto: String,
    /// El color del rótulo (`RRGGBB`), si no es el negro de siempre.
    color: Option<String>,
    /// Tamaño (medios puntos) y desplazamiento vertical (medios puntos) del rótulo, si los lleva.
    tam: Option<i64>,
    posicion: i64,
}

struct Escritor<'a> {
    doc: &'a Documento,
    lib: &'a Libreria,
    rels: Relaciones,
    paquete: Paquete,
    imagenes: HashMap<Arc<str>, String>,
    n_imagen: usize,
    n_dibujo: usize,
    /// La altura (de abajo arriba) del dibujo que se ancla, por el orden en que se pintó en la hoja.
    capa: usize,
    /// Anclas que van en el próximo párrafo (las flotantes de la hoja).
    anclas: String,
    formatos: Vec<FormatoLista>,
    /// (formato, inicio) de cada `w:num`.
    numeros: Vec<(usize, u32)>,
    /// La lista abierta: (formato, num, último valor).
    lista_abierta: Option<(usize, usize, u32)>,
    exacto: bool,
    fuentes: HashMap<String, usize>,
    /// Ancho original / ancho con la letra de Office, por letra (familia, negrita, cursiva):
    /// lo que hay que estirar o encoger los renglones justificados para que midan lo mismo.
    proporciones: HashMap<ClaveLetra, f32>,
    /// La escala horizontal (`w:w`, en %) de las letras que se escriben con una sustituta más
    /// ancha o más estrecha (ver [`Escritor::medir_proporciones`]).
    escalas: HashMap<ClaveLetra, i32>,
    /// Lo que mide de verdad cada letra de Office que solo se mide por aproximación (Verdana,
    /// Georgia…), según el original: con esa proporción se calcula lo que ocupará en Word, y se
    /// escribe tal cual, sin interletrado que la corrija.
    medidas: HashMap<ClaveLetra, f32>,
    /// Factor del espacio antes de los párrafos del flujo (< 1 cuando la hoja no cabe).
    k_antes: f32,
    /// Se está escribiendo el contenido de una celda (sus sangrías no pueden sacar el texto).
    en_celda: bool,
    /// Las cajas de los renglones de la hoja que se escribe (una imagen que pisan va detrás).
    renglones_hoja: Vec<Rect>,
    /// Espacio antes que se ha quitado al comprimir (para el cálculo de dónde acaba la hoja).
    recorte: f32,
    /// Espacio antes total escrito en el flujo de la hoja (para saber cuánto se puede comprimir).
    antes_total: f32,
    /// La hoja lleva algo que Word no coloca como se ha previsto (una tabla flotante junto al
    /// texto: Word hace que el texto la rodee): mejor en modo exacto.
    riesgo: bool,
}

/// Un trozo de un párrafo tal como se escribe: texto con su interletrado o un tabulador.
#[derive(Debug, Clone)]
enum Pieza {
    Texto {
        /// Renglón y tramo de origen.
        ri: usize,
        ti: usize,
        texto: String,
        /// Interletrado (puntos por carácter, ya redondeado a veinteavos).
        extra: f32,
        /// Guion blando al final (palabra partida en el original).
        guion: bool,
        /// Salto de línea al final (renglón que acaba aquí en el original).
        salto: bool,
    },
    /// Un tabulador (en el renglón `ri` del original).
    Tab { ri: usize },
}

/// Cómo son los renglones de un párrafo en Word: lo que mide cada uno, dónde empieza (respecto
/// a la izquierda de la columna) y sus tabulaciones.
#[derive(Debug, Clone)]
struct Medida {
    disp1: f32,
    disp: f32,
    x1: f32,
    x: f32,
    tabs: Vec<f32>,
}

impl Medida {
    fn con(&self, tol: f32) -> Medida {
        Medida { disp1: self.disp1 + tol, disp: self.disp + tol, ..self.clone() }
    }
    /// Adónde salta un tabulador desde `pos` (respecto a la columna): la siguiente tabulación
    /// o, si no hay, la siguiente de las de cada 708 veinteavos de Word.
    fn salto(&self, pos: f32) -> f32 {
        self.tabs.iter().copied().find(|t| *t > pos + 0.5).unwrap_or_else(|| ((pos / 35.4).floor() + 1.0) * 35.4)
    }
}

/// Escribe el documento como `.docx`.
pub fn documento_a_docx(d: &Documento, op: &OpcionesDocx, lib: &Libreria) -> Result<Vec<u8>, String> {
    let mut e = Escritor {
        doc: d,
        lib,
        rels: Relaciones::default(),
        paquete: Paquete::nuevo(),
        imagenes: HashMap::new(),
        n_imagen: 0,
        n_dibujo: 0,
        capa: 0,
        anclas: String::new(),
        formatos: Vec::new(),
        numeros: Vec::new(),
        lista_abierta: None,
        exacto: op.exacto,
        fuentes: HashMap::new(),
        proporciones: HashMap::new(),
        escalas: HashMap::new(),
        medidas: HashMap::new(),
        k_antes: 1.0,
        en_celda: false,
        renglones_hoja: Vec::new(),
        recorte: 0.0,
        antes_total: 0.0,
        riesgo: false,
    };
    e.medir_proporciones();
    let cuerpo = e.cuerpo();
    e.terminar(cuerpo)
}

const ARIAL_NARROW: &str = "arial narrow";

fn familia(t: &Tramo) -> String {
    familia_escrita(&t.letra.familia)
}

/// El nombre de letra que se escribe en el Word. Una familia que no hay en este equipo (ni una
/// integrada que mida como ella), como la Gotham de un informe, se escribe como la sustituta con
/// que se mide (Arial, Times New Roman o Courier New): si no, Word y LibreOffice la cambian por
/// la suya (DejaVu Sans, más ancha) y los renglones se parten donde no se partían y las hojas se
/// desbordan. Las letras de escrituras asiáticas o árabes se dejan: el programa que abre el Word
/// tiene sus propias sustitutas para ellas.
fn familia_escrita(familia: &str) -> String {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let n = ucx_fuentes::nombre_office(familia);
    if let Some(v) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&n) {
        return v.clone();
    }
    let bajo = n.to_lowercase();
    // Arial Narrow es Arial al 82 % (lo pone `w:w`): así se ve igual en Word, que solo la tiene si
    // la trajo Office, y en LibreOffice, Google Docs o un teléfono, que no la tienen y la cambian
    // por una un cuarto más ancha.
    if bajo == ARIAL_NARROW {
        return "Arial".to_string();
    }
    // («Gothic» es una letra japonesa o coreana, salvo en las americanas que se llaman así.)
    let gotica = bajo.contains("gothic")
        && !["franklin", "century", "trade", "news", "letter", "copperplate", "bell", "itc", "avant"].iter().any(|k| bajo.contains(k));
    let asiatica = gotica || ["mincho", "song", "hei", "kai", "ming", "simsun", "yahei", "batang", "gulim", "dotum", "malgun", "meiryo", "arab", "naskh", "noto", "cjk", "symbol", "dingbat", "wingding", "math"]
        .iter()
        .any(|k| bajo.contains(k))
        || !n.is_ascii();
    let v = if n.is_empty() || asiatica || Libreria::global().familia_disponible(&n) {
        n.clone()
    } else if ucx_fuentes::es_fija(&n) {
        "Courier New".to_string()
    } else if ucx_fuentes::es_serif(&n) {
        "Times New Roman".to_string()
    } else {
        "Arial".to_string()
    };
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(n, v.clone());
    v
}

impl Escritor<'_> {
    fn cuerpo(&mut self) -> String {
        let mut secciones: Vec<(String, Seccion)> = Vec::new();
        for (hi, h) in self.doc.hojas.iter().enumerate() {
            self.renglones_hoja = renglones_de_hoja(h);
            self.anclas_de_hoja(h);
            if self.exacto || pagina_de_formulario(h) {
                if std::env::var_os("UCX_DEPURAR").is_some() {
                    eprintln!("hoja {}: formulario", hi + 1);
                }
                secciones.push(self.pagina_exacta(h, hi));
                continue;
            }
            // Flujo. Si lo escrito no cabe en la hoja (según lo que mide en Word), se comprimen
            // los espacios entre párrafos; si ni así, la hoja va en modo exacto: cada hoja del
            // original sigue siendo una hoja del Word.
            let anclas = self.anclas.clone();
            let lista = self.lista_abierta;
            let (secs, fin, limite) = self.hoja_flujo(h, hi, 1.0);
            if std::env::var_os("UCX_DEPURAR").is_some() {
                eprintln!("hoja {}: flujo acaba en {fin:.1} de {limite:.1} (antes total {:.1}){}", hi + 1, self.antes_total, if self.riesgo { " con riesgo" } else { "" });
            }
            if self.riesgo {
                self.anclas = anclas;
                self.lista_abierta = lista;
                secciones.push(self.pagina_exacta(h, hi));
                continue;
            }
            if fin <= limite {
                secciones.extend(secs);
                continue;
            }
            let exceso = fin - limite + 3.0;
            let total = self.antes_total;
            if total > 0.0 && 1.0 - exceso / total >= 0.35 {
                self.anclas = anclas.clone();
                self.lista_abierta = lista;
                let (secs, fin, limite) = self.hoja_flujo(h, hi, 1.0 - exceso / total);
                if fin <= limite + 0.5 {
                    secciones.extend(secs);
                    continue;
                }
            }
            self.anclas = anclas;
            self.lista_abierta = lista;
            secciones.push(self.pagina_exacta(h, hi));
        }
        // Juntar secciones iguales (una columna, misma hoja): sin saltos de sección de más.
        let mut juntas: Vec<(String, Seccion)> = Vec::new();
        for (s, sec) in secciones {
            if let Some((us, usec)) = juntas.last_mut()
                && usec.igual_salvo_tipo(&sec)
            {
                if sec.pagina_nueva {
                    us.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:rPr><w:sz w:val="2"/></w:rPr><w:br w:type="page"/></w:r></w:p>"#);
                }
                us.push_str(&s);
                continue;
            }
            juntas.push((s, sec));
        }
        let mut out = String::new();
        let n = juntas.len();
        for (i, (s, sec)) in juntas.into_iter().enumerate() {
            out.push_str(&s);
            if i + 1 < n {
                let _ = write!(out, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr>{}</w:pPr></w:p>"#, sec.xml());
            } else {
                out.push_str(&sec.xml());
            }
        }
        out
    }

    /// Una hoja en modo exacto (marcos y tablas flotantes), con su sección.
    fn pagina_exacta(&mut self, h: &HojaFlujo, hi: usize) -> (String, Seccion) {
        if std::env::var_os("UCX_DEPURAR").is_some() {
            eprintln!("hoja {}: EXACTA", hi + 1);
        }
        let mut s = String::new();
        self.lista_abierta = None;
        self.hoja_exacta(h, &mut s);
        (s, Seccion { ancho: h.ancho, alto: h.alto, margenes: h.margenes, columnas: Vec::new(), pagina_nueva: hi > 0 })
    }

    /// Una hoja en flujo, con el espacio antes multiplicado por `k`. Devuelve sus secciones,
    /// dónde acaba lo escrito (según Word) y dónde acaba el cuerpo de la hoja.
    fn hoja_flujo(&mut self, h: &HojaFlujo, hi: usize, k: f32) -> (Vec<(String, Seccion)>, f32, f32) {
        self.k_antes = k;
        self.recorte = 0.0;
        self.antes_total = 0.0;
        self.riesgo = false;
        let mut secciones: Vec<(String, Seccion)> = Vec::new();
        // El margen de arriba es donde empieza el primer renglón tal como lo coloca Word
        // (con interlineado exacto, la base queda a ~80 % del renglón).
        let mut h_aj = h.clone();
        if let Some(t) = h.franjas.first().and_then(|f| f.bloques.iter().filter_map(|c| c.first()).map(tope_de).reduce(f32::min)) {
            h_aj.margenes[1] = h.margenes[1].min(t).max(0.0);
        }
        // Abajo, un renglón de holgura: el contenido ya va colocado por sus espacios, y así un
        // último renglón que en Word mida un poco más no salta a otra hoja.
        h_aj.margenes[3] = (h.margenes[3] - 36.0).max(h.margenes[3].min(8.0));
        // A la derecha, la holgura con que se comprueba el corte de renglones: así el renglón
        // más largo de la columna también cabe con margen (ver `piezas`).
        h_aj.margenes[2] = (h.margenes[2] - holgura(h.ancho - h.margenes[0] - h.margenes[2])).max(0.0);
        // El pie (el número de página, la fecha), en un marco en su sitio, fuera del flujo.
        let pie = apartar_pie(&mut h_aj);
        let mut limite = h_aj.alto - h_aj.margenes[3] - 0.5;
        // (El cuerpo no puede bajar hasta el pie.)
        for p in &pie {
            limite = limite.min(p.renglones[0].base - tam(&p.renglones[0]));
        }
        // Lo que cabe se decide con ese margen; la sección se escribe con unos puntos menos abajo
        // (LibreOffice mide los renglones algo más altos que Word: un pie de diapositiva que
        // acaba a 1 pt del límite saltaba solo a otra hoja).
        h_aj.margenes[3] = (h_aj.margenes[3] - 6.0).max(0.0);
        let h = &h_aj;
        let mut fondo_previo = h.margenes[1];
        if h.franjas.is_empty() {
            let mut s = String::new();
            self.parrafo_vacio(&mut s);
            secciones.push((s, Seccion { ancho: h.ancho, alto: h.alto, margenes: h.margenes, columnas: Vec::new(), pagina_nueva: hi > 0 }));
            return (secciones, 0.0, limite);
        }
        let mut fin_real = fondo_previo;
        for (fi, f) in h.franjas.iter().enumerate() {
            let mut s = String::new();
            let n = f.columnas.len();
            let mut margenes = h.margenes;
            let mut columnas = Vec::new();
            if n > 1 {
                margenes[0] = f.columnas[0].0.min(h.margenes[0]);
                margenes[2] = (h.ancho - f.columnas[n - 1].1).min(h.margenes[2]).max(0.0);
                for (i, c) in f.columnas.iter().enumerate() {
                    let izq = if i == 0 { margenes[0] } else { c.0 };
                    let der = if i + 1 == n { h.ancho - margenes[2] } else { (c.1 + holgura(c.1 - c.0)).min(f.columnas[i + 1].0) };
                    let esp = if i + 1 < n { (f.columnas[i + 1].0 - der).max(0.0) } else { 0.0 };
                    columnas.push((der - izq, esp));
                }
            }
            // Columnas de Word muy estrechas con texto (un membrete, una portada con rótulos a
            // los lados): Word y LibreOffice no las colocan como se prevé.
            if n > 1 && f.columnas.iter().zip(&f.bloques).any(|(c, b)| c.1 - c.0 < 70.0 && b.iter().any(|x| matches!(x, Bloque::Parrafo(_)))) {
                self.riesgo = true;
            }
            let mut fin_franja = fondo_previo;
            let recorte_previo = self.recorte;
            let mut fin_real_franja = fin_real;
            for (ci, col) in f.bloques.iter().enumerate() {
                let c = if n > 1 {
                    let c = f.columnas[ci];
                    let der = if ci + 1 == n { h.ancho - margenes[2] } else { (c.1 + holgura(c.1 - c.0)).min(f.columnas[ci + 1].0) };
                    (if ci == 0 { margenes[0] } else { c.0 }, der)
                } else {
                    (h.margenes[0], h.ancho - h.margenes[2])
                };
                let mut previo = fondo_previo;
                self.recorte = recorte_previo;
                if col.is_empty() && n > 1 {
                    self.parrafo_vacio(&mut s);
                }
                // LibreOffice empieza las demás columnas de la sección donde empieza el texto
                // del primer párrafo de la primera, tras su espacio antes: con un párrafo mínimo
                // delante, todas empiezan arriba de la sección.
                if n > 1 && ci == 0 && col.first().is_some_and(|b| tope_de(b) - previo > 1.5) {
                    s.push_str(PARRAFO_MINIMO);
                    previo += 1.0;
                }
                let col = &juntar_misma_base(col, c);
                let lado = lado_a_lado(col);
                for (bi, b) in col.iter().enumerate() {
                    previo = self.bloque(b, c, previo, lado[bi], &mut s);
                }
                fin_franja = fin_franja.max(previo);
                fin_real_franja = fin_real_franja.max(previo - self.recorte);
                if ci + 1 < n {
                    s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr><w:r><w:rPr><w:sz w:val="2"/></w:rPr><w:br w:type="column"/></w:r></w:p>"#);
                }
            }
            fondo_previo = fin_franja;
            fin_real = fin_real_franja;
            self.recorte = fin_franja - fin_real_franja;
            // Lo anclado que queda (imágenes tras el último párrafo) va en esta misma hoja.
            if fi + 1 == h.franjas.len() && (!self.anclas.is_empty() || !pie.is_empty()) {
                self.parrafo_vacio(&mut s);
            }
            if fi + 1 == h.franjas.len() && !pie.is_empty() {
                self.lista_abierta = None;
                self.marcos(pie.iter().flat_map(piezas_exactas).collect(), &mut s);
            }
            let sec = Seccion { ancho: h.ancho, alto: h.alto, margenes, columnas, pagina_nueva: hi > 0 && fi == 0 };
            secciones.push((s, sec));
        }
        (secciones, fin_real, limite)
    }


    fn parrafo_vacio(&mut self, s: &mut String) {
        let anclas = std::mem::take(&mut self.anclas);
        let _ = write!(s, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>{anclas}</w:p>"#);
    }

    /// Las imágenes y dibujos flotantes de una hoja, como anclas para su primer párrafo.
    fn anclas_de_hoja(&mut self, h: &HojaFlujo) {
        // Las formas sencillas de todos los dibujos de la hoja, juntas: la punta de una flecha
        // puede haber quedado en otro dibujo que su línea.
        let mut formas: Vec<Forma> = Vec::new();
        let mut capas: Vec<(Rect, usize)> = Vec::new();
        for (i, b) in h.flotantes.iter().enumerate() {
            self.capa = i;
            match b {
                Bloque::Imagen(im) => {
                    let detras = im.caja.ancho > h.ancho * 0.8 && im.caja.alto > h.alto * 0.8;
                    if let Some(rid) = self.imagen(&im.id) {
                        let a = self.ancla(&rid, im.caja, detras);
                        self.anclas.push_str(&a);
                    }
                }
                Bloque::Dibujo(d) => {
                    if d.caja.ancho < 0.1 && d.caja.alto < 0.1 {
                        continue;
                    }
                    // Lo sencillo (rectángulos, elipses, líneas, flechas, trayectos sueltos) va
                    // como formas de Word, editables; lo complejo, como una imagen.
                    if let Some(fs) = formas_sencillas(&d.elementos) {
                        capas.extend(fs.iter().map(|f| (f.caja, i)));
                        formas.extend(fs);
                        continue;
                    }
                    let caja = Rect::nuevo(d.caja.x - 2.0, d.caja.y - 2.0, d.caja.ancho + 4.0, d.caja.alto + 4.0);
                    if let Some(png) = ucx_pdf::elementos_a_png(&d.elementos, caja, &self.doc.recursos, self.lib, 200.0) {
                        self.n_dibujo += 1;
                        let id: Arc<str> = Arc::from(format!("dibujo{}", self.n_dibujo));
                        self.doc.recursos.poner(id.clone(), Arc::from(png));
                        if let Some(rid) = self.imagen(&id) {
                            let a = self.ancla(&rid, caja, true);
                            self.anclas.push_str(&a);
                        }
                    }
                }
                _ => {}
            }
        }
        juntar_puntas(&mut formas);
        for f in &formas {
            if std::env::var_os("UCX_DEPURAR").is_some() {
                eprintln!("forma {:?} {:?}", f.caja, f.geo);
            }
            // (Una línea a la que se le ha juntado su punta puede haber cambiado de caja.)
            self.capa = capas.iter().find(|c| c.0 == f.caja).or_else(|| capas.iter().find(|c| solape(&c.0, &f.caja) > 0.0)).map_or(h.flotantes.len(), |c| c.1);
            let a = self.ancla_forma(f);
            self.anclas.push_str(&a);
        }
        self.capa = h.flotantes.len();
    }

    /// Escribe un bloque en su columna `c` (izquierda, derecha); `previo` es dónde está el
    /// cursor de Word (en la hoja, sin contar lo comprimido). `lado`: el bloque comparte altura
    /// con otro de la columna (lado a lado), así que no puede ir en el flujo. Devuelve dónde
    /// queda el cursor.
    fn bloque(&mut self, b: &Bloque, c: (f32, f32), previo: f32, lado: bool, s: &mut String) -> f32 {
        match b {
            Bloque::Parrafo(p) => {
                // `previo` es donde está el cursor de Word (no donde acabó lo anterior en el
                // original): si un bloque se solapa con el anterior, el desfase se recupera en
                // los huecos siguientes en vez de acumularse hasta desbordar la hoja.
                let linea = linea_de(p);
                let tope = p.renglones[0].base - linea * 0.8;
                let antes = (tope - previo).max(0.0);
                let k = self.k_antes;
                self.antes_total += antes;
                self.recorte += antes * (1.0 - k);
                let n = self.parrafo(p, c, antes * k, None, s);
                previo + antes + linea * n as f32
            }
            Bloque::Tabla(t) => {
                self.lista_abierta = None;
                if lado {
                    // Junto a otro bloque: tabla flotante en su sitio.
                    self.riesgo = true;
                    if !self.anclas.is_empty() {
                        self.parrafo_vacio(s);
                    }
                    self.tabla(t, c, Some(t.caja), s);
                    self.parrafo_vacio(s);
                    return previo + 1.0;
                }
                let antes = (t.caja.y - previo).max(0.0);
                let mut extra = 0.0;
                if antes > 1.0 || !self.anclas.is_empty() {
                    // Un párrafo mínimo que da el espacio antes de la tabla (y lleva las anclas).
                    let anclas = std::mem::take(&mut self.anclas);
                    let alto = (antes * self.k_antes).max(1.0);
                    self.antes_total += antes;
                    self.recorte += antes - alto;
                    extra = alto - antes * self.k_antes;
                    let _ = write!(s, r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="{}" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>{anclas}</w:p>"#, tw(alto));
                }
                let alto = self.tabla(t, c, None, s);
                previo + antes + extra + alto
            }
            Bloque::Imagen(im) => {
                self.lista_abierta = None;
                // Si el cursor ya pasó su sitio o comparte altura con otro bloque, la imagen va
                // anclada en su sitio (no empuja el flujo); si no, en línea.
                if lado || previo > im.caja.y + 2.0 {
                    if let Some(rid) = self.imagen(&im.id) {
                        let a = self.ancla(&rid, im.caja, false);
                        self.anclas.push_str(&a);
                    }
                    return previo;
                }
                let antes = (im.caja.y - previo).max(0.0);
                self.antes_total += antes;
                self.recorte += antes * (1.0 - self.k_antes);
                self.imagen_en_linea(im, c, antes * self.k_antes, s);
                let ancho_col = (c.1 - c.0).max(10.0);
                previo + antes + im.caja.alto * (im.caja.ancho.min(ancho_col) / im.caja.ancho.max(0.01))
            }
            Bloque::Dibujo(_) => previo,
            Bloque::Formula(e) => {
                // Un renglón exacto del alto de la fórmula (con holgura: LibreOffice la pinta a
                // 12 pt), centrado sobre donde estaba.
                self.lista_abierta = None;
                let alto = alto_ecuacion(e);
                let tope = e.caja.y - (alto - e.caja.alto) / 2.0;
                let antes = (tope - previo).max(0.0);
                let k = self.k_antes;
                self.antes_total += antes;
                self.recorte += antes * (1.0 - k);
                self.ecuacion(e, c, antes * k, alto, None, s);
                previo + antes + alto
            }
        }
    }

    /// Una fórmula aparte: `m:oMathPara` (centrada o en su sitio) o, con número, la fórmula y el
    /// número separados por tabulaciones (centrada y a la derecha, como en LaTeX). `marco`: su
    /// caja si va en un marco (modo exacto).
    fn ecuacion(&mut self, e: &Ecuacion, c: (f32, f32), antes: f32, alto: f32, marco: Option<Rect>, s: &mut String) {
        let mut ppr = String::new();
        let c = match marco {
            Some(m) => {
                let _ = write!(
                    ppr,
                    r#"<w:framePr w:w="{}" w:x="{}" w:y="{}" w:hAnchor="page" w:vAnchor="page" w:wrap="none"/>"#,
                    tw(m.ancho),
                    tw(m.x),
                    tw(m.y)
                );
                (m.x, m.derecha())
            }
            None => c,
        };
        let fx = crate::omml::omml(&e.formula, e.tam);
        let centro = e.caja.x + e.caja.ancho / 2.0;
        match &e.numero {
            Some(n) => {
                let pos = if e.centrada { centro - c.0 } else { (e.caja.x - c.0).max(0.0) };
                let der = (e.derecha_numero.min(c.1) - c.0).max(pos + 10.0);
                let _ = write!(
                    ppr,
                    r#"<w:tabs><w:tab w:val="{}" w:pos="{}"/><w:tab w:val="right" w:pos="{}"/></w:tabs><w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/><w:jc w:val="left"/>"#,
                    if e.centrada { "center" } else { "left" },
                    tw(pos),
                    tw(der),
                    tw(antes),
                    tw(alto)
                );
                let mp = (e.letra.tam * 2.0).round().max(2.0) as i32;
                let f = familia_escrita(&e.letra.familia);
                let rpr = format!(r#"<w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}"/><w:sz w:val="{mp}"/><w:szCs w:val="{mp}"/></w:rPr>"#, esc(&f));
                let anclas = std::mem::take(&mut self.anclas);
                let _ = write!(
                    s,
                    r#"<w:p><w:pPr>{ppr}</w:pPr>{anclas}<w:r>{rpr}<w:tab/></w:r><m:oMath>{fx}</m:oMath><w:r>{rpr}<w:tab/><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                    esc(n)
                );
            }
            None => {
                let (mut izq, mut der) = (0.0f32, 0.0f32);
                if e.centrada {
                    // Centrada respecto a otro eje que el de la columna: las sangrías la llevan.
                    let d = centro - (c.0 + c.1) / 2.0;
                    if d.abs() > 1.0 {
                        izq = (2.0 * d).max(0.0);
                        der = (-2.0 * d).max(0.0);
                    }
                } else {
                    izq = (e.caja.x - c.0).max(0.0);
                }
                let jc = if e.centrada { "center" } else { "left" };
                let _ = write!(ppr, r#"<w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/>"#, tw(antes), tw(alto));
                if izq > 0.05 || der > 0.05 {
                    let _ = write!(ppr, r#"<w:ind w:left="{}" w:right="{}"/>"#, tw(izq), tw(der));
                }
                let _ = write!(ppr, r#"<w:jc w:val="{jc}"/>"#);
                let anclas = std::mem::take(&mut self.anclas);
                let _ = write!(
                    s,
                    r#"<w:p><w:pPr>{ppr}</w:pPr>{anclas}<m:oMathPara><m:oMathParaPr><m:jc m:val="{}"/></m:oMathParaPr><m:oMath>{fx}</m:oMath></m:oMathPara></w:p>"#,
                    if e.centrada { "center" } else { "left" }
                );
            }
        }
    }

    fn imagen(&mut self, id: &Arc<str>) -> Option<String> {
        if let Some(r) = self.imagenes.get(id) {
            return Some(r.clone());
        }
        let b = self.doc.recursos.bytes(id)?;
        let ext = ext_imagen(&b);
        self.n_imagen += 1;
        let nombre = format!("media/imagen{}.{ext}", self.n_imagen);
        self.paquete.parte(&format!("word/{nombre}"), None, b.to_vec());
        let rid = self.rels.nueva(R_IMAGEN, &nombre, false);
        self.imagenes.insert(id.clone(), rid.clone());
        Some(rid)
    }

    fn grafico(&self, rid: &str, w: i64, h: i64, n: usize) -> String {
        format!(
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="Imagen {n}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        )
    }

    fn ancla(&mut self, rid: &str, caja: Rect, detras: bool) -> String {
        // Una imagen con texto encima (un fondo, una banda de color de una tabla escaneada) va
        // detrás: delante lo taparía.
        let detras = detras || self.renglones_hoja.iter().any(|r| solape(r, &caja) > 0.5 * r.ancho * r.alto);
        format!("<w:r><w:drawing>{}</w:drawing></w:r>", self.ancla_imagen(rid, caja, detras))
    }

    /// El `wp:anchor` de una imagen colocada en la hoja.
    fn ancla_imagen(&mut self, rid: &str, caja: Rect, detras: bool) -> String {
        self.n_imagen += 1;
        let n = self.n_imagen + 1000;
        let capa = self.capa.min(20_000) * 100_000 + n;
        let (w, h) = (emu(caja.ancho), emu(caja.alto));
        format!(
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{capa}" behindDoc="{}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{n}" name="Imagen {n}"/><wp:cNvGraphicFramePr/>{}</wp:anchor>"#,
            detras as u8,
            emu(caja.x),
            emu(caja.y),
            self.grafico(rid, w, h, n)
        )
    }

    /// Una forma de Word (`wps:wsp`) colocada en la hoja, detrás del texto, con su imagen de
    /// reserva (`mc:Fallback`) para los lectores que no saben de formas.
    fn ancla_forma(&mut self, f: &Forma) -> String {
        // La reserva, con la caja original; la forma, con las verticales giradas.
        let original = f;
        let girada = vertical_girada(f);
        let f = &girada;
        self.n_imagen += 1;
        let n = self.n_imagen + 1000;
        let capa = self.capa.min(20_000) * 100_000 + n;
        let (sppr, _) = sppr_forma(f);
        let forma = format!(
            r#"<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{capa}" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{}" cy="{}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{n}" name="Forma {n}"/><wp:cNvGraphicFramePr/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr/><wps:spPr>{sppr}</wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor>"#,
            emu(f.caja.x),
            emu(f.caja.y),
            emu(f.caja.ancho).max(0),
            emu(f.caja.alto).max(0),
        );
        let f = original;
        let h = holgura_forma(f);
        let caja = Rect::nuevo(f.caja.x - h, f.caja.y - h, f.caja.ancho + 2.0 * h, f.caja.alto + 2.0 * h);
        let mut reserva = String::new();
        if let Some(png) = ucx_pdf::elementos_a_png(&f.elementos, caja, &self.doc.recursos, self.lib, 150.0) {
            self.n_dibujo += 1;
            let id: Arc<str> = Arc::from(format!("dibujo{}", self.n_dibujo));
            self.doc.recursos.poner(id.clone(), Arc::from(png));
            if let Some(rid) = self.imagen(&id) {
                reserva = format!("<mc:Fallback><w:drawing>{}</w:drawing></mc:Fallback>", self.ancla_imagen(&rid, caja, true));
            }
        }
        format!(r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>{forma}</w:drawing></mc:Choice>{reserva}</mc:AlternateContent></w:r>"#)
    }

    fn imagen_en_linea(&mut self, im: &ImagenBloque, c: (f32, f32), antes: f32, s: &mut String) {
        let Some(rid) = self.imagen(&im.id) else { return };
        let ancho_col = c.1 - c.0;
        let centro = (im.caja.x + im.caja.ancho / 2.0 - (c.0 + c.1) / 2.0).abs() < 6.0 && im.caja.x > c.0 + 6.0;
        let (w, h) = (emu(im.caja.ancho.min(ancho_col.max(10.0))), emu(im.caja.alto * (im.caja.ancho.min(ancho_col.max(10.0)) / im.caja.ancho.max(0.01))));
        self.n_imagen += 1;
        let n = self.n_imagen + 1000;
        let anclas = std::mem::take(&mut self.anclas);
        let ind = if centro { String::new() } else { format!(r#"<w:ind w:left="{}"/>"#, tw((im.caja.x - c.0).max(0.0))) };
        let _ = write!(
            s,
            r#"<w:p><w:pPr><w:spacing w:before="{}" w:after="0" w:line="240" w:lineRule="auto"/>{ind}{}</w:pPr>{anclas}<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{n}" name="Imagen {n}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr>{}</wp:inline></w:drawing></w:r></w:p>"#,
            tw(antes),
            if centro { r#"<w:jc w:val="center"/>"# } else { "" },
            self.grafico(&rid, w, h, n)
        );
    }

    /// Un párrafo. `marco`: su caja si va en un marco (modo exacto). Devuelve cuántos renglones
    /// ocupa en Word.
    fn parrafo(&mut self, p: &Parrafo, c: (f32, f32), antes: f32, marco: Option<Rect>, s: &mut String) -> usize {
        let mut ppr = String::new();
        if let Some(t) = p.titulo {
            let _ = write!(ppr, r#"<w:pStyle w:val="Ttulo{t}"/>"#);
        } else if p.lista.is_some() {
            ppr.push_str(r#"<w:pStyle w:val="Prrafodelista"/>"#);
        }
        if let Some(m) = marco {
            // Holgura: con la letra sustituta un renglón puede medir un poco más y, si el marco
            // va justo, Word lo parte en dos y pisa lo de debajo. La holgura se reparte según la
            // alineación para que el texto siga en su sitio.
            let extra = (m.ancho * 0.08).max(6.0);
            let x = match p.alineacion {
                Alineacion::Centro => m.x - extra / 2.0,
                Alineacion::Derecha => m.x - extra,
                _ => m.x,
            }
            .max(0.0);
            let _ = write!(
                ppr,
                r#"<w:framePr w:w="{}" w:x="{}" w:y="{}" w:hAnchor="page" w:vAnchor="page" w:wrap="none"/>"#,
                tw(m.ancho + 2.0 + extra),
                tw(x),
                tw(m.y)
            );
        }
        // Lista: numeración de Word y el rótulo fuera del texto.
        let mut renglones: Vec<Renglon> = p.renglones.clone();
        let mut sangria = p.sangria;
        let mut primera = p.sangria_primera;
        let mut es_lista = false;
        if let Some(l) = &p.lista
            && marco.is_none()
            && p.titulo.is_none()
            && let Some((mut fmt, inicio)) = formato_de(&l.rotulo, l.numerada)
            // Un párrafo que empieza con «1.» y cuyos renglones siguientes vuelven al margen (no
            // se alinean tras el número) no es una lista con sangría francesa: es un párrafo con
            // sangría de primera línea. Como lista de Word, el texto se estrecharía y crecería.
            && !(p.renglones.len() > 1 && p.renglones[1].caja.x < p.renglones[0].caja.x + 1.0)
        {
            fmt.color = l.color.filter(|c| (c.r, c.g, c.b) != (0, 0, 0)).map(hex);
            fmt.tam = l.tam.map(|t| (t * 2.0).round() as i64);
            fmt.posicion = (l.sube * 2.0).round() as i64;
            let x_rotulo = renglones[0].caja.x;
            let x_texto = if renglones.len() > 1 {
                renglones[1].caja.x
            } else if renglones[0].tramos.len() > 1 && renglones[0].tramos[0].texto.trim() == l.rotulo {
                renglones[0].tramos[1].x
            } else {
                x_rotulo + self.lib_ancho(&format!("{} ", l.rotulo), &renglones[0].tramos[0]) + 4.0
            };
            quitar_rotulo(&mut renglones[0], &l.rotulo, x_texto);
            let fi = match self.formatos.iter().position(|f| *f == fmt) {
                Some(i) => i,
                None => {
                    self.formatos.push(fmt.clone());
                    self.formatos.len() - 1
                }
            };
            let num = match self.lista_abierta {
                Some((f, n, ultimo)) if f == fi && (!l.numerada || inicio == ultimo + 1) => n,
                _ => {
                    self.numeros.push((fi, inicio));
                    self.numeros.len()
                }
            };
            self.lista_abierta = Some((fi, num, inicio));
            let _ = write!(ppr, r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr>"#);
            sangria = (x_texto - c.0).max(0.0);
            primera = -(x_texto - x_rotulo).max(0.0);
            es_lista = true;
        } else {
            self.lista_abierta = None;
        }
        if renglones.iter().all(|r| r.tramos.is_empty()) {
            renglones = p.renglones.clone();
        }
        if let Some(f) = p.fondo {
            let _ = write!(ppr, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(f));
        }
        // De derecha a izquierda (árabe, hebreo): `w:bidi`; en un párrafo así, `left`/`right` de
        // la sangría y la alineación son el comienzo (la derecha) y el final.
        let rtl = ucx_modelo::bidi::parrafo_rtl(p);
        let mut tabs: Vec<f32> = if es_lista { vec![sangria] } else if rtl { Vec::new() } else { p.tabulaciones.clone() };
        // En un marco las tabulaciones cuentan desde el marco, no desde la columna del original.
        if let Some(m) = marco
            && !tabs.is_empty()
        {
            let x_izq = if renglones.len() > 1 { renglones[1..].iter().map(|r| r.caja.x).fold(f32::MAX, f32::min) } else { renglones[0].caja.x };
            let col0 = x_izq - p.sangria;
            tabs = tabs.iter().map(|t| t - (m.x - col0)).filter(|t| *t > 0.5).collect();
        }
        // Una entrada de índice: sus puntos de guía son los de una tabulación a la derecha, que
        // llegan justo hasta el número de página mida lo que mida la letra.
        let origen = marco.map_or(c.0, |m| m.x);
        let indice = if rtl || es_lista { None } else { renglones.last_mut().and_then(|r| self.separar_indice(r)).map(|(x, der, guia)| (x - origen, der - origen, guia)) };
        if let Some((x, ..)) = indice {
            tabs.retain(|t| *t < x - 2.0);
            tabs.push(x);
        }
        if !tabs.is_empty() {
            ppr.push_str("<w:tabs>");
            for t in &tabs {
                match indice {
                    Some((x, der, guia)) if x == *t => {
                        let _ = write!(ppr, r#"<w:tab w:val="right"{} w:pos="{}"/>"#, if guia { r#" w:leader="dot""# } else { "" }, tw(der));
                    }
                    _ => {
                        let _ = write!(ppr, r#"<w:tab w:val="left" w:pos="{}"/>"#, tw(*t));
                    }
                }
            }
            ppr.push_str("</w:tabs>");
        }
        if rtl {
            ppr.push_str("<w:bidi/>");
        }
        let linea = linea_de(p);
        let _ = write!(ppr, r#"<w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/>"#, tw(antes), tw(linea));
        // Sangrías. En multilínea, la derecha hace que se parta donde se partía.
        let der = if marco.is_none() && p.renglones.len() > 1 && !matches!(p.alineacion, Alineacion::Centro) {
            // Con una holgura igual al margen con que se comprueba el corte (ver `piezas`).
            if rtl {
                // (El final de un párrafo de derecha a izquierda es la izquierda.)
                let min_izq = p.renglones.iter().map(|r| r.caja.x).fold(f32::MAX, f32::min);
                (min_izq - c.0 - holgura(c.1 - min_izq)).max(0.0)
            } else {
                let max_der = p.renglones.iter().map(|r| r.caja.derecha()).fold(f32::MIN, f32::max);
                (c.1 - max_der - holgura(max_der - c.0)).max(0.0)
            }
        } else {
            0.0
        };
        let (mut izq, pri) = if marco.is_some() { (0.0, primera.max(0.0)) } else { (sangria, primera) };
        let mut der = der;
        // Centrado respecto a otro eje que el de la columna: las sangrías lo llevan a su sitio.
        if marco.is_none() && p.alineacion == Alineacion::Centro {
            let d = p.caja.x + p.caja.ancho / 2.0 - (c.0 + c.1) / 2.0;
            if d.abs() > 1.0 {
                izq = (2.0 * d).max(0.0);
                der = (-2.0 * d).max(0.0);
                if rtl {
                    std::mem::swap(&mut izq, &mut der);
                }
            }
        }
        // En una celda, la sangría cuenta desde su borde y no puede llevar el texto más allá del
        // otro: con la letra de Word (o un renglón que el OCR leyó corto) quedaría una tira
        // estrecha en la que el texto se parte letra a letra.
        let mut pri = pri;
        if self.en_celda && !rtl && !es_lista {
            let w = c.1 - c.0;
            let yo: &Self = self;
            // La palabra más larga (un renglón de varios puede partirse, pero no una palabra).
            let palabra = |r: &Renglon| {
                r.tramos
                    .iter()
                    .flat_map(|t| t.texto.split_whitespace().map(move |p| yo.ancho_word(p, t, 0.0)))
                    .fold(0.0, f32::max)
            };
            if renglones.len() > 1 {
                let larga = renglones.iter().map(palabra).fold(0.0, f32::max);
                let max_izq = (w - der - larga * 1.05 - 1.0).max(0.0);
                if izq > max_izq {
                    pri += izq - max_izq;
                    izq = max_izq;
                }
                let max_ini = (w - der - palabra(&renglones[0]) * 1.05 - 1.0).max(0.0);
                if izq + pri > max_ini {
                    pri = max_ini - izq;
                }
            } else if let Some(r) = renglones.first() {
                // (Con lo que medía en el original: si allí cabía, se deja donde estaba.)
                let max_ini = (w - der - r.caja.ancho - 1.0).max(0.0);
                if izq + pri > max_ini {
                    izq = max_ini;
                    pri = 0.0;
                }
            }
        }
        let pri_xml = if pri > 0.05 {
            format!(r#" w:firstLine="{}""#, tw(pri))
        } else if pri < -0.05 {
            format!(r#" w:hanging="{}""#, tw(-pri))
        } else {
            String::new()
        };
        let jc = match p.alineacion {
            Alineacion::Centro => "center",
            Alineacion::Derecha if rtl => "left",
            Alineacion::Izquierda if rtl => "right",
            Alineacion::Derecha => "right",
            Alineacion::Justificada => "both",
            Alineacion::Izquierda => "left",
        };
        // El ancho de los renglones en Word (las sangrías en veinteavos, como las redondea Word).
        // (En un marco, el ancho con que se escribe, holgura incluida: si en él cabe la primera
        // palabra del renglón siguiente, Word la sube, así que el corte va como salto de línea.)
        let ancho = match marco {
            Some(m) => tw(m.ancho + 2.0 + (m.ancho * 0.08).max(6.0)) as f32 / 20.0,
            None => c.1 - c.0,
        };
        let (izq_w, der_w, pri_w) = (tw(izq) as f32 / 20.0, tw(der) as f32 / 20.0, tw(pri) as f32 / 20.0);
        let disp = ancho - izq_w - der_w;
        let m = if es_lista {
            Medida { disp1: disp, disp, x1: izq_w, x: izq_w, tabs }
        } else {
            Medida { disp1: disp - pri_w, disp, x1: izq_w + pri_w, x: izq_w, tabs }
        };
        let (piezas, lineas) = self.piezas(&renglones, p.alineacion == Alineacion::Justificada, &m);
        // Con los renglones cortados a mano, un poco más de sitio a la derecha: si en Word alguno
        // mide algo más de lo previsto, sigue siendo un renglón (sin él, su última palabra se iba
        // sola al siguiente). En uno justificado estiraría los renglones, y centrado los movería.
        let forzado = piezas.iter().any(|p| matches!(p, Pieza::Texto { salto: true, .. }));
        if forzado && marco.is_none() && !self.en_celda && !rtl && p.alineacion == Alineacion::Izquierda {
            der -= (0.04 * disp).clamp(2.0, 14.0);
        }
        if izq > 0.05 || der.abs() > 0.05 || !pri_xml.is_empty() {
            let _ = write!(ppr, r#"<w:ind w:left="{}" w:right="{}"{pri_xml}/>"#, tw(izq), tw(der));
        }
        let _ = write!(ppr, r#"<w:jc w:val="{jc}"/>"#);
        s.push_str("<w:p><w:pPr>");
        s.push_str(&ppr);
        s.push_str("</w:pPr>");
        s.push_str(&std::mem::take(&mut self.anclas));
        self.escribir_piezas(&renglones, &piezas, s);
        s.push_str("</w:p>");
        lineas
    }

    fn lib_ancho(&self, t: &str, tramo: &Tramo) -> f32 {
        self.natural(t, tramo)
    }

    /// Quita de un renglón los puntos de guía de una entrada de índice («Título ........ 12»):
    /// quedan el título y el número de página, y se devuelve dónde empieza y dónde acaba este, y
    /// si los puntos los pone la tabulación.
    fn separar_indice(&self, r: &mut Renglon) -> Option<(f32, f32, bool)> {
        if r.tramos.iter().any(|t| t.formula.is_some()) {
            return None;
        }
        let todo: String = r.tramos.iter().map(|t| t.texto.as_str()).collect();
        let (a, b) = ucx_modelo::puntos_de_guia(&todo)?;
        let der = r.caja.derecha();
        // Los de TeX, «. . . .», muy separados, se quedan como texto (los de Word van pegados),
        // pero aparte del título: el espaciado que los ajusta no debe separar sus letras.
        let guia = &todo[a..b];
        if guia.matches(' ').count() * 3 > guia.chars().count() {
            // (El número de página también aparte.)
            for (corte, a_la_derecha) in [(b, true), (a, false)] {
                let mut pos = 0;
                let Some(i) = r.tramos.iter().position(|t| {
                    pos += t.texto.len();
                    pos > corte
                }) else {
                    continue;
                };
                let t = r.tramos[i].clone();
                let (izq, dcha) = t.texto.split_at(corte - (pos - t.texto.len()));
                if izq.is_empty() {
                    continue;
                }
                let propio = |s: &str| self.natural(s.trim_end(), &t) * self.proporciones.get(&clave_letra(&t)).copied().unwrap_or(1.0);
                let ancho_izq = if a_la_derecha { t.ancho - propio(dcha) } else { propio(izq) };
                if ancho_izq > 0.0 && ancho_izq < t.ancho {
                    let uno = Tramo { texto: izq.to_string(), ancho: ancho_izq, ..t.clone() };
                    let otro = Tramo { texto: dcha.to_string(), x: t.x + ancho_izq, ancho: t.ancho - ancho_izq, ..t.clone() };
                    r.tramos.splice(i..=i, [uno, otro]);
                }
            }
            // El número, en su tabulación a la derecha: así acaban todos en el mismo sitio. Los
            // puntos que le quitan el hueco sobran.
            let j = r.tramos.len() - 1;
            let ancho_n = r.tramos[j].ancho;
            let x_pagina = der - ancho_n;
            if j == 0 || r.tramos[j].texto.contains('.') || !r.tramos[j - 1].texto.trim_end().ends_with('.') {
                return None;
            }
            r.tramos[j].x = x_pagina;
            let hueco = 1.6 * tam(r);
            let p = &mut r.tramos[j - 1];
            let n = p.texto.matches('.').count();
            let paso = p.ancho / n.max(1) as f32;
            let sobran = ((p.x + p.ancho - (x_pagina - hueco)) / paso.max(0.1)).ceil().max(0.0) as usize;
            if sobran + 3 >= n {
                return None;
            }
            for _ in 0..sobran {
                p.texto.truncate(p.texto.trim_end().len() - 1);
            }
            p.texto.truncate(p.texto.trim_end().len());
            p.ancho -= sobran as f32 * paso;
            return Some((x_pagina, der, false));
        }
        let mut out: Vec<Tramo> = Vec::new();
        let mut pos = 0;
        let mut x_pagina = f32::MAX;
        for t in &r.tramos {
            let (ini, fin) = (pos, pos + t.texto.len());
            pos = fin;
            // Lo que mide en el original un trozo de este tramo: lo de su letra, no en proporción al
            // tramo entero, cuyos puntos pueden ir más o menos separados que las letras.
            let mide = |s: &str| self.natural(s, t) * self.proporciones.get(&clave_letra(t)).copied().unwrap_or(1.0);
            if ini < a {
                let mut n = t.clone();
                n.texto = t.texto[..a.min(fin) - ini].trim_end_matches(if fin > a { ' ' } else { '\0' }).to_string();
                if fin > a {
                    n.ancho = mide(&n.texto);
                }
                out.push(n);
            }
            if fin > b {
                let mut n = t.clone();
                n.texto = t.texto[b.max(ini) - ini..].trim_end().to_string();
                if n.texto.is_empty() {
                    continue;
                }
                n.ancho = mide(&n.texto);
                n.x = if x_pagina == f32::MAX { der - n.ancho } else { t.x };
                x_pagina = x_pagina.min(n.x);
                out.push(n);
            }
        }
        // El título tiene que acabar antes que los puntos: si no, la tabulación no cabe.
        let previo = out.iter().take_while(|t| t.x < x_pagina).last()?;
        if previo.x + previo.ancho + 1.5 * tam(r) >= x_pagina {
            return None;
        }
        r.tramos = out;
        Some((x_pagina, der, true))
    }

    /// Lo que mide un texto en Word con la letra (y la escala) con que se escribe, sin interletrado.
    fn natural(&self, texto: &str, t: &Tramo) -> f32 {
        use ucx_fuentes::Medidor;
        let k = self.medidas.get(&clave_letra(t)).copied().unwrap_or(self.escala(t) as f32 / 100.0);
        self.lib.ancho(texto, &letra_office(t)) * k
    }

    /// La escala horizontal con que se escribe un tramo (en %).
    fn escala(&self, t: &Tramo) -> i32 {
        self.escalas.get(&clave_letra(t)).copied().unwrap_or(100)
    }

    /// Lo que mide un texto en Word con la letra de Office y un interletrado.
    fn ancho_word(&self, texto: &str, t: &Tramo, extra: f32) -> f32 {
        if texto.is_empty() {
            return 0.0;
        }
        if t.formula.is_some() {
            // Una fórmula: lo que medía en el original con holgura, repartido entre sus
            // caracteres; los espacios, como texto.
            let nucleo = texto.trim();
            let total = t.texto.trim().chars().count().max(1);
            let espacios = texto.chars().count() - nucleo.chars().count();
            // (LibreOffice pinta las fórmulas a 12 pt y con más aire: con esta medida el renglón
            // cabe en Word y en LibreOffice; en Word el texto de al lado puede ir algo apretado.)
            let k = (13.0 / t.letra.tam.max(1.0)).clamp(1.1, 1.4);
            let ancho = (t.ancho * k).max(t.formula.as_deref().map_or(0.0, |f| crate::omml::ancho_en_linea(f, t.letra.tam.max(12.0))));
            return ancho * nucleo.chars().count() as f32 / total as f32 + self.natural(&" ".repeat(espacios), t);
        }
        if ucx_modelo::bidi::tiene_rtl(texto) && t.ancho > 0.0 {
            // Árabe o hebreo: la medida de la librería no une las letras (las mide sueltas, más
            // anchas); vale lo que medía en el original, en proporción a sus letras.
            let total = t.texto.chars().count().max(1);
            return t.ancho * texto.chars().count() as f32 / total as f32;
        }
        self.natural(texto, t) + extra * texto.chars().count() as f32
    }

    /// El interletrado de un tramo para que mida en Word lo que medía en el original (como
    /// `letter-spacing` en pdf2htmlEX). En un renglón justificado (`ajustar` falso) el ancho
    /// incluye el estiramiento: se usa la proporción de la letra medida en el resto del documento.
    fn interletrado(&self, t: &Tramo, ajustar: bool) -> f32 {
        let base = t.texto.trim_end();
        let n = base.chars().count();
        // (Ni en la escritura árabe, cuyas letras van unidas, ni en la hebrea.)
        if n < 2 || t.ancho <= 0.0 || t.formula.is_some() || ucx_modelo::bidi::tiene_rtl(base) {
            return 0.0;
        }
        let natural = self.natural(base, t);
        let extra = if self.medidas.contains_key(&clave_letra(t)) {
            // (Lo que se aparta de la media son las letras de este trozo, no un espaciado.)
            0.0
        } else if ajustar {
            (t.ancho - natural) / n as f32
        } else {
            match self.proporciones.get(&clave_letra(t)) {
                Some(r) if (r - 1.0).abs() > 0.004 => (r - 1.0) * natural / n as f32,
                _ => 0.0,
            }
        };
        if extra.abs() > 0.02 && extra.abs() < t.letra.tam * 0.25 { (extra * 20.0).floor() / 20.0 } else { 0.0 }
    }

    /// La proporción entre el ancho original y el de la letra de Office de cada letra, medida en
    /// los renglones que no están justificados (su ancho es el natural).
    ///
    /// Si la letra se escribe con una sustituta de otras proporciones (Franklin Gothic, Impact o
    /// Arial Narrow como Arial), lo que se diferencian va a la escala horizontal del texto
    /// (`w:w`): las letras salen estrechas o anchas como las del original, no apretadas ni
    /// sueltas, y los renglones miden lo mismo en cualquier programa. El interletrado solo pone
    /// el resto.
    fn medir_proporciones(&mut self) {
        use ucx_fuentes::Medidor;
        /// Lo que miden en el original y con la sustituta: los renglones sueltos (la suma), y la
        /// proporción de cada trozo con lo que pesa.
        #[derive(Default)]
        struct Suma {
            original: f32,
            natural: f32,
            trozos: Vec<(f32, f32)>,
        }
        type Sumas = HashMap<ClaveLetra, Suma>;
        let mut sumas = Sumas::new();
        let ver = |p: &Parrafo, sumas: &mut Sumas| {
            let n = p.renglones.len();
            for (ri, r) in p.renglones.iter().enumerate() {
                let estirado = p.alineacion == Alineacion::Justificada && ri + 1 < n;
                for t in &r.tramos {
                    let base = t.texto.trim_end();
                    if base.chars().count() < 4 || t.ancho <= 0.0 || t.formula.is_some() {
                        continue;
                    }
                    let natural = self.lib.ancho(base, &letra_office(t));
                    let e = sumas.entry(clave_letra(t)).or_default();
                    if !estirado {
                        e.original += t.ancho;
                        e.natural += natural;
                    }
                    e.trozos.push((t.ancho / natural.max(0.1), natural));
                }
            }
        };
        for h in &self.doc.hojas {
            for b in h.bloques() {
                match b {
                    Bloque::Parrafo(p) => ver(p, &mut sumas),
                    Bloque::Tabla(t) => {
                        for c in &t.celdas {
                            for p in &c.parrafos {
                                ver(p, &mut sumas);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for (k, Suma { original: o, natural: n, mut trozos }) in sumas {
            let estrecha = k.0.eq_ignore_ascii_case(ARIAL_NARROW);
            let aproximada = ucx_fuentes::metrica_aproximada(&k.0);
            if estrecha || aproximada || familia_sustituida(&k.0) {
                // La proporción de los trozos menos estirados (el tercio más bajo): los renglones
                // justificados, que no siempre se reconocen como tales, solo la suben.
                trozos.sort_by(|a, b| a.0.total_cmp(&b.0));
                let total: f32 = trozos.iter().map(|t| t.1).sum();
                let mut suma = 0.0;
                let baja = trozos.iter().find(|t| {
                    suma += t.1;
                    suma >= 0.3 * total
                });
                let r = if estrecha { 0.82 } else { baja.filter(|_| total > 40.0).map_or(1.0, |t| t.0) };
                if aproximada {
                    self.medidas.insert(k, r.clamp(0.6, 1.6));
                    continue;
                }
                let escala = (r * 100.0).round().clamp(50.0, 160.0);
                if (escala - 100.0).abs() >= 3.0 {
                    self.escalas.insert(k.clone(), escala as i32);
                    self.proporciones.insert(k, r * 100.0 / escala);
                    continue;
                }
            }
            if n > 60.0 {
                self.proporciones.insert(k, (o / n).clamp(0.85, 1.15));
            }
        }
    }

    /// Los trozos de un párrafo tal como se escriben, y cuántos renglones ocupará en Word.
    ///
    /// Si Word, con las letras de Office y el interletrado, partiría los renglones donde se
    /// partían en el original (con un margen para los redondeos), se deja que el párrafo fluya
    /// (lo más editable, con guiones blandos donde había palabras partidas). Si no, cada renglón
    /// acaba con un salto de línea y, si aun así no cabe, se estrecha su interletrado: el párrafo
    /// ocupa los mismos renglones que en el original.
    fn piezas(&self, renglones: &[Renglon], justificado: bool, m: &Medida) -> (Vec<Pieza>, usize) {
        let n = renglones.len();
        let mut ps: Vec<Pieza> = Vec::new();
        for (ri, r) in renglones.iter().enumerate() {
            let tam_r = tam(r);
            for (ti, t) in r.tramos.iter().enumerate() {
                let mut texto = t.texto.clone();
                if ti > 0 {
                    let fin = r.tramos[ti - 1].x + r.tramos[ti - 1].ancho;
                    if t.x - fin > 1.5 * tam_r {
                        ps.push(Pieza::Tab { ri });
                        texto = texto.trim_start().to_string();
                    }
                }
                let mut guion = false;
                if ti + 1 == r.tramos.len() && ri + 1 < n {
                    // Fin de renglón: espacio, salvo guion de partición (que pasa a ser blando).
                    let siguiente = renglones[ri + 1].texto();
                    let partido = texto.ends_with('-') && !texto.ends_with(" -") && siguiente.chars().next().is_some_and(|c| c.is_lowercase()) && justificado;
                    if partido {
                        texto.pop();
                        guion = true;
                    } else if !texto.ends_with(' ') {
                        texto.push(' ');
                    }
                }
                if texto.is_empty() && !guion {
                    continue;
                }
                let extra = self.interletrado(t, !(justificado && ri + 1 < n));
                ps.push(Pieza::Texto { ri, ti, texto, extra, guion, salto: false });
            }
        }
        if ps.is_empty() {
            return (ps, n);
        }
        let bien = |c: &[(usize, bool)]| c.len() + 1 == n && c.iter().enumerate().all(|(i, &(ri, primera))| ri == i + 1 && primera);
        let tol = holgura(m.disp);
        // Con árabe o hebreo no se sabe cuánto medirá en Word (une las letras, cambia su forma):
        // los renglones van como en el original, con saltos de línea.
        let rtl = renglones.iter().any(|r| r.tramos.iter().any(|t| ucx_modelo::bidi::tiene_rtl(&t.texto)));
        if !rtl && [-0.5 * tol, tol].iter().all(|tol| bien(&self.cortes(renglones, &ps, &m.con(*tol)))) {
            return (ps, n);
        }
        // Saltos de línea donde acababa cada renglón.
        if n > 1 {
            for ri in 0..n - 1 {
                if let Some(Pieza::Texto { texto, guion, salto, .. }) = ps.iter_mut().rev().find(|p| matches!(p, Pieza::Texto { ri: r, .. } if *r == ri)) {
                    let t = texto.trim_end().to_string();
                    *texto = t;
                    if *guion {
                        texto.push('-');
                        *guion = false;
                    }
                    *salto = true;
                }
            }
        }
        // Y que cada renglón quepa: si no, se estrecha (lo que va tras su último tabulador).
        for ri in 0..n {
            let d = if ri == 0 { m.disp1 } else { m.disp };
            // Con margen: Word y LibreOffice redondean el avance de cada letra.
            let lim = d - 0.5 - 0.006 * d;
            let (ancho, letras, desde) = self.fin_renglon(renglones, &ps, ri, m);
            if ancho > lim && letras > 0 {
                let tope = -0.12 * tam(&renglones[ri]);
                let delta = ((lim - ancho) / letras as f32 * 20.0).floor() / 20.0;
                for p in ps.iter_mut().skip(desde) {
                    if let Pieza::Texto { ri: r, extra, texto, .. } = p
                        && *r == ri
                        && !ucx_modelo::bidi::tiene_rtl(texto)
                    {
                        *extra = (*extra + delta).max(tope.min(*extra));
                    }
                }
            }
        }
        if rtl {
            return (ps, n);
        }
        let lineas = self.cortes(renglones, &ps, m).len() + 1;
        (ps, lineas.max(n))
    }

    /// Dónde acaba en Word el renglón `ri` (sin los espacios del final), cuántas letras tiene
    /// tras su último tabulador y desde qué pieza.
    fn fin_renglon(&self, renglones: &[Renglon], ps: &[Pieza], ri: usize, m: &Medida) -> (f32, usize, usize) {
        let inicio = if ri == 0 { m.x1 } else { m.x };
        let mut x = 0.0f32;
        let mut letras = 0usize;
        let mut desde: Option<usize> = None;
        let mut sobra = 0.0f32;
        for (i, p) in ps.iter().enumerate() {
            match p {
                Pieza::Tab { ri: r } if *r == ri => {
                    x = m.salto(inicio + x) - inicio;
                    letras = 0;
                    desde = Some(i + 1);
                    sobra = 0.0;
                }
                Pieza::Texto { ri: r, ti, texto, extra, .. } if *r == ri => {
                    let t = &renglones[ri].tramos[*ti];
                    x += self.ancho_word(texto, t, *extra);
                    // (El interletrado no estrecha una fórmula.)
                    letras += if t.formula.is_some() { 0 } else { texto.chars().count() };
                    let fin = texto.len() - texto.trim_end().len();
                    sobra = self.ancho_word(&texto[texto.len() - fin..], t, *extra);
                    if desde.is_none() {
                        desde = Some(i);
                    }
                }
                _ => {}
            }
        }
        (x - sobra, letras, desde.unwrap_or(0))
    }

    /// Dónde parte Word los renglones (como Word: cada palabra va en el renglón si cabe). Devuelve,
    /// por cada renglón nuevo, el renglón del original donde empieza su primera palabra y si es
    /// la primera de ese renglón.
    fn cortes(&self, renglones: &[Renglon], ps: &[Pieza], m: &Medida) -> Vec<(usize, bool)> {
        struct Estado {
            x: f32,
            lim: f32,
            inicio_x: f32,
            out: Vec<(usize, bool)>,
        }
        let mut e = Estado { x: 0.0, lim: m.disp1, inicio_x: m.x1, out: Vec::new() };
        let colocar = |w: f32, inicio: (usize, bool), e: &mut Estado| {
            if e.x > 0.0 && e.x + w > e.lim {
                e.out.push(inicio);
                e.x = 0.0;
                e.lim = m.disp;
                e.inicio_x = m.x;
            }
            // Una palabra más larga que el renglón: Word la parte por letras.
            let mut w = w;
            while w > e.lim && e.lim > 1.0 {
                e.out.push((usize::MAX, false));
                w -= e.lim;
                e.lim = m.disp;
                e.inicio_x = m.x;
            }
            e.x += w;
        };
        let mut palabra = 0.0f32;
        let mut inicio = (0usize, true);
        let mut ri_previo = usize::MAX;
        for p in ps {
            let (ri, ti, texto, extra, guion, salto) = match p {
                Pieza::Tab { ri } => {
                    colocar(palabra, inicio, &mut e);
                    palabra = 0.0;
                    let x = m.salto(e.inicio_x + e.x) - e.inicio_x;
                    // Un tabulador que se sale del renglón manda lo que sigue al siguiente.
                    e.x = if x > e.lim { e.lim + 0.01 } else { x };
                    ri_previo = *ri;
                    inicio = (*ri, false);
                    continue;
                }
                Pieza::Texto { ri, ti, texto, extra, guion, salto } => (*ri, *ti, texto, *extra, *guion, *salto),
            };
            let t = &renglones[ri].tramos[ti];
            let mut nuevo_renglon = ri != ri_previo;
            ri_previo = ri;
            for trozo in texto.split_inclusive(' ') {
                let w = trozo.trim_end_matches(' ');
                let espacios = trozo.len() - w.len();
                if !w.is_empty() {
                    if palabra == 0.0 {
                        inicio = (ri, nuevo_renglon);
                    }
                    palabra += self.ancho_word(w, t, extra);
                }
                nuevo_renglon = false;
                if espacios > 0 {
                    colocar(palabra, inicio, &mut e);
                    palabra = 0.0;
                    e.x += self.ancho_word(&trozo[w.len()..], t, extra);
                }
            }
            if guion || salto {
                colocar(palabra, inicio, &mut e);
                palabra = 0.0;
            }
            if salto {
                e.out.push((ri + 1, true));
                e.x = 0.0;
                e.lim = m.disp;
                e.inicio_x = m.x;
            }
        }
        colocar(palabra, inicio, &mut e);
        e.out
    }

    fn escribir_piezas(&mut self, renglones: &[Renglon], ps: &[Pieza], s: &mut String) {
        let mut enlace_abierto: Option<Arc<str>> = None;
        for p in ps {
            match p {
                Pieza::Tab { .. } => {
                    self.cerrar_enlace(&mut enlace_abierto, s);
                    s.push_str("<w:r><w:tab/></w:r>");
                }
                Pieza::Texto { ri, ti, texto, extra, guion, salto } => {
                    let t = &renglones[*ri].tramos[*ti];
                    if t.enlace != enlace_abierto {
                        self.cerrar_enlace(&mut enlace_abierto, s);
                        if let Some(u) = &t.enlace {
                            let rid = self.rels.nueva(R_ENLACE, u, true);
                            let _ = write!(s, r#"<w:hyperlink r:id="{rid}">"#);
                            enlace_abierto = Some(u.clone());
                        }
                    }
                    self.run(t, texto, *extra, *guion, *salto, s);
                }
            }
        }
        self.cerrar_enlace(&mut enlace_abierto, s);
    }

    fn cerrar_enlace(&self, e: &mut Option<Arc<str>>, s: &mut String) {
        if e.take().is_some() {
            s.push_str("</w:hyperlink>");
        }
    }

    fn run(&mut self, t: &Tramo, texto: &str, extra: f32, guion: bool, salto: bool, s: &mut String) {
        if texto.is_empty() && !guion && !salto {
            return;
        }
        if let Some(fx) = &t.formula {
            // Fórmula en línea: `m:oMath` entre los espacios que la rodeaban.
            let mut plano = t.clone();
            plano.formula = None;
            let ini = &texto[..texto.len() - texto.trim_start().len()];
            let fin = &texto[texto.trim_end().len()..];
            self.run(&plano, ini, 0.0, false, false, s);
            if !texto.trim().is_empty() {
                s.push_str(&crate::omml::omath(fx, t.letra.tam));
            }
            self.run(&plano, if texto.trim().is_empty() { "" } else { fin }, 0.0, guion, salto, s);
            return;
        }
        let f = familia(t);
        *self.fuentes.entry(f.clone()).or_default() += texto.len();
        let mut rpr = format!(r#"<w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}" w:eastAsia="{0}"/>"#, esc(&f));
        if t.letra.negrita {
            rpr.push_str("<w:b/><w:bCs/>");
        }
        // (Los signos sueltos, rectos: las fuentes de signos de TeX se declaran inclinadas, pero no
        // lo son, y un «∗» inclinado parece un «≠».)
        if t.letra.cursiva && !texto.trim().chars().all(|c| matches!(c, '†' | '‡' | '×' | '·' | '±' | '÷' | '\u{2190}'..='\u{22FF}' | ',' | ' ')) {
            rpr.push_str("<w:i/><w:iCs/>");
        }
        if t.tachado {
            rpr.push_str("<w:strike/>");
        }
        if (t.color.r, t.color.g, t.color.b) != (0, 0, 0) {
            let _ = write!(rpr, r#"<w:color w:val="{}"/>"#, hex(t.color));
        }
        // Interletrado para que el tramo mida lo que medía en el original aunque la letra se
        // sustituya: así los renglones se parten igual.
        if tw(extra) != 0 {
            let _ = write!(rpr, r#"<w:spacing w:val="{}"/>"#, tw(extra));
        }
        let escala = self.escala(t);
        if escala != 100 {
            let _ = write!(rpr, r#"<w:w w:val="{escala}"/>"#);
        }
        if t.sube.abs() > 0.5 {
            let _ = write!(rpr, r#"<w:position w:val="{}"/>"#, (t.sube * 2.0).round() as i32);
        }
        let mp = (t.letra.tam * 2.0).round().max(2.0) as i32;
        let _ = write!(rpr, r#"<w:sz w:val="{mp}"/><w:szCs w:val="{mp}"/>"#);
        if t.subrayado {
            rpr.push_str(r#"<w:u w:val="single"/>"#);
        }
        if let Some(c) = t.resaltado {
            let _ = write!(rpr, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(c));
        }
        // Texto de derecha a izquierda: `w:rtl` y el idioma (para que Word le dé forma y escoja
        // la letra de escritura compleja).
        if let Some(lang) = idioma_rtl(texto) {
            let _ = write!(rpr, r#"<w:rtl/><w:lang w:bidi="{lang}"/>"#);
        }
        let _ = write!(s, r#"<w:r><w:rPr>{rpr}</w:rPr>"#);
        if !texto.is_empty() {
            let _ = write!(s, r#"<w:t xml:space="preserve">{}</w:t>"#, esc(texto));
        }
        if guion {
            s.push_str("<w:softHyphen/>");
        }
        if salto {
            s.push_str("<w:br/>");
        }
        s.push_str("</w:r>");
    }

    fn tabla(&mut self, t: &Tabla, c: (f32, f32), flotante: Option<Rect>, s: &mut String) -> f32 {
        let anchos: Vec<f32> = t.xs.windows(2).map(|w| (w[1] - w[0]).max(1.0)).collect();
        let total: f32 = anchos.iter().sum();
        s.push_str("<w:tbl><w:tblPr>");
        if let Some(r) = flotante {
            let _ = write!(
                s,
                r#"<w:tblpPr w:leftFromText="0" w:rightFromText="0" w:vertAnchor="page" w:horzAnchor="page" w:tblpX="{}" w:tblpY="{}"/><w:tblOverlap w:val="overlap"/>"#,
                tw(r.x),
                tw(r.y)
            );
        }
        let _ = write!(s, r#"<w:tblW w:w="{}" w:type="dxa"/>"#, tw(total));
        if flotante.is_none() {
            let _ = write!(s, r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, tw((t.xs[0] - c.0).max(0.0)));
        }
        if !t.con_lineas {
            s.push_str(r#"<w:tblBorders><w:top w:val="nil"/><w:left w:val="nil"/><w:bottom w:val="nil"/><w:right w:val="nil"/><w:insideH w:val="nil"/><w:insideV w:val="nil"/></w:tblBorders>"#);
        }
        s.push_str(r#"<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="0000"/></w:tblPr><w:tblGrid>"#);
        for a in &anchos {
            let _ = write!(s, r#"<w:gridCol w:w="{}"/>"#, tw(*a));
        }
        s.push_str("</w:tblGrid>");
        let filas = t.filas();
        let cols = t.cols();
        let mut total = 0.0;
        for f in 0..filas {
            let alto = t.ys[f + 1] - t.ys[f];
            // Primero las celdas (para saber lo que miden), luego la fila: alto exacto si lo de
            // dentro cabe (así ningún detalle de Word la hace crecer), si no «al menos».
            let mut fila = String::new();
            let mut contenido = 0.0f32;
            let mut ci = 0;
            while ci < cols {
                if let Some(cel) = t.celdas.iter().find(|x| x.fila == f && x.col == ci) {
                    let h = self.celda(t, cel, false, &mut fila);
                    if cel.filas <= 1 {
                        contenido = contenido.max(h);
                    }
                    ci += cel.cols.max(1);
                } else if let Some(arriba) = t.celdas.iter().find(|x| x.col == ci && x.fila < f && x.fila + x.filas > f) {
                    self.celda(t, arriba, true, &mut fila);
                    ci += arriba.cols.max(1);
                } else {
                    let _ = write!(fila, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/></w:tcPr>{PARRAFO_MINIMO}</w:tc>"#, tw(anchos[ci]));
                    ci += 1;
                }
            }
            // Una tabla flotante (modo exacto, o junto a otro bloque) va siempre con las filas
            // exactas: si algo de dentro mide más en Word, se recorta en vez de empujar la tabla
            // (y lo que viene detrás) fuera de la hoja.
            let exacta = (contenido <= alto + 0.3 || flotante.is_some()) && alto >= 2.0;
            if exacta {
                let _ = write!(s, r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="exact"/></w:trPr>"#, tw(alto));
                total += alto;
            } else {
                if std::env::var_os("UCX_DEPURAR").is_some() {
                    eprintln!("fila {f} de tabla: alto {alto:.1}, contenido {contenido:.1}");
                }
                let _ = write!(s, r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{}" w:hRule="atLeast"/></w:trPr>"#, tw(alto * 0.98));
                total += contenido.max(alto);
            }
            s.push_str(&fila);
            s.push_str("</w:tr>");
        }
        s.push_str("</w:tbl>");
        total
    }

    /// Una celda; devuelve lo que mide su contenido en Word.
    fn celda(&mut self, t: &Tabla, cel: &Celda, continua: bool, s: &mut String) -> f32 {
        let x0 = t.xs[cel.col];
        let x1 = t.xs[(cel.col + cel.cols).min(t.xs.len() - 1)];
        let _ = write!(s, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, tw(x1 - x0));
        if cel.cols > 1 {
            let _ = write!(s, r#"<w:gridSpan w:val="{}"/>"#, cel.cols);
        }
        if cel.filas > 1 {
            s.push_str(if continua { "<w:vMerge/>" } else { r#"<w:vMerge w:val="restart"/>"# });
        }
        if t.con_lineas {
            s.push_str("<w:tcBorders>");
            for (i, nombre) in ["top", "right", "bottom", "left"].iter().enumerate() {
                match cel.bordes[i] {
                    Some(b) => {
                        let _ = write!(s, r#"<w:{nombre} w:val="single" w:sz="{}" w:space="0" w:color="{}"/>"#, ((b.grosor * 8.0).round() as i32).clamp(2, 96), hex(b.color));
                    }
                    None => {
                        let _ = write!(s, r#"<w:{nombre} w:val="nil"/>"#);
                    }
                }
            }
            s.push_str("</w:tcBorders>");
        }
        if let Some(f) = cel.fondo {
            let _ = write!(s, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex(f));
        }
        s.push_str("</w:tcPr>");
        let mut alto = 1.0;
        if continua || cel.parrafos.is_empty() {
            s.push_str(PARRAFO_MINIMO);
        } else {
            let caja = (x0, x1);
            let y0 = t.ys[cel.fila];
            let disponible = t.ys[(cel.fila + cel.filas.max(1)).min(t.ys.len() - 1)] - y0;
            let lista = self.lista_abierta;
            // Con los espacios antes tal cual; si así la celda no cabe en su fila pero sus
            // renglones sí, se escribe otra vez con los espacios encogidos (piezas a media
            // altura, como los corchetes de una matriz, no deben hacer crecer la fila).
            let mut k = 1.0f32;
            for intento in 0..2 {
                let mut cuerpo = String::new();
                let mut previo = y0;
                let mut total_antes = 0.0f32;
                for p in &cel.parrafos {
                    // Una celda de un solo párrafo en una fila más baja que su interlineado (las
                    // tablas densas: letra de 8 pt a 8,5 pt entre filas): el interlineado se
                    // ajusta a la fila, sin bajar del tamaño de la letra, para que la fila sea
                    // exacta y no crezca.
                    let ajustado;
                    let p = if cel.parrafos.len() == 1 && linea_de(p) * p.renglones.len() as f32 > disponible + 0.05 {
                        let t = p.renglones.iter().map(tam).fold(0.0, f32::max);
                        let l = disponible / p.renglones.len() as f32;
                        if l >= t && l < p.interlineado {
                            let mut q = p.clone();
                            q.interlineado = (l * 20.0).floor() / 20.0;
                            ajustado = q;
                            &ajustado
                        } else {
                            p
                        }
                    } else {
                        p
                    };
                    let linea = linea_de(p);
                    let tope = p.renglones[0].base - linea * 0.8;
                    let antes = (tope - previo).max(0.0);
                    total_antes += antes;
                    self.en_celda = true;
                    let n = self.parrafo(p, caja, antes * k, None, &mut cuerpo);
                    self.en_celda = false;
                    previo += antes + linea * n as f32;
                }
                let medido = previo - y0 - total_antes * (1.0 - k);
                let renglones = previo - y0 - total_antes;
                if intento == 0 && medido > disponible + 0.3 && total_antes > 0.5 && renglones <= disponible {
                    k = ((disponible - renglones) / total_antes).clamp(0.0, 1.0);
                    self.lista_abierta = lista;
                    continue;
                }
                s.push_str(&cuerpo);
                alto = medido;
                break;
            }
        }
        s.push_str("</w:tc>");
        alto
    }

    /// Párrafos sueltos, cada renglón en un marco en su sitio de la hoja.
    fn marcos(&mut self, sueltos: Vec<Parrafo>, s: &mut String) {
        for p in en_orden_de_lectura(sueltos) {
            let alto_l = p.interlineado.max(tam(&p.renglones[0]));
            let caja = Rect::nuevo(p.caja.x, p.renglones[0].base - alto_l * 0.8, p.caja.ancho + 1.0, p.caja.alto);
            self.parrafo(&p, (p.caja.x, p.caja.derecha()), 0.0, Some(caja), s);
            // Word y LibreOffice juntan en un marco los párrafos seguidos con marco: uno vacío
            // de 0,1 pt entre ellos los mantiene separados.
            s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="2" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr></w:p>"#);
        }
    }

    /// Modo exacto: cada párrafo en un marco y cada tabla flotante, en su sitio.
    fn hoja_exacta(&mut self, h: &HojaFlujo, s: &mut String) {
        // Las anclas de la hoja, en un párrafo normal (no dentro de un marco).
        if !self.anclas.is_empty() {
            self.parrafo_vacio(s);
        }
        let mut imagenes = String::new();
        // Los párrafos, en orden de lectura: de arriba abajo y, en cada renglón, de izquierda a
        // derecha, con lo que comparte renglón en un solo marco (con tabulaciones). Así el texto
        // se lee (y se copia) como en el original: el importe junto a su concepto en un recibo,
        // no todos los importes al final.
        let sueltos: Vec<Parrafo> = h.franjas.iter().flat_map(|f| f.bloques.iter().flatten()).filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p) } else { None }).flat_map(piezas_exactas).collect();
        self.marcos(sueltos, s);
        for f in &h.franjas {
            for (ci, col) in f.bloques.iter().enumerate() {
                let c = f.columnas[ci];
                for b in col {
                    match b {
                        Bloque::Parrafo(_) => {}
                        Bloque::Tabla(t) => {
                            if !self.anclas.is_empty() {
                                self.parrafo_vacio(s);
                            }
                            self.tabla(t, c, Some(t.caja), s);
                            // Una tabla flotante debe ir seguida de un párrafo.
                            self.parrafo_vacio(s);
                        }
                        Bloque::Imagen(im) => {
                            // Ancladas al párrafo del final (no dentro de un marco).
                            if let Some(rid) = self.imagen(&im.id) {
                                let a = self.ancla(&rid, im.caja, false);
                                imagenes.push_str(&a);
                            }
                        }
                        Bloque::Dibujo(_) => {}
                        Bloque::Formula(e) => {
                            let alto = alto_ecuacion(e);
                            let x1 = if e.numero.is_some() { e.derecha_numero } else { e.caja.derecha() };
                            // Holgura a los lados: la fórmula de Word puede medir algo más.
                            let extra = (e.caja.ancho * 0.25).max(8.0);
                            let caja = Rect::nuevo((e.caja.x - extra / 2.0).max(0.0), e.caja.y - (alto - e.caja.alto) / 2.0, x1 - e.caja.x + extra, alto);
                            self.ecuacion(e, (caja.x, caja.derecha()), 0.0, alto, Some(caja), s);
                            s.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="2" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr></w:p>"#);
                        }
                    }
                }
            }
        }
        // Un párrafo normal al final: los marcos se anclan a él, y así se quedan en su hoja.
        self.anclas.push_str(&imagenes);
        self.parrafo_vacio(s);
    }

    fn terminar(mut self, cuerpo: String) -> Result<Vec<u8>, String> {
        let documento = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{cuerpo}</w:body></w:document>"#);
        // Estilos: la letra del cuerpo es la más usada.
        let cuerpo_letra = self.fuentes.iter().max_by_key(|x| x.1).map(|x| x.0.clone()).unwrap_or_else(|| "Calibri".into());
        let mut estilos = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}" w:eastAsia="{0}"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="es-ES"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:widowControl w:val="0"/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Prrafodelista"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="34"/><w:qFormat/></w:style><w:style w:type="table" w:default="1" w:styleId="Tablanormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="character" w:styleId="Hipervnculo"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style>"#,
            esc(&cuerpo_letra)
        );
        for n in 1..=6 {
            let _ = write!(
                estilos,
                r#"<w:style w:type="paragraph" w:styleId="Ttulo{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:outlineLvl w:val="{}"/></w:pPr></w:style>"#,
                n - 1
            );
        }
        estilos.push_str("</w:styles>");
        self.paquete.parte("word/styles.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"), estilos);
        self.rels.nueva(R_ESTILOS, "styles.xml", false);
        if !self.numeros.is_empty() {
            let mut num = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#);
            for (i, f) in self.formatos.iter().enumerate() {
                let mut fuente = String::new();
                if f.formato == "bullet" {
                    fuente.push_str(r#"<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/>"#);
                }
                if let Some(c) = &f.color {
                    let _ = write!(fuente, r#"<w:color w:val="{c}"/>"#);
                }
                if f.posicion != 0 {
                    let _ = write!(fuente, r#"<w:position w:val="{}"/>"#, f.posicion);
                }
                if let Some(t) = f.tam {
                    let _ = write!(fuente, r#"<w:sz w:val="{t}"/><w:szCs w:val="{t}"/>"#);
                }
                if !fuente.is_empty() {
                    fuente = format!("<w:rPr>{fuente}</w:rPr>");
                }
                let _ = write!(
                    num,
                    r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="{}"/><w:lvlText w:val="{}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>{fuente}</w:lvl></w:abstractNum>"#,
                    f.formato,
                    esc(&f.texto)
                );
            }
            for (i, (f, inicio)) in self.numeros.iter().enumerate() {
                let _ = write!(
                    num,
                    r#"<w:num w:numId="{}"><w:abstractNumId w:val="{f}"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="{inicio}"/></w:lvlOverride></w:num>"#,
                    i + 1
                );
            }
            num.push_str("</w:numbering>");
            self.paquete.parte("word/numbering.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"), num);
            self.rels.nueva("http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering", "numbering.xml", false);
        }
        let ajustes = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:defaultTabStop w:val="708"/><w:characterSpacingControl w:val="doNotCompress"/></w:settings>"#;
        self.paquete.parte("word/settings.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"), ajustes);
        self.rels.nueva("http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings", "settings.xml", false);
        // Dos tablas seguidas sin un párrafo entre ellas son, para Word y LibreOffice, una sola:
        // juntan sus rejillas y las columnas salen estrechas y desplazadas.
        let documento = documento.replace("</w:tbl><w:tbl>", &format!("</w:tbl>{PARRAFO_MINIMO}<w:tbl>"));
        self.paquete.parte("word/document.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"), documento);
        self.paquete.parte("word/_rels/document.xml.rels", None, self.rels.xml());
        let mut raiz = Relaciones::default();
        raiz.nueva(R_DOC, "word/document.xml", false);
        propiedades(&mut self.paquete, &mut raiz, self.doc.meta.titulo.as_deref(), self.doc.meta.autor.as_deref());
        self.paquete.parte("_rels/.rels", None, raiz.xml());
        self.paquete.terminar()
    }
}

/// El margen con que se comprueba si Word parte los renglones como el original (lo que pueden
/// diferir sus medidas de las nuestras por redondeos).
/// El idioma de un texto de derecha a izquierda (`he-IL` si lleva hebreo, `ar-SA` si árabe), o
/// `None` si no lleva letras de esas escrituras.
fn idioma_rtl(texto: &str) -> Option<&'static str> {
    let c = texto.chars().find(|c| ucx_modelo::bidi::es_rtl(*c))?;
    Some(if ('\u{0590}'..='\u{05FF}').contains(&c) || ('\u{FB1D}'..='\u{FB4F}').contains(&c) { "he-IL" } else { "ar-SA" })
}

fn holgura(ancho: f32) -> f32 {
    0.5 + 0.004 * ancho.max(0.0)
}

/// Un párrafo vacío de 1 pt (celdas vacías, anclas).
/// Las cajas de todos los renglones de una hoja (en el flujo, en tablas y flotantes).
fn renglones_de_hoja(h: &HojaFlujo) -> Vec<Rect> {
    fn de_bloque(b: &Bloque, out: &mut Vec<Rect>) {
        match b {
            Bloque::Parrafo(p) => out.extend(p.renglones.iter().filter(|r| r.tramos.iter().any(|t| !t.texto.trim().is_empty())).map(|r| r.caja)),
            Bloque::Tabla(t) => {
                for c in &t.celdas {
                    for p in &c.parrafos {
                        de_bloque(&Bloque::Parrafo(p.clone()), out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for f in &h.franjas {
        for b in f.bloques.iter().flatten() {
            de_bloque(b, &mut out);
        }
    }
    for b in &h.flotantes {
        de_bloque(b, &mut out);
    }
    out
}

/// El área común de dos cajas.
fn solape(a: &Rect, b: &Rect) -> f32 {
    let w = a.derecha().min(b.derecha()) - a.x.max(b.x);
    let h = a.abajo().min(b.abajo()) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

const PARRAFO_MINIMO: &str = r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr></w:p>"#;

/// En modo exacto, un párrafo cuyos renglones llevan piezas separadas (tabulaciones, piezas de
/// tamaños muy distintos como la cabecera de un formulario) va en un marco por pieza: así cada
/// una queda en su sitio sin depender de cómo Word mida las tabulaciones ni del interlineado.
fn piezas_exactas(p: &Parrafo) -> Vec<Parrafo> {
    // (Los tramos de un párrafo de derecha a izquierda van en orden lógico: de derecha a
    // izquierda en la hoja. El hueco entre dos es el que hay entre sus cajas.)
    let rtl = ucx_modelo::bidi::parrafo_rtl(p);
    let hueco = |a: &ucx_modelo::Tramo, b: &ucx_modelo::Tramo| if rtl { (b.x - (a.x + a.ancho)).max(a.x - (b.x + b.ancho)) } else { b.x - (a.x + a.ancho) };
    let separado = |r: &Renglon| {
        let t = tam(r);
        r.tramos.windows(2).any(|w| hueco(&w[0], &w[1]).abs() > 1.5 * t)
    };
    let tams: Vec<f32> = p.renglones.iter().map(tam).collect();
    let mezcla = tams.iter().cloned().fold(0.0, f32::max) > 1.4 * tams.iter().cloned().fold(f32::MAX, f32::min);
    if !mezcla && !p.renglones.iter().any(separado) && p.interlineado >= tams[0] * 0.95 {
        return vec![p.clone()];
    }
    let mut out = Vec::new();
    for r in &p.renglones {
        let t = tam(r);
        let mut grupos: Vec<Vec<ucx_modelo::Tramo>> = Vec::new();
        let mut tramos = r.tramos.clone();
        if !rtl {
            tramos.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        for tr in &tramos {
            match grupos.last_mut() {
                Some(g) if hueco(g.last().unwrap(), tr) <= 1.5 * t => g.push(tr.clone()),
                _ => grupos.push(vec![tr.clone()]),
            }
        }
        for g in grupos {
            let x0 = g.iter().map(|t| t.x).fold(f32::MAX, f32::min);
            let x1 = g.iter().map(|t| t.x + t.ancho).fold(f32::MIN, f32::max);
            let tg = g.iter().map(|t| t.letra.tam).fold(0.0, f32::max).max(1.0);
            let ren = Renglon { base: r.base, caja: Rect::nuevo(x0, r.base - tg * 0.8, x1 - x0, tg), tramos: g };
            out.push(Parrafo {
                caja: ren.caja,
                renglones: vec![ren],
                alineacion: if rtl { Alineacion::Derecha } else { Alineacion::Izquierda },
                sangria: 0.0,
                sangria_primera: 0.0,
                sangria_derecha: 0.0,
                antes: 0.0,
                interlineado: tg * 1.17,
                titulo: None,
                lista: None,
                tabulaciones: Vec::new(),
                fondo: None,
            });
        }
    }
    out
}

/// Los párrafos de una hoja exacta en orden de lectura. Un párrafo de varios renglones que
/// comparte línea base con otro (la columna de conceptos de un recibo junto a la de importes) se
/// parte en renglones; los renglones sueltos de una misma línea base (y letra parecida, sin
/// pisarse) van en un solo párrafo, con una tabulación donde empieza cada pieza; y todo se
/// ordena de arriba abajo y de izquierda a derecha.
fn en_orden_de_lectura(ps: Vec<Parrafo>) -> Vec<Parrafo> {
    let bases: Vec<Vec<f32>> = ps.iter().map(|p| p.renglones.iter().map(|r| r.base).collect()).collect();
    let comparte = |i: usize, b: f32| bases.iter().enumerate().any(|(j, v)| j != i && v.iter().any(|x| (x - b).abs() < 1.0));
    // 1. Partir los párrafos de varios renglones que comparten renglón con otro.
    let mut uno: Vec<Parrafo> = Vec::new();
    for (i, p) in ps.into_iter().enumerate() {
        let rtl = ucx_modelo::bidi::parrafo_rtl(&p);
        if p.renglones.len() > 1 && !rtl && p.renglones.iter().any(|r| comparte(i, r.base)) {
            for r in &p.renglones {
                let tg = tam(r);
                uno.push(Parrafo {
                    caja: Rect::nuevo(r.caja.x, r.base - tg * 0.8, r.caja.ancho, tg),
                    renglones: vec![r.clone()],
                    alineacion: Alineacion::Izquierda,
                    sangria: 0.0,
                    sangria_primera: 0.0,
                    sangria_derecha: 0.0,
                    antes: 0.0,
                    interlineado: p.interlineado,
                    titulo: None,
                    lista: None,
                    tabulaciones: Vec::new(),
                    fondo: None,
                });
            }
        } else {
            uno.push(p);
        }
    }
    // 2. Juntar los de un renglón con la misma línea base.
    let simple = |p: &Parrafo| p.renglones.len() == 1 && p.lista.is_none() && p.titulo.is_none() && p.fondo.is_none() && !ucx_modelo::bidi::parrafo_rtl(p);
    uno.sort_by(|a, b| a.renglones[0].base.total_cmp(&b.renglones[0].base).then(a.caja.x.total_cmp(&b.caja.x)));
    let mut out: Vec<Parrafo> = Vec::new();
    let mut usado = vec![false; uno.len()];
    for i in 0..uno.len() {
        if usado[i] {
            continue;
        }
        usado[i] = true;
        let mut p = uno[i].clone();
        if simple(&p) {
            let base = p.renglones[0].base;
            let t0 = tam(&p.renglones[0]);
            let mut grupo: Vec<usize> = vec![i];
            for j in i + 1..uno.len() {
                let q = &uno[j];
                if q.renglones[0].base - base > 1.0 {
                    break;
                }
                let tq = tam(&q.renglones[0]);
                // (Solo con un hueco grande entre piezas: con la letra de Word el texto de antes
                // de una tabulación cercana podría pasarla y lo de después se iría lejos.)
                let lejos = grupo.iter().all(|&k| (q.caja.x - uno[k].caja.derecha()).max(uno[k].caja.x - q.caja.derecha()) > 3.0 * t0.max(tq));
                if !usado[j] && simple(q) && (q.renglones[0].base - base).abs() < 1.0 && t0.max(tq) < 1.3 * t0.min(tq) && lejos {
                    grupo.push(j);
                }
            }
            if grupo.len() > 1 {
                grupo.sort_by(|&a, &b| uno[a].caja.x.total_cmp(&uno[b].caja.x));
                let primero = &uno[grupo[0]];
                let mut r = primero.renglones[0].clone();
                let mut tabs = Vec::new();
                let x0 = primero.caja.x;
                for &k in &grupo[1..] {
                    usado[k] = true;
                    let q = &uno[k];
                    let mut tramos = q.renglones[0].tramos.clone();
                    // Con tabulación (relativa al marco: su sangría es cero).
                    tabs.push(q.caja.x - x0);
                    r.tramos.append(&mut tramos);
                    let x1 = r.caja.derecha().max(q.caja.derecha());
                    r.caja.ancho = x1 - r.caja.x;
                    let y0 = r.caja.y.min(q.renglones[0].caja.y);
                    r.caja.alto = r.caja.abajo().max(q.renglones[0].caja.abajo()) - y0;
                    r.caja.y = y0;
                }
                let caja = Rect::nuevo(x0, p.caja.y.min(r.caja.y), r.caja.derecha() - x0, p.caja.alto.max(r.caja.alto));
                p = Parrafo {
                    caja,
                    renglones: vec![r],
                    alineacion: Alineacion::Izquierda,
                    sangria: 0.0,
                    sangria_primera: 0.0,
                    sangria_derecha: 0.0,
                    antes: 0.0,
                    interlineado: p.interlineado,
                    titulo: None,
                    lista: None,
                    tabulaciones: tabs,
                    fondo: None,
                };
            }
        }
        out.push(p);
    }
    out
}

/// El alto del renglón de una fórmula aparte (el de su tinta en el original, con algo de aire).
fn alto_ecuacion(e: &Ecuacion) -> f32 {
    // El alto de la tinta del original y un poco de aire: así la hoja mide lo mismo que el
    // original (LibreOffice, que la pinta a 12 pt, puede recortar algo arriba o abajo).
    let alto = (e.caja.alto + 0.2 * e.tam).max(1.15 * e.tam);
    tw(alto) as f32 / 20.0
}

fn tope_de(b: &Bloque) -> f32 {
    match b {
        Bloque::Parrafo(p) => p.renglones[0].base - linea_de(p) * 0.8,
        otro => otro.caja().y,
    }
}

fn tam(r: &Renglon) -> f32 {
    r.tramos.iter().map(|t| t.letra.tam).fold(0.0, f32::max).max(1.0)
}

/// El interlineado exacto con que se escribe un párrafo (lo que mide cada renglón en Word).
fn linea_de(p: &Parrafo) -> f32 {
    let l = p.interlineado.max(p.renglones.iter().map(tam).fold(0.0, f32::max));
    tw(l) as f32 / 20.0
}

/// La letra con la familia de Office con que la escribe (y la mide) Word.
fn letra_office(t: &Tramo) -> ucx_modelo::Letra {
    let mut l = t.letra.clone();
    l.familia = Arc::from(familia(t).as_str());
    // Word solo tiene medios puntos: la letra se mide al tamaño con que se escribe.
    l.tam = (t.letra.tam * 2.0).round().max(2.0) / 2.0;
    l
}

/// Una letra del documento: su familia original (dos que se escriben con la misma sustituta no
/// miden igual), negrita y cursiva.
type ClaveLetra = (Arc<str>, bool, bool);

fn clave_letra(t: &Tramo) -> ClaveLetra {
    (t.letra.familia.clone(), t.letra.negrita, t.letra.cursiva)
}

/// Si una familia se escribe con otra que no mide como ella.
fn familia_sustituida(familia: &str) -> bool {
    !ucx_fuentes::nombre_office(familia).eq_ignore_ascii_case(&familia_escrita(familia))
}

/// Los párrafos de un renglón seguidos que comparten línea base (el título de un índice y su
/// número de página, que el análisis separa por el hueco): en flujo irían en dos renglones y la
/// hoja crecería. Van en un solo párrafo, con una tabulación donde empezaba el segundo.
fn juntar_misma_base(col: &[Bloque], c: (f32, f32)) -> Vec<Bloque> {
    let mut out: Vec<Bloque> = Vec::with_capacity(col.len());
    for b in col {
        if let (Some(Bloque::Parrafo(p)), Bloque::Parrafo(q)) = (out.last_mut(), b)
            && p.renglones.len() == 1
            && q.renglones.len() == 1
            && p.lista.is_none()
            && q.lista.is_none()
            && p.fondo == q.fondo
            && matches!(p.alineacion, Alineacion::Izquierda | Alineacion::Justificada)
            && !ucx_modelo::bidi::parrafo_rtl(p)
            && !ucx_modelo::bidi::parrafo_rtl(q)
            && (p.renglones[0].base - q.renglones[0].base).abs() < 1.0
        {
            let (tp, tq) = (tam(&p.renglones[0]), tam(&q.renglones[0]));
            let hueco = q.renglones[0].caja.x - p.renglones[0].caja.derecha();
            if hueco > 2.0 * tp.max(tq) && tp.max(tq) < 1.3 * tp.min(tq) && q.renglones[0].caja.x > c.0 {
                let r = &mut p.renglones[0];
                let qr = &q.renglones[0];
                r.tramos.extend(qr.tramos.iter().cloned());
                let x1 = r.caja.derecha().max(qr.caja.derecha());
                let y0 = r.caja.y.min(qr.caja.y);
                r.caja.alto = r.caja.abajo().max(qr.caja.abajo()) - y0;
                r.caja.y = y0;
                r.caja.ancho = x1 - r.caja.x;
                p.tabulaciones.push(qr.caja.x - c.0);
                p.tabulaciones.sort_by(f32::total_cmp);
                p.alineacion = Alineacion::Izquierda;
                p.sangria_derecha = 0.0;
                let x0 = p.caja.x;
                let y0 = p.caja.y.min(q.caja.y);
                p.caja = Rect::nuevo(x0, y0, x1 - x0, p.caja.abajo().max(q.caja.abajo()) - y0);
                continue;
            }
        }
        out.push(b.clone());
    }
    out
}

/// Saca de una hoja su pie: los uno o dos renglones sueltos del borde de abajo, tras un hueco. En
/// el flujo, colgados del último párrafo, cualquier renglón de más del cuerpo (otra letra, otro
/// programa) los mandaría solos a una hoja nueva.
fn apartar_pie(h: &mut HojaFlujo) -> Vec<Parrafo> {
    let mut pie: Vec<Parrafo> = Vec::new();
    let Some(f) = h.franjas.last() else { return pie };
    if f.columnas.len() != 1 {
        return pie;
    }
    let col = &f.bloques[0];
    let mut k = col.len();
    while k > 0
        && let Bloque::Parrafo(p) = &col[k - 1]
        && p.renglones.len() == 1
        && p.lista.is_none()
        && p.fondo.is_none()
        && p.renglones[0].base - tam(&p.renglones[0]) > h.alto * 0.88
        && col.len() - k < 2
    {
        k -= 1;
    }
    if k == col.len() {
        return pie;
    }
    let tope = tope_de(&col[k]);
    let encima = match (k > 0, h.franjas.len() > 1) {
        (true, _) => col[k - 1].caja().abajo(),
        (_, true) => h.franjas[h.franjas.len() - 2].y1,
        // Una hoja sin nada más: su contenido es ese renglón.
        _ => return pie,
    };
    if tope - encima < 18.0 {
        return pie;
    }
    let f = h.franjas.last_mut().unwrap();
    pie = f.bloques[0].drain(k..).filter_map(|b| if let Bloque::Parrafo(p) = b { Some(p) } else { None }).collect();
    if f.bloques[0].is_empty() {
        h.franjas.pop();
    }
    pie
}

/// Qué bloques de una columna comparten altura con otro (están lado a lado): esos no pueden ir
/// uno tras otro en el flujo.
fn lado_a_lado(col: &[Bloque]) -> Vec<bool> {
    let cajas: Vec<Rect> = col.iter().map(|b| b.caja()).collect();
    (0..col.len())
        .map(|i| {
            let (a, contiene) = (cajas[i], |b: &Rect| b.x >= cajas[i].x - 2.0 && b.derecha() <= cajas[i].derecha() + 2.0 && b.y >= cajas[i].y - 2.0 && b.abajo() <= cajas[i].abajo() + 2.0);
            // Lo que contiene a otro (una tabla con una imagen dentro) sigue en el flujo; lo de
            // dentro va anclado.
            !matches!(col[i], Bloque::Parrafo(_)) && (0..col.len()).any(|j| j != i && a.abajo().min(cajas[j].abajo()) - a.y.max(cajas[j].y) > 3.0 && !contiene(&cajas[j]))
        })
        .collect()
}

/// Si una hoja es un formulario (cajas, casillas, muchos rótulos cortos sueltos): esas hojas se
/// ven mejor en modo exacto (cada cosa en su sitio) que en flujo.
fn pagina_de_formulario(h: &HojaFlujo) -> bool {
    let Some(pg) = &h.original else { return false };
    // Rectángulos y líneas de la hoja (las cajas del formulario), salvo los de las figuras (los
    // dibujos que el análisis juntó con sus rótulos: una gráfica, un diagrama).
    let figuras: Vec<Rect> = h
        .flotantes
        .iter()
        .filter_map(|b| match b {
            Bloque::Dibujo(d) if d.elementos.iter().any(|e| matches!(e, ucx_modelo::Elemento::Texto(_))) => Some(d.caja),
            _ => None,
        })
        .collect();
    fn contar(els: &[ucx_modelo::Elemento], dx: f32, dy: f32, figuras: &[Rect], n: &mut usize) {
        let en_figura = |x0: f32, y0: f32, x1: f32, y1: f32| figuras.iter().any(|f| x0.min(x1) >= f.x - 2.0 && x0.max(x1) <= f.derecha() + 2.0 && y0.min(y1) >= f.y - 2.0 && y0.max(y1) <= f.abajo() + 2.0);
        for e in els {
            match e {
                ucx_modelo::Elemento::Rect { rect: r, .. } => *n += usize::from(!en_figura(r.x + dx, r.y + dy, r.derecha() + dx, r.abajo() + dy)),
                ucx_modelo::Elemento::Linea { desde: a, hasta: b, .. } => *n += usize::from(!en_figura(a.0 + dx, a.1 + dy, b.0 + dx, b.1 + dy)),
                ucx_modelo::Elemento::Grupo { elementos, transformada: m, .. } => {
                    // Solo los traslados se siguen con su desplazamiento (lo girado o escalado
                    // cuenta como fuera de las figuras).
                    if (m[0] - 1.0).abs() < 1e-3 && m[1].abs() < 1e-3 && m[2].abs() < 1e-3 && (m[3] - 1.0).abs() < 1e-3 {
                        contar(elementos, dx + m[4], dy + m[5], figuras, n)
                    } else {
                        contar(elementos, dx, dy, &[], n)
                    }
                }
                ucx_modelo::Elemento::Efecto { elementos, .. } => contar(elementos, dx, dy, figuras, n),
                _ => {}
            }
        }
    }
    let mut cajas = 0;
    contar(&pg.elementos, 0.0, 0.0, &figuras, &mut cajas);
    let mut parrafos = 0usize;
    let mut cortos = 0usize;
    let mut letras = 0usize;
    let mut en_tablas = 0usize;
    let mut celdas = 0usize;
    for b in h.bloques() {
        match b {
            Bloque::Parrafo(p) => {
                parrafos += 1;
                let n = p.texto().chars().count();
                letras += n;
                if p.renglones.len() == 1 && n < 45 {
                    cortos += 1;
                }
            }
            Bloque::Tabla(t) => {
                // Una tabla de datos (muchas filas, casi todas las celdas llenas, como las de
                // retenciones) no es la rejilla de un formulario (cuyas celdas son casillas
                // vacías por rellenar): su texto cuenta como texto corriente.
                let llenas = t.celdas.iter().filter(|c| !c.parrafos.is_empty()).count();
                if t.filas() >= 8 && llenas * 10 >= t.celdas.len() * 7 {
                    letras += t.celdas.iter().flat_map(|c| &c.parrafos).map(|p| p.texto().chars().count()).sum::<usize>();
                    continue;
                }
                for c in &t.celdas {
                    celdas += 1;
                    for p in &c.parrafos {
                        let n = p.texto().chars().count();
                        en_tablas += n;
                    }
                }
            }
            _ => {}
        }
    }
    let total = (letras + en_tablas).max(1);
    // Muchas cajas y casi todo rótulos cortos sueltos (las celdas de una tabla no cuentan: una
    // tabla de resultados en un artículo no hace de la hoja un formulario), o casi todo el texto
    // en una rejilla de muchas celdas.
    cajas >= 40 && (parrafos >= 12 && cortos * 10 >= parrafos * 6 || en_tablas * 10 >= total * 4 && celdas >= 20)
}

/// El formato de numeración de Word para un rótulo, y su valor inicial.
fn formato_de(rotulo: &str, numerada: bool) -> Option<(FormatoLista, u32)> {
    if !numerada {
        return Some((FormatoLista { formato: "bullet", texto: rotulo.to_string(), color: None, tam: None, posicion: 0 }, 1));
    }
    let abre = rotulo.starts_with('(');
    let cierre = if rotulo.ends_with(')') { ")" } else { "." };
    let cuerpo = rotulo.trim_start_matches('(').trim_end_matches(['.', ')']);
    if cuerpo.contains('.') {
        return None; // 1.2. — numeración de varios niveles: se deja como texto.
    }
    let texto = format!("{}%1{cierre}", if abre { "(" } else { "" });
    if let Ok(n) = cuerpo.parse::<u32>() {
        return Some((FormatoLista { formato: "decimal", texto, color: None, tam: None, posicion: 0 }, n));
    }
    let c = cuerpo.chars().next()?;
    if cuerpo.chars().count() == 1 && c.is_ascii_alphabetic() && !"ivxIVX".contains(c) {
        let n = (c.to_ascii_lowercase() as u32) - ('a' as u32) + 1;
        let f = if c.is_ascii_lowercase() { "lowerLetter" } else { "upperLetter" };
        return Some((FormatoLista { formato: f, texto, color: None, tam: None, posicion: 0 }, n));
    }
    let romano = |s: &str| -> Option<u32> {
        let v = |c: char| match c.to_ascii_lowercase() {
            'i' => Some(1),
            'v' => Some(5),
            'x' => Some(10),
            'l' => Some(50),
            'c' => Some(100),
            _ => None,
        };
        let ds: Option<Vec<u32>> = s.chars().map(v).collect();
        let ds = ds?;
        let mut t = 0i32;
        for (i, d) in ds.iter().enumerate() {
            if ds.get(i + 1).is_some_and(|n| n > d) {
                t -= *d as i32;
            } else {
                t += *d as i32;
            }
        }
        (t > 0).then_some(t as u32)
    };
    let n = romano(cuerpo)?;
    let f = if c.is_ascii_lowercase() { "lowerRoman" } else { "upperRoman" };
    Some((FormatoLista { formato: f, texto, color: None, tam: None, posicion: 0 }, n))
}

/// Quita el rótulo de lista del primer renglón (`x_texto`: donde empieza el texto tras él).
fn quitar_rotulo(r: &mut Renglon, rotulo: &str, x_texto: f32) {
    if let Some(t) = r.tramos.first_mut() {
        let s = t.texto.trim_start();
        if let Some(resto) = s.strip_prefix(rotulo) {
            t.texto = resto.trim_start().to_string();
            // Lo que mide ya no incluye el rótulo (para el interletrado).
            if x_texto > t.x && x_texto < t.x + t.ancho {
                t.ancho = t.x + t.ancho - x_texto;
                t.x = x_texto;
            }
        }
    }
    if r.tramos.first().is_some_and(|t| t.texto.is_empty()) {
        r.tramos.remove(0);
    }
    if let Some(t) = r.tramos.first_mut() {
        t.texto = t.texto.trim_start().to_string();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Read;
    use ucx_fuentes::Medidor;
    use ucx_modelo::{Color, Elemento, Hojas, Letra, Meta, Pagina, Recursos, Texto};

    fn texto(x: f32, y: f32, s: &str, tam: f32, ancho: f32) -> Elemento {
        Elemento::Texto(Texto {
            x,
            y,
            letra: Letra::nueva("Times New Roman", tam),
            color: Color::NEGRO,
            texto: s.into(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho,
            campo: None,
            enlace: None,
        })
    }

    fn docx(paginas: Vec<Pagina>) -> String {
        let h = Hojas { paginas: paginas.into_iter().map(Arc::new).collect(), recursos: Recursos::nuevo(), meta: Meta::default(), origen: Default::default() };
        let d = ucx_pdf::analizar(&h);
        let b = documento_a_docx(&d, &OpcionesDocx::default(), Libreria::global()).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
        let mut s = String::new();
        z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
        s
    }

    fn natural(s: &str, tam: f32) -> f32 {
        Libreria::global().ancho(s, &Letra::nueva("Times New Roman", tam))
    }

    #[test]
    fn renglones_que_en_word_no_caben_acaban_en_salto_de_linea() {
        // Un párrafo justificado cuyo original apretaba los espacios (como TeX): con la letra de
        // Office cada renglón mide más que la columna, así que cada uno acaba en un salto y se
        // estrecha: ocupa los mismos renglones que en el original.
        let rs = [
            "The goal of reducing sequential computation also forms the foundation of the",
            "Extended Neural GPU, ByteNet and ConvS2S, all of which use convolutional neural",
            "networks as basic building block, computing hidden representations in parallel",
            "for all input and output positions.",
        ];
        let ancho = rs[..3].iter().map(|r| natural(r, 10.0)).fold(f32::MAX, f32::min) * 0.96;
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for (i, r) in rs.iter().enumerate() {
            let w = if i < 3 { ancho } else { natural(r, 10.0) * 0.97 };
            p.elementos.push(texto(100.0, 100.0 + i as f32 * 12.0, r, 10.0, w));
        }
        assert!(natural(rs[1], 10.0) > ancho);
        let x = docx(vec![p]);
        assert_eq!(x.matches("<w:br/>").count(), 3, "{x}");
        assert!(x.contains(r#"<w:spacing w:val="-"#));
    }

    /// Un texto con otra letra, que mide `k` veces lo que mide en Arial.
    fn con_letra(x: f32, y: f32, s: &str, familia: &str, k: f32) -> Elemento {
        let Elemento::Texto(mut t) = texto(x, y, s, 10.0, Libreria::global().ancho(s, &Letra::nueva("Arial", 10.0)) * k) else { unreachable!() };
        t.letra.familia = Arc::from(familia);
        Elemento::Texto(t)
    }

    #[test]
    fn una_letra_estrecha_se_escribe_con_arial_a_escala() {
        let rs = ["Los censos de población constituyen la fuente de datos por excelencia para", "conocer las características de la población de un país y de sus regiones."];
        for (familia, k, escala) in [("Arial Narrow", 0.82, 82), ("Franklin Gothic Inventada", 0.9, 90), ("Muy Ancha Inventada", 1.2, 120)] {
            let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
            for (i, r) in rs.iter().enumerate() {
                p.elementos.push(con_letra(100.0, 100.0 + i as f32 * 12.0, r, familia, k));
            }
            let x = docx(vec![p]);
            assert!(x.contains(r#"w:ascii="Arial""#) && !x.contains(familia), "{x}");
            assert!(x.contains(&format!(r#"<w:w w:val="{escala}"/>"#)), "{familia}: {x}");
            assert!(!x.contains("<w:br/>"), "{x}");
        }
    }

    #[test]
    fn una_entrada_de_indice_lleva_tabulacion_con_puntos_de_guia() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for (i, (t, n)) in [("Resumen nacional", "1"), ("Distrito de Boston", "5"), ("Distrito de San Francisco", "46")].into_iter().enumerate() {
            let total = 400.0;
            let puntos = ((total - natural(t, 10.0) - natural(n, 10.0) - 5.0) / natural(".", 10.0)) as usize;
            p.elementos.push(texto(100.0, 100.0 + i as f32 * 14.0, &format!("{t} {} {n}", ".".repeat(puntos)), 10.0, total));
        }
        let x = docx(vec![p]);
        assert_eq!(x.matches(r#"<w:tab w:val="right" w:leader="dot""#).count(), 3, "{x}");
        assert!(!x.contains("....") && x.contains(">46</w:t>"), "{x}");
    }

    #[test]
    fn un_parrafo_que_cabe_fluye_sin_saltos() {
        let rs = ["Un párrafo corto que fluye en Word como en el original porque sus renglones", "miden lo mismo con la letra de Office y se parten donde se partían."];
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for (i, r) in rs.iter().enumerate() {
            p.elementos.push(texto(100.0, 100.0 + i as f32 * 12.0, r, 10.0, natural(r, 10.0)));
        }
        let x = docx(vec![p]);
        assert!(!x.contains("<w:br/>"), "{x}");
        assert!(!x.contains("framePr"));
    }

    #[test]
    fn una_hoja_que_no_cabe_en_flujo_va_en_modo_exacto_y_no_crea_hojas() {
        // Renglones de 12 pt a 8 pt de distancia: en Word (interlineado exacto ≥ la letra) no
        // caben en la hoja; esa hoja va en modo exacto y la siguiente sigue en flujo.
        let mut p1 = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        for i in 0..85 {
            let r = format!("renglón {i}");
            p1.elementos.push(texto(100.0 + (i % 2) as f32 * 300.0, 60.0 + i as f32 * 8.0, &r, 12.0, natural(&r, 12.0)));
        }
        let mut p2 = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        p2.elementos.push(texto(100.0, 100.0, "Segunda hoja", 12.0, natural("Segunda hoja", 12.0)));
        let x = docx(vec![p1, p2]);
        assert!(x.contains("framePr"), "la hoja que no cabe va en marcos");
        let segunda = &x[x.find("Segunda hoja").unwrap().saturating_sub(400)..];
        assert!(!segunda[..400].contains("framePr"), "la segunda sigue en flujo");
        // Dos hojas: un solo cambio de hoja.
        assert_eq!(x.matches(r#"w:val="nextPage""#).count() + x.matches(r#"w:type="page""#).count(), 1);
    }

    #[test]
    fn un_formulario_va_en_modo_exacto() {
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let t = ucx_modelo::Trazo::solido(Color::NEGRO, 0.5);
        for i in 0..30 {
            let y = 60.0 + i as f32 * 22.0;
            // Una casilla y su rótulo corto, en dos columnas desiguales.
            for (x0, w) in [(40.0, 200.0), (300.0, 120.0)] {
                p.elementos.push(Elemento::Rect { rect: Rect::nuevo(x0, y, w, 16.0), relleno: None, borde: Some(t) });
                let r = format!("Casilla {i}");
                p.elementos.push(texto(x0 + w + 6.0, y + 12.0, &r, 8.0, natural(&r, 8.0)));
            }
        }
        let x = docx(vec![p]);
        assert!(x.contains("framePr"));
    }

    #[test]
    fn una_tabla_de_rayas_horizontales_es_una_tabla_de_word_en_flujo() {
        // Una tabla de artículo (booktabs) entre párrafos: tabla de Word con los bordes de las
        // rayas, y la hoja sigue en flujo (sus celdas cortas no la hacen un formulario).
        let mut p = Pagina { ancho: 612.0, alto: 792.0, ..Default::default() };
        let raya = |y: f32| Elemento::Linea { desde: (95.0, y), hasta: (340.0, y), trazo: ucx_modelo::Trazo::solido(Color::NEGRO, 0.5) };
        for i in 0..6 {
            let r = format!("renglón {i} de un párrafo corriente del cuerpo del texto");
            p.elementos.push(texto(72.0, 100.0 + i as f32 * 12.0, &r, 10.0, natural(&r, 10.0)));
        }
        for (x, r) in [(100.0, "Model"), (220.0, "BLEU"), (300.0, "Cost")] {
            p.elementos.push(texto(x, 220.0, r, 9.0, natural(r, 9.0)));
        }
        for i in 0..12 {
            let b = 236.0 + i as f32 * 11.0;
            for (x, r) in [(100.0, format!("Modelo {i}")), (220.0, format!("{}.{}", 20 + i, i)), (300.0, format!("{}", i + 1))] {
                p.elementos.push(texto(x, b, &r, 9.0, natural(&r, 9.0)));
            }
        }
        for y in [210.0, 225.0, 236.0 + 11.0 * 11.0 + 5.0] {
            p.elementos.push(raya(y));
        }
        let x = docx(vec![p]);
        assert!(x.contains("<w:tbl>") && !x.contains("framePr"));
        assert!(x.contains(r#"<w:top w:val="single""#) && x.contains(r#"<w:left w:val="nil"/>"#));
    }

    #[test]
    fn lo_que_comparte_altura_no_va_en_el_flujo() {
        let im = |x: f32, y: f32| Bloque::Imagen(ImagenBloque { id: Arc::from("i"), caja: Rect::nuevo(x, y, 100.0, 100.0), flotante: false });
        // Dos imágenes lado a lado: las dos ancladas.
        assert_eq!(lado_a_lado(&[im(50.0, 100.0), im(300.0, 110.0)]), vec![true, true]);
        // Una debajo de otra: en el flujo.
        assert_eq!(lado_a_lado(&[im(50.0, 100.0), im(50.0, 210.0)]), vec![false, false]);
    }

    #[test]
    fn el_corte_de_renglones_simula_a_word() {
        let d = Documento { hojas: Vec::new(), recursos: Recursos::nuevo(), meta: Meta::default(), origen: Default::default() };
        let e = Escritor {
            doc: &d,
            lib: Libreria::global(),
            rels: Relaciones::default(),
            paquete: Paquete::nuevo(),
            imagenes: HashMap::new(),
            n_imagen: 0,
            n_dibujo: 0,
            capa: 0,
            anclas: String::new(),
            formatos: Vec::new(),
            numeros: Vec::new(),
            lista_abierta: None,
            exacto: false,
            fuentes: HashMap::new(),
            proporciones: HashMap::new(),
            escalas: HashMap::new(),
            medidas: HashMap::new(),
            k_antes: 1.0,
            en_celda: false,
            renglones_hoja: Vec::new(),
            recorte: 0.0,
            antes_total: 0.0,
            riesgo: false,
        };
        let t = Tramo {
            texto: "uno dos tres cuatro cinco seis siete ocho nueve diez".into(),
            letra: Letra::nueva("Times New Roman", 10.0),
            color: Color::NEGRO,
            x: 0.0,
            ancho: 0.0,
            subrayado: false,
            tachado: false,
            sube: 0.0,
            enlace: None,
            resaltado: None,
            formula: None,
        };
        let r = Renglon { base: 10.0, caja: Rect::nuevo(0.0, 0.0, 100.0, 10.0), tramos: vec![t.clone()] };
        let ps = vec![Pieza::Texto { ri: 0, ti: 0, texto: t.texto.clone(), extra: 0.0, guion: false, salto: false }];
        let total = natural(&t.texto, 10.0);
        let m = |w: f32| Medida { disp1: w, disp: w, x1: 0.0, x: 0.0, tabs: Vec::new() };
        assert!(e.cortes(std::slice::from_ref(&r), &ps, &m(total + 1.0)).is_empty());
        assert_eq!(e.cortes(std::slice::from_ref(&r), &ps, &m(total / 2.0 + 5.0)).len(), 1);
        // Una palabra más larga que el renglón se parte por letras.
        let ps = vec![Pieza::Texto { ri: 0, ti: 0, texto: "Supercalifragilístico".into(), extra: 0.0, guion: false, salto: false }];
        assert!(!e.cortes(std::slice::from_ref(&r), &ps, &m(20.0)).is_empty());
    }
}
