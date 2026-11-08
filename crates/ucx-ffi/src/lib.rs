//! # ABI de C de Universal Converter PROMAX
//!
//! Una interfaz estable para llamar al núcleo [`ucx`] desde C, C++, Swift, C#, Kotlin/Java (JNI,
//! con la característica `jni`) o cualquier lenguaje con FFI. La cabecera está en
//! `include/ucx.h`.
//!
//! Reglas de la frontera:
//! - Nada de pánicos hacia fuera: cada función los atrapa (`catch_unwind`) y devuelve un error.
//! - Lo que reserva la biblioteca lo libera la biblioteca: [`ucx_liberar_buffer`] para los
//!   bytes de salida y [`ucx_liberar_cadena`] para las cadenas.
//! - El último error es por hilo: [`ucx_ultimo_error`] devuelve una copia del mensaje.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use ucx::{Formato, ModoDocx, Opciones};

pub mod json;
#[cfg(feature = "jni")]
mod jni;

/// Bytes reservados por la biblioteca. Se liberan con [`ucx_liberar_buffer`].
#[repr(C)]
#[derive(Debug)]
pub struct UcxBuffer {
    pub datos: *mut u8,
    pub len: usize,
}

/// Todo fue bien.
pub const UCX_OK: i32 = 0;
/// Un argumento no vale (puntero nulo, UTF-8 o JSON mal formados, formato de destino desconocido).
pub const UCX_ERR_ARGUMENTO: i32 = 1;
/// No se reconoce el formato del archivo de entrada.
pub const UCX_ERR_DESCONOCIDO: i32 = 2;
/// No hay camino de ese formato al de destino.
pub const UCX_ERR_SIN_CAMINO: i32 = 3;
/// La entrada no se pudo leer (dañada, cifrada sin contraseña...).
pub const UCX_ERR_LECTURA: i32 = 4;
/// La salida no se pudo escribir.
pub const UCX_ERR_ESCRITURA: i32 = 5;
/// Falta algo externo que hace falta para esa conversión.
pub const UCX_ERR_FALTA: i32 = 6;
/// Pánico interno (un error de la biblioteca: por favor, repórtelo).
pub const UCX_ERR_PANICO: i32 = 7;

thread_local! {
    static ULTIMO_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn fijar_error(msg: impl Into<String>) {
    ULTIMO_ERROR.with(|e| *e.borrow_mut() = Some(msg.into()));
}

fn limpiar_error() {
    ULTIMO_ERROR.with(|e| *e.borrow_mut() = None);
}

fn mensaje_de_panico(p: &(dyn std::any::Any + Send)) -> String {
    let m = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned());
    format!("pánico interno en ucx: {}", m.unwrap_or_else(|| "sin mensaje".into()))
}

/// Ejecuta `f` sin dejar escapar un pánico; si lo hay, guarda el error y devuelve `si_panico`.
fn protegido<T>(si_panico: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(p) => {
            fijar_error(mensaje_de_panico(&*p));
            si_panico
        }
    }
}

fn a_c(s: String) -> *mut c_char {
    // Un NUL interior no puede ir en una cadena de C: se quita.
    CString::new(s.replace('\0', "")).map(CString::into_raw).unwrap_or(ptr::null_mut())
}

/// Lee una cadena de C opcional (nulo = `None`).
///
/// # Safety
/// `p` es nulo o apunta a una cadena terminada en NUL válida.
unsafe fn cadena_opcional<'a>(p: *const c_char, que: &str) -> Result<Option<&'a str>, String> {
    if p.is_null() {
        return Ok(None);
    }
    unsafe { CStr::from_ptr(p) }.to_str().map(Some).map_err(|_| format!("{que}: no es UTF-8 válido"))
}

/// Código y mensaje de un error del núcleo.
pub fn codigo_de(e: &ucx::Error) -> i32 {
    match e {
        ucx::Error::Desconocido => UCX_ERR_DESCONOCIDO,
        ucx::Error::SinCamino(..) => UCX_ERR_SIN_CAMINO,
        ucx::Error::Lectura(_) => UCX_ERR_LECTURA,
        ucx::Error::Escritura(_) => UCX_ERR_ESCRITURA,
        ucx::Error::Falta(_) => UCX_ERR_FALTA,
    }
}

