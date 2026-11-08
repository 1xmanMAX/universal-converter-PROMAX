//! **Las fechas de los cronogramas**: un instante de reloj de pared (sin zona horaria), con precisión de
//! minuto, que es lo que guardan MS Project y Primavera. Se cuenta en minutos desde el 1-1-1970 con el
//! calendario gregoriano proléptico (el algoritmo de días civiles de Howard Hinnant), sin dependencias.

use std::fmt;

/// Un instante (fecha y hora local) en minutos desde el 1-1-1970 00:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fecha {
    pub minutos: i64,
}

/// Los días desde el 1-1-1970 de una fecha civil.
fn dias_desde_civil(a: i64, m: u32, d: u32) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let era = if a >= 0 { a } else { a - 399 } / 400;
    let ae = a - era * 400;
    let m = m as i64;
    let dda = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let dde = ae * 365 + ae / 4 - ae / 100 + dda;
    era * 146097 + dde - 719468
}

/// La fecha civil de unos días desde el 1-1-1970.
fn civil_desde_dias(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let dde = z - era * 146097;
    let ae = (dde - dde / 1460 + dde / 36524 - dde / 146096) / 365;
    let a = ae + era * 400;
    let dda = dde - (365 * ae + ae / 4 - ae / 100);
    let mp = (5 * dda + 2) / 153;
    let d = (dda - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { a + 1 } else { a }, m, d)
}

/// Los nombres cortos de los meses y de los días, en castellano.
pub const MESES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
pub const MESES_LARGOS: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
/// Empezando en lunes.
pub const DIAS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

impl Fecha {
    pub fn nueva(a: i64, m: u32, d: u32, h: u32, mi: u32) -> Option<Fecha> {
        if !(1..=12).contains(&m) || d == 0 || d > dias_del_mes(a, m) || h > 24 || mi > 59 {
            return None;
        }
        Some(Fecha { minutos: dias_desde_civil(a, m, d) * 1440 + h as i64 * 60 + mi as i64 })
    }

    pub fn desde_dias(dias: i64) -> Fecha {
        Fecha { minutos: dias * 1440 }
    }

    /// Los días enteros desde el 1-1-1970 (el día de este instante).
    pub fn dia_absoluto(&self) -> i64 {
        self.minutos.div_euclid(1440)
    }

    pub fn ymd(&self) -> (i64, u32, u32) {
        civil_desde_dias(self.dia_absoluto())
    }
    pub fn anio(&self) -> i64 {
        self.ymd().0
    }
    pub fn mes(&self) -> u32 {
        self.ymd().1
    }
    pub fn dia(&self) -> u32 {
        self.ymd().2
    }
    pub fn hora(&self) -> u32 {
        (self.minutos.rem_euclid(1440) / 60) as u32
    }
    pub fn minuto(&self) -> u32 {
        (self.minutos.rem_euclid(60)) as u32
    }
    /// 0 = lunes … 6 = domingo (el 1-1-1970 fue jueves).
    pub fn dia_semana(&self) -> u32 {
        ((self.dia_absoluto() + 3).rem_euclid(7)) as u32
    }
    /// El principio del día.
    pub fn medianoche(&self) -> Fecha {
        Fecha { minutos: self.dia_absoluto() * 1440 }
    }
    pub fn mas_minutos(&self, m: i64) -> Fecha {
        Fecha { minutos: self.minutos + m }
    }
    pub fn mas_dias(&self, d: i64) -> Fecha {
        self.mas_minutos(d * 1440)
    }
    /// El primer día del mes, a medianoche.
    pub fn inicio_de_mes(&self) -> Fecha {
        let (a, m, _) = self.ymd();
        Fecha::nueva(a, m, 1, 0, 0).unwrap()
    }
    /// El primer día del mes siguiente.
    pub fn mes_siguiente(&self) -> Fecha {
        let (a, m, _) = self.ymd();
        if m == 12 { Fecha::nueva(a + 1, 1, 1, 0, 0).unwrap() } else { Fecha::nueva(a, m + 1, 1, 0, 0).unwrap() }
    }
    /// El lunes de la semana, a medianoche.
    pub fn inicio_de_semana(&self) -> Fecha {
        self.medianoche().mas_dias(-(self.dia_semana() as i64))
    }

