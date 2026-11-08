//! Planos de prueba (`pruebas/`, hechos con `pruebas/generar.py` y los de PixPin) por todo el
//! camino: leer, hojas, PDF, página web y DXF.

use std::path::Path;

use ucx_cad::{Forma, OpcionesPlano};
use ucx_modelo::Elemento;

fn plano(nombre: &str) -> ucx_cad::Dibujo {
    let ruta = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("pruebas")
        .join(nombre);
    let b = std::fs::read(&ruta).unwrap();
    ucx_cad::leer(&b, Some(nombre)).unwrap()
}

/// Todos los elementos de una hoja, bajando por los grupos.
fn todos(els: &[Elemento], v: &mut Vec<Elemento>) {
    for e in els {
        if let Elemento::Grupo { elementos, .. } = e {
            todos(elementos, v);
        }
        v.push(e.clone());
    }
}

#[test]
fn el_plano_completo_tiene_de_todo_y_sale_a_pdf() {
    let d = plano("completo.dxf");
    assert_eq!(d.unidades, 4);
    let n = |f: &dyn Fn(&Forma) -> bool| d.modelo.prims.iter().filter(|p| f(&p.forma)).count();
    // Curvas como Bézier, rellenos (sólido, sombreado liso), textos TrueType y letras SHX.
    let curvas = d.modelo.prims.iter().filter(|p| matches!(&p.forma, Forma::Trazo(c) if c.o.iter().any(|o| matches!(o, ucx_cad::geom::Orden::Curva(..))))).count();
    assert!(curvas >= 8, "{curvas}");
    assert!(n(&|f| matches!(f, Forma::Relleno(_))) >= 2);
    assert!(n(&|f| matches!(f, Forma::Texto(t) if t.texto == "PLANTA BAJA")) == 1);
    assert!(n(&|f| matches!(f, Forma::Letras(_))) >= 3);
    // El MTEXT con su formato: «negrita» en negrita y «roja» en rojo.
    assert!(
        d.modelo.prims.iter().any(
            |p| matches!(&p.forma, Forma::Texto(t) if t.negrita && t.texto.contains("negrita"))
        )
    );
    assert!(
        d.modelo
            .prims
            .iter()
            .any(|p| p.color == ucx_cad::ColorCad::Rgb(255, 0, 0)
                && matches!(&p.forma, Forma::Texto(t) if t.texto.contains("roja")))
    );
    // Las cotas salen de su bloque (sus textos).
    assert!(
        d.modelo
            .prims
            .iter()
            .any(|p| matches!(&p.forma, Forma::Texto(t) if t.texto == "10000"))
    );
    // Las capas apagada y congelada no se ven.
    let visible = |n: &str| d.capas.iter().find(|c| c.nombre == n).unwrap().visible;
    assert!(!visible("APAGADA") && !visible("CONGELADA") && visible("MUROS"));
    // Los ejes van a rayas (DASHDOT): muchas figuras en una línea.
    let ejes = d.capas.iter().position(|c| c.nombre == "EJES").unwrap() as u32;
    let rayas = d
        .modelo
        .prims
        .iter()
        .filter(|p| p.capa == ejes)
        .map(|p| match &p.forma {
            Forma::Trazo(c) => {
                c.o.iter()
                    .filter(|o| matches!(o, ucx_cad::geom::Orden::Mover(_)))
                    .count()
            }
            _ => 0,
        })
        .max()
        .unwrap();
    assert!(rayas > 10, "{rayas}");
    // El bloque en matriz (2 x 3) y los otros tres: 9 sillas con su círculo.
    let h = ucx_cad::a_hojas(&d, &OpcionesPlano::default());
    assert_eq!(h.paginas.len(), 1);
    let p = &h.paginas[0];
    assert!(
        (p.ancho - 1190.55).abs() < 0.1 && (p.alto - 841.89).abs() < 0.1,
        "A3 apaisada"
    );
    let mut els = Vec::new();
    todos(&p.elementos, &mut els);
    assert!(
        els.iter()
            .any(|e| matches!(e, Elemento::Texto(t) if t.texto == "Escala 1:40"))
    );
    // Los grosores: la capa MUROS (0,50 mm) más gruesa que lo de por defecto.
    let grosores: Vec<f32> = els
        .iter()
        .filter_map(|e| match e {
            Elemento::Trayecto { borde: Some(t), .. } => Some(t.grosor),
            _ => None,
        })
        .collect();
    assert!(
        grosores
            .iter()
            .any(|g| (*g - 0.5 * 72.0 / 25.4).abs() < 0.01)
    );
    let pdf = ucx_pdf::hojas_a_pdf(&h, ucx_fuentes::Libreria::global()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    // En monocromo no queda ningún color.
    let h = ucx_cad::a_hojas(
        &d,
        &OpcionesPlano {
            monocromo: true,
            ..Default::default()
        },
    );
    let mut els = Vec::new();
    todos(&h.paginas[0].elementos, &mut els);
    let color_de = |e: &Elemento| match e {
        Elemento::Trayecto { borde: Some(t), .. } => Some(t.color),
        Elemento::Texto(t) => Some(t.color),
        _ => None,
    };
    assert!(
        els.iter()
            .filter_map(color_de)
            .all(|c| c.r == c.g && c.g == c.b)
    );
}

#[test]
fn el_dxf_binario_sale_igual_que_el_de_texto() {
    let d = plano("completo.dxf");
    // El mismo plano escrito en binario por acadrust y leído otra vez.
    let bin = ucx_cad::acadrust::DxfWriter::new_binary(&d.doc)
        .write_to_vec()
        .unwrap();
    assert!(bin.starts_with(b"AutoCAD Binary DXF"));
    let b = ucx_cad::leer(&bin, None).unwrap();
    assert_eq!(b.modelo.prims.len(), d.modelo.prims.len());
}

#[test]
fn un_dwg_se_lee_y_el_dxf_que_sale_se_vuelve_a_leer() {
    let d = plano("completo.dxf");
    // Un DWG hecho con el escritor de acadrust (no hay DWG libres de AutoCAD en el repositorio).
    let dwg = ucx_cad::acadrust::DwgWriter::write_to_vec(&d.doc).unwrap();
    assert!(ucx_cad::es_dwg(&dwg));
    let w = ucx_cad::leer(&dwg, Some("completo.dwg")).unwrap();
    assert!(
        w.modelo.prims.len() >= d.modelo.prims.len() * 9 / 10,
        "{} de {}",
        w.modelo.prims.len(),
        d.modelo.prims.len()
    );
    let dxf = ucx_cad::a_dxf(&w).unwrap();
    assert!(dxf.contains("SECTION") && dxf.contains("ENTITIES") && dxf.contains("MUROS"));
    let otra = ucx_cad::leer(dxf.as_bytes(), None).unwrap();
    assert!(otra.modelo.prims.len() >= w.modelo.prims.len() * 9 / 10);
}

#[test]
fn la_presentacion_sale_en_su_hoja_con_sus_ventanas() {
    let d = plano("presentacion.dxf");
    assert_eq!(d.presentaciones.len(), 1);
    let pr = &d.presentaciones[0];
    assert_eq!(pr.ventanas.len(), 2);
    assert_eq!(pr.papel, Some([297.0, 210.0]));
    let h = ucx_cad::a_hojas(&d, &OpcionesPlano::default());
    assert_eq!(h.paginas.len(), 2, "modelo y presentación");
    let p = &h.paginas[1];
    assert!(
        (p.ancho - 841.89).abs() < 0.1 && (p.alto - 595.28).abs() < 0.1,
        "A4 apaisada"
    );
    // Cada ventana es un grupo recortado.
    let recortes = p
        .elementos
        .iter()
        .filter(|e| {
            matches!(
                e,
                Elemento::Grupo {
                    recorte: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(recortes, 2);
    // La ventana 1 está a 1:1: el rectángulo de 200 mm mide 200 mm en la hoja.
    let Elemento::Grupo { elementos, .. } = &p.elementos[0] else {
        panic!()
    };
    let anchos: Vec<f32> = elementos
        .iter()
        .filter_map(|e| match e {
            Elemento::Trayecto { figuras, .. } => {
                let xs: Vec<f32> = figuras
                    .iter()
                    .flat_map(|f| {
                        std::iter::once(f.inicio.0).chain(f.tramos.iter().map(|t| match t {
                            ucx_modelo::TramoTrayecto::Linea(x, _) => *x,
                            ucx_modelo::TramoTrayecto::Bezier(_, _, (x, _)) => *x,
                        }))
                    })
                    .collect();
                Some(
                    xs.iter().cloned().fold(f32::MIN, f32::max)
                        - xs.iter().cloned().fold(f32::MAX, f32::min),
                )
            }
            _ => None,
        })
        .collect();
    assert!(
        anchos.iter().any(|a| (a - 200.0 * 72.0 / 25.4).abs() < 1.0),
        "{anchos:?}"
    );
}

#[test]
fn los_planos_de_pixpin_y_r12_se_leen() {
    let d = plano("capas.dxf");
    // La capa con color negativo está apagada.
    assert!(
        d.capas
            .iter()
            .any(|c| c.nombre.contains("apagada") && !c.visible)
    );
    let r = plano("r12.dxf");
    assert!(r.modelo.prims.len() >= 5);
    for n in ["prueba.dxf", "suelto-lejos.dxf"] {
        let d = plano(n);
        let h = ucx_cad::a_hojas(&d, &OpcionesPlano::default());
        assert!(!h.paginas.is_empty());
    }
    // Basura: un error, no un pánico.
    assert!(ucx_cad::leer(b"no es un plano", None).is_err());
}

#[test]
fn la_pagina_web_lleva_las_capas_y_los_datos_comprimidos() {
    let d = plano("completo.dxf");
    let html = ucx_cad::a_html(&d);
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<canvas") && html.contains("DecompressionStream"));
    assert!(html.contains("\"MUROS\"") && html.contains("PLANTA BAJA"));
    // Nada que cierre el guion antes de tiempo.
    let meta = html
        .split("id=\"meta\">")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    assert!(!meta.contains("</"));
}
