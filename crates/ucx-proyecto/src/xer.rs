//! **Primavera P6 `.xer`**: texto separado por tabuladores (Windows-1252 casi siempre; las versiones
//! nuevas pueden exportar UTF-8).
//!
//! ```text
//! ERMHDR  19.12  …              ← cabecera
//! %T  TASK                      ← empieza una tabla
//! %F  task_id  task_code  …     ← los nombres de sus campos
//! %R  100  A1000  …             ← cada fila
//! %E                            ← fin
//! ```
//!
//! Tablas que se usan: `PROJECT` (nombre, horas por día), `PROJWBS` (la EDT: `parent_wbs_id`, `seq_num`,
//! `proj_node_flag`), `TASK` (código, nombre, fechas `target_*`, reales `act_*` o tempranas `early_*`,
//! `phys_complete_pct`, `target_drtn_hr_cnt`, `task_type` para hitos, `total_float_hr_cnt` y
//! `driving_path_flag` para la ruta crítica), `TASKPRED` (`pred_type`: `PR_FS`, `PR_SS`, `PR_FF`, `PR_SF`;
//! `lag_hr_cnt`), `RSRC` y `TASKRSRC` (los recursos de cada actividad).

use std::collections::{HashMap, HashSet};

use crate::{Fecha, Formato, Predecesora, Proyecto, Tarea, TipoVinculo};

pub type Fila = HashMap<String, String>;

/// Las tablas de un `.xer`: nombre → filas (campo → valor), en orden.
pub fn tablas(texto: &str) -> Vec<(String, Vec<Fila>)> {
    let mut v: Vec<(String, Vec<Fila>)> = Vec::new();
    let mut campos: Vec<String> = Vec::new();
    let mut actual: Option<usize> = None;
    for linea in texto.lines() {
        let l = linea.trim_end_matches('\r');
        if let Some(r) = l.strip_prefix("%T") {
            let nombre = r.trim().to_string();
            actual = Some(match v.iter().position(|(n, _)| *n == nombre) {
                Some(i) => i,
                None => {
                    v.push((nombre, Vec::new()));
                    v.len() - 1
                }
            });
        } else if l.starts_with("%F") {
            campos = l.split('\t').skip(1).map(|s| s.trim().to_string()).collect();
        } else if l.starts_with("%R")
            && let Some(i) = actual
        {
            let valores: Vec<&str> = l.split('\t').skip(1).collect();
            let fila = campos.iter().enumerate().map(|(k, c)| (c.clone(), valores.get(k).copied().unwrap_or("").to_string())).collect();
            v[i].1.push(fila);
        }
    }
    v
}

fn fecha(s: Option<&String>) -> Option<Fecha> {
    s.and_then(|x| Fecha::iso(x))
}

fn num(s: Option<&String>) -> Option<f64> {
    s.and_then(|x| x.trim().parse::<f64>().ok())
}

