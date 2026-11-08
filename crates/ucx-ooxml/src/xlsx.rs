use ucx_modelo::Documento;
pub struct Libro; pub struct Hoja; pub struct CeldaXlsx;
pub fn documento_a_xlsx(_d: &Documento) -> Result<Vec<u8>, String> { Err("pendiente".into()) }
pub fn libro_a_xlsx(_l: &Libro) -> Result<Vec<u8>, String> { Err("pendiente".into()) }
