//! Planos de prueba (`pruebas/`, hechos con `pruebas/generar.py` y los de PixPin) por todo el
//! camino: leer, hojas, PDF, página web y DXF.

use std::collections::HashMap;
use std::fmt::Write as _;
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
    let bin = ucx_cad::acadrust::DxfWriter::new_binary(d.doc.as_ref().unwrap())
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
    let dwg = ucx_cad::acadrust::DwgWriter::write_to_vec(d.doc.as_ref().unwrap()).unwrap();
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

// ------------------------------------------------------------------ lector-cad

/// Un SAT 7.0 de una caja (copiado de las pruebas de `lector-cad`, vendor/lector-cad/tests/tres_d.rs).
fn sat_caja(d: [f64; 3]) -> String {
    let v: Vec<[f64; 3]> = (0..8)
        .map(|i| {
            let (x, y, z) = (
                if i == 1 || i == 2 || i == 5 || i == 6 {
                    d[0]
                } else {
                    0.0
                },
                if i == 2 || i == 3 || i == 6 || i == 7 {
                    d[1]
                } else {
                    0.0
                },
                if i >= 4 { d[2] } else { 0.0 },
            );
            [x, y, z]
        })
        .collect();
    // Antihorarias vistas desde fuera, con su normal.
    let caras: [([usize; 4], [f64; 3]); 6] = [
        ([0, 3, 2, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([1, 2, 6, 5], [1.0, 0.0, 0.0]),
        ([2, 3, 7, 6], [0.0, 1.0, 0.0]),
        ([3, 0, 4, 7], [-1.0, 0.0, 0.0]),
    ];
    let mut aristas: Vec<(usize, usize)> = Vec::new();
    let mut de: HashMap<(usize, usize), usize> = HashMap::new();
    for (c, _) in &caras {
        for k in 0..4 {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            let e = (a.min(b), a.max(b));
            if let std::collections::hash_map::Entry::Vacant(x) = de.entry(e) {
                x.insert(aristas.len());
                aristas.push(e);
            }
        }
    }
    // Indices de los registros.
    let (r_cara, r_lazo, r_co) = (3, 9, 15);
    let r_ar = r_co + 24;
    let r_ve = r_ar + 12;
    let r_pt = r_ve + 8;
    let r_pl = r_pt + 8;
    let r_rc = r_pl + 6;
    let mut s = String::from(
        "700 0 1 0\n@7 pruebas @8 ACIS 7.0 @24 Mon Jan 01 00:00:00 2026\n1 1e-06 1e-10\n",
    );
    s.push_str(&format!("body $-1 -1 $1 $-1 $-1 #\nlump $-1 -1 $-1 $2 $0 #\nshell $-1 -1 $-1 $-1 ${r_cara} $-1 $1 #\n"));
    for i in 0..6 {
        let sig = if i < 5 {
            format!("${}", r_cara + i + 1)
        } else {
            "$-1".into()
        };
        let _ = writeln!(
            s,
            "face $-1 -1 {sig} ${} $2 $-1 ${} forward single #",
            r_lazo + i,
            r_pl + i
        );
    }
    for i in 0..6 {
        let _ = writeln!(s, "loop $-1 -1 $-1 ${} ${} #", r_co + 4 * i, r_cara + i);
    }
    // Coaristas: la pareja es la otra cara que usa la arista.
    let mut usos: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, (c, _)) in caras.iter().enumerate() {
        for k in 0..4 {
            let e = de[&(c[k].min(c[(k + 1) % 4]), c[k].max(c[(k + 1) % 4]))];
            usos.entry(e).or_default().push(4 * i + k);
        }
    }
    for (i, (c, _)) in caras.iter().enumerate() {
        for k in 0..4 {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            let e = de[&(a.min(b), a.max(b))];
            let yo = 4 * i + k;
            let pareja = usos[&e].iter().find(|&&x| x != yo).unwrap();
            let sentido = if a < b { "forward" } else { "reversed" };
            let _ = writeln!(
                s,
                "coedge $-1 -1 ${} ${} ${} ${} {sentido} ${} $-1 #",
                r_co + 4 * i + (k + 1) % 4,
                r_co + 4 * i + (k + 3) % 4,
                r_co + pareja,
                r_ar + e,
                r_lazo + i
            );
        }
    }
    for (e, (a, b)) in aristas.iter().enumerate() {
        let _ = writeln!(
            s,
            "edge $-1 -1 ${} ${} ${} ${} forward @7 unknown #",
            r_ve + a,
            r_ve + b,
            r_co + usos[&e][0],
            r_rc + e
        );
    }
    for i in 0..8 {
        let e = aristas.iter().position(|&(a, b)| a == i || b == i).unwrap();
        let _ = writeln!(s, "vertex $-1 -1 ${} ${} #", r_ar + e, r_pt + i);
    }
    for p in &v {
        let _ = writeln!(s, "point $-1 -1 {} {} {} #", p[0], p[1], p[2]);
    }
    for (c, n) in &caras {
        let o = v[c[0]];
        let u = [v[c[1]][0] - o[0], v[c[1]][1] - o[1], v[c[1]][2] - o[2]];
        let l = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        let _ = writeln!(
            s,
            "plane-surface $-1 -1 {} {} {} {} {} {} {} {} {} forward_v I I I I #",
            o[0],
            o[1],
            o[2],
            n[0],
            n[1],
            n[2],
            u[0] / l,
            u[1] / l,
            u[2] / l
        );
    }
    for (a, b) in &aristas {
        let (p, q) = (v[*a], v[*b]);
        let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let _ = writeln!(
            s,
            "straight-curve $-1 -1 {} {} {} {} {} {} I I #",
            p[0],
            p[1],
            p[2],
            d[0] / l,
            d[1] / l,
            d[2] / l
        );
    }
    s.push_str("End-of-ACIS-data\n");
    s
}


/// Un DXF R2000 mínimo con una línea y, si se pide, cajas 3DSOLID (SAT sin cifrar) en la capa SOLIDOS.
fn dxf_con_solidos(linea: bool, cajas: usize) -> String {

    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    if linea {
        dxf.push_str("0\nLINE\n5\nFF\n8\n0\n100\nAcDbEntity\n100\nAcDbLine\n10\n-5\n20\n-5\n30\n0\n11\n-1\n21\n-1\n31\n0\n");
    }
    for k in 0..cajas {
        dxf.push_str("0\n3DSOLID\n5\n");
        let _ = writeln!(dxf, "{:X}", 0x100 + k);
        dxf.push_str("8\nSOLIDOS\n100\nAcDbEntity\n100\nAcDbModelerGeometry\n70\n1\n");
        for l in sat_caja([1.0 + k as f64, 2.0, 3.0]).lines() {
            let _ = write!(dxf, "1\n{l}\n");
        }
    }
    dxf.push_str("0\nENDSEC\n0\nEOF\n");
    dxf
}

/// Los sólidos ACIS, que `acadrust` no dibuja, salen en alambre desde `lector-cad` (antes quedaban
/// en «sin dibujar» y la hoja salía sin ellos).
#[test]
fn los_solidos_acis_salen_en_alambre() {
    let dxf = dxf_con_solidos(true, 2);
    let d = ucx_cad::leer(dxf.as_bytes(), Some("solidos.dxf")).unwrap();
    assert_eq!(d.lector, ucx_cad::Lector::Acadrust);
    assert!(!d.sin_dibujar.keys().any(|k| k.contains("3DSOLID")), "{:?}", d.sin_dibujar);
    let solidos = d.capas.iter().position(|c| c.nombre == "SOLIDOS").unwrap() as u32;
    let aristas: Vec<_> = d.modelo.prims.iter().filter(|p| p.capa == solidos).collect();
    assert!(!aristas.is_empty());
    // La caja de 2 x 2 (la segunda) llega hasta x = 2, y = 2.
    let caja = aristas.iter().fold(None, |a, p| Some(ucx_cad::geom::unir(a, p.caja))).unwrap();
    assert!((caja[2] - 2.0).abs() < 1e-6 && (caja[3] - 2.0).abs() < 1e-6, "{caja:?}");
    let h = ucx_cad::a_hojas(&d, &OpcionesPlano::default());
    assert!(ucx_pdf::hojas_a_pdf(&h, ucx_fuentes::Libreria::global()).unwrap().starts_with(b"%PDF"));
}

/// Si a `acadrust` no le queda nada que dibujar (un plano solo de sólidos) o no puede abrirlo, el plano
/// entero sale de `lector-cad`, y su DXF es un R12.
#[test]
fn sin_acadrust_el_plano_sale_de_lector_cad() {
    let dxf = dxf_con_solidos(false, 1);
    let d = ucx_cad::leer(dxf.as_bytes(), Some("solo.dxf")).unwrap();
    assert_eq!(d.lector, ucx_cad::Lector::LectorCad);
    assert!(!d.modelo.prims.is_empty());
    let r12 = ucx_cad::a_dxf(&d).unwrap();
    assert!(r12.contains("ENTITIES") && r12.contains("3DFACE"));
    // Forzado: el plano completo de las pruebas por `lector-cad`, con sus capas, textos y presentación.
    let b = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("pruebas/completo.dxf")).unwrap();
    let op = ucx_cad::OpcionesLectura { forzar: Some(ucx_cad::Lector::LectorCad), ..Default::default() };
    let lc = ucx_cad::leer_con(&b, Some("completo.dxf"), &op).unwrap();
    let ar = plano("completo.dxf");
    assert_eq!(lc.capas.len(), ar.capas.len());
    assert_eq!(lc.unidades, 4);
    assert!(lc.modelo.prims.iter().any(|p| matches!(&p.forma, Forma::Texto(t) if t.texto == "PLANTA BAJA")));
    let b = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("pruebas/presentacion.dxf")).unwrap();
    let lc = ucx_cad::leer_con(&b, Some("presentacion.dxf"), &op).unwrap();
    assert_eq!(lc.presentaciones.len(), 1);
    assert_eq!(lc.presentaciones[0].papel, Some([297.0, 210.0]));
    let h = ucx_cad::a_hojas(&lc, &OpcionesPlano::default());
    assert_eq!(h.paginas.len(), 2);
}
