//! **PowerPoint 97-2003 (`.ppt`) a PowerPoint** (lo mejor posible): el contenedor OLE, la
//! cadena de ediciones (`CurrentUser` → `UserEditAtom` → `PersistDirectory`), el documento
//! (tamaño, fuentes, imágenes del `BStore`) y, por diapositiva, sus formas OfficeArt: posición
//! (anclas, grupos), tipo, relleno y línea, imagen y texto (propio o el de `SlideListWithText`)
//! con el formato de `StyleTextPropAtom` (letra, tamaño, negrita, cursiva, color, alineación,
//! viñetas). Lo que no se lee (gráficos, metarchivos comprimidos, la maestra) se omite.

use std::collections::HashMap;

use pixpin_hojas::cfb::Cfb;

use crate::modelo::*;
use crate::pptx::{Diapositiva, Forma, ParrafoD, Presentacion};

fn u16_en(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}
fn u32_en(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        *b.get(i + 3)?,
    ]))
}
fn i32_en(b: &[u8], i: usize) -> Option<i32> {
    u32_en(b, i).map(|v| v as i32)
}

/// Un registro: (versión, instancia, tipo, cuerpo, posición del siguiente).
#[derive(Clone, Copy)]
struct Reg<'a> {
    ver: u16,
    inst: u16,
    tipo: u16,
    cuerpo: &'a [u8],
}

fn reg(b: &[u8], i: usize) -> Option<(Reg<'_>, usize)> {
    let vi = u16_en(b, i)?;
    let tipo = u16_en(b, i + 2)?;
    let len = u32_en(b, i + 4)? as usize;
    let ini = i + 8;
    let fin = ini.checked_add(len)?.min(b.len());
    Some((
        Reg {
            ver: vi & 0xF,
            inst: vi >> 4,
            tipo,
            cuerpo: b.get(ini..fin)?,
        },
        fin,
    ))
}

fn hijos(b: &[u8]) -> Vec<Reg<'_>> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some((r, sig)) = reg(b, i) {
        v.push(r);
        if sig <= i || v.len() > 1_000_000 {
            break;
        }
        i = sig;
    }
    v
}

fn buscar<'a>(b: &'a [u8], tipo: u16) -> Option<Reg<'a>> {
    hijos(b).into_iter().find(|r| r.tipo == tipo)
}

/// Busca en profundidad (contenedores) el primer registro de un tipo.
fn buscar_hondo<'a>(b: &'a [u8], tipo: u16, prof: u32) -> Option<Reg<'a>> {
    if prof > 12 {
        return None;
    }
    for r in hijos(b) {
        if r.tipo == tipo {
            return Some(r);
        }
        if r.ver == 0xF
            && let Some(x) = buscar_hondo(r.cuerpo, tipo, prof + 1)
        {
            return Some(x);
        }
    }
    None
}

/// Un texto con su tipo (TextHeaderAtom) y su formato (StyleTextPropAtom).
#[derive(Clone, Default)]
struct Texto {
    tipo: u32,
    texto: Vec<u16>,
    estilo: Option<Vec<u8>>,
}

fn textos_de(regs: &[Reg]) -> Vec<Texto> {
    let mut v: Vec<Texto> = Vec::new();
    for r in regs {
        match r.tipo {
            0x0F9F => v.push(Texto {
                tipo: u32_en(r.cuerpo, 0).unwrap_or(4),
                ..Default::default()
            }),
            0x0FA0 => {
                if let Some(t) = v.last_mut() {
                    t.texto = (0..r.cuerpo.len() / 2)
                        .filter_map(|k| u16_en(r.cuerpo, k * 2))
                        .collect();
                }
            }
            0x0FA8 => {
                if let Some(t) = v.last_mut() {
                    t.texto = r.cuerpo.iter().map(|b| *b as u16).collect();
                }
            }
            0x0FA1 => {
                if let Some(t) = v.last_mut() {
                    t.estilo = Some(r.cuerpo.to_vec());
                }
            }
            _ => {}
        }
    }
    v
}

