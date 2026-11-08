//! **Geometría del plano**: la matriz afín (la de PixPin, `convertir::Afin`), los caminos con
//! curvas de Bézier (arcos, círculos, elipses y *bulges* se quedan curvas, no se trocean), el
//! troceado cuando hace falta (rayas de un tipo de línea, sombreados con patrón) y las splines.

use std::f64::consts::{FRAC_PI_2, TAU};

/// Una matriz afín 3D (3x4, por filas) en `f64` (la de PixPin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Afin {
    pub m: [[f64; 4]; 3],
}

impl Afin {
    pub const IDENTIDAD: Afin = Afin {
        m: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
    };

    pub fn traslacion(x: f64, y: f64, z: f64) -> Afin {
        let mut a = Afin::IDENTIDAD;
        a.m[0][3] = x;
        a.m[1][3] = y;
        a.m[2][3] = z;
        a
    }

    pub fn giro_z(ang: f64) -> Afin {
        let (s, c) = ang.sin_cos();
        Afin {
            m: [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]],
        }
    }

    pub fn escala(x: f64, y: f64, z: f64) -> Afin {
        Afin {
            m: [[x, 0., 0., 0.], [0., y, 0., 0.], [0., 0., z, 0.]],
        }
    }

    /// `self · o` (primero `o`).
    pub fn por(&self, o: &Afin) -> Afin {
        let mut r = Afin::IDENTIDAD;
        for i in 0..3 {
            for j in 0..4 {
                let mut v = if j == 3 { self.m[i][3] } else { 0.0 };
                for k in 0..3 {
                    v += self.m[i][k] * o.m[k][j];
                }
                r.m[i][j] = v;
            }
        }
        r
    }

    pub fn punto(&self, x: f64, y: f64, z: f64) -> [f64; 2] {
        [
            self.m[0][0] * x + self.m[0][1] * y + self.m[0][2] * z + self.m[0][3],
            self.m[1][0] * x + self.m[1][1] * y + self.m[1][2] * z + self.m[1][3],
        ]
    }

    pub fn p2(&self, p: [f64; 2]) -> [f64; 2] {
        self.punto(p[0], p[1], 0.0)
    }

    /// Cuánto agranda (para grosores y anchos).
    pub fn escala_media(&self) -> f64 {
        let a = (self.m[0][0] * self.m[0][0] + self.m[1][0] * self.m[1][0]).sqrt();
        let b = (self.m[0][1] * self.m[0][1] + self.m[1][1] * self.m[1][1]).sqrt();
        ((a * b).sqrt()).max(1e-300)
    }

    /// Lo plano (2D) de la matriz: `[a, b, c, d, e, f]` con x' = a·x + c·y + e, y' = b·x + d·y + f
    /// (el orden de `Elemento::Grupo`), con la z fija en `z`.
    pub fn plano(&self, z: f64) -> [f64; 6] {
        [
            self.m[0][0],
            self.m[1][0],
            self.m[0][1],
            self.m[1][1],
            self.m[0][2] * z + self.m[0][3],
            self.m[1][2] * z + self.m[1][3],
        ]
    }
}

/// Una afín plana `[a, b, c, d, e, f]` (como `Elemento::Grupo`).
pub type Plana = [f64; 6];

pub fn plana_por(p: &Plana, q: &Plana) -> Plana {
    [
        p[0] * q[0] + p[2] * q[1],
        p[1] * q[0] + p[3] * q[1],
        p[0] * q[2] + p[2] * q[3],
        p[1] * q[2] + p[3] * q[3],
        p[0] * q[4] + p[2] * q[5] + p[4],
        p[1] * q[4] + p[3] * q[5] + p[5],
    ]
}

pub fn plana_punto(p: &Plana, q: [f64; 2]) -> [f64; 2] {
    [
        p[0] * q[0] + p[2] * q[1] + p[4],
        p[1] * q[0] + p[3] * q[1] + p[5],
    ]
}

/// Una orden de un camino.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Orden {
    Mover([f64; 2]),
    Linea([f64; 2]),
    Curva([f64; 2], [f64; 2], [f64; 2]),
    Cerrar,
}

