//! ZIP: escribir el paquete OOXML y leer el de ODF con límites (un ZIP hostil no agota la
//! memoria).

use std::io::{Cursor, Read, Write};

use zip::write::SimpleFileOptions;

/// Lo más que se descomprime de una parte (XML o imagen).
pub const MAX_PARTE: u64 = 256 << 20;

pub struct Zip {
    z: zip::ZipWriter<Cursor<Vec<u8>>>,
}

impl Zip {
    pub fn nuevo() -> Zip {
        Zip {
            z: zip::ZipWriter::new(Cursor::new(Vec::new())),
        }
    }
    pub fn texto(&mut self, nombre: &str, s: &str) -> Result<(), String> {
        self.binario(nombre, s.as_bytes())
    }
    pub fn binario(&mut self, nombre: &str, d: &[u8]) -> Result<(), String> {
        let comprimir =
            !(nombre.ends_with(".png") || nombre.ends_with(".jpeg") || nombre.ends_with(".gif"));
        let o = SimpleFileOptions::default()
            .compression_method(if comprimir {
                zip::CompressionMethod::Deflated
            } else {
                zip::CompressionMethod::Stored
            })
            .large_file(d.len() > u32::MAX as usize / 2);
        self.z.start_file(nombre, o).map_err(|e| e.to_string())?;
        self.z.write_all(d).map_err(|e| e.to_string())
    }
    pub fn fin(self) -> Result<Vec<u8>, String> {
        Ok(self.z.finish().map_err(|e| e.to_string())?.into_inner())
    }
}

/// Un ZIP de entrada.
pub struct Paquete {
    z: zip::ZipArchive<Cursor<Vec<u8>>>,
}

impl Paquete {
    pub fn abrir(b: &[u8]) -> Result<Paquete, String> {
        Ok(Paquete {
            z: zip::ZipArchive::new(Cursor::new(b.to_vec()))
                .map_err(|e| format!("no es un ZIP válido: {e}"))?,
        })
    }
    pub fn leer(&mut self, nombre: &str) -> Option<Vec<u8>> {
        let nombre = nombre.trim_start_matches("./").trim_start_matches('/');
        let f = self.z.by_name(nombre).ok()?;
        let mut v = Vec::new();
        f.take(MAX_PARTE).read_to_end(&mut v).ok()?;
        Some(v)
    }
    pub fn texto(&mut self, nombre: &str) -> Option<String> {
        self.leer(nombre)
            .map(|v| String::from_utf8_lossy(&v).into_owned())
    }
}