#[derive(Clone, Default, Debug)]
struct Pf {
    nivel: u16,
    vineta: Option<bool>,
    car_vineta: Option<u16>,
    alineacion: Option<u16>,
    interlineado: Option<i16>,
    antes: Option<i16>,
    despues: Option<i16>,
    margen: Option<u16>,
    sangria: Option<u16>,
}

#[derive(Clone, Default, Debug)]
struct Cf {
    estilo: Option<u16>,
    fuente: Option<u16>,
    tam: Option<u16>,
    color: Option<[u8; 4]>,
    posicion: Option<i16>,
}

/// Lee un StyleTextPropAtom: tramos de párrafo y de carácter (con su longitud).
fn estilos_texto(b: &[u8], largo: usize) -> (Vec<(usize, Pf)>, Vec<(usize, Cf)>) {
    let mut pfs = Vec::new();
    let mut cfs = Vec::new();
    let mut i = 0usize;
    let mut cubierto = 0usize;
    while cubierto < largo && i + 10 <= b.len() && pfs.len() < 10_000 {
        let Some(n) = u32_en(b, i) else { break };
        let nivel = u16_en(b, i + 4).unwrap_or(0);
        let m = u32_en(b, i + 6).unwrap_or(0);
        i += 10;
        let mut p = Pf {
            nivel,
            ..Default::default()
        };
        let leer16 = |i: &mut usize| {
            let v = u16_en(b, *i);
            *i += 2;
            v
        };
        if m & 0x0F != 0 {
            let f = leer16(&mut i).unwrap_or(0);
            if m & 1 != 0 {
                p.vineta = Some(f & 1 != 0);
            }
        }
        if m & 0x80 != 0 {
            p.car_vineta = leer16(&mut i);
        }
        if m & 0x10 != 0 {
            leer16(&mut i);
        }
        if m & 0x40 != 0 {
            leer16(&mut i);
        }
        if m & 0x20 != 0 {
            i += 4;
        }
        if m & 0x800 != 0 {
            p.alineacion = leer16(&mut i);
        }
        if m & 0x1000 != 0 {
            p.interlineado = leer16(&mut i).map(|v| v as i16);
        }
        if m & 0x2000 != 0 {
            p.antes = leer16(&mut i).map(|v| v as i16);
        }
        if m & 0x4000 != 0 {
            p.despues = leer16(&mut i).map(|v| v as i16);
        }
        if m & 0x100 != 0 {
            p.margen = leer16(&mut i);
        }
        if m & 0x400 != 0 {
            p.sangria = leer16(&mut i);
        }
        if m & 0x8000 != 0 {
            leer16(&mut i);
        }
        if m & 0x10_0000 != 0 {
            let k = leer16(&mut i).unwrap_or(0) as usize;
            i += k * 4;
        }
        if m & 0x1_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0xE_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x20_0000 != 0 {
            leer16(&mut i);
        }
        pfs.push((n as usize, p));
        cubierto += n as usize;
        if n == 0 {
            break;
        }
    }
    cubierto = 0;
    while cubierto < largo && i + 8 <= b.len() && cfs.len() < 10_000 {
        let Some(n) = u32_en(b, i) else { break };
        let m = u32_en(b, i + 4).unwrap_or(0);
        i += 8;
        let mut c = Cf::default();
        let leer16 = |i: &mut usize| {
            let v = u16_en(b, *i);
            *i += 2;
            v
        };
        if m & 0xFFFF != 0 {
            c.estilo = leer16(&mut i).map(|v| v & (m as u16));
        }
        if m & 0x1_0000 != 0 {
            c.fuente = leer16(&mut i);
        }
        if m & 0x20_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x40_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x80_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x2_0000 != 0 {
            c.tam = leer16(&mut i);
        }
        if m & 0x4_0000 != 0 {
            c.color = b.get(i..i + 4).map(|s| [s[0], s[1], s[2], s[3]]);
            i += 4;
        }
        if m & 0x8_0000 != 0 {
            c.posicion = leer16(&mut i).map(|v| v as i16);
        }
        if m & 0x10_0000 != 0 {
            i += 4;
        }
        if m & 0x100_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x200_0000 != 0 {
            leer16(&mut i);
        }
        if m & 0x400_0000 != 0 {
            i += 4;
        }
        cfs.push((n as usize, c));
        cubierto += n as usize;
        if n == 0 {
            break;
        }
    }
    (pfs, cfs)
}