/// Un camino: una o varias figuras (cada una empieza con `Mover`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Camino {
    pub o: Vec<Orden>,
}

impl Camino {
    pub fn nuevo() -> Camino {
        Camino { o: Vec::new() }
    }
    pub fn vacio(&self) -> bool {
        self.o.len() < 2
    }
    pub fn mover(&mut self, p: [f64; 2]) {
        self.o.push(Orden::Mover(p));
    }
    pub fn linea(&mut self, p: [f64; 2]) {
        self.o.push(Orden::Linea(p));
    }
    pub fn curva(&mut self, a: [f64; 2], b: [f64; 2], c: [f64; 2]) {
        self.o.push(Orden::Curva(a, b, c));
    }
    pub fn cerrar(&mut self) {
        self.o.push(Orden::Cerrar);
    }
    /// Una polilínea (sin cerrar).
    pub fn polilinea(pts: &[[f64; 2]]) -> Camino {
        let mut c = Camino::nuevo();
        if let Some(p) = pts.first() {
            c.mover(*p);
            for q in &pts[1..] {
                c.linea(*q);
            }
        }
        c
    }
    pub fn anadir(&mut self, otro: &Camino) {
        self.o.extend_from_slice(&otro.o);
    }

    /// El camino llevado por `m` (una afín conserva las Bézier).
    pub fn transformar(&self, m: &Afin, z: f64) -> Camino {
        let t = |p: [f64; 2]| m.punto(p[0], p[1], z);
        Camino {
            o: self
                .o
                .iter()
                .map(|o| match *o {
                    Orden::Mover(p) => Orden::Mover(t(p)),
                    Orden::Linea(p) => Orden::Linea(t(p)),
                    Orden::Curva(a, b, c) => Orden::Curva(t(a), t(b), t(c)),
                    Orden::Cerrar => Orden::Cerrar,
                })
                .collect(),
        }
    }

    /// La caja `[x0, y0, x1, y1]` (de los puntos de control: basta para recortar y encuadrar).
    pub fn caja(&self) -> Option<[f64; 4]> {
        let mut c = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut ver = |p: &[f64; 2]| {
            c[0] = c[0].min(p[0]);
            c[1] = c[1].min(p[1]);
            c[2] = c[2].max(p[0]);
            c[3] = c[3].max(p[1]);
        };
        for o in &self.o {
            match o {
                Orden::Mover(p) | Orden::Linea(p) => ver(p),
                Orden::Curva(a, b, p) => {
                    ver(a);
                    ver(b);
                    ver(p);
                }
                Orden::Cerrar => {}
            }
        }
        (c[0] <= c[2]
            && c[0].is_finite()
            && c[2].is_finite()
            && c[1].is_finite()
            && c[3].is_finite())
        .then_some(c)
    }

    /// Las figuras como polilíneas (las curvas troceadas con error de cuerda `tol`); la segunda
    /// parte dice si la figura va cerrada.
    pub fn polilineas(&self, tol: f64) -> Vec<(Vec<[f64; 2]>, bool)> {
        let mut v: Vec<(Vec<[f64; 2]>, bool)> = Vec::new();
        let mut actual: Vec<[f64; 2]> = Vec::new();
        let mut cerrada = false;
        for o in &self.o {
            match *o {
                Orden::Mover(p) => {
                    if actual.len() >= 2 {
                        v.push((std::mem::take(&mut actual), cerrada));
                    }
                    actual.clear();
                    cerrada = false;
                    actual.push(p);
                }
                Orden::Linea(p) => actual.push(p),
                Orden::Curva(a, b, c) => {
                    let p0 = *actual.last().unwrap_or(&a);
                    trocear_bezier(p0, a, b, c, tol, &mut actual);
                }
                Orden::Cerrar => {
                    if let (Some(a), Some(b)) = (actual.first().copied(), actual.last().copied())
                        && a != b
                    {
                        actual.push(a);
                    }
                    cerrada = true;
                }
            }
        }
        if actual.len() >= 2 {
            v.push((actual, cerrada));
        }
        v
    }
}

