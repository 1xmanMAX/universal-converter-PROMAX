//! **El plano en hojas** (para el PDF, el SVG y el PNG del conversor): el modelo encajado en una
//! hoja (A3 apaisada por defecto) a una escala normalizada, con su cajetín, y una hoja por cada
//! presentación con lo suyo y lo que enseña cada ventana (el modelo recortado y escalado).
//!
//! Todo va en vectores: los caminos del plano (con sus Bézier) pasan a trayectos de la hoja, los
//! rellenos con su regla par-impar (las islas de un sombreado quedan huecas), los textos TrueType
//! como texto de verdad (en un grupo con su giro, su ancho y su inclinación) y los grosores de
//! línea en puntos. Los trazos seguidos del mismo color y grosor van en un solo trayecto: un plano
//! de 100 000 entidades no son 100 000 objetos en el PDF.

use std::sync::Arc;

use ucx_modelo::{
    Color, Elemento, Figura, Hojas, Letra, Meta, Origen, Pagina, Rect, Recursos, Relleno, Texto,
    TramoTrayecto, Trazo,
};

use crate::escena::{ColorCad, Escena, Forma, Primitiva};
use crate::geom::{self, Orden, Plana};
use crate::{Dibujo, OpcionesPlano};

const PT_POR_MM: f64 = 72.0 / 25.4;

/// Escalas normalizadas (1:N).
const ESCALAS: [f64; 33] = [
    1.0, 2.0, 2.5, 5.0, 10.0, 20.0, 25.0, 30.0, 40.0, 50.0, 75.0, 100.0, 125.0, 150.0, 200.0,
    250.0, 300.0, 400.0, 500.0, 750.0, 1000.0, 1250.0, 1500.0, 2000.0, 2500.0, 5000.0, 7500.0,
    10000.0, 20000.0, 25000.0, 50000.0, 100000.0, 200000.0,
];

/// **El plano en hojas**: el modelo y las presentaciones (según `op`).
pub fn a_hojas(d: &Dibujo, op: &OpcionesPlano) -> Hojas {
    let mut paginas: Vec<Pagina> = Vec::new();
    let hay_presentaciones = op.presentaciones && !d.presentaciones.is_empty();
    if op.modelo || !hay_presentaciones {
        paginas.push(hoja_del_modelo(d, op));
    }
    if hay_presentaciones {
        for p in &d.presentaciones {
            paginas.push(hoja_de_presentacion(d, p, op));
        }
    }
    let total = paginas.len();
    if op.cajetin {
        for (i, p) in paginas.iter_mut().enumerate() {
            if let Some(Elemento::Texto(t)) = p
                .elementos
                .iter_mut()
                .rev()
                .find(|e| matches!(e, Elemento::Texto(t) if t.texto.starts_with("Hoja ")))
            {
                t.texto = format!("Hoja {} de {}", i + 1, total);
            }
        }
    }
    for (i, p) in paginas.iter_mut().enumerate() {
        p.numero = i as u32 + 1;
    }
    Hojas {
        paginas: paginas.into_iter().map(Arc::new).collect(),
        recursos: Recursos::nuevo(),
        meta: Meta {
            titulo: d.nombre.clone(),
            creador: Some("Universal Converter PROMAX (ucx-cad)".into()),
            ..Meta::default()
        },
        origen: Origen::Otro,
    }
}