struct Doc97 {
    fuentes: Vec<String>,
    blips: Vec<Option<Vec<u8>>>,
}

fn colorref(v: u32, esquema: &[Rgb]) -> Option<Rgb> {
    let b = v.to_le_bytes();
    if b[3] == 0x08 {
        return esquema.get(b[0] as usize).copied();
    }
    if b[3] & 0xF0 != 0 {
        return None;
    }
    Some([b[0], b[1], b[2]])
}

/// El texto de una forma a párrafos.
fn parrafos(t: &Texto, d: &Doc97, esquema: &[Rgb]) -> Vec<ParrafoD> {
    let titulo = matches!(t.tipo, 0 | 6);
    let cuerpo = matches!(t.tipo, 1 | 7 | 8);
    let tam_def = if titulo {
        44.0
    } else if cuerpo {
        28.0
    } else if t.tipo == 5 {
        32.0
    } else {
        18.0
    };
    let color_def = esquema
        .get(if titulo { 3 } else { 1 })
        .copied()
        .unwrap_or([0, 0, 0]);
    let (pfs, cfs) = t
        .estilo
        .as_deref()
        .map(|e| estilos_texto(e, t.texto.len() + 1))
        .unwrap_or_default();
    // Formato de carácter por posición.
    let cf_en = |pos: usize| {
        let mut a = 0usize;
        for (n, c) in &cfs {
            if pos < a + n {
                return c.clone();
            }
            a += n;
        }
        Cf::default()
    };
    let pf_en = |pos: usize| {
        let mut a = 0usize;
        for (n, p) in &pfs {
            if pos < a + n {
                return p.clone();
            }
            a += n;
        }
        Pf::default()
    };
    let mut out = Vec::new();
    let mut ini = 0usize;
    let n = t.texto.len();
    let mut k = 0usize;
    while k <= n {
        let fin_par = k == n || t.texto[k] == 0x0D;
        if !fin_par {
            k += 1;
            continue;
        }
        let pf = pf_en(ini);
        let nivel = pf.nivel.min(4) as f32;
        let tam_nivel = if cuerpo {
            [28.0, 24.0, 20.0, 18.0, 18.0][nivel as usize]
        } else {
            tam_def
        };
        let mut pd = ParrafoD {
            alineacion: Some(match pf.alineacion {
                Some(1) => Alineacion::Centro,
                Some(2) => Alineacion::Derecha,
                Some(3) => Alineacion::Justificada,
                Some(_) => Alineacion::Izquierda,
                None if titulo || t.tipo == 5 => Alineacion::Centro,
                None => Alineacion::Izquierda,
            }),
            interlineado: pf.interlineado.filter(|v| *v > 0).map(|v| v as f32 / 100.0),
            antes: pf
                .antes
                .filter(|v| *v > 0)
                .map(|v| v as f32 / 100.0 * tam_nivel),
            despues: pf
                .despues
                .filter(|v| *v > 0)
                .map(|v| v as f32 / 100.0 * tam_nivel),
            ..Default::default()
        };
        // Márgenes en unidades maestras (576 por pulgada).
        let margen = pf.margen.map(|v| v as f32 / 8.0);
        let sangria = pf.sangria.map(|v| v as f32 / 8.0);
        let con_vineta = pf.vineta.unwrap_or(cuerpo);
        if con_vineta {
            let c = pf
                .car_vineta
                .and_then(|c| char::from_u32(c as u32))
                .filter(|c| !c.is_control() && (*c as u32) < 0xF000)
                .unwrap_or('•');
            pd.vineta = Some((c.to_string(), None, None));
            pd.sangria = margen.unwrap_or(27.0 * (nivel + 1.0));
            pd.primera = sangria.map(|s| s - pd.sangria).unwrap_or(-27.0);
        } else {
            pd.sangria = sangria.unwrap_or(0.0);
            pd.primera = margen.map(|m| m - pd.sangria).unwrap_or(0.0);
        }
        // Tramos.
        let mut j = ini;
        while j < k {
            let cf = cf_en(j);
            let mut f = j + 1;
            while f < k
                && cf_en(f).estilo == cf.estilo
                && cf_en(f).tam == cf.tam
                && cf_en(f).color == cf.color
                && cf_en(f).fuente == cf.fuente
            {
                f += 1;
            }
            let s: String = char::decode_utf16(t.texto[j..f].iter().copied())
                .map(|r| r.unwrap_or('\u{fffd}'))
                .map(|c| if c == '\u{0B}' { '\n' } else { c })
                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                .collect();
            let estilo = cf.estilo.unwrap_or(0);
            let e = EstiloCar {
                fuente: cf.fuente.and_then(|i| d.fuentes.get(i as usize).cloned()),
                tam: Some(
                    cf.tam
                        .map(|v| v as f32)
                        .unwrap_or(tam_nivel)
                        .clamp(1.0, 4000.0),
                ),
                negrita: Some(estilo & 1 != 0),
                cursiva: Some(estilo & 2 != 0),
                subrayado: Some(estilo & 4 != 0),
                color: Some(match cf.color {
                    Some(c) if c[3] == 0xFE => [c[0], c[1], c[2]],
                    Some(c) => esquema.get(c[3] as usize).copied().unwrap_or(color_def),
                    None => color_def,
                }),
                vertical: match cf.posicion {
                    Some(p) if p > 0 => 1,
                    Some(p) if p < 0 => -1,
                    _ => 0,
                },
                ..Default::default()
            };
            if pd.car.tam.is_none() {
                pd.car = e.clone();
            }
            if !s.is_empty() {
                pd.tramos.push(Linea::Texto(s, e));
            }
            j = f;
        }
        if pd.car.tam.is_none() {
            pd.car = EstiloCar {
                tam: Some(tam_nivel),
                ..Default::default()
            };
        }
        if pd.tramos.is_empty() {
            pd.vineta = None;
        }
        out.push(pd);
        ini = k + 1;
        k += 1;
        if out.len() > 5000 {
            break;
        }
    }
    out
}

