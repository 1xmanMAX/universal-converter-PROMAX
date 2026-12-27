//! **Letras sin nombre**: fuentes incrustadas que no dicen qué carácter es cada glifo (ni `ToUnicode`, ni
//! codificación, ni nombres). Copiado de cualquier visor, ese texto sale «����» o al azar; en la hoja se ve bien.
//!
//! Cada glifo así se guarda con un código propio (plano 16 de uso privado: el mismo glifo de la misma fuente, el
//! mismo código en todo el documento) y quien tenga ojos —el OCR, `ucx_ocr::descifrar`— averigua después qué letra
//! es cada código. Sin OCR vuelven a lo provisional ([`Cifras::provisional`]).

use std::collections::HashMap;

/// El primer código; caben 65 534 glifos distintos.
const PRIMERO: u32 = 0x10_0000;
const MAXIMO: usize = 0xFFFD;

/// Los glifos sin nombre de un documento.
#[derive(Debug, Default)]
pub struct Cifras {
    indice: HashMap<(String, u32), u32>,
    provisionales: Vec<String>,
}

impl Cifras {
    /// El código del glifo `glifo` de la fuente `fuente`, que hasta averiguarlo vale `provisional`.
    pub fn codigo(&mut self, fuente: &str, glifo: u32, provisional: &str) -> Option<char> {
        if let Some(&i) = self.indice.get(&(fuente.to_string(), glifo)) {
            return char::from_u32(PRIMERO + i);
        }
        if self.provisionales.len() >= MAXIMO {
            return None;
        }
        let i = self.provisionales.len() as u32;
        self.indice.insert((fuente.to_string(), glifo), i);
        self.provisionales.push(provisional.to_string());
        char::from_u32(PRIMERO + i)
    }

    pub fn is_empty(&self) -> bool {
        self.provisionales.is_empty()
    }

    /// Lo que valía el glifo antes de cifrarlo.
    pub fn provisional(&self, c: char) -> Option<&str> {
        (c as u32).checked_sub(PRIMERO).and_then(|i| self.provisionales.get(i as usize)).map(String::as_str)
    }
}

/// ¿Es el código de un glifo sin nombre?
pub fn es_cifra(c: char) -> bool {
    (PRIMERO..PRIMERO + MAXIMO as u32).contains(&(c as u32))
}
