//! Exportaciones JNI para Android: la clase `com.forge.ucx.Ucx` (ver `bindings/kotlin/Ucx.kt`).
//!
//! Los errores se lanzan como `java.lang.IllegalStateException` con el mensaje del núcleo.

use std::panic::{AssertUnwindSafe, catch_unwind};

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jbyteArray, jstring};

use ucx::{Formato, Opciones};

const EXCEPCION: &str = "java/lang/IllegalStateException";

fn lanzar(env: &mut JNIEnv, msg: &str) {
    // Si ya hay una excepción pendiente, la dejamos: lanzar otra encima no se puede.
    if !env.exception_check().unwrap_or(false) {
        let _ = env.throw_new(EXCEPCION, msg);
    }
}

fn cadena(env: &mut JNIEnv, s: &JString) -> Result<Option<String>, String> {
    if s.is_null() {
        return Ok(None);
    }
    env.get_string(s).map(|j| Some(j.into())).map_err(|e| format!("cadena de Java no válida: {e}"))
}

fn nueva_cadena(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Ejecuta `f`; un `Err` o un pánico se convierten en `IllegalStateException` y `nulo`.
fn protegido<'l, T>(env: &mut JNIEnv<'l>, nulo: T, f: impl FnOnce(&mut JNIEnv<'l>) -> Result<T, String>) -> T {
    match catch_unwind(AssertUnwindSafe(|| f(env))) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            lanzar(env, &e);
            nulo
        }
        Err(p) => {
            let m = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned());
            lanzar(env, &format!("pánico interno en ucx: {}", m.unwrap_or_default()));
            nulo
        }
    }
}

/// `external fun convertir(bytes: ByteArray, nombre: String?, destino: String, opciones: String?): ByteArray`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_forge_ucx_Ucx_convertir<'l>(
    mut env: JNIEnv<'l>,
    _clase: JClass<'l>,
    bytes: JByteArray<'l>,
    nombre: JString<'l>,
    destino: JString<'l>,
    opciones: JString<'l>,
) -> jbyteArray {
    protegido(&mut env, std::ptr::null_mut(), |env| {
        if bytes.is_null() {
            return Err("bytes es nulo".into());
        }
        let datos = env.convert_byte_array(&bytes).map_err(|e| format!("no se pudieron leer los bytes: {e}"))?;
        let nombre = cadena(env, &nombre)?;
        let destino = cadena(env, &destino)?.ok_or("destino es nulo")?;
        let destino = Formato::de_extension(&destino).ok_or_else(|| format!("formato de destino desconocido: «{destino}»"))?;
        let op = match cadena(env, &opciones)? {
            Some(t) => crate::opciones_de_json(&t)?,
            None => Opciones::default(),
        };
        let salida = ucx::convertir(&datos, nombre.as_deref(), destino, &op).map_err(|e| e.to_string())?;
        env.byte_array_from_slice(&salida).map(|a| a.into_raw()).map_err(|e| format!("no se pudo crear el resultado: {e}"))
    })
}

/// `external fun detectar(bytes: ByteArray, nombre: String?): String?` (null si no se reconoce)
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_forge_ucx_Ucx_detectar<'l>(mut env: JNIEnv<'l>, _clase: JClass<'l>, bytes: JByteArray<'l>, nombre: JString<'l>) -> jstring {
    protegido(&mut env, std::ptr::null_mut(), |env| {
        let datos = if bytes.is_null() { Vec::new() } else { env.convert_byte_array(&bytes).map_err(|e| e.to_string())? };
        let nombre = cadena(env, &nombre)?;
        Ok(match Formato::detectar(&datos, nombre.as_deref()) {
            Some(f) => nueva_cadena(env, f.extension()),
            None => std::ptr::null_mut(),
        })
    })
}

/// `external fun destinos(ext: String): String` (arreglo JSON)
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_forge_ucx_Ucx_destinos<'l>(mut env: JNIEnv<'l>, _clase: JClass<'l>, ext: JString<'l>) -> jstring {
    protegido(&mut env, std::ptr::null_mut(), |env| {
        let ext = cadena(env, &ext)?.ok_or("ext es nulo")?;
        let f = Formato::de_extension(&ext).ok_or_else(|| format!("formato desconocido: «{ext}»"))?;
        Ok(nueva_cadena(env, &crate::destinos_json(f)))
    })
}

/// `external fun version(): String`
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_forge_ucx_Ucx_version<'l>(mut env: JNIEnv<'l>, _clase: JClass<'l>) -> jstring {
    nueva_cadena(&mut env, env!("CARGO_PKG_VERSION"))
}
