//! **El puente a `lector-project`** (vendor/lector-project, el lector propio de PinDesk, del mismo
//! autor): lee el `.mpp`/`.mpt` de MS Project 98 a 2024 **sin Java**, y también MSPDI, MPX y XER, con
//! el modelo completo (calendarios, recursos, asignaciones, líneas base, campos personalizados) y lo
//! que Project no guarda ya calculado con sus reglas: resúmenes, EDT, holgura total y ruta crítica.
//!
//! Aquí se pasa su [`lector_project::Proyecto`] al modelo de este crate ([`crate::Proyecto`]), que es
//! el que pintan la Gantt, el HTML y la tabla:
//!
//! | lector-project | ucx-proyecto |
//! |---|---|
//! | `nivel` 1.. (la tarea 0 de nivel 0 es el resumen del proyecto) | `nivel` desde 0; la tarea 0 da el título |
//! | `edt` o `numero_esquema` | `wbs` |
//! | `duracion` con su unidad (`Conversion::en_dias`) | `duracion_dias` |
//! | `predecesoras` con tipo y `posposicion` (las de porcentaje, 0) | `predecesoras` con `lag_dias` |
//! | `asignaciones` → nombres de `recursos` | `recursos` («A, B») |
//! | `holgura_total` | `holgura_dias` |
//!
//! Las filas en blanco (`nula`) y las tareas fantasma de otros proyectos (`externa`) no se enseñan.

use std::collections::HashMap;

use lector_project as lp;

use crate::{Fecha, Formato, Predecesora, Proyecto, Tarea, TipoVinculo};

/// Lee con `lector-project`, con el mensaje de error en castellano del lector.
pub fn leer_lp(bytes: &[u8], nombre: Option<&str>) -> Result<lp::Proyecto, String> {
    // El lector no entra en pánico con archivos rotos, pero la frontera va protegida igual.
    let mut p = std::panic::catch_unwind(|| lp::leer(bytes, nombre))
        .map_err(|_| "el lector de cronogramas se cayó con este archivo".to_string())?
        .map_err(|e| e.to_string())?;
    horas_del_mpx(&mut p);
    Ok(p)
}

/// El MPX guarda solo el día: el comienzo a las 8 y el fin a las 17, como el calendario estándar (lo
/// mismo que hace el lector propio de MPX), para que la barra cubra el último día. Los hitos de un solo
/// día se quedan en un instante.
fn horas_del_mpx(p: &mut lp::Proyecto) {
    if p.propiedades.origen != lp::Origen::Mpx {
        return;
    }
    for t in &mut p.tareas {
        if t.hito && t.inicio.is_some() && t.inicio.map(|f| f.fecha) == t.fin.map(|f| f.fecha) {
            t.fin = t.inicio;
            continue;
        }
        if let Some(i) = t.inicio.as_mut().filter(|i| i.minuto == 0) {
            i.minuto = 8 * 60;
        }
        if let Some(x) = t.fin.as_mut().filter(|x| x.minuto == 0) {
            x.minuto = 17 * 60;
        }
    }
    if let Some(x) = p.propiedades.fin.as_mut().filter(|x| x.minuto == 0) {
        x.minuto = 17 * 60;
    }
}

/// **Lee un cronograma con `lector-project`** y lo pasa al modelo de este crate (sin [`Proyecto::completar`]).
pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let p = desde_lp(&leer_lp(bytes, nombre)?, nombre);
    if p.tareas.is_empty() {
        return Err("El cronograma no trae tareas".into());
    }
    Ok(p)
}

pub(crate) fn fecha(f: Option<lp::FechaHora>) -> Option<Fecha> {
    f.map(|f| Fecha { minutos: f.minutos() })
}

fn formato_de(o: lp::Origen) -> Formato {
    match o {
        lp::Origen::Mpp8 | lp::Origen::Mpp9 | lp::Origen::Mpp12 | lp::Origen::Mpp14 => Formato::Mpp,
        lp::Origen::Mspdi => Formato::Mspdi,
        lp::Origen::Mpx => Formato::Mpx,
        lp::Origen::Xer => Formato::Xer,
    }
}