/// Trocea una Bézier cúbica (sin el primer punto).
pub fn trocear_bezier(
    p0: [f64; 2],
    p1: [f64; 2],
    p2: [f64; 2],
    p3: [f64; 2],
    tol: f64,
    salida: &mut Vec<[f64; 2]>,
) {
    let d = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let largo = d(p0, p1) + d(p1, p2) + d(p2, p3);
    let tol = tol.max(largo * 1e-4).max(1e-12);
    let n = ((largo / tol).sqrt() * 0.6).ceil().clamp(1.0, 64.0) as usize;
    for i in 1..=n {
        let t = i as f64 / n as f64;
        let u = 1.0 - t;
        let (a, b, c, e) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        salida.push([
            a * p0[0] + b * p1[0] + c * p2[0] + e * p3[0],
            a * p0[1] + b * p1[1] + c * p2[1] + e * p3[1],
        ]);
    }
}

/// Añade a `c` un arco de circunferencia en Bézier (un trozo por cuarto de vuelta como mucho),
/// de `a0` con `barrido` (radianes, positivo = contra reloj). Si `mover`, empieza con `Mover`;
/// si no, con `Linea` hasta el inicio (salvo que ya esté ahí).
pub fn arco_bezier(c: &mut Camino, centro: [f64; 2], r: f64, a0: f64, barrido: f64, mover: bool) {
    elipse_bezier(c, centro, [r, 0.0], 1.0, a0, barrido, mover)
}