fn geometria(t: u16) -> &'static str {
    match t {
        1 => "rect",
        2 => "roundRect",
        3 => "ellipse",
        4 => "diamond",
        5 => "triangle",
        6 => "rtTriangle",
        7 => "parallelogram",
        8 => "trapezoid",
        9 => "hexagon",
        10 => "octagon",
        12 => "star5",
        13 => "rightArrow",
        20 => "line",
        22 => "can",
        56 => "pentagon",
        66 => "leftArrow",
        67 => "downArrow",
        68 => "upArrow",
        69 => "leftRightArrow",
        _ => "rect",
    }
}

/// Transformación de coordenadas de un grupo (de su espacio hijo a la diapositiva).
#[derive(Clone, Copy)]
struct Marco {
    /// Origen y escala: x' = ox + (x - cx0) * sx
    ox: f32,
    oy: f32,
    cx0: f32,
    cy0: f32,
    sx: f32,
    sy: f32,
}

struct Lector<'a> {
    d: &'a Doc97,
    esquema: Vec<Rgb>,
    textos_ref: Vec<Texto>,
    formas: Vec<Forma>,
}

impl Lector<'_> {
    fn grupo(&mut self, spgr: &[u8], marco: Marco, prof: u32) {
        if prof > 16 {
            return;
        }
        let regs = hijos(spgr);
        // El primero es el propio grupo: su espacio de coordenadas (FSPGR) y su ancla.
        let mut marco_hijos = marco;
        for (k, r) in regs.iter().enumerate() {
            match r.tipo {
                0xF004 if k == 0 => {
                    let h = hijos(r.cuerpo);
                    if let (Some(g), Some(anc)) =
                        (h.iter().find(|x| x.tipo == 0xF009), self.ancla(&h, marco))
                    {
                        let (l, t, rr, b) = (
                            i32_en(g.cuerpo, 0).unwrap_or(0) as f32,
                            i32_en(g.cuerpo, 4).unwrap_or(0) as f32,
                            i32_en(g.cuerpo, 8).unwrap_or(1) as f32,
                            i32_en(g.cuerpo, 12).unwrap_or(1) as f32,
                        );
                        let (w, hh) = ((rr - l).abs().max(1.0), (b - t).abs().max(1.0));
                        marco_hijos = Marco {
                            ox: anc.0,
                            oy: anc.1,
                            cx0: l,
                            cy0: t,
                            sx: anc.2 / w,
                            sy: anc.3 / hh,
                        };
                    }
                }
                0xF004 => self.forma(r.cuerpo, marco_hijos),
                0xF003 => self.grupo(r.cuerpo, marco_hijos, prof + 1),
                _ => {}
            }
            if self.formas.len() > 10_000 {
                return;
            }
        }
    }

    /// (x, y, ancho, alto) en puntos.
    fn ancla(&self, h: &[Reg], marco: Marco) -> Option<(f32, f32, f32, f32)> {
        if let Some(a) = h.iter().find(|x| x.tipo == 0xF010) {
            let (t, l, r, b) = if a.cuerpo.len() >= 16 {
                (
                    i32_en(a.cuerpo, 0)? as f32,
                    i32_en(a.cuerpo, 4)? as f32,
                    i32_en(a.cuerpo, 8)? as f32,
                    i32_en(a.cuerpo, 12)? as f32,
                )
            } else {
                (
                    u16_en(a.cuerpo, 0)? as i16 as f32,
                    u16_en(a.cuerpo, 2)? as i16 as f32,
                    u16_en(a.cuerpo, 4)? as i16 as f32,
                    u16_en(a.cuerpo, 6)? as i16 as f32,
                )
            };
            return Some((l / 8.0, t / 8.0, (r - l) / 8.0, (b - t) / 8.0));
        }
        if let Some(a) = h.iter().find(|x| x.tipo == 0xF00F) {
            let (l, t, r, b) = (
                i32_en(a.cuerpo, 0)? as f32,
                i32_en(a.cuerpo, 4)? as f32,
                i32_en(a.cuerpo, 8)? as f32,
                i32_en(a.cuerpo, 12)? as f32,
            );
            let x = marco.ox + (l - marco.cx0) * marco.sx;
            let y = marco.oy + (t - marco.cy0) * marco.sy;
            return Some((x, y, (r - l) * marco.sx, (b - t) * marco.sy));
        }
        None
    }

    fn forma(&mut self, sp: &[u8], marco: Marco) {
        let h = hijos(sp);
        let Some(fsp) = h.iter().find(|x| x.tipo == 0xF00A) else {
            return;
        };
        let flags = u32_en(fsp.cuerpo, 4).unwrap_or(0);
        if flags & (0x1 | 0x4 | 0x400) != 0 {
            return;
        }
        let Some((x, y, w, alto)) = self.ancla(&h, marco) else {
            return;
        };
        let mut f = Forma {
            x,
            y,
            ancho: w.max(0.0),
            alto: alto.max(0.0),
            geometria: geometria(fsp.inst).into(),
            voltear_h: flags & 0x40 != 0,
            voltear_v: flags & 0x80 != 0,
            ajustar: true,
            margenes: [7.2, 3.6, 7.2, 3.6],
            ..Default::default()
        };
        // Propiedades.
        let mut props: HashMap<u16, u32> = HashMap::new();
        for opt in h
            .iter()
            .filter(|x| x.tipo == 0xF00B || x.tipo == 0xF121 || x.tipo == 0xF122)
        {
            for k in 0..(opt.inst as usize).min(opt.cuerpo.len() / 6) {
                let id = u16_en(opt.cuerpo, k * 6).unwrap_or(0) & 0x3FFF;
                let v = u32_en(opt.cuerpo, k * 6 + 2).unwrap_or(0);
                props.insert(id, v);
            }
        }
        let marcador = h
            .iter()
            .any(|x| x.tipo == 0xF011 && buscar(x.cuerpo, 0x0BC3).is_some());
        let por_defecto = fsp.inst != 202 && fsp.inst != 75 && !marcador;
        let relleno_activo = props
            .get(&0x01BF)
            .map(|v| {
                if v & 0x10_0000 != 0 {
                    v & 0x10 != 0
                } else {
                    por_defecto
                }
            })
            .unwrap_or(por_defecto);
        if relleno_activo && let Some(c) = props.get(&0x0181) {
            f.relleno = colorref(*c, &self.esquema);
        } else if relleno_activo && fsp.inst != 0 {
            f.relleno = self.esquema.get(4).copied();
        }
        let linea_activa = props
            .get(&0x01FF)
            .map(|v| {
                if v & 0x8_0000 != 0 {
                    v & 0x08 != 0
                } else {
                    por_defecto
                }
            })
            .unwrap_or(por_defecto);
        if linea_activa {
            let c = props
                .get(&0x01C0)
                .and_then(|c| colorref(*c, &self.esquema))
                .unwrap_or([0, 0, 0]);
            let g = props
                .get(&0x01CB)
                .map(|v| *v as f32 / 12700.0)
                .unwrap_or(0.75);
            f.linea = Some((c, g));
        }
        if let Some(r) = props.get(&0x0004) {
            f.giro = (*r as i32) as f32 / 65536.0;
        }
        for (id, k) in [(0x0081u16, 0usize), (0x0082, 1), (0x0083, 2), (0x0084, 3)] {
            if let Some(v) = props.get(&id) {
                f.margenes[k] = *v as f32 / 12700.0;
            }
        }
        f.ancla = match props.get(&0x0087).copied().unwrap_or(0) {
            1 | 4 | 7 => Vertical::Centro,
            2 | 5 | 8 => Vertical::Abajo,
            _ => Vertical::Arriba,
        };
        // Imagen.
        if fsp.inst == 75 || props.contains_key(&0x0104) {
            if let Some(pib) = props.get(&0x0104)
                && let Some(Some(img)) = self.d.blips.get((*pib as usize).wrapping_sub(1))
            {
                f.imagen = Some(img.clone());
                f.relleno = None;
                self.formas.push(f);
            }
            return;
        }
        // Texto: propio o por referencia.
        if let Some(tb) = h.iter().find(|x| x.tipo == 0xF00D) {
            let regs = hijos(tb.cuerpo);
            let t = if let Some(r) = regs.iter().find(|r| r.tipo == 0x0F9E) {
                let i = u32_en(r.cuerpo, 0).unwrap_or(0) as usize;
                self.textos_ref.get(i).cloned()
            } else {
                textos_de(&regs).into_iter().next()
            };
            if let Some(t) = t {
                f.parrafos = parrafos(&t, self.d, &self.esquema);
                if matches!(t.tipo, 0 | 6 | 5) && !props.contains_key(&0x0087) {
                    f.ancla = Vertical::Centro;
                }
            }
        }
        if f.parrafos.is_empty() && f.relleno.is_none() && f.linea.is_none() {
            return;
        }
        self.formas.push(f);
    }
}

