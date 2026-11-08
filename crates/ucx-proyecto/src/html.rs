//! **La página del cronograma** (como `CronogramaDeObra.html` de PixPin): el resumen (inicio, fin, plazo,
//! avance físico ponderado por duración, actividades críticas), la tabla con la EDT sangrada y la **Gantt**
//! en barras (lo crítico en rojo, los resúmenes en barra negra, los hitos en rombo y el avance dentro de
//! cada barra), con la escala de meses encima. Autónoma, sin JavaScript, con modo noche.

use crate::fecha::MESES;
use crate::{Fecha, Proyecto, esc, numero};

pub(crate) fn cronograma(p: &Proyecto) -> String {
    let ini = p.inicio.or_else(|| p.tareas.iter().filter_map(|t| t.inicio).min());
    let fin = p.fin.or_else(|| p.tareas.iter().filter_map(|t| t.fin).max());
    let dias = match (ini, fin) {
        (Some(a), Some(b)) => (b.dia_absoluto() - a.dia_absoluto()).max(0) + 1,
        _ => 1,
    };
    let origen = ini.map(|i| i.medianoche());
    let pos = |x: Option<Fecha>| -> f64 {
        match (origen, x) {
            (Some(o), Some(x)) => (x.minutos - o.minutos) as f64 / (dias as f64 * 1440.0) * 100.0,
            _ => 0.0,
        }
    };
    let d = |x: Option<Fecha>| x.map(|f| f.corta()).unwrap_or_default();

    // Las marcas de los meses sobre la Gantt.
    let mut meses = String::new();
    if let (Some(a), Some(b)) = (ini, fin) {
        let mut m = a.inicio_de_mes();
        let mut guarda = 0;
        while m <= b && guarda < 1200 {
            let x = pos(Some(m)).clamp(0.0, 100.0);
            meses.push_str(&format!(r#"<span class="mes" style="left:{x:.3}%">{} {:02}</span>"#, MESES[m.mes() as usize - 1], m.anio().rem_euclid(100)));
            m = m.mes_siguiente();
            guarda += 1;
        }
    }

    let mut filas = String::new();
    for t in &p.tareas {
        let mut clases = Vec::new();
        if t.resumen {
            clases.push("res");
        }
        if t.critica && !t.resumen {
            clases.push("cri");
        }
        if t.hito {
            clases.push("hit");
        }
        // Una barra que empieza al final del todo no puede tener menos de su ancho mínimo a la derecha.
        let minimo = if t.hito { 0.0 } else { 0.4 };
        let izq = pos(t.inicio).clamp(0.0, 100.0 - minimo);
        let ancho = (pos(t.fin) - pos(t.inicio)).clamp(minimo, (100.0 - izq).max(minimo));
        let barra = if t.inicio.is_none() {
            String::new()
        } else if t.hito {
            format!(r#"<i class="rombo" style="left:{izq:.3}%"></i>"#)
        } else {
            format!(r#"<i class="barra" style="left:{izq:.3}%;width:{ancho:.3}%"><b style="width:{:.0}%"></b></i>"#, t.avance.clamp(0.0, 100.0))
        };
        let codigo = if t.wbs.is_empty() { &t.id } else { &t.wbs };
        let dec = if t.duracion_dias.unwrap_or(0.0).fract() == 0.0 { 0 } else { 1 };
        filas.push_str(&format!(
            r#"<tr class="{}"><td class="cod">{}</td><td class="nom" style="padding-left:{}px">{}</td><td class="n">{}</td><td>{}</td><td>{}</td><td class="n">{}</td><td class="pre">{}</td><td class="g"><div class="pista">{barra}</div></td></tr>"#,
            clases.join(" "),
            esc(codigo),
            8 + t.nivel * 16,
            esc(&t.nombre),
            t.duracion_dias.map(|x| numero(x, dec)).unwrap_or_default(),
            d(t.inicio),
            d(t.fin),
            if t.resumen && t.avance == 0.0 { String::new() } else { format!("{}%", numero(t.avance, 0)) },
            esc(&p.texto_predecesoras(t)),
        ));
        filas.push('\n');
    }
    let avance = p.avance_fisico().map(|a| format!(r#"<div class="k"><b>{}%</b><span>Avance físico</span></div>"#, numero(a, 1))).unwrap_or_default();
    let autor = if p.autor.is_empty() { String::new() } else { format!(" · {}", esc(&p.autor)) };
    format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{titulo}</title><style>
:root{{--tx:#1d1d22;--fondo:#fff;--suave:#6b6b76;--tarjeta:#f3f4f8;--cab:#eef0f6;--linea:#eceef3;--linea2:#d6d8e2;--res:#f7f8fb;
--barra:#7c93f5;--avance:#2f49c9;--cri:#f28b8b;--cri-av:#c62828;--negro:#30323d;--rombo:#111}}
@media (prefers-color-scheme:dark){{:root{{--tx:#e8e8ee;--fondo:#16171c;--suave:#9a9aa8;--tarjeta:#22242c;--cab:#23252e;--linea:#2a2c35;--linea2:#373a46;--res:#1d1f26;
--barra:#5468c9;--avance:#9db0ff;--cri:#9c3a3a;--cri-av:#ff8a80;--negro:#c9ccd8;--rombo:#eee}}}}
body{{font:14px/1.35 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;margin:0;padding:18px;color:var(--tx);background:var(--fondo)}}
h1{{font-size:22px;margin:0 0 4px}} .sub{{color:var(--suave);font-size:13px;margin-bottom:14px}}
.res-g{{display:flex;flex-wrap:wrap;gap:10px;margin:0 0 16px}} .k{{background:var(--tarjeta);border-radius:12px;padding:10px 14px;min-width:120px}}
.k b{{display:block;font-size:18px}} .k span{{color:var(--suave);font-size:12px}}
.marco{{overflow-x:auto}}
table{{border-collapse:collapse;width:100%;min-width:980px}} th{{position:sticky;top:0;background:var(--cab);text-align:left;font-size:12px;padding:6px;border-bottom:1px solid var(--linea2);z-index:1}}
td{{padding:5px 6px;border-bottom:1px solid var(--linea);vertical-align:middle;white-space:nowrap}} td.nom{{white-space:normal;min-width:220px}}
td.n{{text-align:right}} td.cod{{color:var(--suave);font-size:12px}} td.pre{{color:var(--suave);font-size:12px;max-width:120px;overflow:hidden;text-overflow:ellipsis}}
tr.res td{{font-weight:700;background:var(--res)}} tr.cri td.nom{{color:var(--cri-av)}}
td.g{{width:45%;min-width:420px;padding:0 6px}} .pista{{position:relative;height:16px}}
.barra{{position:absolute;top:3px;height:10px;background:var(--barra);border-radius:4px;overflow:hidden}} .barra b{{display:block;height:100%;background:var(--avance)}}
tr.cri .barra{{background:var(--cri)}} tr.cri .barra b{{background:var(--cri-av)}} tr.res .barra{{background:var(--negro);height:6px;top:5px;border-radius:2px}} tr.res .barra b{{background:var(--negro)}}
.rombo{{position:absolute;top:2px;width:11px;height:11px;margin-left:-6px;background:var(--rombo);transform:rotate(45deg)}}
.escala{{position:relative;height:18px;font-size:11px;color:var(--suave);font-weight:400}} .mes{{position:absolute;top:2px;border-left:1px solid var(--linea2);padding-left:3px;white-space:nowrap}}
.ley{{font-size:12px;color:var(--suave);margin-top:10px}} .ley i{{display:inline-block;width:18px;height:8px;border-radius:3px;margin:0 4px 0 12px;vertical-align:middle}}
@media print{{th{{position:static}} .marco{{overflow:visible}}}}
</style></head><body>
<h1>{titulo}</h1><div class="sub">{origen}{autor} · {actividades} actividades</div>
<div class="res-g"><div class="k"><b>{ini}</b><span>Inicio</span></div><div class="k"><b>{fin}</b><span>Fin</span></div>
<div class="k"><b>{dias} días</b><span>Plazo calendario</span></div>{avance}
<div class="k"><b>{criticas}</b><span>Actividades críticas</span></div></div>
<div class="marco"><table><thead><tr><th>Código</th><th>Actividad</th><th>Días</th><th>Inicio</th><th>Fin</th><th>%</th><th>Predecesoras</th><th><div class="escala">{meses}</div></th></tr></thead>
<tbody>
{filas}</tbody></table></div>
<div class="ley"><i style="background:var(--avance)"></i>Avance<i style="background:var(--cri-av)"></i>Ruta crítica<i style="background:var(--negro);height:4px"></i>Resumen ◆ Hito</div>
</body></html>"#,
        titulo = esc(&p.titulo),
        origen = esc(&p.origen),
        actividades = p.actividades(),
        ini = d(ini),
        fin = d(fin),
        criticas = p.criticas(),
    )
}
