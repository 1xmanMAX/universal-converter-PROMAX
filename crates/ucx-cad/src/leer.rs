//! Abrir un DWG o un DXF con `acadrust` (el `leer.rs` de PixPin, desde bytes): primero
//! estricto y, si se saltó algo, otra vez en modo tolerante (lo que hace OpenCADStudio).

use std::io::Cursor;

use acadrust::{CadDocument, DwgReadOptions, DwgReader, DxfReader, DxfReaderConfiguration};

/// Si los primeros bytes son de un DWG (`AC10xx`).
pub fn es_dwg(cabeza: &[u8]) -> bool {
    cabeza.len() >= 6 && cabeza.starts_with(b"AC10")
}

/// Si parece un DXF: binario (`AutoCAD Binary DXF`) o de texto que empieza por un código de
/// grupo y `SECTION` (o un comentario 999).
pub fn es_dxf(cabeza: &[u8]) -> bool {
    if cabeza.starts_with(b"AutoCAD Binary DXF") {
        return true;
    }
    let inicio = &cabeza[..cabeza.len().min(4096)];
    let texto = String::from_utf8_lossy(inicio);
    let mut renglones = texto.trim_start_matches('\u{feff}').lines().map(str::trim);
    match (renglones.next(), renglones.next()) {
        (Some("0"), Some("SECTION")) => true,
        (Some("999"), _) => texto.contains("SECTION"),
        _ => false,
    }
}

pub fn documento(bytes: &[u8]) -> Result<CadDocument, String> {
    let r = std::panic::catch_unwind(|| documento_sin_red(bytes));
    r.unwrap_or_else(|_| Err("el lector de planos se cayó con este fichero".into()))
}

fn documento_sin_red(bytes: &[u8]) -> Result<CadDocument, String> {
    if es_dwg(bytes) {
        let estricto = DwgReader::from_stream(Cursor::new(bytes.to_vec())).read_with_stats();
        match estricto {
            Ok(r) if r.stats.skipped_source_records == 0 && r.stats.stream_completed => {
                Ok(r.document)
            }
            _ => DwgReader::from_stream_with_options(
                Cursor::new(bytes.to_vec()),
                DwgReadOptions::failsafe(),
            )
            .read()
            .map_err(|e| e.to_string()),
        }
    } else if es_dxf(bytes) {
        let estricto = DxfReader::from_reader(Cursor::new(bytes.to_vec()))
            .map_err(|e| e.to_string())?
            .read_with_stats();
        match estricto {
            Ok(r) if r.stats.skipped_source_records == 0 && r.stats.stream_completed => {
                Ok(r.document)
            }
            _ => DxfReader::from_reader(Cursor::new(bytes.to_vec()))
                .map_err(|e| e.to_string())?
                .with_configuration(DxfReaderConfiguration {
                    failsafe: true,
                    default_encoding: None,
                })
                .read()
                .map_err(|e| e.to_string()),
        }
    } else {
        Err("no es un DWG ni un DXF".into())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_reconoce_por_el_contenido() {
        assert!(es_dwg(b"AC1032\0\0"));
        assert!(es_dxf(b"  0\nSECTION\n  2\nHEADER\n"));
        assert!(es_dxf(b"AutoCAD Binary DXF\r\n\x1a\0"));
        assert!(!es_dxf(b"%PDF-1.7"));
        assert!(!es_dwg(b"PK\x03\x04"));
        assert!(documento(b"basura").is_err());
    }
}