pub fn ppt_a_presentacion(bytes: &[u8]) -> Result<Presentacion, String> {
    let cfb = Cfb::abrir(bytes)?;
    let pd = cfb
        .flujo("PowerPoint Document")?
        .ok_or("no es un PowerPoint (falta «PowerPoint Document»)")?;
    let fotos = cfb.flujo("Pictures").ok().flatten().unwrap_or_default();
    // Directorio de persistencia: de la edición más vieja a la más nueva.
    let mut persist: HashMap<u32, usize> = HashMap::new();
    let mut doc_ref = 0u32;
    let cu = cfb.flujo("Current User").ok().flatten().unwrap_or_default();
    let mut off = u32_en(&cu, 16).map(|v| v as usize);
    let mut ediciones: Vec<usize> = Vec::new();
    while let Some(o) = off {
        if ediciones.contains(&o) || ediciones.len() > 1000 {
            break;
        }
        let Some((r, _)) = reg(&pd, o) else { break };
        if r.tipo != 0x0FF5 {
            break;
        }
        ediciones.push(o);
        if doc_ref == 0 {
            doc_ref = u32_en(r.cuerpo, 16).unwrap_or(0);
        }
        off = u32_en(r.cuerpo, 8).filter(|v| *v != 0).map(|v| v as usize);
    }
    if ediciones.is_empty() {
        // Sin «Current User» válido: busca los UserEditAtom a mano.
        let mut i = 0;
        while let Some((r, sig)) = reg(&pd, i) {
            if r.tipo == 0x0FF5 {
                ediciones.insert(0, i);
                doc_ref = u32_en(r.cuerpo, 16).unwrap_or(doc_ref);
            }
            if sig <= i {
                break;
            }
            i = sig;
        }
    }
    for &o in ediciones.iter().rev() {
        let Some((r, _)) = reg(&pd, o) else { continue };
        let Some(dir_off) = u32_en(r.cuerpo, 12) else {
            continue;
        };
        let Some((dir, _)) = reg(&pd, dir_off as usize) else {
            continue;
        };
        let b = dir.cuerpo;
        let mut i = 0;
        while i + 4 <= b.len() {
            let e = u32_en(b, i).unwrap_or(0);
            let (id0, n) = (e & 0xF_FFFF, (e >> 20) as usize);
            i += 4;
            for k in 0..n {
                if let Some(v) = u32_en(b, i + k * 4) {
                    persist.insert(id0 + k as u32, v as usize);
                }
            }
            i += n * 4;
        }
    }
    let doc_off = *persist.get(&doc_ref).ok_or("PowerPoint sin documento")?;
    let (doc, _) = reg(&pd, doc_off).ok_or("documento de PowerPoint dañado")?;
    if doc.tipo != 0x03E8 {
        return Err("documento de PowerPoint dañado".into());
    }
    let regs_doc = hijos(doc.cuerpo);
    let (mut ancho, mut alto) = (720.0, 540.0);
    if let Some(a) = regs_doc.iter().find(|r| r.tipo == 0x03E9) {
        ancho = (i32_en(a.cuerpo, 0).unwrap_or(5760) as f32 / 8.0).clamp(72.0, 4000.0);
        alto = (i32_en(a.cuerpo, 4).unwrap_or(4320) as f32 / 8.0).clamp(72.0, 4000.0);
    }
    // Fuentes.
    let mut fuentes = Vec::new();
    if let Some(env) = regs_doc.iter().find(|r| r.tipo == 0x03F2)
        && let Some(fc) = buscar(env.cuerpo, 0x07D5)
    {
        for f in hijos(fc.cuerpo).iter().filter(|r| r.tipo == 0x0FB7) {
            let n: String = char::decode_utf16(
                (0..32)
                    .filter_map(|k| u16_en(f.cuerpo, k * 2))
                    .take_while(|c| *c != 0),
            )
            .map(|r| r.unwrap_or('?'))
            .collect();
            fuentes.push(n);
        }
    }
    // Imágenes del BStore.
    let mut blips = Vec::new();
    if let Some(dg) = regs_doc.iter().find(|r| r.tipo == 0x040B)
        && let Some(bs) = buscar_hondo(dg.cuerpo, 0xF001, 0)
    {
        for fbse in hijos(bs.cuerpo).into_iter().take(10_000) {
            let mut img = None;
            if fbse.tipo == 0xF007 {
                let fo = u32_en(fbse.cuerpo, 28).unwrap_or(u32::MAX) as usize;
                let cb_nombre = *fbse.cuerpo.get(33).unwrap_or(&0) as usize;
                let blip = if fo < fotos.len() {
                    reg(&fotos, fo).map(|x| x.0)
                } else {
                    reg(fbse.cuerpo, 36 + cb_nombre).map(|x| x.0)
                };
                if let Some(b) = blip {
                    let dos = matches!(b.inst, 0x46B | 0x6E3 | 0x6E1 | 0x6E5 | 0x7A9);
                    img = match b.tipo {
                        0xF01D | 0xF01E | 0xF02A | 0xF029 => b
                            .cuerpo
                            .get(16 + if dos { 16 } else { 0 } + 1..)
                            .map(|d| d.to_vec()),
                        _ => None,
                    };
                }
            }
            blips.push(img.filter(|d| matches!(tipo_imagen(d).0, "png" | "jpeg" | "tiff")));
        }
    }
    let d97 = Doc97 { fuentes, blips };
    // Las diapositivas en orden (SlideListWithText de instancia 0) con sus textos.
    let mut lista: Vec<(u32, Vec<Texto>)> = Vec::new();
    if let Some(slwt) = regs_doc.iter().find(|r| r.tipo == 0x0FF0 && r.inst == 0) {
        let rs = hijos(slwt.cuerpo);
        let mut i = 0;
        while i < rs.len() {
            if rs[i].tipo == 0x03F3 {
                let id = u32_en(rs[i].cuerpo, 0).unwrap_or(0);
                let mut j = i + 1;
                while j < rs.len() && rs[j].tipo != 0x03F3 {
                    j += 1;
                }
                lista.push((id, textos_de(&rs[i + 1..j])));
                i = j;
            } else {
                i += 1;
            }
        }
    }
    let mut diapositivas = Vec::new();
    for (id, textos) in lista.into_iter().take(5000) {
        let Some(&o) = persist.get(&id) else { continue };
        let Some((sl, _)) = reg(&pd, o) else { continue };
        let regs = hijos(sl.cuerpo);
        let mut esquema: Vec<Rgb> = vec![
            [255, 255, 255],
            [0, 0, 0],
            [128, 128, 128],
            [0, 0, 0],
            [0xBB, 0xE0, 0xE3],
            [0x33, 0x33, 0x99],
            [0, 0x99, 0x99],
            [0x99, 0xCC, 0],
        ];
        if let Some(cs) = regs.iter().find(|r| r.tipo == 0x07F0) {
            esquema = (0..8)
                .filter_map(|k| u32_en(cs.cuerpo, k * 4))
                .map(|v| {
                    let b = v.to_le_bytes();
                    [b[0], b[1], b[2]]
                })
                .collect();
        }
        let mut l = Lector {
            d: &d97,
            esquema: esquema.clone(),
            textos_ref: textos.clone(),
            formas: Vec::new(),
        };
        if let Some(dr) = regs.iter().find(|r| r.tipo == 0x040C)
            && let Some(dg) = buscar(dr.cuerpo, 0xF002)
            && let Some(spgr) = buscar(dg.cuerpo, 0xF003)
        {
            l.grupo(
                spgr.cuerpo,
                Marco {
                    ox: 0.0,
                    oy: 0.0,
                    cx0: 0.0,
                    cy0: 0.0,
                    sx: 1.0 / 8.0,
                    sy: 1.0 / 8.0,
                },
                0,
            );
        }
        // Sin formas con texto pero con textos en la lista: título y cuerpo en su sitio típico.
        if l.formas.iter().all(|f| f.parrafos.is_empty()) && !textos.is_empty() {
            for t in &textos {
                let titulo = matches!(t.tipo, 0 | 6);
                let (y, h) = if titulo {
                    (alto * 0.05, alto * 0.18)
                } else {
                    (alto * 0.25, alto * 0.68)
                };
                l.formas.push(Forma {
                    x: ancho * 0.07,
                    y,
                    ancho: ancho * 0.86,
                    alto: h,
                    ajustar: true,
                    ancla: if titulo {
                        Vertical::Centro
                    } else {
                        Vertical::Arriba
                    },
                    margenes: [7.2, 3.6, 7.2, 3.6],
                    parrafos: parrafos(t, &d97, &esquema),
                    ..Default::default()
                });
            }
        }
        diapositivas.push(Diapositiva {
            fondo: esquema.first().copied().filter(|c| *c != [255, 255, 255]),
            formas: l.formas,
            notas: String::new(),
        });
    }
    if diapositivas.is_empty() {
        return Err("el PowerPoint no tiene diapositivas legibles".into());
    }
    Ok(Presentacion {
        ancho,
        alto,
        diapositivas,
        titulo: None,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn registros_cortados() {
        let b = [0x0F, 0x00, 0xE8, 0x03, 0xFF, 0xFF, 0xFF, 0x7F, 1, 2];
        assert_eq!(hijos(&b).len(), 1);
        for n in 0..b.len() {
            let _ = hijos(&b[..n]);
            let _ = estilos_texto(&b[..n], 100);
        }
        assert!(ppt_a_presentacion(b"basura").is_err());
    }
}