/// Lista de páginas: `[1, 3, 5]` o `"1-3,5"`.
fn paginas_de(v: &json::Valor) -> Result<Vec<usize>, String> {
    match v {
        json::Valor::Nulo => Ok(Vec::new()),
        json::Valor::Lista(l) => l
            .iter()
            .map(|x| match x {
                json::Valor::Numero(n) if *n >= 1.0 && n.fract() == 0.0 => Ok(*n as usize),
                _ => Err("opciones.paginas: cada página es un entero desde 1".to_string()),
            })
            .collect(),
        json::Valor::Cadena(s) => paginas_de_texto(s),
        _ => Err("opciones.paginas: se esperaba una lista o un texto como \"1-3,5\"".into()),
    }
}

/// `"1-3, 5"` → `[1, 2, 3, 5]`. Vacío = todas.
pub fn paginas_de_texto(s: &str) -> Result<Vec<usize>, String> {
    let mut v = Vec::new();
    for parte in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let num = |t: &str| t.trim().parse::<usize>().ok().filter(|&n| n >= 1).ok_or_else(|| format!("página no válida: «{t}»"));
        match parte.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (num(a)?, num(b)?);
                if b < a || b - a > 100_000 {
                    return Err(format!("intervalo no válido: «{parte}»"));
                }
                v.extend(a..=b);
            }
            None => v.push(num(parte)?),
        }
    }
    Ok(v)
}

/// Opciones a partir de su JSON (todos los campos son opcionales):
///
/// ```json
/// {"modo_docx": "flujo" | "exacto", "paginas": [1, 2] | "1-3,5",
///  "html_exacto": true, "ppp": 150, "contrasena": "..."}
/// ```
///
/// También se aceptan `modoDocx`, `htmlExacto` y `"editable"` como sinónimo de `"flujo"`.
pub fn opciones_de_json(texto: &str) -> Result<Opciones, String> {
    let mut op = Opciones::default();
    if texto.trim().is_empty() {
        return Ok(op);
    }
    let v = json::leer(texto)?;
    if !matches!(v, json::Valor::Objeto(_) | json::Valor::Nulo) {
        return Err("las opciones deben ser un objeto JSON".into());
    }
    let campo = |a: &str, b: &str| v.campo(a).or_else(|| v.campo(b)).filter(|x| **x != json::Valor::Nulo);
    if let Some(m) = campo("modo_docx", "modoDocx") {
        op.modo_docx = match m {
            json::Valor::Cadena(s) => match s.to_ascii_lowercase().as_str() {
                "flujo" | "editable" => ModoDocx::Flujo,
                "exacto" | "identico" | "idéntico" => ModoDocx::Exacto,
                otro => return Err(format!("opciones.modo_docx: «{otro}» no es «flujo» ni «exacto»")),
            },
            _ => return Err("opciones.modo_docx: se esperaba un texto".into()),
        };
    }
    if let Some(p) = campo("paginas", "páginas") {
        op.paginas = paginas_de(p)?;
    }
    if let Some(h) = campo("html_exacto", "htmlExacto") {
        op.html_exacto = match h {
            json::Valor::Bool(b) => *b,
            _ => return Err("opciones.html_exacto: se esperaba true o false".into()),
        };
    }
    if let Some(p) = campo("ppp", "dpi") {
        op.ppp = match p {
            json::Valor::Numero(n) if *n >= 1.0 && *n <= 2400.0 => *n as f32,
            _ => return Err("opciones.ppp: se esperaba un número entre 1 y 2400".into()),
        };
    }
    if let Some(c) = campo("contrasena", "contraseña") {
        op.contrasena = match c {
            json::Valor::Cadena(s) if s.is_empty() => None,
            json::Valor::Cadena(s) => Some(s.clone()),
            _ => return Err("opciones.contrasena: se esperaba un texto".into()),
        };
    }
    Ok(op)
}