/// Un arco de elipse en Bézier: centro, semieje mayor (vector), razón del menor, parámetro de
/// inicio y barrido (radianes del parámetro).
pub fn elipse_bezier(
    c: &mut Camino,
    centro: [f64; 2],
    mayor: [f64; 2],
    razon: f64,
    t0: f64,
    barrido: f64,
    mover: bool,
) {
    let menor = [-mayor[1] * razon, mayor[0] * razon];
    let pt = |t: f64| {
        let (s, k) = t.sin_cos();
        [
            centro[0] + mayor[0] * k + menor[0] * s,
            centro[1] + mayor[1] * k + menor[1] * s,
        ]
    };
    // La derivada respecto a t.
    let der = |t: f64| {
        let (s, k) = t.sin_cos();
        [-mayor[0] * s + menor[0] * k, -mayor[1] * s + menor[1] * k]
    };
    let inicio = pt(t0);
    if mover {
        c.mover(inicio);
    } else {
        match c.o.last() {
            Some(Orden::Mover(p) | Orden::Linea(p) | Orden::Curva(_, _, p))
                if (p[0] - inicio[0]).abs() + (p[1] - inicio[1]).abs()
                    < 1e-9 * (1.0 + inicio[0].abs() + inicio[1].abs()) => {}
            Some(Orden::Cerrar) | None => c.mover(inicio),
            Some(_) => c.linea(inicio),
        }
    }
    if !barrido.is_finite() || barrido.abs() < 1e-12 {
        return;
    }
    let n = (barrido.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let paso = barrido / n as f64;
    let k = 4.0 / 3.0 * (paso / 4.0).tan();
    for i in 0..n {
        let (ta, tb) = (t0 + paso * i as f64, t0 + paso * (i + 1) as f64);
        let (pa, pb) = (pt(ta), pt(tb));
        let (da, db) = (der(ta), der(tb));
        c.curva(
            [pa[0] + k * da[0], pa[1] + k * da[1]],
            [pb[0] - k * db[0], pb[1] - k * db[1]],
            pb,
        );
    }
}

/// Un círculo entero en Bézier.
pub fn circulo(centro: [f64; 2], r: f64) -> Camino {
    let mut c = Camino::nuevo();
    arco_bezier(&mut c, centro, r, 0.0, TAU, true);
    c.cerrar();
    c
}

/// El tramo de polilínea de `p` a `q` con su *bulge* (tangente de un cuarto del ángulo;
/// positivo = contra reloj), sin el punto `p`: un arco en Bézier o una recta.
pub fn tramo_bulge(c: &mut Camino, p: [f64; 2], q: [f64; 2], bulge: f64) {
    let bulge = bulge.clamp(-1e6, 1e6);
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let cuerda = (dx * dx + dy * dy).sqrt();
    if bulge.abs() < 1e-9 || cuerda < 1e-12 || !bulge.is_finite() {
        c.linea(q);
        return;
    }
    let theta = 4.0 * bulge.atan();
    let r = cuerda * (1.0 + bulge * bulge) / (4.0 * bulge.abs());
    let (mx, my) = ((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0);
    let (nx, ny) = (-dy / cuerda, dx / cuerda);
    let h = cuerda * (1.0 - bulge * bulge) / (4.0 * bulge);
    let centro = [mx + nx * h, my + ny * h];
    let a0 = (p[1] - centro[1]).atan2(p[0] - centro[0]);
    arco_bezier(c, centro, r, a0, theta, false);
    // Que acabe exactamente en q.
    if let Some(Orden::Curva(_, _, fin)) = c.o.last_mut() {
        *fin = q;
    }
}

/// Una polilínea 2D con sus *bulges* como camino.
pub fn polilinea_bulges(v: &[([f64; 2], f64)], cerrada: bool) -> Camino {
    let mut c = Camino::nuevo();
    if v.is_empty() {
        return c;
    }
    c.mover(v[0].0);
    let n = v.len();
    let tramos = if cerrada { n } else { n - 1 };
    for i in 0..tramos {
        let (p, b) = v[i];
        let q = v[(i + 1) % n].0;
        if i + 1 == n && p == q {
            break;
        }
        tramo_bulge(&mut c, p, q, b);
    }
    if cerrada {
        c.cerrar();
    }
    c
}

/// Una B-spline (racional si hay pesos) muestreada con de Boor (la de PixPin).
pub fn spline(grado: usize, nudos: &[f64], control: &[[f64; 3]], pesos: &[f64]) -> Vec<[f64; 3]> {
    let n = control.len();
    if n < 2 {
        return Vec::new();
    }
    let p = grado.clamp(1, 10).min(n - 1);
    let nudos: Vec<f64> = if nudos.len() == n + p + 1 {
        nudos.to_vec()
    } else {
        let mut k = vec![0.0; p + 1];
        for i in 1..(n - p) {
            k.push(i as f64);
        }
        k.extend(std::iter::repeat_n((n - p) as f64, p + 1));
        k
    };
    let peso = |i: usize| -> f64 {
        let w = pesos.get(i).copied().unwrap_or(1.0);
        if w > 0.0 && w.is_finite() { w } else { 1.0 }
    };
    let (u0, u1) = (nudos[p], nudos[n]);
    if !(u1 > u0) {
        return control.to_vec();
    }
    if p == 1 {
        return control.to_vec();
    }
    let muestras = (n * 16).clamp(24, 4000);
    let mut out = Vec::with_capacity(muestras + 1);
    for s in 0..=muestras {
        let u = u0 + (u1 - u0) * s as f64 / muestras as f64;
        let mut k = p;
        while k < n - 1 && nudos[k + 1] <= u {
            k += 1;
        }
        let mut d: Vec<[f64; 4]> = (0..=p)
            .map(|j| {
                let c = control[j + k - p];
                let w = peso(j + k - p);
                [c[0] * w, c[1] * w, c[2] * w, w]
            })
            .collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = j + k - p;
                let den = nudos[i + p + 1 - r] - nudos[i];
                let a = if den.abs() < 1e-300 {
                    0.0
                } else {
                    (u - nudos[i]) / den
                };
                for e in 0..4 {
                    d[j][e] = (1.0 - a) * d[j - 1][e] + a * d[j][e];
                }
            }
        }
        let w = if d[p][3].abs() < 1e-300 { 1.0 } else { d[p][3] };
        out.push([d[p][0] / w, d[p][1] / w, d[p][2] / w]);
    }
    out
}

/// Una curva suave por los puntos (spline solo con puntos de paso): Catmull-Rom en Bézier.
pub fn por_puntos(pts: &[[f64; 2]]) -> Camino {
    if pts.len() < 3 {
        return Camino::polilinea(pts);
    }
    let mut c = Camino::nuevo();
    c.mover(pts[0]);
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        let a = [p1[0] + (p2[0] - p0[0]) / 6.0, p1[1] + (p2[1] - p0[1]) / 6.0];
        let b = [p2[0] - (p3[0] - p1[0]) / 6.0, p2[1] - (p3[1] - p1[1]) / 6.0];
        c.curva(a, b, p2);
    }
    c
}