fn hoja_del_modelo(d: &Dibujo, op: &OpcionesPlano) -> Pagina {
    let (w, h) = (op.hoja_mm.0 * PT_POR_MM, op.hoja_mm.1 * PT_POR_MM);
    let m = op.margen_mm * PT_POR_MM;
    let alto_cajetin = if op.cajetin { 12.0 * PT_POR_MM } else { 0.0 };
    let area = [m, m, w - m, h - m - alto_cajetin];
    let mut elementos = Vec::new();
    let caja = d.modelo.caja_util(|c| d.capa_visible(c));
    let mut rotulo_escala = String::from("Sin dibujo");
    if let Some(c) = caja {
        let (bw, bh) = ((c[2] - c[0]).max(1e-9), (c[3] - c[1]).max(1e-9));
        let (aw, ah) = (area[2] - area[0], area[3] - area[1]);
        let ajuste = (aw / bw).min(ah / bh) * 0.97;
        let s = match (d.mm_por_unidad(), op.escala) {
            (Some(u), Some(n)) if n > 0.0 => {
                rotulo_escala = format!("Escala 1:{}", fmt_n(n));
                u / n * PT_POR_MM
            }
            (Some(u), _) => {
                // La normalizada más grande que quepa (1:N con N lo más pequeño posible).
                let n_ajuste = u / (ajuste / PT_POR_MM);
                match ESCALAS.iter().find(|n| **n >= n_ajuste * 0.999) {
                    Some(n) => {
                        rotulo_escala = format!("Escala 1:{}", fmt_n(*n));
                        u / n * PT_POR_MM
                    }
                    None => {
                        rotulo_escala = format!("Escala 1:{}", fmt_n(n_ajuste.round()));
                        ajuste
                    }
                }
            }
            (None, _) => {
                rotulo_escala = "Ajustado a la hoja (sin unidades)".into();
                ajuste
            }
        };
        let (cx, cy) = ((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
        let (ox, oy) = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
        let p: Plana = [s, 0.0, 0.0, -s, ox - cx * s, oy + cy * s];
        // Lo que cae en la hoja (con un poco de holgura).
        let visto = [
            cx - (w / 2.0) / s,
            cy - (h / 2.0) / s,
            cx + (w / 2.0) / s,
            cy + (h / 2.0) / s,
        ];
        let mut dentro = Vec::new();
        pintar(
            &d.modelo,
            &p,
            &visto,
            &|c| d.capa_visible(c),
            op,
            &mut dentro,
        );
        elementos.push(Elemento::Grupo {
            transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            recorte: Some(Rect::nuevo(
                area[0] as f32,
                area[1] as f32,
                (area[2] - area[0]) as f32,
                (area[3] - area[1]) as f32,
            )),
            elementos: dentro,
        });
    }
    if op.cajetin {
        cajetin(
            &mut elementos,
            d,
            op,
            w,
            h,
            m,
            alto_cajetin,
            &rotulo_escala,
            "Modelo",
        );
    }
    Pagina {
        ancho: w as f32,
        alto: h as f32,
        fondo: Some(Relleno::Solido(Color::BLANCO)),
        elementos,
        numero: 1,
    }
}

fn hoja_de_presentacion(d: &Dibujo, pr: &crate::Presentacion, op: &OpcionesPlano) -> Pagina {
    // Lo que ocupa: lo dibujado en el papel y las ventanas.
    let mut caja = pr.escena.caja_util(|c| d.capa_visible(c));
    for v in &pr.ventanas {
        caja = Some(geom::unir(
            caja,
            [
                v.centro[0] - v.ancho / 2.0,
                v.centro[1] - v.alto / 2.0,
                v.centro[0] + v.ancho / 2.0,
                v.centro[1] + v.alto / 2.0,
            ],
        ));
    }
    let c = caja.unwrap_or([0.0, 0.0, 297.0, 210.0]);
    let (bw, bh) = ((c[2] - c[0]).max(1e-9), (c[3] - c[1]).max(1e-9));
    // Unidades del papel: mm salvo en planos en pulgadas o pies.
    let mm_unidad = if matches!(d.unidades, 1 | 2) {
        25.4
    } else {
        1.0
    };
    let (mut pw, mut ph) = match pr.papel {
        Some([a, b]) => (a, b),
        None => op.hoja_mm,
    };
    if (bw > bh) != (pw > ph) {
        std::mem::swap(&mut pw, &mut ph);
    }
    let (w, h) = (pw * PT_POR_MM, ph * PT_POR_MM);
    let real = mm_unidad * PT_POR_MM;
    let s = if bw * real <= w * 1.001 && bh * real <= h * 1.001 {
        real
    } else {
        ((w - 20.0) / bw).min((h - 20.0) / bh)
    };
    let (cx, cy) = ((c[0] + c[2]) / 2.0, (c[1] + c[3]) / 2.0);
    let p: Plana = [s, 0.0, 0.0, -s, w / 2.0 - cx * s, h / 2.0 + cy * s];
    let mut elementos = Vec::new();
    // Primero lo que enseñan las ventanas, encima lo del papel (el cajetín y los rótulos).
    for v in &pr.ventanas {
        let m = geom::plana_por(&p, &v.a_papel());
        let k = if v.vista_alto > 0.0 {
            v.alto / v.vista_alto
        } else {
            1.0
        };
        let r = (v.ancho.hypot(v.alto) / 2.0) / k;
        let visto = [
            v.vista_centro[0] - r,
            v.vista_centro[1] - r,
            v.vista_centro[0] + r,
            v.vista_centro[1] + r,
        ];
        let mut dentro = Vec::new();
        pintar(
            &d.modelo,
            &m,
            &visto,
            &|c| d.capa_visible(c) && !v.congeladas.contains(&c),
            op,
            &mut dentro,
        );
        let a = geom::plana_punto(
            &p,
            [v.centro[0] - v.ancho / 2.0, v.centro[1] + v.alto / 2.0],
        );
        let recorte = Rect::nuevo(
            a[0] as f32,
            a[1] as f32,
            (v.ancho * s) as f32,
            (v.alto * s) as f32,
        );
        elementos.push(Elemento::Grupo {
            transformada: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            recorte: Some(recorte),
            elementos: dentro,
        });
    }
    let visto = [c[0] - bw, c[1] - bh, c[2] + bw, c[3] + bh];
    pintar(
        &pr.escena,
        &p,
        &visto,
        &|c| d.capa_visible(c),
        op,
        &mut elementos,
    );
    if op.cajetin {
        // Las presentaciones traen su cajetín: solo el número de hoja, discreto.
        elementos.push(texto_simple(
            &format!("{} · {}", d.nombre.as_deref().unwrap_or("plano"), pr.nombre),
            4.0,
            h as f32 - 4.0,
            6.0,
            false,
            Color::rgb(120, 120, 120),
        ));
        elementos.push(texto_simple(
            "Hoja 1 de 1",
            w as f32 - 50.0,
            h as f32 - 4.0,
            6.0,
            false,
            Color::rgb(120, 120, 120),
        ));
    }
    Pagina {
        ancho: w as f32,
        alto: h as f32,
        fondo: Some(Relleno::Solido(Color::BLANCO)),
        elementos,
        numero: 1,
    }
}

fn fmt_n(n: f64) -> String {
    if (n - n.round()).abs() < 1e-9 {
        format!("{}", n.round() as i64)
    } else {
        format!("{n}")
    }
}

fn texto_simple(s: &str, x: f32, y: f32, tam: f32, negrita: bool, color: Color) -> Elemento {
    use ucx_fuentes::Medidor;
    let mut letra = Letra::nueva("Arial", tam);
    letra.negrita = negrita;
    let mut av = Vec::new();
    ucx_fuentes::Libreria::global().avances(s, &letra, &mut av);
    Elemento::Texto(Texto {
        x,
        y,
        letra,
        color,
        texto: s.to_string(),
        subrayado: None,
        tachado: false,
        espaciado: 0.0,
        extra_espacio: 0.0,
        ancho: av.iter().sum(),
        campo: None,
        enlace: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn cajetin(
    el: &mut Vec<Elemento>,
    d: &Dibujo,
    _op: &OpcionesPlano,
    w: f64,
    h: f64,
    m: f64,
    alto: f64,
    escala: &str,
    espacio: &str,
) {
    let gris = Color::rgb(60, 60, 60);
    let marco = Trazo::solido(gris, 0.7);
    el.push(Elemento::Rect {
        rect: Rect::nuevo(
            m as f32,
            m as f32,
            (w - 2.0 * m) as f32,
            (h - 2.0 * m) as f32,
        ),
        relleno: None,
        borde: Some(marco),
    });
    let y0 = (h - m - alto) as f32;
    el.push(Elemento::Linea {
        desde: (m as f32, y0),
        hasta: ((w - m) as f32, y0),
        trazo: marco,
    });
    let ancho = (w - 2.0 * m) as f32;
    let cols = [0.0, 0.45, 0.70, 0.86, 1.0];
    for c in &cols[1..4] {
        let x = m as f32 + ancho * c;
        el.push(Elemento::Linea {
            desde: (x, y0),
            hasta: (x, (h - m) as f32),
            trazo: marco,
        });
    }
    let base = y0 + alto as f32 * 0.62;
    let x = |i: usize| m as f32 + ancho * cols[i] + 6.0;
    let nombre = d.nombre.clone().unwrap_or_else(|| "Plano".into());
    el.push(texto_simple(&nombre, x(0), base, 11.0, true, Color::NEGRO));
    el.push(texto_simple(escala, x(1), base, 9.0, false, Color::NEGRO));
    let unidades = match d.unidades {
        1 => "Unidades: pulgadas",
        2 => "Unidades: pies",
        4 => "Unidades: mm",
        5 => "Unidades: cm",
        6 => "Unidades: m",
        _ => "Unidades: sin definir",
    };
    el.push(texto_simple(
        &format!("{unidades} · {espacio}"),
        x(2),
        base,
        8.0,
        false,
        Color::NEGRO,
    ));
    el.push(texto_simple(
        "Hoja 1 de 1",
        x(3),
        base,
        9.0,
        false,
        Color::NEGRO,
    ));
}

/// Un color del plano en la hoja (papel blanco).
fn color_hoja(c: ColorCad, op: &OpcionesPlano) -> Color {
    if op.monocromo {
        return if c == ColorCad::Fondo {
            Color::BLANCO
        } else {
            Color::NEGRO
        };
    }
    let (r, g, b) = c.rgb(false);
    Color::rgb(r, g, b)
}

fn figuras(c: &geom::Camino, p: &Plana, rellenar: bool) -> Vec<Figura> {
    let t = |q: [f64; 2]| {
        let r = geom::plana_punto(p, q);
        (r[0] as f32, r[1] as f32)
    };
    let mut v: Vec<Figura> = Vec::new();
    for o in &c.o {
        match *o {
            Orden::Mover(q) => v.push(Figura {
                inicio: t(q),
                tramos: Vec::new(),
                cerrada: false,
                rellenar,
                trazar: !rellenar,
                sombra: Default::default(),
            }),
            Orden::Linea(q) => {
                if let Some(f) = v.last_mut() {
                    let (x, y) = t(q);
                    f.tramos.push(TramoTrayecto::Linea(x, y));
                }
            }
            Orden::Curva(a, b, q) => {
                if let Some(f) = v.last_mut() {
                    f.tramos.push(TramoTrayecto::Bezier(t(a), t(b), t(q)));
                }
            }
            Orden::Cerrar => {
                if let Some(f) = v.last_mut() {
                    f.cerrada = true;
                }
            }
        }
    }
    v.retain(|f| !f.tramos.is_empty());
    v
}

/// Lo que se va juntando: trazos seguidos con el mismo color y grosor.
struct Lote {
    trazo: Option<Trazo>,
    figuras: Vec<Figura>,
}

impl Lote {
    fn vaciar(&mut self, salida: &mut Vec<Elemento>) {
        if let (Some(t), false) = (self.trazo, self.figuras.is_empty()) {
            salida.push(Elemento::Trayecto {
                figuras: std::mem::take(&mut self.figuras),
                relleno: None,
                borde: Some(t),
            });
        }
        self.figuras.clear();
        self.trazo = None;
    }
    fn poner(&mut self, t: Trazo, f: Vec<Figura>, salida: &mut Vec<Elemento>) {
        if self.trazo != Some(t) || self.figuras.len() > 4000 {
            self.vaciar(salida);
            self.trazo = Some(t);
        }
        self.figuras.extend(f);
    }
}

/// **Pinta una escena** con `p` (del plano a la hoja): lo que toca `visto` y está en una capa
/// visible.
#[allow(clippy::too_many_arguments)]
fn pintar(
    e: &Escena,
    p: &Plana,
    visto: &[f64; 4],
    visible: &dyn Fn(u32) -> bool,
    op: &OpcionesPlano,
    salida: &mut Vec<Elemento>,
) {
    let escala = (p[0] * p[3] - p[1] * p[2]).abs().sqrt();
    let mut lote = Lote {
        trazo: None,
        figuras: Vec::new(),
    };
    for pr in &e.prims {
        if !visible(pr.capa) || !geom::se_tocan(&pr.caja, visto) {
            continue;
        }
        pintar_una(pr, p, escala, op, &mut lote, salida);
    }
    lote.vaciar(salida);
}

fn grosor_pt(pr: &Primitiva, escala: f64, op: &OpcionesPlano) -> f32 {
    if pr.ancho > 0.0 {
        return ((pr.ancho * escala) as f32).max(0.1);
    }
    let mm = if op.grosores && pr.grosor > 0.0 {
        pr.grosor
    } else {
        op.grosor_defecto_mm
    };
    // Un grosor 0 de AutoCAD es la raya más fina que saque la impresora.
    (mm.max(0.05) * PT_POR_MM as f32).max(0.1)
}

fn pintar_una(
    pr: &Primitiva,
    p: &Plana,
    escala: f64,
    op: &OpcionesPlano,
    lote: &mut Lote,
    salida: &mut Vec<Elemento>,
) {
    let color = color_hoja(pr.color, op);
    match &pr.forma {
        Forma::Trazo(c) | Forma::Letras(c) => {
            let grosor = if matches!(pr.forma, Forma::Letras(_)) {
                grosor_pt(pr, escala, op).min(0.6)
            } else {
                grosor_pt(pr, escala, op)
            };
            let f = figuras(c, p, false);
            if !f.is_empty() {
                lote.poner(Trazo::solido(color, grosor), f, salida);
            }
        }
        Forma::Relleno(c) => {
            lote.vaciar(salida);
            let f = figuras(c, p, true);
            if !f.is_empty() {
                salida.push(Elemento::Trayecto {
                    figuras: f,
                    relleno: Some(Relleno::Solido(color)),
                    borde: None,
                });
            }
        }
        Forma::Punto(q) => {
            lote.vaciar(salida);
            let c = geom::circulo(*q, 0.6 / escala.max(1e-300));
            salida.push(Elemento::Trayecto {
                figuras: figuras(&c, p, true),
                relleno: Some(Relleno::Solido(color)),
                borde: None,
            });
        }
        Forma::Texto(t) => {
            lote.vaciar(salida);
            // El texto se escribe en un sistema propio (en puntos, y hacia abajo) que el grupo
            // lleva a la hoja: em del plano → hoja, con la y dada la vuelta.
            const T: f64 = 10.0;
            let m = geom::plana_por(
                p,
                &geom::plana_por(&t.m, &[1.0 / T, 0.0, 0.0, -1.0 / T, 0.0, 0.0]),
            );
            // Un texto que en la hoja mide menos de 0,3 pt no se lee: fuera.
            let alto = (m[2] * m[2] + m[3] * m[3]).sqrt() * T;
            if !(alto > 0.3) || !m.iter().all(|v| v.is_finite()) {
                return;
            }
            let texto = Texto {
                x: 0.0,
                y: 0.0,
                letra: Letra {
                    familia: t.familia.clone(),
                    tam: T as f32,
                    negrita: t.negrita,
                    cursiva: t.cursiva,
                },
                color,
                texto: t.texto.clone(),
                subrayado: None,
                tachado: false,
                espaciado: 0.0,
                extra_espacio: 0.0,
                ancho: (t.ancho * T) as f32,
                campo: None,
                enlace: None,
            };
            salida.push(Elemento::Grupo {
                transformada: m.map(|v| v as f32),
                recorte: None,
                elementos: vec![Elemento::Texto(texto)],
            });
        }
    }
}