/// Convierte `len` bytes de `entrada` al formato cuya extensión es `destino_ext` (`"pdf"`,
/// `"docx"`...). `nombre` (el nombre del archivo, puede ser nulo) ayuda a detectar el formato;
/// `opciones_json` (puede ser nulo) es un objeto JSON, ver [`opciones_de_json`].
///
/// Devuelve [`UCX_OK`] y deja el resultado en `*salida` (que se libera con
/// [`ucx_liberar_buffer`]), o un código de error y el mensaje en [`ucx_ultimo_error`]; en ese caso
/// `*salida` queda vacío (`datos = NULL`, `len = 0`).
///
/// # Safety
/// `entrada` apunta a `len` bytes legibles (o es nulo con `len == 0`); las cadenas son nulas o
/// cadenas de C válidas terminadas en NUL; `salida` apunta a un `UcxBuffer` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucx_convertir(
    entrada: *const u8,
    len: usize,
    nombre: *const c_char,
    destino_ext: *const c_char,
    opciones_json: *const c_char,
    salida: *mut UcxBuffer,
) -> i32 {
    protegido(UCX_ERR_PANICO, || {
        limpiar_error();
        if salida.is_null() {
            fijar_error("salida es nulo");
            return UCX_ERR_ARGUMENTO;
        }
        unsafe { salida.write(UcxBuffer { datos: ptr::null_mut(), len: 0 }) };
        if entrada.is_null() && len != 0 {
            fijar_error("entrada es nulo");
            return UCX_ERR_ARGUMENTO;
        }
        let bytes: &[u8] = if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(entrada, len) } };
        let argumentos = (|| -> Result<_, String> {
            let nombre = unsafe { cadena_opcional(nombre, "nombre") }?;
            let destino = unsafe { cadena_opcional(destino_ext, "destino") }?.ok_or("destino es nulo")?;
            let destino = Formato::de_extension(destino).ok_or_else(|| format!("formato de destino desconocido: «{destino}»"))?;
            let op = match unsafe { cadena_opcional(opciones_json, "opciones") }? {
                Some(t) => opciones_de_json(t)?,
                None => Opciones::default(),
            };
            Ok((nombre, destino, op))
        })();
        let (nombre, destino, op) = match argumentos {
            Ok(a) => a,
            Err(e) => {
                fijar_error(e);
                return UCX_ERR_ARGUMENTO;
            }
        };
        match ucx::convertir(bytes, nombre, destino, &op) {
            Ok(v) => {
                let caja = v.into_boxed_slice();
                let len = caja.len();
                let datos = Box::into_raw(caja) as *mut u8;
                unsafe { salida.write(UcxBuffer { datos, len }) };
                UCX_OK
            }
            Err(e) => {
                fijar_error(e.to_string());
                codigo_de(&e)
            }
        }
    })
}

/// Detecta el formato de `len` bytes (con la ayuda opcional de `nombre`). Devuelve su extensión
/// (`"pdf"`, `"docx"`...), que se libera con [`ucx_liberar_cadena`], o NULL si no se reconoce.
///
/// # Safety
/// Como en [`ucx_convertir`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucx_detectar(entrada: *const u8, len: usize, nombre: *const c_char) -> *mut c_char {
    protegido(ptr::null_mut(), || {
        limpiar_error();
        if entrada.is_null() && len != 0 {
            fijar_error("entrada es nulo");
            return ptr::null_mut();
        }
        let bytes: &[u8] = if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(entrada, len) } };
        let nombre = match unsafe { cadena_opcional(nombre, "nombre") } {
            Ok(n) => n,
            Err(e) => {
                fijar_error(e);
                return ptr::null_mut();
            }
        };
        match Formato::detectar(bytes, nombre) {
            Some(f) => a_c(f.extension().to_string()),
            None => {
                fijar_error(ucx::Error::Desconocido.to_string());
                ptr::null_mut()
            }
        }
    })
}

/// Los destinos posibles desde un formato (por su extensión), como arreglo JSON de extensiones:
/// `["pdf","html",...]`. Se libera con [`ucx_liberar_cadena`]. NULL si la extensión no se conoce.
///
/// # Safety
/// `ext` es nulo o una cadena de C válida.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucx_destinos(ext: *const c_char) -> *mut c_char {
    protegido(ptr::null_mut(), || {
        limpiar_error();
        let f = match unsafe { cadena_opcional(ext, "ext") } {
            Ok(Some(e)) => match Formato::de_extension(e) {
                Some(f) => f,
                None => {
                    fijar_error(format!("formato desconocido: «{e}»"));
                    return ptr::null_mut();
                }
            },
            Ok(None) => {
                fijar_error("ext es nulo");
                return ptr::null_mut();
            }
            Err(e) => {
                fijar_error(e);
                return ptr::null_mut();
            }
        };
        a_c(destinos_json(f))
    })
}