    /// Lee `2026-01-05T08:00:00`, `2026-01-05 08:00`, `2026-01-05` (lo de MSPDI y XER); ignora segundos,
    /// fracciones y zona.
    pub fn iso(s: &str) -> Option<Fecha> {
        let s = s.trim();
        let b = s.as_bytes();
        if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let a: i64 = s.get(0..4)?.parse().ok()?;
        let m: u32 = s.get(5..7)?.parse().ok()?;
        let d: u32 = s.get(8..10)?.parse().ok()?;
        let (mut h, mut mi) = (0, 0);
        if b.len() >= 16 && (b[10] == b'T' || b[10] == b' ') {
            h = s.get(11..13)?.parse().ok()?;
            mi = s.get(14..16)?.parse().ok()?;
        }
        Fecha::nueva(a, m, d, h, mi)
    }

    /// `dd/mm/aa`.
    pub fn corta(&self) -> String {
        let (a, m, d) = self.ymd();
        format!("{:02}/{:02}/{:02}", d, m, a.rem_euclid(100))
    }
    /// `dd/mm/aaaa`.
    pub fn dma(&self) -> String {
        let (a, m, d) = self.ymd();
        format!("{:02}/{:02}/{:04}", d, m, a)
    }
    /// `lun 02/03/26`, como imprime MS Project en castellano.
    pub fn con_dia(&self) -> String {
        format!("{} {}", DIAS[self.dia_semana() as usize], self.corta())
    }
    /// `dd/mm/aaaa hh:mm`.
    pub fn dma_hora(&self) -> String {
        format!("{} {:02}:{:02}", self.dma(), self.hora(), self.minuto())
    }
    /// `aaaa-mm-ddThh:mm:00`.
    pub fn a_iso(&self) -> String {
        let (a, m, d) = self.ymd();
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:00", a, m, d, self.hora(), self.minuto())
    }

    /// Hoy (hora UTC del sistema).
    pub fn hoy() -> Fecha {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        Fecha { minutos: s / 60 }
    }
}

impl fmt::Display for Fecha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.dma_hora())
    }
}

pub fn es_bisiesto(a: i64) -> bool {
    (a % 4 == 0 && a % 100 != 0) || a % 400 == 0
}

pub fn dias_del_mes(a: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if es_bisiesto(a) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Los días laborables (lunes a viernes) que toca el intervalo, contando el primero y el último:
/// la duración que daría MS Project a un resumen con el calendario estándar.
pub fn laborables(ini: Fecha, fin: Fecha) -> f64 {
    if fin < ini {
        return 0.0;
    }
    let (a, b) = (ini.dia_absoluto(), fin.dia_absoluto());
    let mut n = 0;
    let mut d = a;
    while d <= b && n < 100_000 {
        if Fecha::desde_dias(d).dia_semana() < 5 {
            n += 1;
        }
        d += 1;
    }
    n as f64
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let f = Fecha::nueva(2026, 3, 2, 8, 0).unwrap();
        assert_eq!(f.ymd(), (2026, 3, 2));
        assert_eq!(f.dia_semana(), 0); // lunes
        assert_eq!(f.hora(), 8);
        assert_eq!(Fecha::iso("2026-03-02T08:00:00"), Some(f));
        assert_eq!(Fecha::iso("2026-03-02 08:00"), Some(f));
        assert_eq!(Fecha::nueva(1970, 1, 1, 0, 0).unwrap().minutos, 0);
        assert_eq!(Fecha::nueva(2024, 2, 29, 0, 0).unwrap().mas_dias(1).ymd(), (2024, 3, 1));
        assert!(Fecha::nueva(2026, 2, 29, 0, 0).is_none());
        assert_eq!(f.con_dia(), "lun 02/03/26");
        assert_eq!(f.mes_siguiente().ymd(), (2026, 4, 1));
        assert_eq!(Fecha::nueva(2026, 3, 5, 0, 0).unwrap().inicio_de_semana().ymd(), (2026, 3, 2));
        assert_eq!(laborables(f, Fecha::nueva(2026, 3, 13, 17, 0).unwrap()), 10.0);
    }
}
