//! **Las rayas de un sombreado con patrón** (ANSI31, BRICK…): cada familia de líneas del patrón
//! (ángulo, punto base, desplazamiento entre líneas y trazos) se corta con el contorno por la
//! regla par-impar —las islas quedan sin rayar— y cada trozo se raya con sus trazos. Las
//! familias ya vienen giradas y escaladas en el sombreado (es lo que guarda el DXF).

use acadrust::entities::hatch::HatchPatternLine;

use crate::geom::Camino;

/// Las rayas del patrón dentro de los `anillos` (en el sistema del sombreado). `None` si
/// saldrían más de `max` trozos (un patrón diminuto para su contorno: se rellena).
pub fn rayas(
    anillos: &[Vec<[f64; 2]>],
    familias: &[HatchPatternLine],
    max: usize,
) -> Option<Camino> {
    let mut c = Camino::nuevo();
    let mut cuenta = 0usize;
    for f in familias {
        let (s, k) = f.angle.sin_cos();
        let d = [k, s];
        let n = [-s, k];
        let b = [f.base_point.x, f.base_point.y];
        let mut sep = f.offset.x * n[0] + f.offset.y * n[1];
        let mut corre = f.offset.x * d[0] + f.offset.y * d[1];
        if !sep.is_finite() || sep.abs() < 1e-12 {
            continue;
        }
        if sep < 0.0 {
            sep = -sep;
            corre = -corre;
        }
        // Los anillos en el sistema de la familia: u a lo largo, v de través.
        let locales: Vec<Vec<[f64; 2]>> = anillos
            .iter()
            .map(|a| {
                a.iter()
                    .map(|p| {
                        let q = [p[0] - b[0], p[1] - b[1]];
                        [q[0] * d[0] + q[1] * d[1], q[0] * n[0] + q[1] * n[1]]
                    })
                    .collect()
            })
            .collect();
        let (mut v0, mut v1) = (f64::MAX, f64::MIN);
        for a in &locales {
            for p in a {
                v0 = v0.min(p[1]);
                v1 = v1.max(p[1]);
            }
        }
        if v0 > v1 {
            continue;
        }
        let (k0, k1) = ((v0 / sep).ceil() as i64, (v1 / sep).floor() as i64);
        if k1 - k0 > max as i64 {
            return None;
        }
        let total: f64 = f.dash_lengths.iter().map(|x| x.abs()).sum();
        let con_trazos = f.dash_lengths.len() >= 2 && total > 0.0;
        let punto = total.max(sep) * 2e-3;
        let mut cortes: Vec<f64> = Vec::new();
        for kk in k0..=k1 {
            let v = kk as f64 * sep;
            cortes.clear();
            for a in &locales {
                let m = a.len();
                for i in 0..m {
                    let (p, q) = (a[i], a[(i + 1) % m]);
                    if (p[1] > v) != (q[1] > v) {
                        let t = (v - p[1]) / (q[1] - p[1]);
                        cortes.push(p[0] + t * (q[0] - p[0]));
                    }
                }
            }
            cortes.sort_by(f64::total_cmp);
            let a_mundo = |u: f64| [b[0] + d[0] * u + n[0] * v, b[1] + d[1] * u + n[1] * v];
            for par in cortes.chunks_exact(2) {
                let (u0, u1) = (par[0], par[1]);
                if u1 - u0 < 1e-12 {
                    continue;
                }
                if !con_trazos {
                    c.mover(a_mundo(u0));
                    c.linea(a_mundo(u1));
                    cuenta += 1;
                } else {
                    // Donde cae u0 dentro del patrón (que empieza en el origen de esta línea).
                    let origen = kk as f64 * corre;
                    let mut pos = (u0 - origen).rem_euclid(total);
                    let mut i = 0;
                    for _ in 0..f.dash_lengths.len() * 2 {
                        let l = f.dash_lengths[i].abs();
                        if pos < l || (l == 0.0 && pos <= 0.0) {
                            break;
                        }
                        pos -= l;
                        i = (i + 1) % f.dash_lengths.len();
                    }
                    let mut u = u0;
                    while u < u1 {
                        let l = f.dash_lengths[i];
                        let largo = (l.abs() - pos).max(0.0);
                        let fin = (u + largo).min(u1);
                        if l > 0.0 && fin > u {
                            c.mover(a_mundo(u));
                            c.linea(a_mundo(fin));
                            cuenta += 1;
                        } else if l == 0.0 {
                            c.mover(a_mundo(u));
                            c.linea(a_mundo((u + punto).min(u1)));
                            cuenta += 1;
                        }
                        u = if largo > 0.0 {
                            fin
                        } else {
                            u + 1e-12_f64.max(punto * 1e-3)
                        };
                        pos = 0.0;
                        i = (i + 1) % f.dash_lengths.len();
                        if cuenta > max {
                            return None;
                        }
                    }
                }
                if cuenta > max {
                    return None;
                }
            }
        }
    }
    Some(c)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use acadrust::types::Vector2;

    fn familia(angulo: f64, sep: f64, trazos: Vec<f64>) -> HatchPatternLine {
        HatchPatternLine {
            angle: angulo,
            base_point: Vector2::new(0.0, 0.0),
            offset: Vector2::new(0.0, sep),
            dash_lengths: trazos,
        }
    }

    #[test]
    fn el_hueco_se_queda_sin_rayas() {
        let fuera = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let dentro = vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]];
        let c = rayas(&[fuera, dentro], &[familia(0.0, 1.0, vec![])], 1000).unwrap();
        let polis = c.polilineas(1e-6);
        // La línea y = 5 va partida en dos: de 0 a 4 y de 6 a 10.
        let en5: Vec<_> = polis
            .iter()
            .filter(|(p, _)| (p[0][1] - 5.0).abs() < 1e-9)
            .collect();
        assert_eq!(en5.len(), 2);
        assert!(polis.iter().all(|(p, _)| !(p[0][0] > 4.0 + 1e-9
            && p[0][0] < 6.0 - 1e-9
            && (p[0][1] - 5.0).abs() < 1e-9)));
        // Un patrón demasiado fino no se raya.
        assert!(
            rayas(
                &[vec![[0.0, 0.0], [1e6, 0.0], [1e6, 1e6]]],
                &[familia(0.0, 1e-3, vec![])],
                1000
            )
            .is_none()
        );
    }

    #[test]
    fn los_trazos_dejan_huecos() {
        let c = rayas(
            &[vec![[0.0, -0.5], [10.0, -0.5], [10.0, 0.5], [0.0, 0.5]]],
            &[familia(0.0, 1.0, vec![2.0, -1.0])],
            1000,
        )
        .unwrap();
        let n = c.polilineas(1e-6).len();
        assert_eq!(n, 4);
    }
}
