//! **El puente a `lector-cad`** (vendor/lector-cad, el lector propio de PinDesk, del mismo autor):
//! DWG R13 a 2018+ y DXF ASCII y binario, con los **sólidos ACIS** (3DSOLID, REGION, BODY y las
//! superficies) leídos y dibujados en alambre, MPOLYGON, MULTILEADER, presentaciones con lo que enseña
//! cada ventana ya recortado, y todo sin `unsafe` ni dependencias.
//!
//! Su teselado ([`lector_cad::teselar`]: polilíneas ya troceadas con capa, color, grosor y relleno, y
//! los textos colocados) se pasa aquí a la misma [`Escena`] que hace `acadrust`, así que las hojas, el
//! PDF, el PNG y el visor web no cambian. Se usa de dos maneras (ver [`crate::leer_con`]):
//!
//! * **Lo que a `acadrust` le falta**: los sólidos y superficies ACIS que `acadrust` no dibuja se
//!   añaden a su escena desde aquí ([`acis`]).
//! * **Todo el plano**, si `acadrust` no puede abrirlo (o se cae): [`dibujo`].

use lector_cad as lc;
use lector_cad::teselar::{self, Clase, OpcionesTeselado, Teselado};

use crate::escena::{CapaCad, ColorCad, Escena, Forma, Presentacion, Primitiva};
use crate::geom::{self, Afin, Camino};
use crate::texto::Fuentes;

/// Abre un plano con `lector-cad` (con los hilos de la máquina para los objetos de un DWG).
pub fn abrir(bytes: &[u8]) -> Result<lc::Dibujo, String> {
    std::panic::catch_unwind(|| lc::leer(bytes, &lc::Opciones::default()))
        .map_err(|_| "lector-cad se cayó con este plano".to_string())?
        .map_err(|e| e.to_string())
}

fn color(c: u32) -> ColorCad {
    if c & teselar::COLOR_7 != 0 {
        ColorCad::Tinta
    } else {
        ColorCad::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    }
}

fn color_capa(c: lc::Color) -> ColorCad {
    match c {
        lc::Color::Indice(7) => ColorCad::Tinta,
        c => c.rgb().map(color).unwrap_or(ColorCad::Tinta),
    }
}

/// Centésimas de mm → mm; los «por defecto», «por capa»… → -1 (el de por defecto).
fn grosor(g: lc::Grosor) -> f32 {
    if g >= 0 { g as f32 / 100.0 } else { -1.0 }
}

/// Las capas del plano, en el orden de `lector-cad` (sus índices son los de los trazos).
pub fn capas(d: &lc::Dibujo) -> Vec<CapaCad> {
    d.capas
        .iter()
        .map(|c| CapaCad { nombre: c.nombre.clone(), color: color_capa(c.color), visible: c.visible(), imprimible: c.imprimible })
        .collect()
}

/// La clave de la fuente de un estilo de texto, como la entiende [`Fuentes`] (`romans.shx`,
/// `ttf:Arial|0|0`, `arial.ttf`).
fn fuente_de(d: &lc::Dibujo, estilo: &str) -> String {
    let e = d
        .estilos_texto
        .iter()
        .find(|s| s.nombre.eq_ignore_ascii_case(if estilo.is_empty() { "Standard" } else { estilo }));
    let Some(s) = e else { return "txt".into() };
    let f = s.fuente.trim().to_lowercase();
    if f.ends_with(".shx") {
        return f;
    }
    if let Some(fam) = s.familia_ttf.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
        return format!("ttf:{fam}|0|0");
    }
    if f.is_empty() { "txt".into() } else { f }
}

