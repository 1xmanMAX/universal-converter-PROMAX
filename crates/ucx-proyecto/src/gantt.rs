//! **La Gantt imprimible**, como la imprime MS Project: hojas A3 apaisadas con la tabla a la izquierda
//! (Id, EDT, nombre sangrado por nivel, duración, comienzo, fin, % y predecesoras) y la escala de tiempo a
//! la derecha (dos niveles: meses y semanas, o años y meses… según el plazo), con los fines de semana
//! sombreados, las barras (azules; rojas las críticas; con el progreso dentro), los resúmenes en corchete
//! negro, los hitos en rombo y las flechas de los vínculos. Las filas se reparten en hojas con la cabecera
//! repetida, y el pie dice el título, la fecha y «Página N de M».
//!
//! Todo va en puntos y cada texto con su ancho **medido** con las mismas letras con que se pinta.

use std::collections::HashMap;
use std::sync::Arc;

use ucx_fuentes::{Libreria, Medidor};
use ucx_modelo::{Color, Elemento, Figura, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Sombra, Texto, TramoTrayecto, Trazo};

use crate::fecha::{DIAS, MESES, MESES_LARGOS};
use crate::{Fecha, Proyecto, Tarea, TipoVinculo, numero};

/// Cómo se imprime la Gantt.
#[derive(Debug, Clone)]
pub struct OpcionesGantt {
    /// Tamaño de la hoja en puntos (A3 apaisado por omisión).
    pub ancho: f32,
    pub alto: f32,
    pub margen: f32,
    /// Las flechas de los vínculos.
    pub vinculos: bool,
    /// Los recursos a la derecha de cada barra.
    pub recursos: bool,
    /// La letra de la tabla.
    pub familia: String,
    pub tam: f32,
    /// La fecha de impresión del pie (hoy si no se da).
    pub impreso: Option<Fecha>,
}

impl Default for OpcionesGantt {
    fn default() -> Self {
        OpcionesGantt {
            ancho: 1190.55,
            alto: 841.89,
            margen: 28.0,
            vinculos: true,
            recursos: true,
            familia: "Arial".into(),
            tam: 7.5,
            impreso: None,
        }
    }
}

const NEGRO: Color = Color::rgb(0x1d, 0x1d, 0x22);
const GRIS: Color = Color::rgb(0x6b, 0x6b, 0x76);
const LINEA: Color = Color::rgb(0xd5, 0xd9, 0xe2);
const LINEA_SUAVE: Color = Color::rgb(0xe9, 0xec, 0xf1);
const CABECERA: Color = Color::rgb(0xe8, 0xeb, 0xf2);
const FINDE: Color = Color::rgb(0xf3, 0xf4, 0xf7);
const AZUL: Color = Color::rgb(0x8e, 0xaa, 0xe6);
const AZUL_BORDE: Color = Color::rgb(0x3d, 0x63, 0xc4);
const AZUL_AVANCE: Color = Color::rgb(0x1a, 0x2f, 0x7a);
const ROJO: Color = Color::rgb(0xf2, 0x9b, 0x9b);
const ROJO_BORDE: Color = Color::rgb(0xc0, 0x1c, 0x1c);
const ROJO_AVANCE: Color = Color::rgb(0x7a, 0x0b, 0x0b);
const RESUMEN: Color = Color::rgb(0x22, 0x22, 0x28);
const VINCULO: Color = Color::rgb(0x55, 0x6f, 0xa8);

/// Lo que se va pintando en una hoja.
struct Lienzo<'a, M: Medidor> {
    els: Vec<Elemento>,
    m: &'a M,
}