/// «MS Project 2010–2024 (.mpp)», «Primavera P6 (.xer)»…
pub fn origen_de(p: &lp::Proyecto, nombre: Option<&str>) -> String {
    let ext = nombre
        .and_then(|n| n.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| e == "mpp" || e == "mpt")
        .unwrap_or_else(|| "mpp".into());
    match p.propiedades.origen {
        lp::Origen::Mpp8 => format!("MS Project 98 (.{ext})"),
        lp::Origen::Mpp9 => format!("MS Project 2000–2003 (.{ext})"),
        lp::Origen::Mpp12 => format!("MS Project 2007 (.{ext})"),
        lp::Origen::Mpp14 => format!("MS Project 2010–2024 (.{ext})"),
        lp::Origen::Mspdi => "MS Project (XML)".into(),
        lp::Origen::Mpx => "MS Project (.mpx)".into(),
        lp::Origen::Xer => "Primavera P6 (.xer)".into(),
    }
}

/// Pasa el modelo de `lector-project` al de este crate.
pub fn desde_lp(p: &lp::Proyecto, nombre: Option<&str>) -> Proyecto {
    let conv = p.propiedades.conversion;
    let dias = |d: lp::Duracion| -> Option<f64> { (!d.unidad.es_porcentaje()).then(|| conv.en_dias(d)) };

    // Los recursos de cada tarea, en el orden de las asignaciones y sin repetir.
    let nombres: HashMap<i32, &str> =
        p.recursos.iter().filter(|r| !r.nombre.trim().is_empty()).map(|r| (r.uid, r.nombre.trim())).collect();
    let mut asignados: HashMap<i32, Vec<&str>> = HashMap::new();
    for a in &p.asignaciones {
        if let Some(n) = a.recurso.and_then(|r| nombres.get(&r)) {
            let l = asignados.entry(a.tarea).or_default();
            if !l.contains(n) {
                l.push(n);
            }
        }
    }

    let visibles: Vec<&lp::Tarea> = p.tareas.iter().filter(|t| !t.nula && !t.externa && t.nivel > 0).collect();
    let uids: std::collections::HashSet<i32> = visibles.iter().map(|t| t.uid).collect();
    let tareas: Vec<Tarea> = visibles
        .iter()
        .map(|t| Tarea {
            uid: t.uid.to_string(),
            id: t.id.to_string(),
            wbs: t.edt.clone().filter(|s| !s.is_empty()).or_else(|| t.numero_esquema.clone()).unwrap_or_default(),
            nombre: t.nombre.clone(),
            nivel: (t.nivel - 1).max(0) as u32,
            inicio: fecha(t.inicio),
            fin: fecha(t.fin),
            duracion_dias: t.duracion.and_then(dias),
            avance: t.porcentaje.unwrap_or(0.0).clamp(0.0, 100.0),
            hito: t.hito,
            resumen: t.resumen,
            critica: t.critica,
            predecesoras: t
                .predecesoras
                .iter()
                .filter(|v| uids.contains(&v.predecesora))
                .map(|v| Predecesora {
                    uid: v.predecesora.to_string(),
                    tipo: match v.tipo {
                        lp::TipoVinculo::FC => TipoVinculo::FC,
                        lp::TipoVinculo::CC => TipoVinculo::CC,
                        lp::TipoVinculo::FF => TipoVinculo::FF,
                        lp::TipoVinculo::CF => TipoVinculo::CF,
                    },
                    lag_dias: dias(v.posposicion).unwrap_or(0.0),
                })
                .collect(),
            recursos: asignados.get(&t.uid).map(|v| v.join(", ")).unwrap_or_default(),
            costo: t.costo.filter(|c| *c > 0.0),
            holgura_dias: t.holgura_total.and_then(dias),
        })
        .collect();

    let no_vacio = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let raiz = p.tareas.iter().find(|t| !t.nula && t.nivel == 0);
    let titulo = no_vacio(&p.propiedades.titulo)
        .or_else(|| raiz.map(|t| t.nombre.trim().to_string()).filter(|s| !s.is_empty()))
        .map(|t| if t.to_ascii_lowercase().ends_with(".mpp") { crate::base(Some(&t)) } else { t })
        .unwrap_or_else(|| crate::base(nombre));
    Proyecto {
        titulo,
        autor: no_vacio(&p.propiedades.autor).unwrap_or_default(),
        inicio: fecha(p.propiedades.inicio),
        fin: fecha(p.propiedades.fin),
        horas_por_dia: conv.minutos_dia / 60.0,
        formato: formato_de(p.propiedades.origen),
        origen: origen_de(p, nombre),
        tareas,
    }
}