/// Pasa un teselado a primitivas. `capa` traduce el índice de capa de `lector-cad` al de la escena.
fn primitivas(
    d: &lc::Dibujo,
    t: &Teselado,
    capa: &dyn Fn(u32) -> u32,
    fuentes: &mut Fuentes,
    filtro: &dyn Fn(&lc::teselar::Trazo) -> bool,
    con_textos: bool,
) -> Vec<Primitiva> {
    let mut v: Vec<Primitiva> = Vec::with_capacity(t.trazos.len() + t.textos.len());
    let mut i = 0;
    let trazos = &t.trazos;
    while i < trazos.len() {
        let tr = &trazos[i];
        if !filtro(tr) {
            i += 1;
            continue;
        }
        let e = t.estilo_de(tr);
        let pts = t.puntos_de(tr);
        let caja = [tr.caja.min[0], tr.caja.min[1], tr.caja.max[0], tr.caja.max[1]];
        if e.relleno {
            // Los contornos de un mismo grupo son un solo relleno (par-impar: los de dentro, huecos).
            let mut c = Camino::nuevo();
            let mut cj = caja;
            let mut j = i;
            while j < trazos.len() && trazos[j].grupo == tr.grupo && t.estilo_de(&trazos[j]) == e {
                let p = t.puntos_de(&trazos[j]);
                if p.len() >= 3 {
                    c.anadir(&Camino::polilinea(p));
                    c.cerrar();
                    let b = &trazos[j].caja;
                    cj = geom::unir(Some(cj), [b.min[0], b.min[1], b.max[0], b.max[1]]);
                }
                j += 1;
            }
            if !c.vacio() {
                v.push(Primitiva { capa: capa(e.capa), color: color(e.color), grosor: grosor(e.grosor), ancho: 0.0, forma: Forma::Relleno(c), caja: cj });
            }
            i = j.max(i + 1);
            continue;
        }
        let forma = if tr.clase == Clase::Punto || pts.len() == 1 {
            match pts.first() {
                Some(p) => Forma::Punto(*p),
                None => {
                    i += 1;
                    continue;
                }
            }
        } else {
            let mut c = Camino::polilinea(pts);
            if tr.cerrado {
                c.cerrar();
            }
            Forma::Trazo(c)
        };
        v.push(Primitiva { capa: capa(e.capa), color: color(e.color), grosor: grosor(e.grosor), ancho: 0.0, forma, caja });
        i += 1;
    }
    if con_textos {
        for x in &t.textos {
            let clave = fuente_de(d, &x.estilo);
            let ancho = if x.factor_ancho > 0.0 && x.factor_ancho.is_finite() { x.factor_ancho } else { 1.0 };
            let mut salida = Vec::new();
            // Las líneas del MTEXT (sus «\P») una debajo de otra, a 5/3 del alto como AutoCAD.
            for (k, linea) in x.texto.split('\n').enumerate() {
                let m = Afin::traslacion(x.pos[0], x.pos[1], 0.0)
                    .por(&Afin::giro_z(x.giro))
                    .por(&Afin::traslacion(0.0, -(k as f64) * x.alto * 5.0 / 3.0, 0.0))
                    .por(&Afin::escala(x.alto * ancho, x.alto, 1.0));
                fuentes.escribir(&clave, linea, &m, color(x.color), &mut salida);
            }
            let caja = [x.caja.min[0], x.caja.min[1], x.caja.max[0], x.caja.max[1]];
            for (forma, col) in salida {
                v.push(Primitiva { capa: capa(x.capa), color: col, grosor: -1.0, ancho: 0.0, forma, caja });
            }
        }
    }
    v
}

fn escena_de(prims: Vec<Primitiva>) -> Escena {
    let caja = prims.iter().fold(None, |a, p| Some(geom::unir(a, p.caja)));
    Escena { prims, caja }
}

fn opciones() -> OpcionesTeselado {
    OpcionesTeselado { tipos_de_linea: true, ..Default::default() }
}