impl<'a, M: Medidor> Lienzo<'a, M> {
    fn ancho(&self, s: &str, l: &Letra) -> f32 {
        self.m.ancho(s, l)
    }
    fn texto(&mut self, x: f32, y: f32, s: &str, l: &Letra, color: Color) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let ancho = self.ancho(s, l);
        self.els.push(Elemento::Texto(Texto {
            x,
            y,
            letra: l.clone(),
            color,
            texto: s.to_string(),
            subrayado: None,
            tachado: false,
            espaciado: 0.0,
            extra_espacio: 0.0,
            ancho,
            campo: None,
            enlace: None,
        }));
        ancho
    }
    fn texto_derecha(&mut self, derecha: f32, y: f32, s: &str, l: &Letra, color: Color) {
        let a = self.ancho(s, l);
        self.texto(derecha - a, y, s, l, color);
    }
    fn texto_centro(&mut self, centro: f32, y: f32, s: &str, l: &Letra, color: Color) {
        let a = self.ancho(s, l);
        self.texto(centro - a / 2.0, y, s, l, color);
    }
    /// El texto recortado con «…» para que quepa en `max`.
    fn recortar(&self, s: &str, l: &Letra, max: f32) -> String {
        if max <= 0.0 {
            return String::new();
        }
        if self.ancho(s, l) <= max {
            return s.to_string();
        }
        let cs: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0usize, cs.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let t: String = cs[..mid].iter().collect::<String>().trim_end().to_string() + "…";
            if self.ancho(&t, l) <= max { lo = mid } else { hi = mid - 1 }
        }
        if lo == 0 { String::new() } else { cs[..lo].iter().collect::<String>().trim_end().to_string() + "…" }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, relleno: Option<Color>, borde: Option<(Color, f32)>) {
        self.els.push(Elemento::Rect {
            rect: Rect::nuevo(x, y, w.max(0.0), h.max(0.0)),
            relleno: relleno.map(Relleno::Solido),
            borde: borde.map(|(c, g)| Trazo::solido(c, g)),
        });
    }
    fn linea(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, c: Color, g: f32) {
        self.els.push(Elemento::Linea { desde: (x1, y1), hasta: (x2, y2), trazo: Trazo::solido(c, g) });
    }
    fn poligono(&mut self, pts: &[(f32, f32)], relleno: Color, borde: Option<(Color, f32)>) {
        if pts.len() < 3 {
            return;
        }
        self.els.push(Elemento::Trayecto {
            figuras: vec![Figura {
                inicio: pts[0],
                tramos: pts[1..].iter().map(|p| TramoTrayecto::Linea(p.0, p.1)).collect(),
                cerrada: true,
                rellenar: true,
                trazar: borde.is_some(),
                sombra: Sombra::Ninguna,
            }],
            relleno: Some(Relleno::Solido(relleno)),
            borde: borde.map(|(c, g)| Trazo::solido(c, g)),
        });
    }
    fn polilinea(&mut self, pts: &[(f32, f32)], c: Color, g: f32) {
        if pts.len() < 2 {
            return;
        }
        self.els.push(Elemento::Trayecto {
            figuras: vec![Figura {
                inicio: pts[0],
                tramos: pts[1..].iter().map(|p| TramoTrayecto::Linea(p.0, p.1)).collect(),
                cerrada: false,
                rellenar: false,
                trazar: true,
                sombra: Sombra::Ninguna,
            }],
            relleno: None,
            borde: Some(Trazo::solido(c, g)),
        });
    }
}

/// Las unidades de la escala de tiempo.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Unidad {
    Dia,
    Semana,
    Mes,
    Trimestre,
    Anio,
}

fn siguiente(u: Unidad, f: Fecha) -> Fecha {
    match u {
        Unidad::Dia => f.medianoche().mas_dias(1),
        Unidad::Semana => f.inicio_de_semana().mas_dias(7),
        Unidad::Mes => f.mes_siguiente(),
        Unidad::Trimestre => {
            let mut m = f.mes_siguiente();
            while (m.mes() - 1) % 3 != 0 {
                m = m.mes_siguiente();
            }
            m
        }
        Unidad::Anio => Fecha::nueva(f.anio() + 1, 1, 1, 0, 0).unwrap(),
    }
}

fn comienzo(u: Unidad, f: Fecha) -> Fecha {
    match u {
        Unidad::Dia => f.medianoche(),
        Unidad::Semana => f.inicio_de_semana(),
        Unidad::Mes => f.inicio_de_mes(),
        Unidad::Trimestre => {
            let m = (f.mes() - 1) / 3 * 3 + 1;
            Fecha::nueva(f.anio(), m, 1, 0, 0).unwrap()
        }
        Unidad::Anio => Fecha::nueva(f.anio(), 1, 1, 0, 0).unwrap(),
    }
}

