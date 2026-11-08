//! **Word 97-2003 (`.doc`) a Word**: el contenedor OLE, la FIB, la tabla de piezas (CLX) para
//! el texto exacto (piezas de 8 y de 16 bits), la hoja de estilos (STSH), las fuentes (SttbfFfn),
//! el formato de carácter y de párrafo de las FKP (CHPX/PAPX), las listas (LST/LFO), las tablas
//! (marcas de celda y TAPX), la sección (página y márgenes), cabecera y pie, campos
//! (hipervínculos, número de página) e imágenes en línea (PNG/JPEG del flujo `Data`).

use std::collections::HashMap;

use pixpin_hojas::cfb::Cfb;

use crate::modelo::*;

/// Cuántos caracteres como mucho.
const MAX_CP: usize = 64 << 20;

fn u16_en(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}
fn i16_en(b: &[u8], i: usize) -> Option<i16> {
    u16_en(b, i).map(|v| v as i16)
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

/// Recorre un grpprl: (sprm, operando).
fn sprms(g: &[u8]) -> Vec<(u16, &[u8])> {
    let mut v = Vec::new();
    let mut i = 0usize;
    while i + 2 <= g.len() {
        let sprm = u16::from_le_bytes([g[i], g[i + 1]]);
        i += 2;
        let spra = sprm >> 13;
        let (ini, largo) = match spra {
            0 | 1 => (i, 1),
            2 | 4 | 5 => (i, 2),
            3 => (i, 4),
            7 => (i, 3),
            _ => {
                if sprm == 0xD608 || sprm == 0xD606 {
                    match u16_en(g, i) {
                        Some(cb) => (i + 2, (cb as usize).saturating_sub(1)),
                        None => break,
                    }
                } else if sprm == 0xC615 {
                    match g.get(i) {
                        Some(&255) => {
                            // sprmPChgTabs largo: se calcula de los conteos.
                            let del = *g.get(i + 1).unwrap_or(&0) as usize;
                            let add_i = i + 2 + del * 4;
                            let add = *g.get(add_i).unwrap_or(&0) as usize;
                            (i + 1, 1 + del * 4 + 1 + add * 3)
                        }
                        Some(&cb) => (i + 1, cb as usize),
                        None => break,
                    }
                } else {
                    match g.get(i) {
                        Some(&cb) => (i + 1, cb as usize),
                        None => break,
                    }
                }
            }
        };
        let fin = ini.saturating_add(largo);
        if fin > g.len() {
            break;
        }
        v.push((sprm, &g[ini..fin]));
        i = fin;
    }
    v
}

/// Un color de la paleta antigua de Word (ico).
fn ico(i: u8) -> Option<Rgb> {
    Some(match i {
        1 => [0, 0, 0],
        2 => [0, 0, 255],
        3 => [0, 255, 255],
        4 => [0, 255, 0],
        5 => [255, 0, 255],
        6 => [255, 0, 0],
        7 => [255, 255, 0],
        8 => [255, 255, 255],
        9 => [0, 0, 128],
        10 => [0, 128, 128],
        11 => [0, 128, 0],
        12 => [128, 0, 128],
        13 => [128, 0, 0],
        14 => [128, 128, 0],
        15 => [128, 128, 128],
        16 => [192, 192, 192],
        _ => return None,
    })
}

/// Un COLORREF (r, g, b, marca; 0xFF000000 = automático).
fn colorref(b: &[u8]) -> Option<Rgb> {
    if b.len() < 4 || b[3] == 0xFF {
        return None;
    }
    Some([b[0], b[1], b[2]])
}

#[derive(Clone, Debug, Default)]
struct Chp {
    negrita: bool,
    cursiva: bool,
    tachado: bool,
    versalitas: bool,
    mayusculas: bool,
    oculto: bool,
    subrayado: bool,
    tam: u16,
    fuente: u16,
    color: Option<Rgb>,
    fondo: Option<Rgb>,
    vertical: i8,
    espaciado: i16,
    pic: Option<u32>,
    especial: bool,
    datos: bool,
    objeto: bool,
}

#[derive(Clone, Debug, Default)]
struct Pap {
    istd: u16,
    jc: u8,
    izq: i32,
    der: i32,
    primera: i32,
    antes: i32,
    despues: i32,
    linea: Option<(i16, i16)>,
    juntas: bool,
    con_siguiente: bool,
    salto: bool,
    en_tabla: bool,
    ttp: bool,
    prof: i32,
    ilfo: i32,
    ilvl: u8,
    nivel: Option<u8>,
    fondo: Option<Rgb>,
    bordes: [Option<Borde>; 4],
    contextual: bool,
    tabs: Vec<(i16, u8)>,
}

/// Un BRC de 8 bytes (cv, grosor en octavos de punto, tipo).
fn brc(b: &[u8]) -> Option<Borde> {
    if b.len() < 8 {
        return None;
    }
    let tipo = b[5];
    if tipo == 0 || tipo == 0xFF {
        return Some(Borde {
            grosor: 0.0,
            color: [0, 0, 0],
            tipo: TipoLinea::Simple,
        });
    }
    Some(Borde {
        grosor: (b[4] as f32 / 8.0).clamp(0.25, 6.0),
        color: colorref(&b[0..4]).unwrap_or([0, 0, 0]),
        tipo: tipo_brc(tipo),
    })
}

/// Un BRC80 de 4 bytes (grosor, tipo, ico).
fn brc80(b: &[u8]) -> Option<Borde> {
    if b.len() < 4 {
        return None;
    }
    if b == [0xFF, 0xFF, 0xFF, 0xFF] {
        return None;
    }
    let tipo = b[1];
    if tipo == 0 || tipo == 0xFF {
        return Some(Borde {
            grosor: 0.0,
            color: [0, 0, 0],
            tipo: TipoLinea::Simple,
        });
    }
    Some(Borde {
        grosor: (b[0] as f32 / 8.0).clamp(0.25, 6.0),
        color: ico(b[2]).unwrap_or([0, 0, 0]),
        tipo: tipo_brc(tipo),
    })
}

fn tipo_brc(t: u8) -> TipoLinea {
    match t {
        3 | 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 => TipoLinea::Doble,
        6 => TipoLinea::Punteada,
        7 | 8 | 9 | 22 | 23 => TipoLinea::Discontinua,
        _ => TipoLinea::Simple,
    }
}

/// Un SHD (10 bytes: cvFore, cvBack, ipat): el color del fondo.
fn shd(b: &[u8]) -> Option<Rgb> {
    if b.len() < 10 {
        return None;
    }
    let ipat = u16::from_le_bytes([b[8], b[9]]);
    if ipat == 0xFFFF {
        return None;
    }
    if ipat == 1 {
        return colorref(&b[0..4]);
    }
    colorref(&b[4..8])
}

fn shd80(v: u16) -> Option<Rgb> {
    let fore = (v & 0x1F) as u8;
    let back = ((v >> 5) & 0x1F) as u8;
    let pat = v >> 10;
    if pat == 1 { ico(fore) } else { ico(back) }
}

fn aplicar_chp(c: &mut Chp, g: &[u8], base: &Chp) {
    let bool_de = |v: u8, b: bool| match v {
        0 => false,
        1 => true,
        128 => b,
        129 => !b,
        _ => b,
    };
    for (s, o) in sprms(g) {
        let b0 = o.first().copied().unwrap_or(0);
        let w = || u16_en(o, 0).unwrap_or(0);
        match s {
            0x0835 => c.negrita = bool_de(b0, base.negrita),
            0x0836 => c.cursiva = bool_de(b0, base.cursiva),
            0x0837 | 0x2A53 => c.tachado = bool_de(b0, base.tachado),
            0x083A => c.versalitas = bool_de(b0, base.versalitas),
            0x083B => c.mayusculas = bool_de(b0, base.mayusculas),
            0x083C => c.oculto = bool_de(b0, base.oculto),
            0x2A3E => c.subrayado = b0 != 0,
            0x4A43 => c.tam = w().clamp(2, 3276),
            0x4A4F => c.fuente = w(),
            0x2A42 => c.color = ico(b0),
            0x6870 => c.color = colorref(o),
            0x2A48 => {
                c.vertical = match b0 {
                    1 => 1,
                    2 => -1,
                    _ => 0,
                }
            }
            0x2A0C => c.fondo = ico(b0),
            0xCA71 => {
                if let Some(f) = shd(o) {
                    c.fondo = Some(f);
                }
            }
            0x4866 => {
                if let Some(f) = shd80(w()) {
                    c.fondo = Some(f);
                }
            }
            0x8840 => c.espaciado = w() as i16,
            0x6A03 => c.pic = u32_en(o, 0),
            0x0855 => c.especial = b0 != 0,
            0x0806 => c.datos = b0 != 0,
            0x080A => c.objeto = b0 != 0,
            _ => {}
        }
    }
}

fn aplicar_pap(p: &mut Pap, g: &[u8]) {
    for (s, o) in sprms(g) {
        let b0 = o.first().copied().unwrap_or(0);
        let w = || i16_en(o, 0).unwrap_or(0) as i32;
        match s {
            0x4600 => p.istd = u16_en(o, 0).unwrap_or(0),
            0x2403 | 0x2461 => p.jc = b0,
            0x845E | 0x840F => p.izq = w(),
            0x845D | 0x840E => p.der = w(),
            0x8460 | 0x8411 => p.primera = w(),
            0xA413 => p.antes = w().max(0),
            0xA414 => p.despues = w().max(0),
            0x6412 => p.linea = Some((i16_en(o, 0).unwrap_or(240), i16_en(o, 2).unwrap_or(1))),
            0x2405 => p.juntas = b0 != 0,
            0x2406 => p.con_siguiente = b0 != 0,
            0x2407 => p.salto = b0 != 0,
            0x2416 => p.en_tabla = b0 != 0,
            0x2417 => p.ttp = b0 != 0,
            0x244C => p.ttp = p.ttp || b0 != 0,
            0x6649 => p.prof = i32_en(o, 0).unwrap_or(0),
            0x460B => p.ilfo = w(),
            0x260A => p.ilvl = b0.min(8),
            0x2640 => p.nivel = if b0 < 9 { Some(b0) } else { None },
            0x442D => p.fondo = shd80(u16_en(o, 0).unwrap_or(0)),
            0xC64D => p.fondo = shd(o.get(0..10).unwrap_or(&[])),
            0x6424 => p.bordes[0] = brc80(o),
            0x6425 => p.bordes[1] = brc80(o),
            0x6426 => p.bordes[2] = brc80(o),
            0x6427 => p.bordes[3] = brc80(o),
            0xC64E => p.bordes[0] = brc(o),
            0xC64F => p.bordes[1] = brc(o),
            0xC650 => p.bordes[2] = brc(o),
            0xC651 => p.bordes[3] = brc(o),
            0x246D => p.contextual = b0 != 0,
            0xC60D | 0xC615 => {
                // PChgTabsPapx: borrar y añadir tabulaciones.
                let del = *o.first().unwrap_or(&0) as usize;
                let borrar: Vec<i16> = (0..del).filter_map(|k| i16_en(o, 1 + k * 2)).collect();
                p.tabs.retain(|t| !borrar.contains(&t.0));
                let ia = 1 + del * 2;
                let add = *o.get(ia).unwrap_or(&0) as usize;
                for k in 0..add {
                    if let Some(pos) = i16_en(o, ia + 1 + k * 2) {
                        let tipo = o.get(ia + 1 + add * 2 + k).copied().unwrap_or(0) & 7;
                        if p.tabs.len() < 64 {
                            p.tabs.push((pos, tipo));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

struct Estilo {
    sti: u16,
    base: u16,
    papx: Vec<u8>,
    chpx: Vec<u8>,
    nombre: String,
}

/// La hoja de estilos (STSH).
fn leer_estilos(t: &[u8]) -> (Vec<Option<Estilo>>, u16) {
    let mut v = Vec::new();
    let Some(cb_stshi) = u16_en(t, 0) else {
        return (v, 0);
    };
    let stshi = &t[2.min(t.len())..(2 + cb_stshi as usize).min(t.len())];
    let cstd = u16_en(stshi, 0).unwrap_or(0) as usize;
    let cb_base = u16_en(stshi, 2).unwrap_or(10) as usize;
    let fuente_def = u16_en(stshi, 12).unwrap_or(0);
    let mut i = 2 + cb_stshi as usize;
    for _ in 0..cstd.min(4096) {
        let Some(cb) = u16_en(t, i) else { break };
        i += 2;
        let cb = cb as usize;
        if cb == 0 {
            v.push(None);
            continue;
        }
        let Some(std) = t.get(i..i + cb) else { break };
        i += cb;
        let w0 = u16_en(std, 0).unwrap_or(0);
        let w1 = u16_en(std, 2).unwrap_or(0);
        let w2 = u16_en(std, 4).unwrap_or(0);
        let sti = w0 & 0x0FFF;
        let stk = (w1 & 0x000F) as u8;
        let base = w1 >> 4;
        let cupx = (w2 & 0x000F) as usize;
        let mut j = cb_base;
        let cch = u16_en(std, j).unwrap_or(0) as usize;
        let nombre: String =
            char::decode_utf16((0..cch.min(256)).filter_map(|k| u16_en(std, j + 2 + k * 2)))
                .map(|r| r.unwrap_or('\u{fffd}'))
                .collect();
        j += 2 + cch * 2 + 2;
        let mut upx: Vec<Vec<u8>> = Vec::new();
        for _ in 0..cupx.min(3) {
            if j % 2 == 1 {
                j += 1;
            }
            let Some(cbu) = u16_en(std, j) else { break };
            j += 2;
            let d = std.get(j..j + cbu as usize).unwrap_or(&[]).to_vec();
            j += cbu as usize;
            upx.push(d);
        }
        let (papx, chpx) = match stk {
            1 => (
                upx.first()
                    .map(|u| u.get(2..).unwrap_or(&[]).to_vec())
                    .unwrap_or_default(),
                upx.get(1).cloned().unwrap_or_default(),
            ),
            2 => (Vec::new(), upx.first().cloned().unwrap_or_default()),
            _ => (Vec::new(), Vec::new()),
        };
        v.push(Some(Estilo {
            sti,
            base,
            papx,
            chpx,
            nombre,
        }));
    }
    (v, fuente_def)
}

/// Una pieza del texto.
#[derive(Clone, Copy)]
struct Pieza {
    cp0: u32,
    cp1: u32,
    fc: u32,
    comprimida: bool,
    prm: u16,
}

struct Lector<'a> {
    wd: &'a [u8],
    tabla: &'a [u8],
    datos: Option<Vec<u8>>,
    piezas: Vec<Pieza>,
    prc: Vec<Vec<u8>>,
    /// (fc0, fc1, grpprl) del formato de carácter.
    chpx: Vec<(u32, u32, Vec<u8>)>,
    /// (fc0, fc1, grpprl con istd) del de párrafo.
    papx: Vec<(u32, u32, Vec<u8>)>,
    estilos: Vec<Option<Estilo>>,
    fuente_def: u16,
    fuentes: Vec<String>,
    listas: Vec<Lista>,
    /// ilfo (desde 1) → índice en `listas` y el grpprl de párrafo de cada nivel.
    lfo: Vec<Option<(usize, Vec<Vec<u8>>)>>,
    cache_estilo_chp: HashMap<u16, Chp>,
    cache_estilo_pap: HashMap<u16, Pap>,
}

impl<'a> Lector<'a> {
    fn fc_lcb(fib: &[u8], k: usize) -> Option<(u32, u32)> {
        let csw = u16_en(fib, 32)? as usize;
        let i = 34 + csw * 2;
        let cslw = u16_en(fib, i)? as usize;
        let j = i + 2 + cslw * 4;
        let cb = u16_en(fib, j)? as usize;
        if k >= cb {
            return None;
        }
        let p = j + 2 + k * 8;
        Some((u32_en(fib, p)?, u32_en(fib, p + 4)?))
    }

    fn trozo(&self, fc: u32, lcb: u32) -> &'a [u8] {
        let (a, b) = (fc as usize, fc as usize + lcb as usize);
        self.tabla.get(a..b.min(self.tabla.len())).unwrap_or(&[])
    }

    fn estilo_chp(&mut self, istd: u16, prof: u32) -> Chp {
        if let Some(c) = self.cache_estilo_chp.get(&istd) {
            return c.clone();
        }
        let base_def = Chp {
            tam: 20,
            fuente: self.fuente_def,
            ..Default::default()
        };
        if prof > 20 {
            return base_def;
        }
        let Some(Some(e)) = self.estilos.get(istd as usize) else {
            return base_def;
        };
        let (b, g) = (e.base, e.chpx.clone());
        let base = if b != 0x0FFF && b != istd {
            self.estilo_chp(b, prof + 1)
        } else {
            base_def
        };
        let mut c = base.clone();
        aplicar_chp(&mut c, &g, &base);
        self.cache_estilo_chp.insert(istd, c.clone());
        c
    }

    fn estilo_pap(&mut self, istd: u16, prof: u32) -> Pap {
        if let Some(c) = self.cache_estilo_pap.get(&istd) {
            return c.clone();
        }
        if prof > 20 {
            return Pap::default();
        }
        let Some(Some(e)) = self.estilos.get(istd as usize) else {
            return Pap {
                istd,
                ..Default::default()
            };
        };
        let (b, g, sti) = (e.base, e.papx.clone(), e.sti);
        // Títulos por su nombre también (estilos propios «Heading 2», «Título 1»...).
        let por_nombre = e
            .nombre
            .to_lowercase()
            .strip_prefix("heading ")
            .or_else(|| e.nombre.to_lowercase().strip_prefix("título ").map(|_| ""))
            .and_then(|n| n.trim().parse::<u8>().ok())
            .filter(|n| (1..=9).contains(n));
        let mut p = if b != 0x0FFF && b != istd {
            self.estilo_pap(b, prof + 1)
        } else {
            Pap::default()
        };
        aplicar_pap(&mut p, &g);
        p.istd = istd;
        if (1..=9).contains(&sti) {
            p.nivel = Some((sti - 1) as u8);
        } else if let Some(n) = por_nombre {
            p.nivel = Some(n - 1);
        }
        self.cache_estilo_pap.insert(istd, p.clone());
        p
    }

    fn buscar(v: &[(u32, u32, Vec<u8>)], fc: u32) -> Option<usize> {
        let i = v.partition_point(|x| x.1 <= fc);
        (i < v.len() && v[i].0 <= fc).then_some(i)
    }

    /// Las FKP de una PlcBte (de carácter o de párrafo).
    fn fkps(&self, fc: u32, lcb: u32, parrafo: bool) -> Vec<(u32, u32, Vec<u8>)> {
        let plc = self.trozo(fc, lcb);
        let n = (plc.len().saturating_sub(4)) / 8;
        let mut v = Vec::new();
        for k in 0..n.min(1 << 20) {
            let Some(pn) = u32_en(plc, (n + 1) * 4 + k * 4) else {
                break;
            };
            let pn = (pn & 0x3F_FFFF) as usize;
            let Some(pag) = self.wd.get(pn * 512..pn * 512 + 512) else {
                continue;
            };
            let cuenta = pag[511] as usize;
            for r in 0..cuenta {
                let (Some(f0), Some(f1)) = (u32_en(pag, r * 4), u32_en(pag, r * 4 + 4)) else {
                    break;
                };
                let g = if parrafo {
                    let bx = (cuenta + 1) * 4 + r * 13;
                    let off = *pag.get(bx).unwrap_or(&0) as usize * 2;
                    if off == 0 {
                        // Sin PAPX: estilo Normal.
                        vec![0, 0]
                    } else {
                        let cb = *pag.get(off).unwrap_or(&0) as usize;
                        let (ini, largo) = if cb == 0 {
                            (off + 2, *pag.get(off + 1).unwrap_or(&0) as usize * 2)
                        } else {
                            (off + 1, cb * 2 - 1)
                        };
                        pag.get(ini..(ini + largo).min(511)).unwrap_or(&[]).to_vec()
                    }
                } else {
                    let off = *pag.get((cuenta + 1) * 4 + r).unwrap_or(&0) as usize * 2;
                    if off == 0 {
                        Vec::new()
                    } else {
                        let cb = *pag.get(off).unwrap_or(&0) as usize;
                        pag.get(off + 1..(off + 1 + cb).min(511))
                            .unwrap_or(&[])
                            .to_vec()
                    }
                };
                if f1 > f0 {
                    v.push((f0, f1, g));
                }
            }
        }
        v.sort_by_key(|x| x.0);
        v
    }

    /// El carácter y su fc de un CP.
    fn caracter(&self, cp: u32, pieza: &mut usize) -> Option<(u16, u32)> {
        let p = if self
            .piezas
            .get(*pieza)
            .is_some_and(|p| p.cp0 <= cp && cp < p.cp1)
        {
            self.piezas[*pieza]
        } else {
            let i = self.piezas.partition_point(|p| p.cp1 <= cp);
            *pieza = i;
            *self.piezas.get(i).filter(|p| p.cp0 <= cp)?
        };
        let k = cp - p.cp0;
        if p.comprimida {
            let fc = p.fc + k;
            let b = *self.wd.get(fc as usize)?;
            let c = match b {
                0x80..=0x9F => encoding_rs::WINDOWS_1252
                    .decode_without_bom_handling(&[b])
                    .0
                    .chars()
                    .next()
                    .map(|c| c as u32 as u16)
                    .unwrap_or(b as u16),
                _ => b as u16,
            };
            Some((c, fc))
        } else {
            let fc = p.fc + k * 2;
            Some((u16_en(self.wd, fc as usize)?, fc))
        }
    }

    fn chp_en(&mut self, fc: u32, istd_par: u16, prm: u16) -> Chp {
        let base = self.estilo_chp(istd_par, 0);
        let mut c = base.clone();
        if let Some(i) = Self::buscar(&self.chpx, fc) {
            let g = self.chpx[i].2.clone();
            // Estilo de carácter primero.
            if let Some((_, o)) = sprms(&g).into_iter().find(|(s, _)| *s == 0x4A30) {
                let ist = u16_en(o, 0).unwrap_or(10);
                if ist != 10 {
                    let ce = self.estilo_chp(ist, 0);
                    let mut c2 = c.clone();
                    if let Some(Some(e)) = self.estilos.get(ist as usize) {
                        let gg = e.chpx.clone();
                        aplicar_chp(&mut c2, &gg, &base);
                    }
                    let _ = ce;
                    c = c2;
                }
            }
            aplicar_chp(&mut c, &g, &base);
        }
        self.aplicar_prm(prm, |g| aplicar_chp(&mut c, g, &base));
        c
    }

    fn aplicar_prm(&self, prm: u16, mut f: impl FnMut(&[u8])) {
        if prm & 1 == 1 {
            if let Some(g) = self.prc.get((prm >> 1) as usize) {
                f(g);
            }
        } else if prm != 0 {
            // Prm0: un sprm de un byte de operando, por su índice isprm (solo los más comunes).
            let isprm = (prm >> 1) & 0x7F;
            let val = (prm >> 8) as u8;
            let sprm: u16 = match isprm {
                0x35 => 0x0835,
                0x36 => 0x0836,
                0x37 => 0x0837,
                0x3E => 0x2A3E,
                0x42 => 0x2A42,
                _ => 0,
            };
            if sprm != 0 {
                let g = [(sprm & 0xFF) as u8, (sprm >> 8) as u8, val];
                f(&g);
            }
        }
    }

    fn pap_en(&mut self, fc: u32, prm: u16) -> (Pap, Vec<u8>) {
        let g = Self::buscar(&self.papx, fc)
            .map(|i| self.papx[i].2.clone())
            .unwrap_or_default();
        let istd = u16_en(&g, 0).unwrap_or(0);
        let mut p = self.estilo_pap(istd, 0);
        let directo = g.get(2..).unwrap_or(&[]).to_vec();
        // La lista va entre el estilo y lo directo.
        let mut tmp = p.clone();
        aplicar_pap(&mut tmp, &directo);
        if tmp.ilfo > 0
            && let Some(Some((_, niveles))) = self.lfo.get(tmp.ilfo as usize - 1)
            && let Some(gn) = niveles.get(tmp.ilvl as usize)
        {
            aplicar_pap(&mut p, gn);
        }
        aplicar_pap(&mut p, &directo);
        p.istd = istd;
        self.aplicar_prm(prm, |gg| aplicar_pap(&mut p, gg));
        (p, directo)
    }

    fn leer_listas(&mut self, fib: &[u8]) {
        let Some((fc, lcb)) = Self::fc_lcb(fib, 73) else {
            return;
        };
        if lcb == 0 {
            return;
        }
        let t = self.tabla;
        let Some(c) = i16_en(t, fc as usize) else {
            return;
        };
        let c = c.clamp(0, 4096) as usize;
        let mut lsts: Vec<(i32, bool)> = Vec::new();
        for k in 0..c {
            let p = fc as usize + 2 + k * 28;
            let (Some(lsid), Some(fl)) = (i32_en(t, p), t.get(p + 26)) else {
                break;
            };
            lsts.push((lsid, fl & 1 == 1));
        }
        // Los LVL siguen a las LSTF.
        let mut i = fc as usize + 2 + c * 28;
        let mut por_lsid: HashMap<i32, (usize, Vec<Vec<u8>>)> = HashMap::new();
        for (lsid, simple) in lsts {
            let n = if simple { 1 } else { 9 };
            let mut lista = Lista::numerada();
            let mut gpap: Vec<Vec<u8>> = Vec::new();
            for nv in 0..n {
                let Some(lvlf) = t.get(i..i + 28) else { return };
                let inicio = i32_en(lvlf, 0).unwrap_or(1).clamp(0, 32767) as u32;
                let nfc = lvlf[4];
                let num_pos: Vec<u8> = lvlf[6..15].to_vec();
                let cb_chpx = lvlf[24] as usize;
                let cb_papx = lvlf[25] as usize;
                i += 28;
                let gp = t.get(i..i + cb_papx).unwrap_or(&[]).to_vec();
                i += cb_papx;
                let gc = t.get(i..i + cb_chpx).unwrap_or(&[]).to_vec();
                i += cb_chpx;
                let cch = u16_en(t, i).unwrap_or(0) as usize;
                let xst: Vec<u16> = (0..cch.min(64))
                    .filter_map(|k| u16_en(t, i + 2 + k * 2))
                    .collect();
                i += 2 + cch * 2;
                let _ = num_pos;
                // El texto: los caracteres < 9 son los números de cada nivel.
                let mut texto = String::new();
                for &u in &xst {
                    if u < 9 {
                        texto.push_str(&format!("%{}", u + 1));
                    } else if let Some(ch) = char::from_u32(u as u32) {
                        texto.push(ch);
                    }
                }
                let formato = match nfc {
                    0 => "decimal",
                    1 => "upperRoman",
                    2 => "lowerRoman",
                    3 => "upperLetter",
                    4 => "lowerLetter",
                    22 => "decimalZero",
                    23 => "bullet",
                    255 => "none",
                    _ => "decimal",
                };
                let mut pap = Pap::default();
                aplicar_pap(&mut pap, &gp);
                let mut chp = Chp {
                    tam: 0,
                    fuente: u16::MAX,
                    ..Default::default()
                };
                let base = chp.clone();
                aplicar_chp(&mut chp, &gc, &base);
                let fuente = (chp.fuente != u16::MAX)
                    .then(|| self.fuentes.get(chp.fuente as usize).cloned())
                    .flatten();
                if formato == "bullet" && fuente.as_deref() == Some("Symbol") {
                    texto = texto
                        .chars()
                        .map(|c| {
                            if (c as u32) < 0x100 {
                                char::from_u32(0xF000 + c as u32).unwrap_or(c)
                            } else {
                                c
                            }
                        })
                        .collect();
                }
                if let Some(l) = lista.niveles.get_mut(nv) {
                    *l = NivelLista {
                        formato: formato.into(),
                        texto,
                        inicio,
                        sangria: pap.izq as f32 / 20.0,
                        colgante: -(pap.primera as f32) / 20.0,
                        fuente,
                        car: EstiloCar {
                            color: chp.color,
                            negrita: chp.negrita.then_some(true),
                            ..Default::default()
                        },
                    };
                }
                gpap.push(gp);
            }
            if self.listas.len() < 5000 {
                self.listas.push(lista);
                por_lsid.insert(lsid, (self.listas.len() - 1, gpap));
            }
        }
        // LFO: ilfo → lsid.
        let Some((fc2, lcb2)) = Self::fc_lcb(fib, 74) else {
            return;
        };
        if lcb2 == 0 {
            return;
        }
        let n = u32_en(t, fc2 as usize).unwrap_or(0).min(8192) as usize;
        for k in 0..n {
            let p = fc2 as usize + 4 + k * 16;
            let Some(lsid) = i32_en(t, p) else { break };
            self.lfo.push(por_lsid.get(&lsid).cloned());
        }
    }

    fn leer_fuentes(&mut self, fib: &[u8]) {
        let Some((fc, lcb)) = Self::fc_lcb(fib, 15) else {
            return;
        };
        let t = self.trozo(fc, lcb);
        let n = u16_en(t, 0).unwrap_or(0) as usize;
        let mut i = 4;
        for _ in 0..n.min(10_000) {
            let Some(&cb) = t.get(i) else { break };
            let ffn = t.get(i + 1..i + 1 + cb as usize).unwrap_or(&[]);
            let nombre: String = char::decode_utf16(
                (0..)
                    .map_while(|k| u16_en(ffn, 39 + k * 2).filter(|&c| c != 0))
                    .take(64),
            )
            .map(|r| r.unwrap_or('\u{fffd}'))
            .collect();
            self.fuentes.push(nombre);
            i += 1 + cb as usize;
        }
    }

    /// Una imagen en línea del flujo Data (PICF + OfficeArt).
    fn imagen(&self, fc: u32) -> Option<Imagen> {
        let d = self.datos.as_ref()?;
        let fc = fc as usize;
        let lcb = u32_en(d, fc)? as usize;
        let cb_cab = u16_en(d, fc + 4)? as usize;
        let fin = fc.checked_add(lcb)?.min(d.len());
        let mm = i16_en(d, fc + 6)?;
        let dxa = u16_en(d, fc + 28)? as f32;
        let dya = u16_en(d, fc + 30)? as f32;
        let mx = u16_en(d, fc + 32)? as f32;
        let my = u16_en(d, fc + 34)? as f32;
        let mut i = fc + cb_cab;
        if mm == 0x66 {
            i += 1 + *d.get(i)? as usize;
        }
        // Registros OfficeArt: busca el blip (PNG, JPEG, DIB...).
        let mut pila = vec![fin];
        let mut vueltas = 0;
        while i + 8 <= *pila.last()? && vueltas < 10_000 {
            vueltas += 1;
            let ver_inst = u16_en(d, i)?;
            let tipo = u16_en(d, i + 2)?;
            let largo = u32_en(d, i + 4)? as usize;
            let fin_r = (i + 8).checked_add(largo)?.min(*pila.last()?);
            match tipo {
                0xF01D | 0xF01E | 0xF02A | 0xF01F => {
                    let inst = ver_inst >> 4;
                    let dos = matches!(inst, 0x46B | 0x6E3 | 0x6E1 | 0x6E5 | 0x7A9);
                    let ini = i + 8 + 16 + if dos { 16 } else { 0 } + 1;
                    let datos = d.get(ini..fin_r)?.to_vec();
                    let datos = if tipo == 0xF01F {
                        dib_a_bmp(&datos)?
                    } else {
                        datos
                    };
                    let w = dxa * mx.max(1.0) / 1000.0 / 20.0;
                    let h = dya * my.max(1.0) / 1000.0 / 20.0;
                    let (w, h) = if w > 0.5 && h > 0.5 {
                        (w, h)
                    } else {
                        tam_imagen(&datos)
                            .map(|(a, b)| (a as f32 * 0.75, b as f32 * 0.75))
                            .unwrap_or((100.0, 100.0))
                    };
                    return Some(Imagen {
                        datos,
                        ancho: w,
                        alto: h,
                    });
                }
                0xF007 => {
                    // FBSE: 36 bytes + nombre, luego el blip.
                    let cb_nombre = *d.get(i + 8 + 33)? as usize;
                    i = i + 8 + 36 + cb_nombre;
                    continue;
                }
                _ if ver_inst & 0x0F == 0x0F => {
                    pila.push(fin_r);
                    i += 8;
                    continue;
                }
                _ => {}
            }
            i = fin_r;
            while pila.len() > 1 && i >= *pila.last()? {
                pila.pop();
            }
        }
        None
    }
}

/// Un DIB (sin cabecera de archivo) a BMP.
fn dib_a_bmp(d: &[u8]) -> Option<Vec<u8>> {
    let cab = u32_en(d, 0)? as usize;
    let bits = u16_en(d, 14)? as usize;
    let colores = u32_en(d, 32).unwrap_or(0) as usize;
    let paleta = if bits <= 8 {
        (if colores == 0 {
            1usize << bits
        } else {
            colores
        }) * 4
    } else {
        0
    };
    let off = 14 + cab + paleta;
    let mut v = Vec::with_capacity(d.len() + 14);
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&((d.len() + 14) as u32).to_le_bytes());
    v.extend_from_slice(&[0, 0, 0, 0]);
    v.extend_from_slice(&(off as u32).to_le_bytes());
    v.extend_from_slice(d);
    Some(v)
}

/// Un párrafo leído del texto (antes de agruparse en tablas).
struct ParLeido {
    par: Parrafo,
    pap: Pap,
    /// Termina en marca de celda (0x07).
    celda: bool,
    directo: Vec<u8>,
}

impl Lector<'_> {
    fn car_de(&self, c: &Chp) -> EstiloCar {
        EstiloCar {
            fuente: self
                .fuentes
                .get(c.fuente as usize)
                .cloned()
                .filter(|f| !f.is_empty()),
            tam: Some(c.tam.max(2) as f32 / 2.0),
            negrita: Some(c.negrita),
            cursiva: Some(c.cursiva),
            subrayado: Some(c.subrayado),
            tachado: Some(c.tachado),
            color: c.color,
            fondo: c.fondo,
            vertical: c.vertical,
            versalitas: c.versalitas,
            mayusculas: c.mayusculas,
            oculto: c.oculto,
            espaciado: if c.espaciado != 0 {
                Some(c.espaciado as f32 / 20.0)
            } else {
                None
            },
        }
    }

    fn estilo_par(&self, p: &Pap) -> EstiloPar {
        let tw = |v: i32| v as f32 / 20.0;
        EstiloPar {
            alineacion: Some(match p.jc {
                1 => Alineacion::Centro,
                2 => Alineacion::Derecha,
                3..=5 => Alineacion::Justificada,
                _ => Alineacion::Izquierda,
            }),
            sangria_izq: Some(tw(p.izq)),
            sangria_der: Some(tw(p.der)),
            primera: Some(tw(p.primera)),
            antes: Some(tw(p.antes)),
            despues: Some(tw(p.despues)),
            interlineado: Some(match p.linea {
                Some((l, 1)) => Interlineado::Multiple((l.max(1) as f32 / 240.0).clamp(0.25, 10.0)),
                Some((l, _)) if l < 0 => Interlineado::Exacto(tw(-(l as i32))),
                Some((l, _)) => Interlineado::Minimo(tw(l as i32)),
                None => Interlineado::Multiple(1.0),
            }),
            fondo: p.fondo,
            bordes: p.bordes,
            salto_antes: p.salto,
            con_siguiente: p.con_siguiente,
            juntas: p.juntas,
            tabs: p
                .tabs
                .iter()
                .map(|(pos, t)| {
                    (
                        *pos as f32 / 20.0,
                        match t {
                            1 => TipoTab::Centro,
                            2 => TipoTab::Derecha,
                            3 => TipoTab::Decimal,
                            _ => TipoTab::Izquierda,
                        },
                    )
                })
                .collect(),
            contextual: p.contextual,
        }
    }

    /// Lee los párrafos del rango de CP `[a, b)`.
    fn parrafos(&mut self, a: u32, b: u32) -> Vec<ParLeido> {
        let mut v = Vec::new();
        let mut pieza = 0usize;
        let mut cp = a;
        // Campos: (instrucción, índice en contenido donde empieza el resultado, estado: 0 instr, 1 resultado).
        let mut campos: Vec<(String, (usize, usize), u8)> = Vec::new();
        while cp < b {
            // Un párrafo: hasta 0x0D o 0x07.
            let ini = cp;
            let mut fin = cp;
            let mut celda = false;
            let mut fc_fin = 0u32;
            let mut prm_fin = 0u16;
            while fin < b {
                let Some((c, fc)) = self.caracter(fin, &mut pieza) else {
                    break;
                };
                fin += 1;
                if c == 0x0D || c == 0x07 {
                    celda = c == 0x07;
                    fc_fin = fc;
                    prm_fin = self.piezas.get(pieza).map(|p| p.prm).unwrap_or(0);
                    break;
                }
            }
            if fin == ini {
                break;
            }
            let (pap, directo) = self.pap_en(fc_fin, prm_fin);
            let car_par = self.estilo_chp(pap.istd, 0);
            let mut contenido: Vec<Linea> = Vec::new();
            let mut ult_marca = self.car_de(&car_par);
            let mut k = ini;
            let mut cache: HashMap<(usize, u16), EstiloCar> = HashMap::new();
            while k < fin {
                let Some((c, fc)) = self.caracter(k, &mut pieza) else {
                    break;
                };
                k += 1;
                let prm = self.piezas.get(pieza).map(|p| p.prm).unwrap_or(0);
                let idx = Self::buscar(&self.chpx, fc).unwrap_or(usize::MAX);
                let chp = self.chp_en(fc, pap.istd, prm);
                let e = if let Some(e) = cache.get(&(idx, prm)) {
                    e.clone()
                } else {
                    let e = self.car_de(&chp);
                    cache.insert((idx, prm), e.clone());
                    e
                };
                if c == 0x0D || c == 0x07 {
                    ult_marca = e;
                    break;
                }
                // Dentro de la instrucción de un campo: se guarda aparte.
                if let Some(cm) = campos.last_mut()
                    && cm.2 == 0
                    && c != 0x13
                    && c != 0x14
                    && c != 0x15
                {
                    if cm.0.len() < 2048
                        && let Some(ch) = char::from_u32(c as u32)
                    {
                        cm.0.push(ch);
                    }
                    continue;
                }
                match c {
                    0x13 => {
                        if campos.len() < 32 {
                            campos.push((String::new(), marca(&contenido), 0));
                        }
                    }
                    0x14 => {
                        if let Some(cm) = campos.last_mut() {
                            cm.2 = 1;
                            cm.1 = marca(&contenido);
                        }
                    }
                    0x15 => {
                        if let Some((instr, ini_r, estado)) = campos.pop() {
                            let i = instr.trim();
                            let m = i.to_ascii_uppercase();
                            if m.starts_with("HYPERLINK") {
                                let resto = i[9..].trim();
                                let ancla = resto.contains("\\l");
                                let url = resto.split('"').nth(1).map(String::from).unwrap_or_else(
                                    || resto.split_whitespace().next().unwrap_or("").to_string(),
                                );
                                let url = if ancla && !url.contains("://") {
                                    format!("#{url}")
                                } else {
                                    url
                                };
                                let dentro = separar(&mut contenido, ini_r);
                                if !url.is_empty() && !dentro.is_empty() {
                                    contenido.push(Linea::Enlace(url, dentro));
                                } else {
                                    contenido.extend(dentro);
                                }
                            } else if (m.starts_with("PAGE") && !m.starts_with("PAGEREF"))
                                || m.starts_with("NUMPAGES")
                            {
                                separar(&mut contenido, ini_r);
                                contenido.push(if m.starts_with("PAGE") {
                                    Linea::NumPagina(e.clone())
                                } else {
                                    Linea::NumPaginas(e.clone())
                                });
                            } else if estado == 0 {
                                // Campo sin resultado.
                            }
                        }
                    }
                    0x09 => contenido.push(Linea::Tab(e)),
                    0x0B => contenido.push(Linea::Salto),
                    0x0C => contenido.push(Linea::SaltoPagina),
                    0x0E => contenido.push(Linea::SaltoPagina),
                    0x01 if chp.especial || chp.pic.is_some() => {
                        if let Some(im) = chp.pic.and_then(|p| self.imagen(p)) {
                            contenido.push(Linea::Imagen(im));
                        }
                    }
                    0x01..=0x08 if chp.especial => {
                        if c == 0x02 {
                            // Llamada de nota automática.
                            let mut e2 = e.clone();
                            e2.vertical = 1;
                            empujar(&mut contenido, "*", &e2);
                        }
                    }
                    0x1E => empujar(&mut contenido, "\u{2011}", &e),
                    0x1F => {}
                    c if c < 0x20 => {}
                    c => {
                        let ch = if (0xD800..0xDC00).contains(&c) {
                            // Par sustituto.
                            if let Some((c2, _)) = self
                                .caracter(k, &mut pieza)
                                .filter(|(c2, _)| (0xDC00..0xE000).contains(c2))
                            {
                                k += 1;
                                char::from_u32(
                                    0x10000 + (((c as u32) - 0xD800) << 10) + (c2 as u32 - 0xDC00),
                                )
                            } else {
                                None
                            }
                        } else {
                            char::from_u32(c as u32)
                        };
                        if let Some(ch) = ch {
                            let mut buf = [0u8; 4];
                            empujar(&mut contenido, ch.encode_utf8(&mut buf), &e);
                        }
                    }
                }
            }
            // Campos abiertos al final del párrafo siguen en el siguiente: se recolocan.
            for cm in campos.iter_mut() {
                cm.1 = (0, 0);
            }
            let lista = if pap.ilfo > 0 {
                self.lfo
                    .get(pap.ilfo as usize - 1)
                    .and_then(|x| x.as_ref())
                    .map(|(i, _)| (*i, pap.ilvl))
            } else {
                None
            };
            let titulo = pap.nivel.filter(|n| *n < 6).map(|n| n + 1);
            let clase = Some(format!("{}", pap.istd));
            let par = Parrafo {
                estilo: self.estilo_par(&pap),
                car: ult_marca,
                contenido,
                titulo,
                lista,
                clase,
            };
            v.push(ParLeido {
                par,
                pap,
                celda,
                directo,
            });
            cp = fin;
            if v.len() > 2_000_000 {
                break;
            }
        }
        v
    }
}

fn empujar(o: &mut Vec<Linea>, s: &str, e: &EstiloCar) {
    if let Some(Linea::Texto(t, e0)) = o.last_mut()
        && e0 == e
    {
        t.push_str(s);
        return;
    }
    o.push(Linea::Texto(s.to_string(), e.clone()));
}

/// La definición de una fila (TAPX del párrafo de fin de fila).
struct DefFila {
    bordes: Vec<(
        f32,
        [Option<Borde>; 4],
        Option<bool>,
        Option<bool>,
        Vertical,
    )>,
    izquierda: f32,
    fondos: Vec<Option<Rgb>>,
    alto: Option<(f32, bool)>,
    alineacion: Option<Alineacion>,
    bordes_tabla: [Option<Borde>; 6],
    cabecera: bool,
}

fn def_fila(g: &[u8]) -> DefFila {
    let mut d = DefFila {
        bordes: Vec::new(),
        izquierda: 0.0,
        fondos: Vec::new(),
        alto: None,
        alineacion: None,
        bordes_tabla: [None; 6],
        cabecera: false,
    };
    let mut fondos3: Vec<Option<Rgb>> = Vec::new();
    let mut set_brc: Vec<(usize, usize, u8, Borde)> = Vec::new();
    for (s, o) in sprms(g) {
        match s {
            0xD608 => {
                let n = *o.first().unwrap_or(&0) as usize;
                let centros: Vec<i16> = (0..=n).filter_map(|k| i16_en(o, 1 + k * 2)).collect();
                if let Some(&c0) = centros.first() {
                    d.izquierda = c0 as f32 / 20.0;
                }
                let tc0 = 1 + (n + 1) * 2;
                d.bordes = (0..n)
                    .map(|k| {
                        let ancho = (centros.get(k + 1).copied().unwrap_or(0) as i32
                            - centros.get(k).copied().unwrap_or(0) as i32)
                            .max(0) as f32
                            / 20.0;
                        let tc = o.get(tc0 + k * 20..tc0 + k * 20 + 20);
                        let mut b = [None; 4];
                        let (mut hf, mut vf, mut va) = (None, None, Vertical::Arriba);
                        if let Some(tc) = tc {
                            let grf = u16::from_le_bytes([tc[0], tc[1]]);
                            if grf & 0x0001 != 0 {
                                hf = Some(true);
                            } else if grf & 0x0002 != 0 {
                                hf = Some(false);
                            }
                            if grf & 0x0040 != 0 {
                                vf = Some(true);
                            } else if grf & 0x0020 != 0 {
                                vf = Some(false);
                            }
                            va = match (grf >> 7) & 3 {
                                1 => Vertical::Centro,
                                2 => Vertical::Abajo,
                                _ => Vertical::Arriba,
                            };
                            b = [
                                brc80(&tc[4..8]),
                                brc80(&tc[8..12]),
                                brc80(&tc[12..16]),
                                brc80(&tc[16..20]),
                            ];
                        }
                        (ancho, b, hf, vf, va)
                    })
                    .collect();
            }
            0xD612 | 0xD616 | 0xD60C => {
                // Fondos de celda (SHD por celda); 0xD616/0xD60C siguen a partir de la 22/44.
                let desde = match s {
                    0xD612 => 0,
                    0xD616 => 22,
                    _ => 44,
                };
                let n = o.len() / 10;
                for k in 0..n {
                    let i = desde + k;
                    if fondos3.len() <= i {
                        fondos3.resize(i + 1, None);
                    }
                    fondos3[i] = shd(&o[k * 10..k * 10 + 10]);
                }
            }
            0xD609 => {
                // sprmTDefTableShd80: SHD80 de 2 bytes por celda.
                if d.fondos.is_empty() {
                    d.fondos = (0..o.len() / 2)
                        .map(|k| shd80(u16_en(o, k * 2).unwrap_or(0)))
                        .collect();
                }
            }
            0xD605 => {
                for k in 0..6 {
                    d.bordes_tabla[k] = o.get(k * 8..k * 8 + 8).and_then(brc);
                }
            }
            0xD613 => {
                for k in 0..6 {
                    d.bordes_tabla[k] = o.get(k * 4..k * 4 + 4).and_then(brc80);
                }
            }
            0xD62F => {
                // sprmTSetBrc: itcFirst, itcLim, lados, BRC.
                if o.len() >= 11
                    && let Some(b) = brc(&o[3..11])
                {
                    set_brc.push((o[0] as usize, o[1] as usize, o[2], b));
                }
            }
            0xD620 => {
                if o.len() >= 7
                    && let Some(b) = brc80(&o[3..7])
                {
                    set_brc.push((o[0] as usize, o[1] as usize, o[2], b));
                }
            }
            0x9407 => {
                let h = i16_en(o, 0).unwrap_or(0);
                if h != 0 {
                    d.alto = Some(((h as i32).unsigned_abs() as f32 / 20.0, h < 0));
                }
            }
            0x5400 | 0x548A => {
                d.alineacion = match u16_en(o, 0).unwrap_or(0) {
                    1 => Some(Alineacion::Centro),
                    2 => Some(Alineacion::Derecha),
                    _ => None,
                }
            }
            0x3404 => d.cabecera = o.first().copied().unwrap_or(0) != 0,
            _ => {}
        }
    }
    if !fondos3.is_empty() {
        d.fondos = fondos3;
    }
    for (a, b, lados, borde) in set_brc {
        for k in a..b.min(d.bordes.len()) {
            for (bit, lado) in [(1u8, 0usize), (2, 1), (4, 2), (8, 3)] {
                if lados & bit != 0 {
                    d.bordes[k].1[lado] = Some(borde);
                }
            }
        }
    }
    d
}

/// Agrupa los párrafos en tablas por sus marcas de celda.
fn agrupar(pars: Vec<ParLeido>, lector: &Lector) -> Vec<Bloque> {
    let _ = lector;
    let mut out = Vec::new();
    let mut filas: Vec<(DefFila, Vec<Vec<Bloque>>)> = Vec::new();
    let mut celdas: Vec<Vec<Bloque>> = Vec::new();
    let mut celda: Vec<Bloque> = Vec::new();
    let cerrar = |filas: &mut Vec<(DefFila, Vec<Vec<Bloque>>)>, out: &mut Vec<Bloque>| {
        if filas.is_empty() {
            return;
        }
        out.push(Bloque::Tabla(tabla_de(std::mem::take(filas))));
    };
    for p in pars {
        let en_tabla = p.pap.en_tabla || p.pap.prof > 0 || p.celda;
        if !en_tabla {
            if !celda.is_empty() || !celdas.is_empty() {
                // Tabla sin fin de fila: se cierra como pueda.
                if !celda.is_empty() {
                    celdas.push(std::mem::take(&mut celda));
                }
                filas.push((def_fila(&[]), std::mem::take(&mut celdas)));
            }
            cerrar(&mut filas, &mut out);
            out.push(Bloque::Parrafo(p.par));
            continue;
        }
        if p.celda && p.pap.ttp {
            // Fin de fila: el párrafo lleva la definición de la fila.
            if !celda.is_empty() {
                celdas.push(std::mem::take(&mut celda));
            }
            let d = def_fila(&p.directo);
            if filas.len() < 50_000 {
                filas.push((d, std::mem::take(&mut celdas)));
            }
            continue;
        }
        let mut par = p.par;
        par.titulo = None;
        celda.push(Bloque::Parrafo(par));
        if p.celda && celdas.len() < 1000 {
            celdas.push(std::mem::take(&mut celda));
        }
    }
    if !celda.is_empty() {
        celdas.push(celda);
    }
    if !celdas.is_empty() {
        filas.push((def_fila(&[]), celdas));
    }
    cerrar(&mut filas, &mut out);
    out
}

fn tabla_de(filas: Vec<(DefFila, Vec<Vec<Bloque>>)>) -> Tabla {
    // Rejilla común: los bordes de celda de todas las filas.
    let mut limites: Vec<f32> = Vec::new();
    for (d, cs) in &filas {
        let mut x = d.izquierda;
        limites.push(x);
        for k in 0..cs.len().max(d.bordes.len()) {
            x += d.bordes.get(k).map(|b| b.0).unwrap_or(72.0).max(1.0);
            limites.push(x);
        }
    }
    limites.sort_by(f32::total_cmp);
    limites.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    limites.truncate(1025);
    let col_de = |x: f32| {
        limites
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0)
    };
    let mut t = Tabla {
        anchos: limites.windows(2).map(|w| w[1] - w[0]).collect(),
        ..Default::default()
    };
    if let Some((d, _)) = filas.first() {
        t.alineacion = d.alineacion;
        t.sangria = (d.izquierda + 5.4).clamp(-200.0, 600.0);
    }
    for (d, cs) in filas {
        let mut fila = Fila {
            alto: d.alto,
            cabecera: d.cabecera,
            celdas: Vec::new(),
        };
        let mut x = d.izquierda;
        let mut col_prev = col_de(x);
        for (k, bloques) in cs.into_iter().enumerate() {
            let def =
                d.bordes
                    .get(k)
                    .cloned()
                    .unwrap_or((72.0, [None; 4], None, None, Vertical::Arriba));
            x += def.0.max(1.0);
            let col = col_de(x);
            let span = col.saturating_sub(col_prev).max(1) as u32;
            col_prev = col;
            let mut bordes = def.1;
            for (lado, tb) in [(0usize, 0usize), (1, 1), (2, 2), (3, 3)] {
                if bordes[lado].is_none() {
                    bordes[lado] = d.bordes_tabla[tb];
                }
            }
            if def.2 == Some(false)
                && let Some(ant) = fila.celdas.last_mut()
            {
                ant.columnas += span;
                continue;
            }
            fila.celdas.push(Celda {
                columnas: span,
                combinar_v: def.3,
                bloques: if def.3 == Some(false) {
                    Vec::new()
                } else {
                    bloques
                },
                fondo: d.fondos.get(k).copied().flatten(),
                bordes,
                vertical: def.4,
                margenes: None,
            });
        }
        t.filas.push(fila);
    }
    t
}

fn sep(g: &[u8], pg: &mut Pagina) {
    for (s, o) in sprms(g) {
        let w = || u16_en(o, 0).unwrap_or(0) as f32 / 20.0;
        let i = || i16_en(o, 0).unwrap_or(0) as f32 / 20.0;
        match s {
            0xB01F => pg.ancho = w().clamp(72.0, 1584.0),
            0xB020 => pg.alto = w().clamp(72.0, 1584.0),
            0xB021 => pg.margenes[3] = w().clamp(0.0, 600.0),
            0xB022 => pg.margenes[1] = w().clamp(0.0, 600.0),
            0x9023 => pg.margenes[0] = i().abs().clamp(0.0, 600.0),
            0x9024 => pg.margenes[2] = i().abs().clamp(0.0, 600.0),
            0xB017 => pg.dist_cabecera = w().clamp(0.0, 600.0),
            0xB018 => pg.dist_pie = w().clamp(0.0, 600.0),
            0x500B => pg.columnas = (u16_en(o, 0).unwrap_or(0) as u32 + 1).clamp(1, 10),
            _ => {}
        }
    }
}

/// `.doc` (Word 97-2003) a documento de flujo.
pub fn doc_a_doc(bytes: &[u8]) -> Result<Doc, String> {
    let cfb = Cfb::abrir(bytes)?;
    let wd = cfb
        .flujo("WordDocument")?
        .ok_or("no es un documento de Word (falta WordDocument)")?;
    if u16_en(&wd, 0) != Some(0xA5EC) {
        return Err("FIB de Word dañada".into());
    }
    let nfib = u16_en(&wd, 2).unwrap_or(0);
    if nfib < 101 {
        return Err("Word 6/95 no está admitido (solo Word 97-2003)".into());
    }
    let flags = u16_en(&wd, 0x0A).unwrap_or(0);
    if flags & 0x0100 != 0 {
        return Err("el documento de Word está cifrado".into());
    }
    let nombre_tabla = if flags & 0x0200 != 0 {
        "1Table"
    } else {
        "0Table"
    };
    let tabla = cfb
        .flujo(nombre_tabla)?
        .ok_or("falta el flujo de tabla del .doc")?;
    let datos = cfb.flujo("Data").ok().flatten();
    let fib = wd.get(..wd.len().min(2048)).unwrap_or(&[]).to_vec();
    let csw = u16_en(&fib, 32).unwrap_or(0) as usize;
    let lw = 34 + csw * 2 + 2;
    let ccp = |k: usize| i32_en(&fib, lw + k * 4).unwrap_or(0).max(0) as u32;
    let (ccp_text, ccp_ftn, ccp_hdd) = (ccp(3), ccp(4), ccp(5));

    let mut l = Lector {
        wd: &wd,
        tabla: &tabla,
        datos,
        piezas: Vec::new(),
        prc: Vec::new(),
        chpx: Vec::new(),
        papx: Vec::new(),
        estilos: Vec::new(),
        fuente_def: 0,
        fuentes: Vec::new(),
        listas: Vec::new(),
        lfo: Vec::new(),
        cache_estilo_chp: HashMap::new(),
        cache_estilo_pap: HashMap::new(),
    };
    // CLX: Prc* y Pcdt.
    let (fc_clx, lcb_clx) = Lector::fc_lcb(&fib, 33).ok_or("FIB sin CLX")?;
    let clx = l.trozo(fc_clx, lcb_clx);
    let mut i = 0usize;
    while i < clx.len() {
        match clx[i] {
            1 => {
                let cb = u16_en(clx, i + 1).unwrap_or(0) as usize;
                l.prc
                    .push(clx.get(i + 3..i + 3 + cb).unwrap_or(&[]).to_vec());
                i += 3 + cb;
            }
            2 => {
                let lcb = u32_en(clx, i + 1).unwrap_or(0) as usize;
                let plc = clx.get(i + 5..(i + 5 + lcb).min(clx.len())).unwrap_or(&[]);
                let n = plc.len().saturating_sub(4) / 12;
                for k in 0..n {
                    let (Some(c0), Some(c1)) = (u32_en(plc, k * 4), u32_en(plc, k * 4 + 4)) else {
                        break;
                    };
                    let pcd = (n + 1) * 4 + k * 8;
                    let fc_raw = u32_en(plc, pcd + 2).unwrap_or(0);
                    let prm = u16_en(plc, pcd + 6).unwrap_or(0);
                    let comprimida = fc_raw & 0x4000_0000 != 0;
                    let fc = if comprimida {
                        (fc_raw & !0x4000_0000) / 2
                    } else {
                        fc_raw
                    };
                    if c1 > c0 {
                        l.piezas.push(Pieza {
                            cp0: c0,
                            cp1: c1,
                            fc,
                            comprimida,
                            prm,
                        });
                    }
                }
                break;
            }
            _ => break,
        }
    }
    l.piezas.sort_by_key(|p| p.cp0);
    if l.piezas.is_empty() {
        return Err("el .doc no tiene tabla de piezas".into());
    }
    // Estilos, fuentes, formato y listas.
    if let Some((fc, lcb)) = Lector::fc_lcb(&fib, 1) {
        let (e, f) = leer_estilos(l.trozo(fc, lcb));
        l.estilos = e;
        l.fuente_def = f;
    }
    l.leer_fuentes(&fib);
    if let Some((fc, lcb)) = Lector::fc_lcb(&fib, 12) {
        l.chpx = l.fkps(fc, lcb, false);
    }
    if let Some((fc, lcb)) = Lector::fc_lcb(&fib, 13) {
        l.papx = l.fkps(fc, lcb, true);
    }
    l.leer_listas(&fib);

    let total = ccp_text.min(MAX_CP as u32);
    let pars = l.parrafos(0, total);
    let mut doc = Doc {
        bloques: agrupar(pars, &l),
        ..Default::default()
    };
    // Sección: la primera.
    let mut pg = Pagina {
        ancho: 612.0,
        alto: 792.0,
        margenes: [72.0, 90.0, 72.0, 90.0],
        ..Default::default()
    };
    if let Some((fc, lcb)) = Lector::fc_lcb(&fib, 6)
        && lcb >= 16
    {
        let plc = l.trozo(fc, lcb);
        let n = (plc.len() - 4) / 16;
        if n > 0
            && let Some(fc_sepx) = i32_en(plc, (n + 1) * 4 + 2)
            && fc_sepx > 0
            && let Some(cb) = i16_en(&wd, fc_sepx as usize)
        {
            let g = wd
                .get(
                    fc_sepx as usize + 2..(fc_sepx as usize + 2 + cb.max(0) as usize).min(wd.len()),
                )
                .unwrap_or(&[]);
            sep(g, &mut pg);
        }
    }
    // Cabecera y pie (historias de la primera sección: impar).
    if ccp_hdd > 0
        && let Some((fc, lcb)) = Lector::fc_lcb(&fib, 11)
    {
        let plc = l.trozo(fc, lcb).to_vec();
        let cps: Vec<u32> = (0..plc.len() / 4)
            .filter_map(|k| u32_en(&plc, k * 4))
            .collect();
        let base = ccp_text + ccp_ftn;
        let historia = |l: &mut Lector, k: usize| -> Vec<Bloque> {
            let (Some(&a), Some(&b)) = (cps.get(k), cps.get(k + 1)) else {
                return Vec::new();
            };
            if b <= a || b > ccp_hdd {
                return Vec::new();
            }
            let mut pars = l.parrafos(base + a, base + b);
            // El último párrafo de cada historia es una marca de guarda vacía.
            if pars.len() > 1 && pars.last().is_some_and(|p| p.par.contenido.is_empty()) {
                pars.pop();
            }
            if pars.iter().all(|p| p.par.contenido.is_empty()) {
                return Vec::new();
            }
            agrupar(pars, l)
        };
        let cab = historia(&mut l, 7);
        let cab = if cab.is_empty() {
            historia(&mut l, 10)
        } else {
            cab
        };
        let pie = historia(&mut l, 9);
        let pie = if pie.is_empty() {
            historia(&mut l, 11)
        } else {
            pie
        };
        pg.cabecera = cab;
        pg.pie = pie;
    }
    doc.pagina = pg;
    doc.listas = std::mem::take(&mut l.listas);
    // Lo de por defecto: el estilo Normal.
    let normal = l.estilo_chp(0, 0);
    doc.car = l.car_de(&normal);
    Ok(doc)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sprms_cortados() {
        let g = [0x35, 0x08, 0x01, 0x43, 0x4A, 0x18, 0x00, 0x08, 0xD6, 0xFF];
        let v = sprms(&g);
        assert_eq!(v.len(), 2);
        for n in 0..g.len() {
            let _ = sprms(&g[..n]);
        }
    }

    #[test]
    fn basura_no_entra_en_panico() {
        assert!(doc_a_doc(b"no es un doc").is_err());
        let mut v = pixpin_hojas::cfb::FIRMA.to_vec();
        v.extend(std::iter::repeat_n(0xFFu8, 4000));
        assert!(doc_a_doc(&v).is_err());
    }
}
