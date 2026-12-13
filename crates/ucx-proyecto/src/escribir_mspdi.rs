//! **Escribir MSPDI** (el XML de MS Project, «Guardar como → XML») desde el modelo completo de
//! `lector-project`: así un `.mpp`, un `.mpx` o un `.xer` pasan a XML **sin Java** (antes hacía falta
//! MPXJ). Lo abren MS Project, ProjectLibre, GanttProject y cualquier programa que lea MSPDI.
//!
//! Se escribe lo que el modelo trae: propiedades, calendarios (semana tipo y excepciones al estilo
//! `DayType` 0, que leen todas las versiones), tareas (EDT, esquema, fechas, duración con su formato,
//! avance, hito, resumen, crítica, restricción, holguras, costos, notas, línea base 0 y predecesoras con
//! tipo y posposición), recursos y asignaciones. Unidades de MSPDI: duraciones en ISO 8601 (`PT40H0M0S`),
//! posposiciones y holguras en décimas de minuto, costos en céntimos, unidades y capacidad en tanto por uno.

use std::fmt::Write as _;

use lector_project as lp;

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // Los de control que el XML 1.0 no admite.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

fn fecha(f: lp::FechaHora) -> String {
    format!("{}T{:02}:{:02}:00", f.fecha, f.minuto / 60, f.minuto % 60)
}

fn dia(f: lp::Fecha) -> String {
    format!("{f}T00:00:00")
}

/// Minutos → `PT8H30M0S`.
fn pt(minutos: f64) -> String {
    let neg = minutos < 0.0;
    let s = (minutos.abs() * 60.0).round() as i64;
    format!("{}PT{}H{}M{}S", if neg { "-" } else { "" }, s / 3600, (s / 60) % 60, s % 60)
}

/// El código de `DurationFormat` / `LagFormat` de una unidad (estimada: +32).
fn codigo(u: lp::Unidad, estimada: bool) -> u32 {
    use lp::Unidad::*;
    let c = match u {
        Minutos => 3,
        MinutosT => 4,
        Horas => 5,
        HorasT => 6,
        Dias | Anios => 7,
        DiasT | AniosT => 8,
        Semanas => 9,
        SemanasT => 10,
        Meses => 11,
        MesesT => 12,
        Porcentaje => 19,
        PorcentajeT => 20,
    };
    if estimada && c != 19 && c != 20 { c + 32 } else { c }
}

/// Los minutos (laborables, o de reloj si es transcurrida) de una duración.
fn minutos(conv: &lp::Conversion, d: lp::Duracion) -> f64 {
    conv.minutos_de(d.unidad).map(|m| m * d.valor).unwrap_or(0.0)
}

fn hora(m: u16) -> String {
    let m = m.min(1440);
    if m == 1440 { "00:00:00".into() } else { format!("{:02}:{:02}:00", m / 60, m % 60) }
}

fn tramos(o: &mut String, t: &[lp::Tramo]) {
    if t.is_empty() {
        return;
    }
    o.push_str("<WorkingTimes>");
    for x in t {
        let _ = write!(o, "<WorkingTime><FromTime>{}</FromTime><ToTime>{}</ToTime></WorkingTime>", hora(x.desde), hora(x.hasta));
    }
    o.push_str("</WorkingTimes>");
}

fn calendario(o: &mut String, c: &lp::Calendario) {
    let _ = write!(o, "<Calendar><UID>{}</UID><Name>{}</Name>", c.uid, esc(&c.nombre));
    let _ = write!(o, "<IsBaseCalendar>{}</IsBaseCalendar>", if c.base.is_none() { 1 } else { 0 });
    if let Some(b) = c.base {
        let _ = write!(o, "<BaseCalendarUID>{b}</BaseCalendarUID>");
    }
    o.push_str("<WeekDays>");
    // MSPDI: 1 = domingo … 7 = sábado; el modelo va de lunes (0) a domingo (6).
    for tipo in 1..=7u32 {
        let i = ((tipo + 5) % 7) as usize;
        match &c.semana[i] {
            lp::Dia::Heredado => {}
            lp::Dia::NoLaborable => {
                let _ = write!(o, "<WeekDay><DayType>{tipo}</DayType><DayWorking>0</DayWorking></WeekDay>");
            }
            lp::Dia::Laborable(t) => {
                let _ = write!(o, "<WeekDay><DayType>{tipo}</DayType><DayWorking>1</DayWorking>");
                tramos(o, t);
                o.push_str("</WeekDay>");
            }
        }
    }
    for e in &c.excepciones {
        let _ = write!(
            o,
            "<WeekDay><DayType>0</DayType><DayWorking>{}</DayWorking><TimePeriod><FromDate>{}</FromDate><ToDate>{}T23:59:00</ToDate></TimePeriod>",
            if e.laborable() { 1 } else { 0 },
            dia(e.desde),
            e.hasta
        );
        tramos(o, &e.tramos);
        o.push_str("</WeekDay>");
    }
    o.push_str("</WeekDays></Calendar>");
}

