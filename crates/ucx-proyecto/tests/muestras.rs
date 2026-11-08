//! **Las muestras de obra**: el mismo cronograma (un edificio de 40 tareas, programado con el CPM de MPXJ)
//! en MSPDI, XER y MPX (inglés y castellano) se lee igual por los tres caminos; y de punta a punta, la Gantt
//! y el presupuesto se pasan a PDF.
//!
//! Con `UCX_PRUEBAS_SALIDA=<carpeta>` se dejan ahí los PDF y HTML para mirarlos; con `UCX_PRUEBAS_MPP=<carpeta>`
//! se leen además los `.mpp` de esa carpeta (con Java y MPXJ).

use std::path::PathBuf;

use ucx_proyecto::{Fecha, Formato, TipoVinculo, a_hojas, a_html, a_tabla, bc3, leer};

fn datos(n: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(n)).unwrap()
}

fn salida() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("UCX_PRUEBAS_SALIDA")?);
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

#[test]
fn el_mismo_cronograma_por_los_tres_formatos() {
    let xml = leer(&datos("los_alamos.xml"), Some("los_alamos.xml")).unwrap();
    let xer = leer(&datos("los_alamos.xer"), Some("los_alamos.xer")).unwrap();
    let mpx = leer(&datos("los_alamos.mpx"), Some("los_alamos.mpx")).unwrap();
    let mpx_es = leer(&datos("los_alamos_es.mpx"), Some("los_alamos_es.mpx")).unwrap();

    assert_eq!(xml.formato, Formato::Mspdi);
    assert_eq!(xml.titulo, "Edificio Multifamiliar Los Álamos — Etapa 1");
    assert_eq!(mpx.titulo, xml.titulo);
    assert_eq!(xml.tareas.len(), 40);
    assert_eq!(mpx.tareas.len(), 40);
    assert_eq!(mpx_es.tareas, mpx.tareas);
    // En Primavera la raíz es el nodo del proyecto y los resúmenes son la EDT.
    assert_eq!(xer.titulo, "Edificio Multifamiliar Los Álamos");
    assert_eq!(xer.tareas.len(), 39);

    for (a, b) in xml.tareas.iter().zip(mpx.tareas.iter()) {
        assert_eq!(a.nombre, b.nombre);
        assert_eq!(a.nivel, b.nivel, "{}", a.nombre);
        assert_eq!(a.resumen, b.resumen, "{}", a.nombre);
        assert_eq!(a.hito, b.hito, "{}", a.nombre);
        assert_eq!(a.critica, b.critica, "{}", a.nombre);
        // El MPX no guarda la hora: se compara el día.
        assert_eq!(a.inicio.map(|f| f.ymd()), b.inicio.map(|f| f.ymd()), "{}", a.nombre);
        assert_eq!(a.fin.map(|f| f.ymd()), b.fin.map(|f| f.ymd()), "{}", a.nombre);
        assert_eq!(a.avance, b.avance, "{}", a.nombre);
        assert_eq!(a.recursos, b.recursos, "{}", a.nombre);
        assert_eq!(xml.texto_predecesoras(a), mpx.texto_predecesoras(b), "{}", a.nombre);
        assert!((a.duracion_dias.unwrap_or(0.0) - b.duracion_dias.unwrap_or(0.0)).abs() < 1e-6, "{}", a.nombre);
    }
    // Las actividades de Primavera: las mismas fechas y duraciones que en Project.
    for t in xer.tareas.iter().filter(|t| !t.resumen) {
        let x = xml.tareas.iter().find(|x| x.wbs == t.wbs && !x.resumen).unwrap();
        assert_eq!(t.inicio, x.inicio, "{}", t.nombre);
        assert_eq!(t.fin, x.fin, "{}", t.nombre);
        assert!((t.duracion_dias.unwrap() - x.duracion_dias.unwrap()).abs() < 1e-6);
        assert_eq!(t.predecesoras.len(), x.predecesoras.len(), "{}", t.nombre);
    }

    let lim = xml.tareas.iter().find(|t| t.nombre == "Limpieza del terreno").unwrap();
    assert_eq!(lim.predecesoras[0].tipo, TipoVinculo::CC);
    assert!((lim.predecesoras[0].lag_dias - 2.0).abs() < 1e-9);
    assert_eq!(xml.texto_predecesoras(lim), "4CC+2 días");
    assert_eq!(lim.recursos, "Cuadrilla general");
    let exc = xml.tareas.iter().find(|t| t.nombre.starts_with("Excavación")).unwrap();
    assert_eq!(exc.inicio, Fecha::nueva(2026, 3, 12, 8, 0));
    assert!(exc.critica && exc.avance == 100.0);
    assert_eq!(xml.inicio, Fecha::nueva(2026, 3, 2, 8, 0));
    assert_eq!(xml.fin, Fecha::nueva(2026, 8, 4, 17, 0));
    assert!(xml.tareas.iter().filter(|t| t.hito).count() == 4);
    assert!(xml.avance_fisico().unwrap() > 5.0);

    let tabla = a_tabla(&xml);
    assert_eq!(tabla.len(), 41);
    assert_eq!(tabla[0][2], "Nombre");
    assert!(tabla.iter().all(|f| f.len() == tabla[0].len()));
}