/// **Las rayas de un tipo de línea** sobre las polilíneas: `patron` en unidades del plano
/// (positivo = raya, negativo = hueco, 0 = punto). Devuelve `None` si saldrían demasiadas (el
/// patrón es diminuto para lo que mide la línea: se ve continua).
pub fn rayar(polis: &[(Vec<[f64; 2]>, bool)], patron: &[f64], max: usize) -> Option<Camino> {
    let total: f64 = patron.iter().map(|x| x.abs()).sum();
    if !(total > 0.0) || !total.is_finite() {
        return None;
    }
    let largo: f64 = polis
        .iter()
        .map(|(p, _)| p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>())
        .sum();
    if largo / total * patron.len() as f64 > max as f64 {
        return None;
    }
    let punto = total * 1e-3;
    let mut c = Camino::nuevo();
    for (p, _) in polis {
        let (mut i, mut resto) = (
            0usize,
            patron[0]
                .abs()
                .max(if patron[0] == 0.0 { punto } else { 0.0 }),
        );
        let mut abajo = patron[0] >= 0.0;
        if abajo {
            c.mover(p[0]);
        }
        for w in p.windows(2) {
            let (a, b) = (w[0], w[1]);
            let l = dist(a, b);
            let mut hecho = 0.0;
            while l - hecho > resto {
                hecho += resto;
                let t = hecho / l;
                let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                if abajo {
                    c.linea(q);
                }
                i = (i + 1) % patron.len();
                let v = patron[i];
                abajo = v >= 0.0;
                resto = if v == 0.0 { punto } else { v.abs() };
                if abajo {
                    c.mover(q);
                }
            }
            resto -= l - hecho;
            if abajo {
                c.linea(b);
            }
        }
    }
    // Quitar los `Mover` sueltos.
    let mut limpio = Camino::nuevo();
    for (k, o) in c.o.iter().enumerate() {
        if matches!(o, Orden::Mover(_)) && !matches!(c.o.get(k + 1), Some(Orden::Linea(_))) {
            continue;
        }
        limpio.o.push(*o);
    }
    Some(limpio)
}

pub fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Une dos cajas.
pub fn unir(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        None => b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    }
}

/// Si dos cajas se tocan.
pub fn se_tocan(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_bulge_de_uno_es_medio_circulo_hacia_la_derecha_de_la_cuerda() {
        // De (0,0) a (2,0) con bulge 1: semicírculo contra reloj, pasa por (1,-1).
        let c = polilinea_bulges(&[([0.0, 0.0], 1.0), ([2.0, 0.0], 0.0)], false);
        let p = c.polilineas(1e-4);
        let min_y = p[0].0.iter().map(|q| q[1]).fold(f64::MAX, f64::min);
        assert!((min_y + 1.0).abs() < 1e-3, "{min_y}");
        let fin = *p[0].0.last().unwrap();
        assert!(dist(fin, [2.0, 0.0]) < 1e-9);
    }

    #[test]
    fn el_circulo_en_bezier_queda_en_su_radio() {
        let c = circulo([1.0, 2.0], 3.0);
        for (pts, cerrada) in c.polilineas(1e-4) {
            assert!(cerrada);
            for p in pts {
                assert!((dist(p, [1.0, 2.0]) - 3.0).abs() < 3e-3);
            }
        }
    }

    #[test]
    fn las_rayas_alternan_y_un_patron_diminuto_no_se_raya() {
        let polis = vec![(vec![[0.0, 0.0], [10.0, 0.0]], false)];
        let c = rayar(&polis, &[2.0, -1.0], 1000).unwrap();
        let n = c.o.iter().filter(|o| matches!(o, Orden::Mover(_))).count();
        assert_eq!(n, 4); // 0-2, 3-5, 6-8, 9-10
        assert!(rayar(&polis, &[1e-6, -1e-6], 1000).is_none());
    }
}
