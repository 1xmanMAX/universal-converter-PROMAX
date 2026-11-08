//! **Aligerar una letra TrueType antes de incrustarla.** No se renumeran los glifos (eso obliga
//! a rehacer `cmap`, `hmtx`, `GPOS`…): se **vacían** los que no se usan en `glyf` y se rehace
//! `loca`. El archivo sigue siendo la misma letra para el navegador —mismo `cmap`, mismas
//! métricas— pero sin los perfiles que no se pintan, que es casi todo su peso.
//!
//! Se quita `GSUB` (y `morx`): con los glifos vacíos una ligadura «fi» saldría en blanco, y el
//! escritor de PDF tampoco sustituye nada (pinta glifo a glifo por el `cmap`), así que la página
//! web queda igual que el PDF. Una letra CFF (`OTTO`) o una colección se dejan como están.

fn u16_en(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]))
}

fn u32_en(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*d.get(i)?, *d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?]))
}

fn suma(d: &[u8]) -> u32 {
    let mut s = 0u32;
    for c in d.chunks(4) {
        let mut b = [0u8; 4];
        b[..c.len()].copy_from_slice(c);
        s = s.wrapping_add(u32::from_be_bytes(b));
    }
    s
}

/// La letra con solo los glifos `usados` (y los que estos componen). `None` si no es una
/// TrueType sencilla o algo no cuadra (entonces se incrusta entera).
pub fn recortar(datos: &[u8], usados: &[u16]) -> Option<Vec<u8>> {
    let version = u32_en(datos, 0)?;
    if version != 0x0001_0000 && version != 0x7472_7565 {
        return None;
    }
    let n = u16_en(datos, 4)? as usize;
    let mut tablas: Vec<([u8; 4], usize, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        let r = 12 + i * 16;
        let tag: [u8; 4] = datos.get(r..r + 4)?.try_into().ok()?;
        let off = u32_en(datos, r + 8)? as usize;
        let len = u32_en(datos, r + 12)? as usize;
        if off.checked_add(len)? > datos.len() {
            return None;
        }
        tablas.push((tag, off, len));
    }
    let tabla = |t: &[u8; 4]| tablas.iter().find(|x| &x.0 == t).map(|x| &datos[x.1..x.1 + x.2]);
    let head = tabla(b"head")?;
    let maxp = tabla(b"maxp")?;
    let loca = tabla(b"loca")?;
    let glyf = tabla(b"glyf")?;
    let largo = u16_en(head, 50)? != 0;
    let num_glifos = u16_en(maxp, 4)? as usize;
    let pos = |g: usize| -> Option<(usize, usize)> {
        let (a, b) = if largo {
            (u32_en(loca, g * 4)? as usize, u32_en(loca, g * 4 + 4)? as usize)
        } else {
            (u16_en(loca, g * 2)? as usize * 2, u16_en(loca, g * 2 + 2)? as usize * 2)
        };
        if a > b || b > glyf.len() { None } else { Some((a, b)) }
    };
    // Los usados y, por los compuestos, sus piezas.
    let mut quedan = vec![false; num_glifos];
    let mut pila: Vec<usize> = std::iter::once(0).chain(usados.iter().map(|&g| g as usize)).filter(|&g| g < num_glifos).collect();
    while let Some(g) = pila.pop() {
        if quedan[g] {
            continue;
        }
        quedan[g] = true;
        let (a, b) = pos(g)?;
        if b - a < 10 {
            continue;
        }
        let gl = &glyf[a..b];
        if (u16_en(gl, 0)? as i16) >= 0 {
            continue;
        }
        let mut i = 10;
        loop {
            let banderas = u16_en(gl, i)?;
            let pieza = u16_en(gl, i + 2)? as usize;
            if pieza < num_glifos {
                pila.push(pieza);
            }
            i += 4 + if banderas & 0x0001 != 0 { 4 } else { 2 };
            if banderas & 0x0008 != 0 {
                i += 2;
            } else if banderas & 0x0040 != 0 {
                i += 4;
            } else if banderas & 0x0080 != 0 {
                i += 8;
            }
            if banderas & 0x0020 == 0 {
                break;
            }
        }
    }
    let mut nuevo_glyf = Vec::with_capacity(glyf.len() / 4);
    let mut nueva_loca = Vec::with_capacity((num_glifos + 1) * 4);
    for g in 0..num_glifos {
        nueva_loca.extend_from_slice(&(nuevo_glyf.len() as u32).to_be_bytes());
        if quedan[g] {
            let (a, b) = pos(g)?;
            nuevo_glyf.extend_from_slice(&glyf[a..b]);
            while nuevo_glyf.len() % 4 != 0 {
                nuevo_glyf.push(0);
            }
        }
    }
    nueva_loca.extend_from_slice(&(nuevo_glyf.len() as u32).to_be_bytes());
    let mut nueva_head = head.to_vec();
    nueva_head[50] = 0;
    nueva_head[51] = 1;
    nueva_head[8..12].copy_from_slice(&[0, 0, 0, 0]);

    let fuera: [&[u8; 4]; 5] = [b"GSUB", b"morx", b"mort", b"DSIG", b"hdmx"];
    let mut salen: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for (tag, off, len) in &tablas {
        if fuera.contains(&tag) {
            continue;
        }
        let d = match tag {
            b"glyf" => std::mem::take(&mut nuevo_glyf),
            b"loca" => std::mem::take(&mut nueva_loca),
            b"head" => nueva_head.clone(),
            _ => datos[*off..*off + *len].to_vec(),
        };
        salen.push((*tag, d));
    }
    salen.sort_by(|a, b| a.0.cmp(&b.0));
    let nt = salen.len();
    let mut pot = 1usize;
    let mut sel = 0u16;
    while pot * 2 <= nt {
        pot *= 2;
        sel += 1;
    }
    let mut o = Vec::with_capacity(12 + nt * 16 + salen.iter().map(|x| x.1.len() + 3).sum::<usize>());
    o.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    o.extend_from_slice(&(nt as u16).to_be_bytes());
    o.extend_from_slice(&((pot * 16) as u16).to_be_bytes());
    o.extend_from_slice(&sel.to_be_bytes());
    o.extend_from_slice(&((nt * 16 - pot * 16) as u16).to_be_bytes());
    let mut off = 12 + nt * 16;
    let mut pos_head = None;
    for (tag, d) in &salen {
        o.extend_from_slice(tag);
        o.extend_from_slice(&suma(d).to_be_bytes());
        o.extend_from_slice(&(off as u32).to_be_bytes());
        o.extend_from_slice(&(d.len() as u32).to_be_bytes());
        if tag == b"head" {
            pos_head = Some(off);
        }
        off += (d.len() + 3) & !3;
    }
    for (_, d) in &salen {
        o.extend_from_slice(d);
        while o.len() % 4 != 0 {
            o.push(0);
        }
    }
    if let Some(h) = pos_head {
        let ajuste = 0xB1B0_AFBAu32.wrapping_sub(suma(&o));
        o[h + 8..h + 12].copy_from_slice(&ajuste.to_be_bytes());
    }
    Some(o)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ucx_fuentes::{Letra, Libreria};

    #[test]
    fn la_letra_recortada_pesa_menos_y_sigue_leyendose() {
        let lib = Libreria::nueva(false);
        let e = lib.elegir(&Letra::nueva("Calibri", 11.0));
        let cara = lib.cara(e.cara);
        let gids: Vec<u16> = "Hola".chars().filter_map(|c| cara.glifo(c).map(|g| g.0)).collect();
        let r = recortar(cara.datos, &gids).expect("TrueType");
        assert!(r.len() < cara.datos.len() / 2, "{} vs {}", r.len(), cara.datos.len());
        // La recortada se vuelve a leer y conserva el glifo de la «H».
        let l2 = Libreria::nueva(false);
        let i = l2.agregar(r)[0];
        let c2 = l2.cara(i);
        assert_eq!(c2.glifo('H').map(|g| g.0), cara.glifo('H').map(|g| g.0));
        assert_eq!(suma(&[0, 0, 0, 1, 0, 0, 0, 2]), 3);
    }
}
