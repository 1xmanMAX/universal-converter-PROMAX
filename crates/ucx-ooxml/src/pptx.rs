use ucx_fuentes::Libreria;
use ucx_modelo::{Documento, Hojas};
pub fn documento_a_pptx(_d: &Documento, _l: &Libreria) -> Result<Vec<u8>, String> { Err("pendiente".into()) }
pub fn hojas_a_pptx(_d: &Hojas, _l: &Libreria) -> Result<Vec<u8>, String> { Err("pendiente".into()) }