/// `["pdf","html",...]`
pub fn destinos_json(f: Formato) -> String {
    let partes: Vec<String> = ucx::destinos_de(f).into_iter().map(|d| json::cadena(d.extension())).collect();
    format!("[{}]", partes.join(","))
}

/// Libera un buffer devuelto por [`ucx_convertir`] y lo deja vacío. Admite NULL y buffers vacíos.
///
/// # Safety
/// `buf` es nulo o apunta a un `UcxBuffer` que llenó esta biblioteca y aún no se liberó.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucx_liberar_buffer(buf: *mut UcxBuffer) {
    if buf.is_null() {
        return;
    }
    let b = unsafe { &mut *buf };
    if !b.datos.is_null() {
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(b.datos, b.len)) });
    }
    b.datos = ptr::null_mut();
    b.len = 0;
}

/// Libera una cadena devuelta por esta biblioteca. Admite NULL.
///
/// # Safety
/// `s` es nulo o una cadena devuelta por `ucx_detectar`, `ucx_destinos` o `ucx_ultimo_error` que
/// aún no se liberó.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ucx_liberar_cadena(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Copia del mensaje del último error de este hilo (NULL si la última llamada fue bien). Se libera
/// con [`ucx_liberar_cadena`].
#[unsafe(no_mangle)]
pub extern "C" fn ucx_ultimo_error() -> *mut c_char {
    ULTIMO_ERROR.with(|e| e.borrow().clone()).map(a_c).unwrap_or(ptr::null_mut())
}

static VERSION: &CStr = match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
    Ok(c) => c,
    Err(_) => c"0.0.0",
};