pub fn leer(bytes: &[u8], nombre: Option<&str>) -> Result<Proyecto, String> {
    let texto = crate::texto_ansi_o_utf8(bytes);
    let t = tablas(&texto);
    let tabla = |n: &str| t.iter().find(|(x, _)| x == n).map(|(_, f)| f.as_slice()).unwrap_or(&[]);
    let tareas = tabla("TASK");
    if tareas.is_empty() {
        return Err("El .xer no trae actividades (tabla TASK)".into());
    }
    let vacio = String::new();
    let g = |f: &Fila, k: &str| -> String { f.get(k).unwrap_or(&vacio).trim().to_string() };
    let proyecto = tabla("PROJECT").first();
    let wbs: HashMap<String, &Fila> = tabla("PROJWBS").iter().map(|w| (g(w, "wbs_id"), w)).collect();
    let es_nodo = |w: &Fila| g(w, "proj_node_flag") == "Y";
    let mut preds: HashMap<String, Vec<&Fila>> = HashMap::new();
    for p in tabla("TASKPRED") {
        preds.entry(g(p, "task_id")).or_default().push(p);
    }
    // Las horas por día: del proyecto o, si no, del calendario por defecto.
    let horas_dia = proyecto
        .and_then(|p| num(p.get("day_hr_cnt")))
        .or_else(|| tabla("CALENDAR").iter().find(|c| g(c, "default_flag") == "Y").and_then(|c| num(c.get("day_hr_cnt"))))
        .filter(|h| *h > 0.0)
        .unwrap_or(8.0);
    let rsrc: HashMap<String, String> = tabla("RSRC").iter().map(|r| (g(r, "rsrc_id"), g(r, "rsrc_name"))).collect();
    let mut recursos: HashMap<String, Vec<String>> = HashMap::new();
    for a in tabla("TASKRSRC") {
        if let Some(n) = rsrc.get(&g(a, "rsrc_id")).filter(|n| !n.is_empty()) {
            let l = recursos.entry(g(a, "task_id")).or_default();
            if !l.contains(n) {
                l.push(n.clone());
            }
        }
    }

    let actividad = |a: &Fila, nivel: u32| -> Tarea {
        let ini = fecha(a.get("act_start_date"))
            .or(fecha(a.get("target_start_date")))
            .or(fecha(a.get("early_start_date")))
            .or(fecha(a.get("restart_date")));
        let fin = fecha(a.get("act_end_date"))
            .or(fecha(a.get("target_end_date")))
            .or(fecha(a.get("early_end_date")))
            .or(fecha(a.get("reend_date")));
        let tipo = g(a, "task_type");
        let dur = num(a.get("target_drtn_hr_cnt")).map(|h| h / horas_dia);
        let holgura = num(a.get("total_float_hr_cnt"));
        let id = g(a, "task_id");
        let hito = tipo == "TT_Mile" || tipo == "TT_FinMile" || (dur == Some(0.0) && ini.is_some() && ini == fin);
        let avance = num(a.get("phys_complete_pct")).unwrap_or_else(|| if g(a, "status_code") == "TK_Complete" { 100.0 } else { 0.0 });
        Tarea {
            uid: id.clone(),
            id: String::new(),
            wbs: g(a, "task_code"),
            nombre: g(a, "task_name"),
            nivel,
            inicio: ini,
            fin,
            duracion_dias: dur,
            avance,
            hito,
            resumen: tipo == "TT_WBS",
            critica: g(a, "driving_path_flag") == "Y" || (holgura.is_some_and(|h| h <= 0.0) && g(a, "status_code") != "TK_Complete"),
            predecesoras: preds
                .get(&id)
                .map(|l| {
                    l.iter()
                        .map(|p| Predecesora {
                            uid: g(p, "pred_task_id"),
                            tipo: TipoVinculo::de_texto(&g(p, "pred_type")).unwrap_or_default(),
                            lag_dias: num(p.get("lag_hr_cnt")).unwrap_or(0.0) / horas_dia,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            recursos: recursos.get(&id).map(|v| v.join(", ")).unwrap_or_default(),
            costo: None,
            holgura_dias: holgura.map(|h| h / horas_dia),
        }
    };

    // Cada EDT como fila de resumen y, debajo, sus actividades (por fecha) y luego sus EDT hijas.
    let mut por_wbs: HashMap<String, Vec<&Fila>> = HashMap::new();
    for a in tareas {
        por_wbs.entry(g(a, "wbs_id")).or_default().push(a);
    }
    let mut hijas: HashMap<String, Vec<&Fila>> = HashMap::new();
    for w in wbs.values() {
        hijas.entry(g(w, "parent_wbs_id")).or_default().push(w);
    }
    let seq = |w: &Fila| num(w.get("seq_num")).unwrap_or(0.0);
    for l in hijas.values_mut() {
        l.sort_by(|a, b| seq(a).total_cmp(&seq(b)).then_with(|| g(a, "wbs_id").cmp(&g(b, "wbs_id"))));
    }
    let mut salida: Vec<Tarea> = Vec::new();
    let mut vistas: HashSet<String> = HashSet::new();
    fn bajar<'a>(
        id: &str,
        n: u32,
        guarda: u32,
        ctx: &Ctx<'a>,
        actividad: &dyn Fn(&Fila, u32) -> Tarea,
        salida: &mut Vec<Tarea>,
        vistas: &mut HashSet<String>,
    ) {
        if guarda > 60 || !vistas.insert(format!("wbs{id}")) {
            return;
        }
        let w = ctx.wbs.get(id);
        let es_resumen = w.is_some_and(|w| w.get("proj_node_flag").map(|s| s.as_str()) != Some("Y"));
        if let (true, Some(w)) = (es_resumen, w) {
            salida.push(Tarea {
                uid: format!("wbs{id}"),
                wbs: w.get("wbs_short_name").cloned().unwrap_or_default(),
                nombre: w.get("wbs_name").cloned().unwrap_or_default(),
                nivel: n,
                resumen: true,
                ..Default::default()
            });
        }
        let nh = if es_resumen { n + 1 } else { n };
        let mut sus: Vec<&Fila> = ctx.por_wbs.get(id).cloned().unwrap_or_default();
        let clave = |a: &Fila| {
            fecha(a.get("act_start_date"))
                .or(fecha(a.get("target_start_date")))
                .or(fecha(a.get("early_start_date")))
                .unwrap_or(Fecha { minutos: i64::MAX })
        };
        sus.sort_by_key(|a| clave(a));
        for a in sus {
            let t = actividad(a, nh);
            vistas.insert(t.uid.clone());
            salida.push(t);
        }
        for h in ctx.hijas.get(id).cloned().unwrap_or_default() {
            let hid = h.get("wbs_id").cloned().unwrap_or_default();
            bajar(&hid, nh, guarda + 1, ctx, actividad, salida, vistas);
        }
    }
    struct Ctx<'a> {
        wbs: &'a HashMap<String, &'a Fila>,
        por_wbs: &'a HashMap<String, Vec<&'a Fila>>,
        hijas: &'a HashMap<String, Vec<&'a Fila>>,
    }
    let ctx = Ctx { wbs: &wbs, por_wbs: &por_wbs, hijas: &hijas };
    let mut raices: Vec<&Fila> = wbs.values().copied().filter(|w| es_nodo(w) || !wbs.contains_key(&g(w, "parent_wbs_id"))).collect();
    raices.sort_by(|a, b| {
        (!es_nodo(a)).cmp(&!es_nodo(b)).then(seq(a).total_cmp(&seq(b))).then_with(|| g(a, "wbs_id").cmp(&g(b, "wbs_id")))
    });
    if raices.is_empty() {
        bajar("", 0, 0, &ctx, &actividad, &mut salida, &mut vistas);
    } else {
        for r in &raices {
            bajar(&g(r, "wbs_id"), 0, 0, &ctx, &actividad, &mut salida, &mut vistas);
        }
    }
    // Actividades sin EDT conocida, al final.
    for a in tareas {
        if !vistas.contains(&g(a, "task_id")) {
            salida.push(actividad(a, 0));
        }
    }
    for (i, t) in salida.iter_mut().enumerate() {
        t.id = (i + 1).to_string();
    }
    // El título: el nombre del nodo del proyecto en la EDT; si no, el nombre corto del proyecto.
    let titulo = raices
        .iter()
        .find(|w| es_nodo(w))
        .map(|w| g(w, "wbs_name"))
        .filter(|s| !s.is_empty())
        .or_else(|| proyecto.map(|p| g(p, "proj_short_name")).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| crate::base(nombre));
    Ok(Proyecto {
        titulo,
        autor: String::new(),
        inicio: proyecto.and_then(|p| fecha(p.get("plan_start_date"))),
        fin: proyecto.and_then(|p| fecha(p.get("scd_end_date")).or(fecha(p.get("plan_end_date")))),
        horas_por_dia: horas_dia,
        formato: Formato::Xer,
        origen: "Primavera P6 (.xer)".into(),
        tareas: salida,
    })
}

#[cfg(test)]
mod pruebas {
    /// La muestra de `ObraTest.primaveraXer` de PixPin.
    pub(crate) const XER: &str = "ERMHDR\t19.12\t2026-11-07\tProject\tadmin\tAdmin\tdbxDatabaseNoName\tProject Management\tUSD
%T\tPROJECT
%F\tproj_id\tproj_short_name\tday_hr_cnt
%R\t1\tEdificio Las Palmas\t8
%T\tPROJWBS
%F\twbs_id\tproj_id\tparent_wbs_id\twbs_short_name\twbs_name\tseq_num\tproj_node_flag
%R\t10\t1\t\tLP\tEdificio Las Palmas\t0\tY
%R\t11\t1\t10\tEST\tEstructuras\t1\tN
%T\tTASK
%F\ttask_id\tproj_id\twbs_id\ttask_code\ttask_name\ttask_type\ttarget_drtn_hr_cnt\ttarget_start_date\ttarget_end_date\tphys_complete_pct\ttotal_float_hr_cnt\tdriving_path_flag
%R\t100\t1\t11\tA1000\tExcavación\tTT_Task\t40\t2026-01-05 08:00\t2026-01-09 17:00\t100\t0\tY
%R\t101\t1\t11\tA1010\tVaciado de zapatas\tTT_Task\t24\t2026-01-12 08:00\t2026-01-14 17:00\t50\t16\tN
%R\t102\t1\t11\tM100\tFin de cimentación\tTT_FinMile\t0\t2026-01-14 17:00\t2026-01-14 17:00\t0\t0\tY
%T\tTASKPRED
%F\ttask_pred_id\ttask_id\tpred_task_id\tpred_type
%R\t1\t101\t100\tPR_FS
%R\t2\t102\t101\tPR_SS
%E
";

    #[test]
    fn primavera_xer() {
        let bytes = crate::decodificar(XER.as_bytes(), crate::Juego::Utf8);
        let bytes = encoding_rs::WINDOWS_1252.encode(&bytes).0;
        let p = crate::leer(&bytes, Some("obra.xer")).unwrap();
        assert_eq!(p.titulo, "Edificio Las Palmas");
        let est = p.tareas.iter().find(|t| t.resumen).unwrap();
        assert_eq!(est.nombre, "Estructuras");
        assert_eq!(est.inicio, crate::Fecha::iso("2026-01-05 08:00"));
        let exc = p.tareas.iter().find(|t| t.wbs == "A1000").unwrap();
        assert!((exc.duracion_dias.unwrap() - 5.0).abs() < 0.01);
        assert!(exc.critica);
        assert_eq!(exc.nivel, 1);
        assert_eq!(exc.nombre, "Excavación");
        assert_eq!(p.texto_predecesoras(p.tareas.iter().find(|t| t.wbs == "A1010").unwrap()), "A1000");
        let m = p.tareas.iter().find(|t| t.wbs == "M100").unwrap();
        assert_eq!(p.texto_predecesoras(m), "A1010 CC");
        assert!(m.hito);
        let html = crate::a_html(&p);
        assert!(html.contains("Vaciado de zapatas") && html.contains("class=\"barra\"") && html.contains("class=\"rombo\"") && !html.contains("<script"));
        // El resumen es crítico si lo es alguna de sus actividades, y su avance, el ponderado: (100·5 + 50·3) / 8.
        assert!(est.critica);
        assert!((est.avance - 650.0 / 8.0).abs() < 1e-9);
    }
}