/// El rótulo de una casilla de la escala, el más largo que quepa en `ancho`.
fn rotulos(u: Unidad, f: Fecha, superior: bool) -> Vec<String> {
    let (a, m, d) = f.ymd();
    match u {
        Unidad::Dia => vec![DIAS[f.dia_semana() as usize].chars().next().unwrap().to_uppercase().to_string(), format!("{d}")],
        Unidad::Semana if superior => {
            vec![format!("{} {} {}", d, MESES[m as usize - 1], a), format!("{} {}", d, MESES[m as usize - 1]), format!("{d}")]
        }
        Unidad::Semana => vec![format!("{:02}", d), format!("{d}")],
        Unidad::Mes if superior => vec![format!("{} {}", MESES_LARGOS[m as usize - 1], a), format!("{} {}", MESES[m as usize - 1], a), MESES[m as usize - 1].into()],
        Unidad::Mes => vec![MESES_LARGOS[m as usize - 1].into(), MESES[m as usize - 1].into(), MESES[m as usize - 1][..1].to_uppercase()],
        Unidad::Trimestre => vec![format!("T{} {}", (m - 1) / 3 + 1, a), format!("T{}", (m - 1) / 3 + 1)],
        Unidad::Anio => vec![format!("{a}"), format!("{:02}", a.rem_euclid(100))],
    }
}

fn duracion(t: &Tarea) -> String {
    match t.duracion_dias {
        Some(d) => {
            let s = numero(d, 2);
            format!("{s} {}", if s == "1" { "día" } else { "días" })
        }
        None => String::new(),
    }
}

/// **La Gantt en hojas** con las opciones de omisión (A3 apaisado) y las letras del conversor.
pub fn a_hojas(p: &Proyecto) -> Hojas {
    a_hojas_con(p, &OpcionesGantt::default(), Libreria::global())
}