#[test]
fn la_gantt_a_pdf() {
    let p = leer(&datos("los_alamos.xml"), Some("los_alamos.xml")).unwrap();
    let hojas = a_hojas(&p);
    assert_eq!(hojas.origen, ucx_modelo::Origen::Cronograma);
    assert_eq!(hojas.paginas.len(), 1);
    let textos: Vec<String> = hojas.paginas[0].textos().iter().map(|(t, _)| t.texto.clone()).collect();
    assert!(textos.iter().any(|t| t == "Página 1 de 1"));
    assert!(textos.iter().any(|t| t == "Zapatas y vigas de cimentación"));
    assert!(textos.iter().any(|t| t == "lun 02/03/26"));
    // Cada texto lleva su ancho medido.
    assert!(hojas.paginas[0].textos().iter().all(|(t, _)| t.ancho > 0.0));
    let pdf = ucx_pdf::hojas_a_pdf(&hojas, ucx_fuentes::Libreria::global()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let xer = leer(&datos("los_alamos.xer"), Some("los_alamos.xer")).unwrap();
    let pdf_xer = ucx_pdf::hojas_a_pdf(&a_hojas(&xer), ucx_fuentes::Libreria::global()).unwrap();
    if let Some(d) = salida() {
        std::fs::write(d.join("los_alamos.pdf"), &pdf).unwrap();
        std::fs::write(d.join("los_alamos_xer.pdf"), &pdf_xer).unwrap();
        std::fs::write(d.join("los_alamos.html"), a_html(&p)).unwrap();
    }

    // Un cronograma largo se reparte en hojas con la cabecera repetida.
    let mut largo = p.clone();
    let base = p.tareas.clone();
    for k in 1..4 {
        for t in &base {
            let mut t = t.clone();
            t.uid = format!("{}-{k}", t.uid);
            t.id = (largo.tareas.len() + 1).to_string();
            t.predecesoras.iter_mut().for_each(|pr| pr.uid = format!("{}-{k}", pr.uid));
            largo.tareas.push(t);
        }
    }
    let h = a_hojas(&largo);
    assert!(h.paginas.len() >= 3, "{}", h.paginas.len());
    let n = h.paginas.len();
    for (i, pg) in h.paginas.iter().enumerate() {
        let t: Vec<String> = pg.textos().iter().map(|(t, _)| t.texto.clone()).collect();
        assert!(t.contains(&format!("Página {} de {n}", i + 1)));
        assert!(t.contains(&"Nombre de tarea".to_string()));
    }
    if let Some(d) = salida() {
        std::fs::write(d.join("largo.pdf"), ucx_pdf::hojas_a_pdf(&h, ucx_fuentes::Libreria::global()).unwrap()).unwrap();
    }
}

#[test]
fn el_presupuesto_a_pdf() {
    let o = bc3::leer_bc3(&datos("vivienda.bc3")).unwrap();
    assert_eq!(o.titulo, "Vivienda unifamiliar de dos plantas — Lote 14");
    assert_eq!(o.raiz.hijos.len(), 6);
    assert_eq!(o.partidas, 15);
    assert_eq!(o.programa, "S10 Costos y Presupuestos 2005");
    let exc = &o.raiz.hijos[1].hijos[0];
    assert!((exc.cantidad - 52.992).abs() < 1e-9);
    let ciclopeo = &o.raiz.hijos[2].hijos[1];
    let med = ciclopeo.medicion.as_ref().unwrap();
    assert!((med.lineas.iter().filter_map(|l| l.parcial).sum::<f64>() - 35.328).abs() < 1e-9);
    // El porcentaje de herramientas: 3 % de la mano de obra (lo que empieza por «MO»).
    let zap = &o.raiz.hijos[3].hijos[0];
    let her = zap.hijos.iter().find(|h| h.codigo == "MO%HM").unwrap();
    let mo: f64 = zap.hijos.iter().filter(|h| h.codigo.starts_with("MO") && h.codigo != "MO%HM").map(|h| h.importe()).sum();
    assert!((her.importe() - 0.03 * mo).abs() < 1e-9);
    let suma: f64 = o.raiz.hijos.iter().map(|c| c.importe()).sum();
    assert!((o.raiz.importe() - suma).abs() < 1e-6);
    let hojas = bc3::obra_a_hojas(&o);
    let pdf = ucx_pdf::hojas_a_pdf(&hojas, ucx_fuentes::Libreria::global()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let tabla = bc3::obra_a_tabla(&o);
    assert_eq!(tabla.len(), 1 + 6 + 15 + 1);
    if let Some(d) = salida() {
        std::fs::write(d.join("vivienda.pdf"), &pdf).unwrap();
        std::fs::write(d.join("vivienda.html"), bc3::obra_a_html(&o)).unwrap();
    }
}

/// Los `.mpp` de verdad (con Java y MPXJ): los de `UCX_PRUEBAS_MPP`. Sin ella, se salta.
#[test]
fn los_mpp_de_verdad() {
    let Some(dir) = std::env::var_os("UCX_PRUEBAS_MPP").map(PathBuf::from) else { return };
    let mut leidos = 0;
    for e in std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()) {
        let ruta = e.path();
        let ext = ruta.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !matches!(ext.as_str(), "mpp" | "mpt") {
            continue;
        }
        let bytes = std::fs::read(&ruta).unwrap();
        let ficha = ucx_proyecto::mpp::ficha(&bytes).unwrap();
        let nombre = ruta.file_name().unwrap().to_string_lossy().to_string();
        let p = leer(&bytes, Some(&nombre)).unwrap_or_else(|e| panic!("{nombre}: {e}"));
        println!("{nombre}: «{}» [{}], {} tareas, {:?} → {:?}, críticas {}", p.titulo, ficha.describir(), p.tareas.len(), p.inicio, p.fin, p.criticas());
        assert!(!p.tareas.is_empty());
        if let Some(d) = salida() {
            let base = ruta.file_stem().unwrap().to_string_lossy().to_string();
            std::fs::write(d.join(format!("{base}.pdf")), ucx_pdf::hojas_a_pdf(&a_hojas(&p), ucx_fuentes::Libreria::global()).unwrap()).unwrap();
        }
        leidos += 1;
    }
    assert!(leidos > 0);
}