/// **Todo el plano con `lector-cad`**: capas, el modelo y las presentaciones (con lo que enseña cada
/// ventana ya dentro de su escena, por eso sin [`crate::Ventana`]s), y lo que no se pudo dibujar.
pub fn dibujo(
    d: &lc::Dibujo,
    fuentes: &mut Fuentes,
) -> (Vec<CapaCad>, Escena, Vec<Presentacion>, std::collections::BTreeMap<String, usize>) {
    let capas = capas(d);
    let mismo = |i: u32| i;
    let todo = |_: &lc::teselar::Trazo| true;
    let t = teselar::teselar(d, &opciones());
    let mut sin_dibujar = std::collections::BTreeMap::new();
    for s in &t.sin_dibujar {
        *sin_dibujar.entry(s.clone()).or_default() += 1;
    }
    let modelo = escena_de(primitivas(d, &t, &mismo, fuentes, &todo, true));
    let mut lista: Vec<&lc::Presentacion> =
        d.presentaciones.iter().filter(|p| !p.bloque.eq_ignore_ascii_case("*Model_Space") && !p.nombre.eq_ignore_ascii_case("model")).collect();
    lista.sort_by(|a, b| a.orden.cmp(&b.orden).then_with(|| a.nombre.cmp(&b.nombre)));
    let mut presentaciones = Vec::new();
    for p in lista {
        let t = teselar::teselar(d, &OpcionesTeselado { presentacion: Some(p.nombre.clone()), ..opciones() });
        let escena = escena_de(primitivas(d, &t, &mismo, fuentes, &todo, true));
        if escena.prims.is_empty() {
            continue;
        }
        let papel = p.papel.filter(|x| x.ancho > 0.0 && x.alto > 0.0).map(|x| {
            // En pulgadas (72 = 0) se pasa a mm; girado 90 o 270, se cambian.
            let k = if x.unidades == 0 { 25.4 } else { 1.0 };
            if x.giro % 2 == 1 { [x.alto * k, x.ancho * k] } else { [x.ancho * k, x.alto * k] }
        });
        presentaciones.push(Presentacion { nombre: p.nombre.clone(), orden: p.orden.clamp(i16::MIN as i32, i16::MAX as i32) as i16, papel, escena, ventanas: Vec::new() });
    }
    (capas, modelo, presentaciones, sin_dibujar)
}

/// Las entidades ACIS (3DSOLID, REGION, BODY, superficies) que hay en un bloque o en los que inserta.
fn tiene_acis(d: &lc::Dibujo) -> bool {
    d.bloques.iter().any(|b| b.entidades.iter().any(|e| matches!(e.tres_d.as_deref(), Some(lc::Geom3d::Acis(_)))))
}

/// **Los sólidos y superficies ACIS del modelo**, en alambre (sus aristas, como en planta en
/// AutoCAD), para añadirlos a la escena de `acadrust`, que no los dibuja. Se tesela una copia del
/// plano con solo los ACIS y los INSERT (sin atributos), para que no salga nada dos veces. `capa`
/// da el índice de la escena para el nombre de una capa de `lector-cad`.
pub fn acis(d: &lc::Dibujo, capa: &mut dyn FnMut(&str) -> u32) -> Vec<Primitiva> {
    if !tiene_acis(d) {
        return Vec::new();
    }
    let mut solo = d.clone();
    for b in &mut solo.bloques {
        b.entidades.retain(|e| matches!(e.tres_d.as_deref(), Some(lc::Geom3d::Acis(_))) || matches!(e.forma, lc::Forma::Insercion(_)));
        for e in &mut b.entidades {
            if let lc::Forma::Insercion(i) = &mut e.forma {
                i.atributos.clear();
            }
        }
        b.cajas.clear();
    }
    let t = teselar::teselar(&solo, &OpcionesTeselado { alambre_3d: true, ..Default::default() });
    let traduccion: Vec<u32> = d.capas.iter().map(|c| capa(&c.nombre)).collect();
    let traducir = |i: u32| traduccion.get(i as usize).copied().unwrap_or(0);
    let mut f = Fuentes::nuevo();
    primitivas(&solo, &t, &traducir, &mut f, &|_| true, false)
}