/// **La Gantt en hojas**, con opciones y medidor propios.
pub fn a_hojas_con<M: Medidor>(p: &Proyecto, o: &OpcionesGantt, medidor: &M) -> Hojas {
    let (w, h, mg) = (o.ancho, o.alto, o.margen);
    let fam = o.familia.as_str();
    let normal = Letra::nueva(fam, o.tam);
    let negrita = Letra { negrita: true, ..normal.clone() };
    let pequena = Letra::nueva(fam, o.tam - 1.0);
    let escala_l = Letra::nueva(fam, o.tam - 0.5);
    let titulo_l = Letra { negrita: true, ..Letra::nueva(fam, 15.0) };
    let sub_l = Letra::nueva(fam, 8.0);
    let medir = Lienzo { els: Vec::new(), m: medidor };

    // ------------------------------------------------------------- las columnas de la tabla
    let mut alto_fila = (o.tam * 1.8).max(11.0);
    let sangria = 9.0;
    let pad = 3.0;
    let max_ancho = |f: &dyn Fn(&Tarea) -> (String, bool, f32)| -> f32 {
        p.tareas
            .iter()
            .map(|t| {
                let (s, b, extra) = f(t);
                medir.ancho(&s, if b { &negrita } else { &normal }) + extra
            })
            .fold(0.0f32, f32::max)
    };
    let c_id = (medir.ancho(&p.tareas.len().to_string(), &normal) + 2.0 * pad).max(20.0);
    let c_edt = (max_ancho(&|t| (t.wbs.clone(), t.resumen, 0.0)) + 2.0 * pad).clamp(26.0, 70.0);
    let c_nom = (max_ancho(&|t| (t.nombre.clone(), t.resumen, t.nivel as f32 * sangria)) + 2.0 * pad + 2.0).clamp(150.0, 270.0);
    let c_dur = (max_ancho(&|t| (duracion(t), t.resumen, 0.0)) + 2.0 * pad).clamp(40.0, 60.0);
    let c_fecha = ["mié 30/09/26", "mar 04/08/26", "sáb 28/08/28"].iter().map(|x| medir.ancho(x, &negrita)).fold(0.0f32, f32::max) + 2.0 * pad + 2.0;
    let c_pct = medir.ancho("100%", &negrita) + 2.0 * pad;
    let c_pre = (max_ancho(&|t| (p.texto_predecesoras(t), false, 0.0)) + 2.0 * pad).clamp(52.0, 90.0);
    let cols: Vec<(&str, f32, bool)> = vec![
        ("Id", c_id, true),
        ("EDT", c_edt, false),
        ("Nombre de tarea", c_nom, false),
        ("Duración", c_dur, true),
        ("Comienzo", c_fecha, false),
        ("Fin", c_fecha, false),
        ("%", c_pct, true),
        ("Predecesoras", c_pre, false),
    ];
    let ancho_tabla: f32 = cols.iter().map(|c| c.1).sum();
    let xs: Vec<f32> = cols.iter().scan(mg, |x, c| {
        let a = *x;
        *x += c.1;
        Some(a)
    }).collect();

    // ------------------------------------------------------------- la escala de tiempo
    let g0 = mg + ancho_tabla;
    let g1 = w - mg;
    let ancho_g = g1 - g0;
    let hoy = o.impreso.unwrap_or_else(Fecha::hoy);
    let ini_p = p.inicio.or_else(|| p.tareas.iter().filter_map(|t| t.inicio).min()).unwrap_or(hoy);
    let fin_p = p.fin.or_else(|| p.tareas.iter().filter_map(|t| t.fin).max()).unwrap_or(ini_p.mas_dias(30)).max(ini_p.mas_dias(1));
    let dias_brutos = ((fin_p.minutos - ini_p.minutos) as f32 / 1440.0).max(1.0);
    // Un poco de aire a la derecha para los rótulos de las barras.
    let ppd_previa = ancho_g / (dias_brutos * 1.12 + 2.0);
    let (sup, inf) = if ppd_previa >= 14.0 {
        (Unidad::Semana, Unidad::Dia)
    } else if ppd_previa >= 2.2 {
        (Unidad::Mes, Unidad::Semana)
    } else if ppd_previa >= 0.75 {
        (Unidad::Anio, Unidad::Mes)
    } else if ppd_previa >= 0.2 {
        (Unidad::Anio, Unidad::Trimestre)
    } else {
        (Unidad::Anio, Unidad::Anio)
    };
    let t0 = comienzo(inf, ini_p.mas_dias(-1)).min(comienzo(Unidad::Semana, ini_p));
    let t0 = if inf == Unidad::Dia { ini_p.medianoche().mas_dias(-1) } else { t0 };
    let tf = fin_p.mas_minutos(((fin_p.minutos - ini_p.minutos) as f32 * 0.12) as i64 + 1440);
    let dias_tot = ((tf.minutos - t0.minutos) as f32 / 1440.0).max(1.0);
    let ppd = ancho_g / dias_tot;
    let x_de = |f: Fecha| g0 + (f.minutos - t0.minutos) as f32 / 1440.0 * ppd;

    // ------------------------------------------------------------- la paginación
    let alto_titulo = 44.0;
    let cab_y = mg + alto_titulo;
    let alto_cab = 2.0 * (o.tam + 4.5);
    let filas_y = cab_y + alto_cab;
    let pie_y = h - mg - 22.0;
    // Si todo cabe en una hoja, las filas se abren un poco (hasta un 40 %) para llenarla.
    let disponible = pie_y - 4.0 - filas_y;
    if !p.tareas.is_empty() && (p.tareas.len() as f32) * alto_fila <= disponible {
        alto_fila = (disponible / p.tareas.len() as f32).min(alto_fila * 1.4);
    }
    let alto_fila = alto_fila;
    let por_hoja = ((disponible / alto_fila).floor() as usize).max(1);
    let mut trozos: Vec<std::ops::Range<usize>> = Vec::new();
    let mut i = 0;
    let n = p.tareas.len();
    while i < n {
        let mut f = (i + por_hoja).min(n);
        // Un resumen no se queda solo al pie de la hoja: pasa a la siguiente con sus tareas.
        while f < n && f > i + 1 && p.tareas[f - 1].resumen {
            f -= 1;
        }
        trozos.push(i..f);
        i = f;
    }
    if trozos.is_empty() {
        trozos.push(0..0);
    }
    let total = trozos.len();
    let fila_de: HashMap<&str, usize> = p.tareas.iter().enumerate().map(|(k, t)| (t.uid.as_str(), k)).collect();

    let plazo = p.plazo_dias();
    let mut sub = vec![p.origen.clone()];
    if let (Some(a), Some(b)) = (p.inicio, p.fin) {
        sub.push(format!("Comienzo {} · Fin {}", a.con_dia(), b.con_dia()));
    }
    if let Some(d) = plazo {
        sub.push(format!("{d} días calendario"));
    }
    sub.push(format!("{} actividades ({} críticas)", p.actividades(), p.criticas()));
    if let Some(a) = p.avance_fisico() {
        sub.push(format!("avance físico {} %", numero(a, 1)));
    }
    let subtitulo = sub.join("  ·  ");

    let mut paginas = Vec::new();
    for (k, trozo) in trozos.iter().enumerate() {
        let mut l = Lienzo { els: Vec::new(), m: medidor };
        let filas = trozo.len();
        let fondo_y = filas_y + filas as f32 * alto_fila;
        let fondo_area = fondo_y.max(filas_y + alto_fila);

        // El título.
        let titulo = l.recortar(&p.titulo, &titulo_l, w - 2.0 * mg - 160.0);
        l.texto(mg, mg + 14.0, &titulo, &titulo_l, NEGRO);
        let subt = l.recortar(&subtitulo, &sub_l, w - 2.0 * mg);
        l.texto(mg, mg + 29.0, &subt, &sub_l, GRIS);
        if !p.autor.is_empty() {
            l.texto_derecha(g1, mg + 14.0, &p.autor, &sub_l, GRIS);
        }

        // Los fines de semana (con días o semanas en la escala) y la rejilla de la escala.
        if matches!(inf, Unidad::Dia | Unidad::Semana) && ppd >= 2.2 {
            let mut d = t0.medianoche();
            while d < tf {
                if d.dia_semana() == 5 {
                    let x = x_de(d).max(g0);
                    let x2 = x_de(d.mas_dias(2)).min(g1);
                    if x2 > x {
                        l.rect(x, filas_y, x2 - x, fondo_area - filas_y, Some(FINDE), None);
                    }
                }
                d = d.mas_dias(1);
            }
        }

        // La cabecera de la tabla.
        l.rect(mg, cab_y, ancho_tabla, alto_cab, Some(CABECERA), None);
        for (c, (nombre, ancho, derecha)) in cols.iter().enumerate() {
            let base = cab_y + alto_cab / 2.0 + o.tam * 0.36;
            if *derecha {
                l.texto_derecha(xs[c] + ancho - pad, base, nombre, &negrita, NEGRO);
            } else {
                l.texto(xs[c] + pad, base, nombre, &negrita, NEGRO);
            }
        }
        // La escala de tiempo: dos niveles.
        let medio = cab_y + alto_cab / 2.0;
        l.rect(g0, cab_y, ancho_g, alto_cab, Some(CABECERA), None);
        for (u, y0, y1, superior) in [(sup, cab_y, medio, true), (inf, medio, cab_y + alto_cab, false)] {
            let mut f = comienzo(u, t0);
            let mut guarda = 0;
            while f < tf && guarda < 5000 {
                let s = siguiente(u, f);
                let xa = x_de(f).max(g0);
                let xb = x_de(s).min(g1);
                if xb > xa {
                    if x_de(f) >= g0 {
                        l.linea(xa, y0, xa, y1, LINEA, 0.5);
                        // La rejilla vertical de la escala de abajo sobre las filas (más fuerte la de arriba).
                        let c = if superior { LINEA } else { LINEA_SUAVE };
                        if superior || ppd * 7.0 >= 6.0 || u != Unidad::Semana {
                            l.linea(xa, filas_y, xa, fondo_area, c, if superior { 0.6 } else { 0.4 });
                        }
                    }
                    let opciones = rotulos(u, f, superior);
                    let hueco = xb - xa - 4.0;
                    if let Some(r) = opciones.iter().find(|r| l.ancho(r, &escala_l) <= hueco) {
                        let base = (y0 + y1) / 2.0 + escala_l.tam * 0.36;
                        if superior && u != Unidad::Anio {
                            l.texto(xa + 3.0, base, r, &escala_l, NEGRO);
                        } else {
                            l.texto_centro((xa + xb) / 2.0, base, r, &escala_l, NEGRO);
                        }
                    }
                }
                f = s;
                guarda += 1;
            }
        }
        l.linea(g0, medio, g1, medio, LINEA, 0.5);

        // Las filas: la tabla.
        for (r, ti) in trozo.clone().enumerate() {
            let t = &p.tareas[ti];
            let y = filas_y + r as f32 * alto_fila;
            let base = y + alto_fila / 2.0 + o.tam * 0.36;
            let letra = if t.resumen { &negrita } else { &normal };
            let color = NEGRO;
            let pct = if t.resumen && t.avance == 0.0 { String::new() } else { format!("{}%", numero(t.avance, 0)) };
            let valores = [
                t.id.clone(),
                t.wbs.clone(),
                t.nombre.clone(),
                duracion(t),
                t.inicio.map(|f| f.con_dia()).unwrap_or_default(),
                t.fin.map(|f| f.con_dia()).unwrap_or_default(),
                pct,
                p.texto_predecesoras(t),
            ];
            for (c, v) in valores.iter().enumerate() {
                let (_, ancho, derecha) = cols[c];
                let extra = if c == 2 { t.nivel as f32 * sangria } else { 0.0 };
                let letra_c = if c == 0 { &normal } else { letra };
                let color_c = if c == 0 { GRIS } else { color };
                let v = l.recortar(v, letra_c, ancho - 2.0 * pad - extra);
                if derecha {
                    l.texto_derecha(xs[c] + ancho - pad, base, &v, letra_c, color_c);
                } else {
                    l.texto(xs[c] + pad + extra, base, &v, letra_c, color_c);
                }
            }
            l.linea(mg, y + alto_fila, g0, y + alto_fila, LINEA_SUAVE, 0.4);
        }
        // Las líneas de las columnas y el marco.
        for (c, x) in xs.iter().enumerate().skip(1) {
            let _ = c;
            l.linea(*x, cab_y, *x, fondo_area, LINEA, 0.5);
        }
        l.linea(g0, cab_y, g0, fondo_area, Color::rgb(0x9a, 0xa0, 0xae), 0.8);
        l.rect(mg, cab_y, w - 2.0 * mg, fondo_area - cab_y, None, Some((Color::rgb(0x9a, 0xa0, 0xae), 0.8)));
        l.linea(mg, filas_y, g1, filas_y, Color::rgb(0x9a, 0xa0, 0xae), 0.6);

        // Las barras.
        let centro = |r: usize| filas_y + r as f32 * alto_fila + alto_fila / 2.0;
        let alto_barra = (alto_fila * 0.5).max(5.0);
        let mut extremos: HashMap<usize, (f32, f32)> = HashMap::new();
        for (r, ti) in trozo.clone().enumerate() {
            let t = &p.tareas[ti];
            let (Some(a), Some(b)) = (t.inicio, t.fin.or(t.inicio)) else { continue };
            let yc = centro(r);
            let xa = x_de(a).clamp(g0, g1);
            let xb = x_de(b).clamp(g0, g1).max(xa);
            extremos.insert(ti, (xa, xb));
            let mut fin_rotulo = xb;
            if t.hito {
                let s = alto_barra * 0.75;
                l.poligono(&[(xa, yc - s), (xa + s, yc), (xa, yc + s), (xa - s, yc)], RESUMEN, None);
                let fecha = format!("{:02}/{:02}", a.dia(), a.mes());
                fin_rotulo = xa + s + 2.0 + l.texto(xa + s + 2.0, yc + pequena.tam * 0.36, &fecha, &pequena, GRIS);
            } else if t.resumen {
                let alto = alto_barra * 0.55;
                let y0 = yc - alto_barra / 2.0;
                let xb = xb.max(xa + 1.0);
                l.rect(xa, y0, xb - xa, alto, Some(RESUMEN), None);
                let p_ = alto_barra * 0.55;
                l.poligono(&[(xa, y0), (xa + p_, y0), (xa, y0 + alto + p_ * 0.9)], RESUMEN, None);
                l.poligono(&[(xb, y0), (xb - p_, y0), (xb, y0 + alto + p_ * 0.9)], RESUMEN, None);
            } else {
                let (relleno, borde, avance) = if t.critica { (ROJO, ROJO_BORDE, ROJO_AVANCE) } else { (AZUL, AZUL_BORDE, AZUL_AVANCE) };
                let xb = xb.max(xa + 1.0);
                l.rect(xa, yc - alto_barra / 2.0, xb - xa, alto_barra, Some(relleno), Some((borde, 0.5)));
                if t.avance > 0.0 {
                    let xp = xa + (xb - xa) * (t.avance.min(100.0) as f32 / 100.0);
                    let ap = alto_barra * 0.36;
                    l.rect(xa, yc - ap / 2.0, xp - xa, ap, Some(avance), None);
                }
            }
            if o.recursos && !t.recursos.is_empty() && !t.hito {
                let espacio = g1 - fin_rotulo - 4.0;
                let s = l.recortar(&t.recursos, &pequena, espacio.min(160.0));
                l.texto(fin_rotulo + 3.0, yc + pequena.tam * 0.36, &s, &pequena, GRIS);
            }
        }

        // Las flechas de los vínculos (entre tareas de la misma hoja).
        if o.vinculos {
            for (r, ti) in trozo.clone().enumerate() {
                let t = &p.tareas[ti];
                let Some(&(sa, sb)) = extremos.get(&ti) else { continue };
                let ys = centro(r);
                for pr in &t.predecesoras {
                    let Some(&pi) = fila_de.get(pr.uid.as_str()) else { continue };
                    if !trozo.contains(&pi) || pi == ti {
                        continue;
                    }
                    let Some(&(pa, pb)) = extremos.get(&pi) else { continue };
                    let pt = &p.tareas[pi];
                    let rp = pi - trozo.start;
                    let yp = centro(rp);
                    let color = if t.critica && pt.critica { ROJO_BORDE } else { VINCULO };
                    let abajo = r > rp;
                    let borde_s = if abajo { ys - alto_barra / 2.0 - 0.3 } else { ys + alto_barra / 2.0 + 0.3 };
                    let medio_y = if abajo { yp + alto_fila / 2.0 } else { yp - alto_fila / 2.0 };
                    let flecha = 2.6;
                    match pr.tipo {
                        TipoVinculo::FC | TipoVinculo::CF => {
                            let desde = if pr.tipo == TipoVinculo::FC { pb } else { pa };
                            let hasta = if pr.tipo == TipoVinculo::FC { sa } else { sb };
                            let desde = if pt.hito { desde + alto_barra * 0.75 } else { desde };
                            if hasta >= desde + 3.0 {
                                // En codo: a la derecha y baja a la barra.
                                let xq = hasta + 2.0;
                                l.polilinea(&[(desde, yp), (xq, yp), (xq, borde_s)], color, 0.5);
                                let d = if abajo { 1.0 } else { -1.0 };
                                l.poligono(&[(xq - flecha * 0.6, borde_s - d * flecha), (xq + flecha * 0.6, borde_s - d * flecha), (xq, borde_s)], color, None);
                            } else {
                                // Rodea: sale, baja entre las filas y entra por la izquierda.
                                let xa_ = desde + 4.0;
                                let xi = hasta - 5.0;
                                l.polilinea(&[(desde, yp), (xa_, yp), (xa_, medio_y), (xi, medio_y), (xi, ys), (hasta - 0.3, ys)], color, 0.5);
                                l.poligono(&[(hasta - flecha - 0.3, ys - flecha * 0.6), (hasta - flecha - 0.3, ys + flecha * 0.6), (hasta - 0.3, ys)], color, None);
                            }
                        }
                        TipoVinculo::CC => {
                            let x = pa.min(sa) - 5.0;
                            let x = x.max(g0 + 1.0);
                            l.polilinea(&[(pa, yp), (x, yp), (x, ys), (sa - 0.3, ys)], color, 0.5);
                            l.poligono(&[(sa - flecha - 0.3, ys - flecha * 0.6), (sa - flecha - 0.3, ys + flecha * 0.6), (sa - 0.3, ys)], color, None);
                        }
                        TipoVinculo::FF => {
                            let x = (pb.max(sb) + 5.0).min(g1 - 1.0);
                            l.polilinea(&[(pb, yp), (x, yp), (x, ys), (sb + 0.3, ys)], color, 0.5);
                            l.poligono(&[(sb + flecha + 0.3, ys - flecha * 0.6), (sb + flecha + 0.3, ys + flecha * 0.6), (sb + 0.3, ys)], color, None);
                        }
                    }
                }
            }
        }

        // El pie: la leyenda, el título y la fecha, y el número de página.
        l.linea(mg, pie_y, w - mg, pie_y, LINEA, 0.6);
        let yb = pie_y + 13.0;
        let mut x = mg;
        let ab = 6.0;
        for (nombre, tipo) in [("Tarea", 0), ("Tarea crítica", 1), ("Progreso", 2), ("Resumen", 3), ("Hito", 4), ("Vínculo", 5)] {
            let yc = yb - 2.6;
            match tipo {
                0 | 1 => {
                    let (r, b) = if tipo == 0 { (AZUL, AZUL_BORDE) } else { (ROJO, ROJO_BORDE) };
                    l.rect(x, yc - ab / 2.0, 22.0, ab, Some(r), Some((b, 0.5)));
                }
                2 => {
                    l.rect(x, yc - ab / 2.0, 22.0, ab, Some(AZUL), Some((AZUL_BORDE, 0.5)));
                    l.rect(x, yc - 1.1, 13.0, 2.2, Some(AZUL_AVANCE), None);
                }
                3 => {
                    let y0 = yc - ab / 2.0;
                    l.rect(x, y0, 22.0, ab * 0.55, Some(RESUMEN), None);
                    l.poligono(&[(x, y0), (x + 3.3, y0), (x, y0 + 6.3)], RESUMEN, None);
                    l.poligono(&[(x + 22.0, y0), (x + 18.7, y0), (x + 22.0, y0 + 6.3)], RESUMEN, None);
                }
                4 => {
                    let s = 4.2;
                    l.poligono(&[(x + 11.0, yc - s), (x + 11.0 + s, yc), (x + 11.0, yc + s), (x + 11.0 - s, yc)], RESUMEN, None);
                }
                _ => {
                    l.polilinea(&[(x, yc), (x + 19.0, yc)], VINCULO, 0.6);
                    l.poligono(&[(x + 19.0, yc - 1.6), (x + 19.0, yc + 1.6), (x + 22.0, yc)], VINCULO, None);
                }
            }
            x += 26.0;
            x += l.texto(x, yb, nombre, &pequena, NEGRO) + 14.0;
        }
        let centro_txt = format!("{} · Impreso el {}", p.titulo, hoy.dma());
        let centro_txt = l.recortar(&centro_txt, &pequena, (w - 2.0 * mg) * 0.35);
        l.texto_centro(w / 2.0 + 120.0, yb, &centro_txt, &pequena, GRIS);
        l.texto_derecha(w - mg, yb, &format!("Página {} de {}", k + 1, total), &pequena, NEGRO);

        paginas.push(Arc::new(Pagina { ancho: w, alto: h, fondo: Some(Relleno::Solido(Color::BLANCO)), elementos: l.els, numero: (k + 1) as u32 }));
    }
    Hojas {
        paginas,
        recursos: Recursos::nuevo(),
        meta: Meta {
            titulo: Some(p.titulo.clone()),
            autor: (!p.autor.is_empty()).then(|| p.autor.clone()),
            asunto: Some(format!("Cronograma · {}", p.origen)),
            creador: Some("Universal Converter PROMAX".into()),
            idioma: Some("es".into()),
        },
        origen: Origen::Cronograma,
    }
}
