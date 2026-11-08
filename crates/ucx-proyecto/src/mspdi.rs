//! **MS Project en XML (MSPDI)**: «Guardar como → XML» de Project, y lo que escriben ProjectLibre,
//! GanttProject y MPXJ. Espacio de nombres `http://schemas.microsoft.com/project`. Se lee **sin DTD ni
//! entidades** (`roxmltree` rechaza el `<!DOCTYPE>`): un XML de fuera no puede leer archivos del equipo.
//!
//! `<Task>`: `UID`, `ID`, `Name`, `WBS`, `OutlineLevel`, `Start`, `Finish`, `Duration` (ISO 8601,
//! `PT40H0M0S`), `PercentComplete`, `Milestone`, `Summary`, `Critical`, `TotalSlack` (décimas de minuto),
//! `Cost` (céntimos) y `PredecessorLink` (`PredecessorUID`, `Type`: 0 FF, 1 FC, 2 CF, 3 CC; `LinkLag` en
//! décimas de minuto). `MinutesPerDay` convierte horas en días. Los recursos salen de `<Resources>` y
//! `<Assignments>`.

use std::collections::HashMap;

use crate::{Fecha, Formato, Predecesora, Proyecto, Tarea, TipoVinculo};

/// «PT40H0M0S» (o «P2DT4H», «-PT8H») → horas.
pub fn horas(d: &str) -> Option<f64> {
    let d = d.trim();
    let (neg, d) = match d.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, d),
    };
    let d = d.strip_prefix('P')?;
    let (fecha, hora) = match d.split_once('T') {
        Some((a, b)) => (a, b),
        None => (d, ""),
    };
    let mut total = 0.0;
    let mut leer = |s: &str, unidades: &[(char, f64)]| -> Option<()> {
        let mut num = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() || c == '.' || c == ',' {
                num.push(if c == ',' { '.' } else { c });
            } else {
                let f = unidades.iter().find(|(u, _)| *u == c)?.1;
                total += num.parse::<f64>().ok()? * f;
                num.clear();
            }
        }
        num.is_empty().then_some(())
    };
    leer(fecha, &[('Y', 24.0 * 365.0), ('M', 24.0 * 30.0), ('W', 24.0 * 7.0), ('D', 24.0)])?;
    leer(hora, &[('H', 1.0), ('M', 1.0 / 60.0), ('S', 1.0 / 3600.0)])?;
    Some(if neg { -total } else { total })
}

fn hijo<'a>(n: roxmltree::Node<'a, 'a>, nombre: &str) -> Option<&'a str> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == nombre).and_then(|c| c.text()).map(|s| s.trim())
}

fn hijos<'a>(n: roxmltree::Node<'a, 'a>, nombre: &'a str) -> impl Iterator<Item = roxmltree::Node<'a, 'a>> + 'a {
    n.children().filter(move |c| c.is_element() && c.tag_name().name() == nombre)
}

pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let texto = crate::texto_ansi_o_utf8(bytes);
    // Quitar la declaración de codificación si no es UTF-8: el texto ya está decodificado.
    let opciones = roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&texto, opciones).map_err(|e| format!("El XML no se puede leer: {e}"))?;
    let raiz = doc.root_element();
    if raiz.tag_name().name() != "Project" {
        return Err("El XML no es un proyecto de MS Project (falta <Project>)".into());
    }
    let minutos_dia = hijo(raiz, "MinutesPerDay").and_then(|s| s.parse::<f64>().ok()).filter(|x| *x > 0.0).unwrap_or(480.0);
    let fecha = |s: Option<&str>| s.and_then(Fecha::iso);

    // Los recursos y sus asignaciones.
    let mut recursos: HashMap<String, String> = HashMap::new();
    if let Some(rs) = hijos(raiz, "Resources").next() {
        for r in hijos(rs, "Resource") {
            if let (Some(u), Some(n)) = (hijo(r, "UID"), hijo(r, "Name"))
                && !n.is_empty()
            {
                recursos.insert(u.to_string(), n.to_string());
            }
        }
    }
    let mut asignados: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(asg) = hijos(raiz, "Assignments").next() {
        for a in hijos(asg, "Assignment") {
            if let (Some(t), Some(r)) = (hijo(a, "TaskUID"), hijo(a, "ResourceUID"))
                && let Some(n) = recursos.get(r)
            {
                let l = asignados.entry(t.to_string()).or_default();
                if !l.contains(n) {
                    l.push(n.clone());
                }
            }
        }
    }

    let mut tareas = Vec::new();
    let mut resumen_proyecto: Option<String> = None;
    if let Some(ts) = hijos(raiz, "Tasks").next() {
        for e in hijos(ts, "Task") {
            if hijo(e, "IsNull") == Some("1") {
                continue;
            }
            let uid = hijo(e, "UID").unwrap_or("").to_string();
            let nivel = hijo(e, "OutlineLevel").and_then(|s| s.parse::<i64>().ok()).unwrap_or(1);
            // La tarea 0 de nivel 0 es el resumen del proyecto: su nombre sirve de título.
            if nivel == 0 || (uid == "0" && hijo(e, "OutlineLevel").is_none()) {
                resumen_proyecto = hijo(e, "Name").map(|s| s.to_string());
                continue;
            }
            let predecesoras = hijos(e, "PredecessorLink")
                .filter_map(|p| {
                    let u = hijo(p, "PredecessorUID")?.to_string();
                    let tipo = match hijo(p, "Type") {
                        Some("0") => TipoVinculo::FF,
                        Some("2") => TipoVinculo::CF,
                        Some("3") => TipoVinculo::CC,
                        _ => TipoVinculo::FC,
                    };
                    // LinkLag en décimas de minuto; con LagFormat 19/20 (porcentaje) no son minutos.
                    let formato = hijo(p, "LagFormat").unwrap_or("7");
                    let lag = hijo(p, "LinkLag").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                    let lag_dias = if formato == "19" || formato == "20" { 0.0 } else { lag / 10.0 / minutos_dia };
                    Some(Predecesora { uid: u, tipo, lag_dias })
                })
                .collect();
            tareas.push(Tarea {
                id: hijo(e, "ID").unwrap_or(&uid).to_string(),
                wbs: hijo(e, "WBS").or(hijo(e, "OutlineNumber")).unwrap_or("").to_string(),
                nombre: hijo(e, "Name").unwrap_or("").to_string(),
                nivel: (nivel - 1).max(0) as u32,
                inicio: fecha(hijo(e, "Start")),
                fin: fecha(hijo(e, "Finish")),
                duracion_dias: hijo(e, "Duration").and_then(horas).map(|h| h * 60.0 / minutos_dia),
                avance: hijo(e, "PercentComplete").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0),
                hito: hijo(e, "Milestone") == Some("1"),
                resumen: hijo(e, "Summary") == Some("1"),
                critica: hijo(e, "Critical") == Some("1"),
                predecesoras,
                recursos: asignados.get(&uid).map(|v| v.join(", ")).unwrap_or_default(),
                costo: hijo(e, "Cost").and_then(|s| s.parse::<f64>().ok()).map(|c| c / 100.0).filter(|c| *c > 0.0),
                holgura_dias: hijo(e, "TotalSlack").and_then(|s| s.parse::<f64>().ok()).map(|s| s / 10.0 / minutos_dia),
                uid,
            });
        }
    }
    if tareas.is_empty() {
        return Err("El XML de Project no trae tareas".into());
    }
    let no_vacio = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let titulo = no_vacio(hijo(raiz, "Title"))
        .or_else(|| resumen_proyecto.filter(|s| !s.trim().is_empty()))
        .or_else(|| no_vacio(hijo(raiz, "Name")).map(|n| crate::base(Some(&n))))
        .unwrap_or_else(|| crate::base(nombre));
    Ok(Proyecto {
        titulo,
        autor: hijo(raiz, "Author").unwrap_or("").to_string(),
        inicio: fecha(hijo(raiz, "StartDate")),
        fin: fecha(hijo(raiz, "FinishDate")),
        horas_por_dia: minutos_dia / 60.0,
        formato: Formato::Mspdi,
        origen: "MS Project (XML)".into(),
        tareas,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn duraciones() {
        assert_eq!(horas("PT40H0M0S"), Some(40.0));
        assert_eq!(horas("PT7H30M0S"), Some(7.5));
        assert_eq!(horas("P1DT2H"), Some(26.0));
        assert_eq!(horas("-PT8H0M0S"), Some(-8.0));
        assert_eq!(horas("40h"), None);
    }

    /// La muestra de `ObraTest.msProjectXml` de PixPin.
    #[test]
    fn ms_project_xml() {
        let xml = r#"<?xml version="1.0"?><Project xmlns="http://schemas.microsoft.com/project"><Name>Casa.mpp</Name><Title>Casa Torres</Title><MinutesPerDay>480</MinutesPerDay>
          <Tasks><Task><UID>0</UID><ID>0</ID><Name>Casa</Name><OutlineLevel>0</OutlineLevel><Summary>1</Summary></Task>
          <Task><UID>1</UID><ID>1</ID><Name>Obras preliminares</Name><OutlineLevel>1</OutlineLevel><Summary>1</Summary><Start>2026-02-02T08:00:00</Start><Finish>2026-02-06T17:00:00</Finish><Duration>PT40H0M0S</Duration></Task>
          <Task><UID>2</UID><ID>2</ID><Name>Trazo y replanteo</Name><OutlineLevel>2</OutlineLevel><Start>2026-02-02T08:00:00</Start><Finish>2026-02-03T17:00:00</Finish><Duration>PT16H0M0S</Duration><PercentComplete>100</PercentComplete><Critical>1</Critical></Task>
          <Task><UID>3</UID><ID>3</ID><Name>Limpieza</Name><OutlineLevel>2</OutlineLevel><Start>2026-02-04T08:00:00</Start><Finish>2026-02-06T17:00:00</Finish><Duration>PT24H0M0S</Duration><PredecessorLink><PredecessorUID>2</PredecessorUID><Type>1</Type></PredecessorLink></Task>
          </Tasks></Project>"#;
        let p = crate::leer(xml.as_bytes(), Some("casa.xml")).unwrap();
        assert_eq!(p.titulo, "Casa Torres");
        assert_eq!(p.tareas.len(), 3);
        let trazo = p.tareas.iter().find(|t| t.nombre == "Trazo y replanteo").unwrap();
        assert!((trazo.duracion_dias.unwrap() - 2.0).abs() < 0.01);
        assert_eq!(trazo.nivel, 1);
        let limpieza = p.tareas.iter().find(|t| t.nombre == "Limpieza").unwrap();
        assert_eq!(p.texto_predecesoras(limpieza), "2");
        assert_eq!(p.inicio, Fecha::iso("2026-02-02T08:00:00"));
        // El resumen toma el avance ponderado de sus tareas: 100 × 2 / 5.
        assert!((p.tareas[0].avance - 40.0).abs() < 1e-9);
        let html = crate::a_html(&p);
        assert!(html.contains("Trazo y replanteo") && html.contains("class=\"barra\"") && !html.contains("<script"));
    }

    #[test]
    fn sin_dtd() {
        let xml = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><Project xmlns="http://schemas.microsoft.com/project"><Tasks><Task><UID>1</UID><Name>&e;</Name></Task></Tasks></Project>"#;
        assert!(leer(xml.as_bytes(), None).is_err());
    }
}