/// La versión de la biblioteca (`"0.1.0"`). Cadena estática: **no** se libera.
#[unsafe(no_mangle)]
pub extern "C" fn ucx_version() -> *const c_char {
    VERSION.as_ptr()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn c(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    fn tomar(p: *mut c_char) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string();
        unsafe { ucx_liberar_cadena(p) };
        Some(s)
    }

    fn muestra(nombre: &str) -> Option<Vec<u8>> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../pruebas/archivos/").to_string() + nombre).ok()
    }

    const PDF_MINIMO: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n";

    #[test]
    fn version() {
        let v = unsafe { CStr::from_ptr(ucx_version()) }.to_str().unwrap();
        assert_eq!(v, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn detecta() {
        let n = c("x.bin");
        let e = tomar(unsafe { ucx_detectar(PDF_MINIMO.as_ptr(), PDF_MINIMO.len(), n.as_ptr()) });
        assert_eq!(e.as_deref(), Some("pdf"));
        assert!(tomar(ucx_ultimo_error()).is_none());
        // Sin nombre y sin bytes: lo que diga el núcleo, pero sin romperse ni dejar error a medias.
        match tomar(unsafe { ucx_detectar(ptr::null(), 0, ptr::null()) }) {
            Some(_) => assert!(tomar(ucx_ultimo_error()).is_none()),
            None => assert!(tomar(ucx_ultimo_error()).is_some()),
        }
        // Puntero nulo con longitud: error de argumento, sin pánico.
        assert!(unsafe { ucx_detectar(ptr::null(), 10, ptr::null()) }.is_null());
        assert_eq!(tomar(ucx_ultimo_error()).as_deref(), Some("entrada es nulo"));
    }

    #[test]
    fn destinos() {
        let s = tomar(unsafe { ucx_destinos(c("pdf").as_ptr()) }).unwrap();
        assert!(s.starts_with('[') && s.ends_with(']'));
        let v = json::leer(&s).unwrap();
        let json::Valor::Lista(l) = v else { panic!("no es lista: {s}") };
        let esperado: Vec<_> = ucx::destinos_de(Formato::Pdf).iter().map(|f| json::Valor::Cadena(f.extension().into())).collect();
        assert_eq!(l, esperado);
        assert!(unsafe { ucx_destinos(c("nada-de-nada").as_ptr()) }.is_null());
        assert!(tomar(ucx_ultimo_error()).unwrap().contains("desconocido"));
        assert!(unsafe { ucx_destinos(ptr::null()) }.is_null());
    }

    #[test]
    fn opciones() {
        let op = opciones_de_json(r#"{"modo_docx":"exacto","paginas":"1-3, 7","html_exacto":false,"ppp":300,"contrasena":"clave"}"#).unwrap();
        assert_eq!(op.modo_docx, ModoDocx::Exacto);
        assert_eq!(op.paginas, vec![1, 2, 3, 7]);
        assert!(!op.html_exacto);
        assert_eq!(op.ppp, 300.0);
        assert_eq!(op.contrasena.as_deref(), Some("clave"));
        let op = opciones_de_json(r#"{"modoDocx":"editable","paginas":[2,4],"contrasena":""}"#).unwrap();
        assert_eq!(op.modo_docx, ModoDocx::Flujo);
        assert_eq!(op.paginas, vec![2, 4]);
        assert!(op.contrasena.is_none());
        assert!(opciones_de_json("").is_ok());
        assert!(opciones_de_json("{}").is_ok());
        assert!(opciones_de_json(r#"{"modo_docx":"raro"}"#).is_err());
        assert!(opciones_de_json(r#"{"paginas":[0]}"#).is_err());
        assert!(opciones_de_json("[1]").is_err());
        assert!(paginas_de_texto("3-1").is_err());
    }

    #[test]
    fn errores_de_convertir() {
        let mut out = UcxBuffer { datos: ptr::dangling_mut(), len: 99 };
        // Salida nula.
        assert_eq!(unsafe { ucx_convertir(PDF_MINIMO.as_ptr(), PDF_MINIMO.len(), ptr::null(), c("pdf").as_ptr(), ptr::null(), ptr::null_mut()) }, UCX_ERR_ARGUMENTO);
        // Destino desconocido: la salida queda vacía.
        let r = unsafe { ucx_convertir(PDF_MINIMO.as_ptr(), PDF_MINIMO.len(), ptr::null(), c("zzz").as_ptr(), ptr::null(), &mut out) };
        assert_eq!(r, UCX_ERR_ARGUMENTO);
        assert!(out.datos.is_null() && out.len == 0);
        assert!(tomar(ucx_ultimo_error()).unwrap().contains("zzz"));
        // JSON malo.
        let r = unsafe { ucx_convertir(PDF_MINIMO.as_ptr(), PDF_MINIMO.len(), ptr::null(), c("pdf").as_ptr(), c("{malo").as_ptr(), &mut out) };
        assert_eq!(r, UCX_ERR_ARGUMENTO);
        // Bytes que no son nada.
        let basura = [0u8, 1, 2, 3, 250, 251];
        let r = unsafe { ucx_convertir(basura.as_ptr(), basura.len(), ptr::null(), c("pdf").as_ptr(), ptr::null(), &mut out) };
        assert_eq!(r, UCX_ERR_DESCONOCIDO, "{:?}", tomar(ucx_ultimo_error()));
        assert!(out.datos.is_null());
        // Liberar lo vacío o nulo no rompe nada.
        unsafe { ucx_liberar_buffer(&mut out) };
        unsafe { ucx_liberar_buffer(ptr::null_mut()) };
        unsafe { ucx_liberar_cadena(ptr::null_mut()) };
    }

    #[test]
    fn el_error_es_por_hilo() {
        assert!(unsafe { ucx_destinos(c("zzz").as_ptr()) }.is_null());
        assert!(std::thread::spawn(|| tomar(ucx_ultimo_error())).join().unwrap().is_none());
        assert!(tomar(ucx_ultimo_error()).is_some());
    }

    #[test]
    fn los_panicos_no_cruzan() {
        let r = protegido(UCX_ERR_PANICO, || -> i32 { panic!("a propósito") });
        assert_eq!(r, UCX_ERR_PANICO);
        assert!(tomar(ucx_ultimo_error()).unwrap().contains("a propósito"));
    }

    #[test]
    fn convierte_docx_a_pdf() {
        let Some(docx) = muestra("informe.docx") else { return };
        let mut out = UcxBuffer { datos: ptr::null_mut(), len: 0 };
        let op = c(r#"{"paginas":[1]}"#);
        let r = unsafe { ucx_convertir(docx.as_ptr(), docx.len(), c("informe.docx").as_ptr(), c("pdf").as_ptr(), op.as_ptr(), &mut out) };
        assert_eq!(r, UCX_OK, "{:?}", tomar(ucx_ultimo_error()));
        assert!(!out.datos.is_null() && out.len > 100);
        let bytes = unsafe { std::slice::from_raw_parts(out.datos, out.len) };
        assert!(bytes.starts_with(b"%PDF-"));
        unsafe { ucx_liberar_buffer(&mut out) };
        assert!(out.datos.is_null() && out.len == 0);
    }
}