/// `<Etiqueta>valor</Etiqueta>` si hay valor.
macro_rules! campo {
    ($o:expr, $et:literal, $v:expr) => {
        if let Some(v) = $v {
            let _ = write!($o, concat!("<", $et, ">{}</", $et, ">"), v);
        }
    };
}

fn restriccion(r: lp::Restriccion) -> u32 {
    use lp::Restriccion::*;
    match r {
        LoAntesPosible => 0,
        LoMasTardePosible => 1,
        DebeComenzarEl => 2,
        DebeFinalizarEl => 3,
        NoComenzarAntesDel => 4,
        NoComenzarDespuesDel => 5,
        NoFinalizarAntesDel => 6,
        NoFinalizarDespuesDel => 7,
    }
}

fn tipo_vinculo(t: lp::TipoVinculo) -> u32 {
    match t {
        lp::TipoVinculo::FF => 0,
        lp::TipoVinculo::FC => 1,
        lp::TipoVinculo::CF => 2,
        lp::TipoVinculo::CC => 3,
    }
}

fn centimos(v: Option<f64>) -> Option<String> {
    v.map(|c| format!("{}", (c * 100.0).round()))
}

/// **El proyecto en MSPDI** (UTF-8).
pub fn a_mspdi(p: &lp::Proyecto, nombre: Option<&str>) -> String {
    let pr = &p.propiedades;
    let conv = pr.conversion;
    let mut o = String::with_capacity(4096 + p.tareas.len() * 900);
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    o.push_str("<Project xmlns=\"http://schemas.microsoft.com/project\">\n");
    o.push_str("<SaveVersion>14</SaveVersion>");
    let nombre_archivo = nombre.map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).to_string());
    campo!(o, "Name", nombre_archivo.as_deref().map(esc));
    campo!(o, "Title", pr.titulo.as_deref().map(esc));
    campo!(o, "Subject", pr.asunto.as_deref().map(esc));
    campo!(o, "Author", pr.autor.as_deref().map(esc));
    campo!(o, "Company", pr.empresa.as_deref().map(esc));
    campo!(o, "Manager", pr.responsable.as_deref().map(esc));
    campo!(o, "Category", pr.categoria.as_deref().map(esc));
    campo!(o, "Keywords", pr.palabras_clave.as_deref().map(esc));
    campo!(o, "Comments", pr.comentarios.as_deref().map(esc));
    campo!(o, "CreationDate", pr.creado.map(fecha));
    campo!(o, "LastSaved", pr.guardado.map(fecha));
    let _ = write!(o, "<ScheduleFromStart>{}</ScheduleFromStart>", if pr.desde_el_comienzo { 1 } else { 0 });
    campo!(o, "StartDate", pr.inicio.map(fecha));
    campo!(o, "FinishDate", pr.fin.map(fecha));
    campo!(o, "StatusDate", pr.fecha_estado.map(fecha));
    campo!(o, "CalendarUID", pr.calendario);
    let _ = write!(
        o,
        "<DurationFormat>{}</DurationFormat><MinutesPerDay>{}</MinutesPerDay><MinutesPerWeek>{}</MinutesPerWeek><DaysPerMonth>{}</DaysPerMonth>",
        codigo(pr.unidad_duracion, false),
        conv.minutos_dia.round(),
        conv.minutos_semana.round(),
        conv.dias_mes.round()
    );
    campo!(o, "CurrencySymbol", pr.moneda.as_deref().map(esc));
    campo!(o, "CurrencyCode", pr.codigo_moneda.as_deref().map(esc));
    o.push('\n');

    if !p.calendarios.is_empty() {
        o.push_str("<Calendars>\n");
        for c in &p.calendarios {
            calendario(&mut o, c);
            o.push('\n');
        }
        o.push_str("</Calendars>\n");
    }

    o.push_str("<Tasks>\n");
    for t in p.tareas.iter().filter(|t| !t.externa) {
        let _ = write!(o, "<Task><UID>{}</UID><ID>{}</ID>", t.uid, t.id);
        if t.nula {
            o.push_str("<IsNull>1</IsNull></Task>\n");
            continue;
        }
        let _ = write!(o, "<Name>{}</Name>", esc(&t.nombre));
        campo!(o, "WBS", t.edt.as_deref().map(esc));
        campo!(o, "OutlineNumber", t.numero_esquema.as_deref().map(esc));
        let _ = write!(o, "<OutlineLevel>{}</OutlineLevel>", t.nivel);
        campo!(o, "Priority", t.prioridad);
        campo!(o, "Start", t.inicio.map(fecha));
        campo!(o, "Finish", t.fin.map(fecha));
        if let Some(d) = t.duracion {
            let _ = write!(o, "<Duration>{}</Duration><DurationFormat>{}</DurationFormat>", pt(minutos(&conv, d)), codigo(d.unidad, d.estimada));
        }
        if let Some(w) = t.trabajo {
            let _ = write!(o, "<Work>{}</Work>", pt(minutos(&conv, w)));
        }
        let si = |b: bool| if b { 1 } else { 0 };
        let _ = write!(
            o,
            "<Milestone>{}</Milestone><Summary>{}</Summary><Critical>{}</Critical><Active>{}</Active><Manual>{}</Manual>",
            si(t.hito),
            si(t.resumen),
            si(t.critica),
            si(t.activa),
            si(t.manual)
        );
        campo!(o, "PercentComplete", t.porcentaje.map(|v| v.round()));
        campo!(o, "PercentWorkComplete", t.porcentaje_trabajo.map(|v| v.round()));
        campo!(o, "Cost", centimos(t.costo));
        campo!(o, "ActualCost", centimos(t.costo_real));
        campo!(o, "FixedCost", centimos(t.costo_fijo));
        campo!(o, "ActualStart", t.inicio_real.map(fecha));
        campo!(o, "ActualFinish", t.fin_real.map(fecha));
        campo!(o, "EarlyStart", t.inicio_temprano.map(fecha));
        campo!(o, "EarlyFinish", t.fin_temprano.map(fecha));
        campo!(o, "LateStart", t.inicio_tardio.map(fecha));
        campo!(o, "LateFinish", t.fin_tardio.map(fecha));
        // Holguras en décimas de minuto.
        campo!(o, "TotalSlack", t.holgura_total.map(|d| (minutos(&conv, d) * 10.0).round()));
        campo!(o, "FreeSlack", t.holgura_libre.map(|d| (minutos(&conv, d) * 10.0).round()));
        let _ = write!(o, "<ConstraintType>{}</ConstraintType>", restriccion(t.restriccion));
        campo!(o, "ConstraintDate", t.fecha_restriccion.map(fecha));
        campo!(o, "Deadline", t.fecha_limite.map(fecha));
        campo!(o, "CalendarUID", t.calendario);
        campo!(o, "Notes", t.notas.as_deref().map(esc));
        campo!(o, "Hyperlink", t.hipervinculo.as_deref().map(esc));
        for v in &t.predecesoras {
            let lag = if v.posposicion.unidad.es_porcentaje() { v.posposicion.valor } else { minutos(&conv, v.posposicion) * 10.0 };
            let _ = write!(
                o,
                "<PredecessorLink><PredecessorUID>{}</PredecessorUID><Type>{}</Type><CrossProject>0</CrossProject><LinkLag>{}</LinkLag><LagFormat>{}</LagFormat></PredecessorLink>",
                v.predecesora,
                tipo_vinculo(v.tipo),
                lag.round(),
                codigo(v.posposicion.unidad, false)
            );
        }
        for b in t.lineas_base.iter().filter(|b| !b.vacia()) {
            let _ = write!(o, "<Baseline><Number>{}</Number>", b.numero);
            campo!(o, "Start", b.inicio.map(fecha));
            campo!(o, "Finish", b.fin.map(fecha));
            if let Some(d) = b.duracion {
                let _ = write!(o, "<Duration>{}</Duration><DurationFormat>{}</DurationFormat>", pt(minutos(&conv, d)), codigo(d.unidad, d.estimada));
            }
            campo!(o, "Work", b.trabajo.map(|h| pt(h * 60.0)));
            campo!(o, "Cost", centimos(b.costo));
            o.push_str("</Baseline>");
        }
        o.push_str("</Task>\n");
    }
    o.push_str("</Tasks>\n");

    if !p.recursos.is_empty() {
        o.push_str("<Resources>\n");
        for r in &p.recursos {
            let tipo = match r.tipo {
                lp::TipoRecurso::Material => 0,
                lp::TipoRecurso::Trabajo => 1,
                lp::TipoRecurso::Costo => 2,
            };
            let _ = write!(o, "<Resource><UID>{}</UID><ID>{}</ID><Name>{}</Name><Type>{tipo}</Type>", r.uid, r.id, esc(&r.nombre));
            if r.tipo == lp::TipoRecurso::Costo {
                o.push_str("<IsCostResource>1</IsCostResource>");
            }
            campo!(o, "Initials", r.iniciales.as_deref().map(esc));
            campo!(o, "Group", r.grupo.as_deref().map(esc));
            campo!(o, "EmailAddress", r.correo.as_deref().map(esc));
            campo!(o, "MaterialLabel", r.etiqueta_material.as_deref().map(esc));
            campo!(o, "Code", r.codigo.as_deref().map(esc));
            campo!(o, "MaxUnits", r.capacidad.map(|c| c / 100.0));
            if let Some(t) = r.tasa {
                let _ = write!(o, "<StandardRate>{t}</StandardRate><StandardRateFormat>2</StandardRateFormat>");
            }
            if let Some(t) = r.tasa_extra {
                let _ = write!(o, "<OvertimeRate>{t}</OvertimeRate><OvertimeRateFormat>2</OvertimeRateFormat>");
            }
            campo!(o, "CostPerUse", centimos(r.costo_por_uso));
            campo!(o, "Cost", centimos(r.costo));
            if let Some(w) = r.trabajo {
                let _ = write!(o, "<Work>{}</Work>", pt(minutos(&conv, w)));
            }
            campo!(o, "CalendarUID", r.calendario);
            campo!(o, "Notes", r.notas.as_deref().map(esc));
            o.push_str("</Resource>\n");
        }
        o.push_str("</Resources>\n");
    }

    if !p.asignaciones.is_empty() {
        o.push_str("<Assignments>\n");
        for a in &p.asignaciones {
            // -65535: la asignación «sin recurso» de Project.
            let _ = write!(
                o,
                "<Assignment><UID>{}</UID><TaskUID>{}</TaskUID><ResourceUID>{}</ResourceUID>",
                a.uid,
                a.tarea,
                a.recurso.unwrap_or(-65535)
            );
            campo!(o, "Units", a.unidades.map(|u| u / 100.0));
            campo!(o, "Work", a.trabajo.map(|h| pt(h * 60.0)));
            campo!(o, "ActualWork", a.trabajo_real.map(|h| pt(h * 60.0)));
            campo!(o, "RemainingWork", a.trabajo_restante.map(|h| pt(h * 60.0)));
            campo!(o, "Cost", centimos(a.costo));
            campo!(o, "ActualCost", centimos(a.costo_real));
            campo!(o, "Start", a.inicio.map(fecha));
            campo!(o, "Finish", a.fin.map(fecha));
            campo!(o, "Notes", a.notas.as_deref().map(esc));
            o.push_str("</Assignment>\n");
        }
        o.push_str("</Assignments>\n");
    }
    o.push_str("</Project>\n");
    o
}

/// **Un cronograma (MPP, MPX, XER o MSPDI) a MSPDI**: con `lector-project` (sin Java); si ese no puede
/// y hay Java con MPXJ, con MPXJ.
pub fn convertir(bytes: &[u8], nombre: Option<&str>) -> Result<Vec<u8>, String> {
    match crate::lector::leer_lp(bytes, nombre) {
        Ok(p) if p.tareas.iter().any(|t| !t.nula) => Ok(a_mspdi(&p, nombre).into_bytes()),
        Ok(_) => Err("El cronograma no trae tareas".into()),
        Err(e) if crate::mpp::puente().is_ok() => {
            crate::mpp::a_mspdi_con_mpxj(bytes, nombre).map_err(|e2| format!("{e} (MPXJ tampoco pudo: {e2})"))
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn duraciones_y_codigos() {
        assert_eq!(pt(480.0), "PT8H0M0S");
        assert_eq!(pt(90.5), "PT1H30M30S");
        assert_eq!(pt(-60.0), "-PT1H0M0S");
        assert_eq!(codigo(lp::Unidad::Dias, false), 7);
        assert_eq!(codigo(lp::Unidad::Dias, true), 39);
        assert_eq!(codigo(lp::Unidad::DiasT, false), 8);
        assert_eq!(esc("a<b & \u{1}c"), "a&lt;b &amp; c");
    }
}
