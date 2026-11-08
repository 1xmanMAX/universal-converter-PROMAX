//! Universal Converter PROMAX — la app (Tauri 2) para Windows, macOS, Linux, Android e iOS.
//!
//! Órdenes que ve la interfaz (`app/ui/app.js`):
//!
//! | Orden | Cuerpo | Cabeceras | Devuelve |
//! |---|---|---|---|
//! | `detectar` | bytes crudos | `x-ucx-nombre` | extensión o `null` |
//! | `destinos` | `{ext}` (JSON) | — | `["pdf", ...]` |
//! | `convertir` | bytes crudos | `x-ucx-nombre`, `x-ucx-destino`, `x-ucx-opciones` | bytes crudos |
//! | `guardar` | bytes crudos | `x-ucx-nombre` | ruta elegida o `null` (cancelado) |
//! | `version` | — | — | `"0.1.0"` |
//!
//! Los bytes viajan crudos (sin JSON) para que un PDF de 100 MB no se convierta en un arreglo de
//! números. Las cabeceras de texto van codificadas con `encodeURIComponent`. Las conversiones se
//! hacen en el grupo de hilos bloqueantes (`spawn_blocking`) para no congelar la interfaz.

use std::io::Write;

use serde::Deserialize;
use tauri::{AppHandle, Runtime};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FsExt, OpenOptions};
use ucx::{Formato, ModoDocx, Opciones};

/// Las opciones tal como las manda la interfaz (todas opcionales).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OpcionesUi {
    /// `"flujo"`/`"editable"` o `"exacto"`.
    #[serde(alias = "modoDocx")]
    pub modo_docx: Option<String>,
    /// `[1, 2]` o `"1-3,5"`.
    pub paginas: Option<serde_json::Value>,
    #[serde(alias = "htmlExacto")]
    pub html_exacto: Option<bool>,
    pub ppp: Option<f32>,
    pub contrasena: Option<String>,
}

/// `"1-3, 5"` → `[1, 2, 3, 5]`.
pub fn paginas_de_texto(s: &str) -> Result<Vec<usize>, String> {
    let mut v = Vec::new();
    for parte in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let num = |t: &str| t.trim().parse::<usize>().ok().filter(|&n| n >= 1).ok_or_else(|| format!("página no válida: «{}»", t.trim()));
        match parte.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (num(a)?, num(b)?);
                if b < a || b - a > 100_000 {
                    return Err(format!("intervalo de páginas no válido: «{parte}»"));
                }
                v.extend(a..=b);
            }
            None => v.push(num(parte)?),
        }
    }
    Ok(v)
}

impl OpcionesUi {
    pub fn a_opciones(&self) -> Result<Opciones, String> {
        let mut op = Opciones::default();
        if let Some(m) = &self.modo_docx {
            op.modo_docx = match m.to_lowercase().as_str() {
                "flujo" | "editable" => ModoDocx::Flujo,
                "exacto" => ModoDocx::Exacto,
                otro => return Err(format!("modo de Word desconocido: «{otro}»")),
            };
        }
        match &self.paginas {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::String(s)) => op.paginas = paginas_de_texto(s)?,
            Some(serde_json::Value::Array(a)) => {
                op.paginas = a
                    .iter()
                    .map(|x| x.as_u64().filter(|&n| n >= 1).map(|n| n as usize).ok_or_else(|| "cada página es un entero desde 1".to_string()))
                    .collect::<Result<_, _>>()?
            }
            Some(_) => return Err("páginas: se esperaba una lista o un texto como «1-3,5»".into()),
        }
        if let Some(h) = self.html_exacto {
            op.html_exacto = h;
        }
        if let Some(p) = self.ppp {
            if !(1.0..=2400.0).contains(&p) {
                return Err("la resolución debe estar entre 1 y 2400 ppp".into());
            }
            op.ppp = p;
        }
        op.contrasena = self.contrasena.clone().filter(|c| !c.is_empty());
        Ok(op)
    }
}

/// Deshace `encodeURIComponent`.
pub fn decodificar_uri(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let n = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00"), 16).unwrap_or(0);
            out.push(n);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cabecera(req: &Request<'_>, nombre: &str) -> Option<String> {
    req.headers().get(nombre).and_then(|v| v.to_str().ok()).map(decodificar_uri).filter(|s| !s.is_empty())
}

/// Los bytes del cuerpo: crudos, o (por si acaso) un arreglo JSON de números.
fn cuerpo(req: &Request<'_>) -> Result<Vec<u8>, String> {
    match req.body() {
        InvokeBody::Raw(b) => Ok(b.clone()),
        InvokeBody::Json(serde_json::Value::Array(a)) => {
            a.iter().map(|x| x.as_u64().filter(|&n| n < 256).map(|n| n as u8).ok_or_else(|| "bytes no válidos".to_string())).collect()
        }
        InvokeBody::Json(serde_json::Value::Object(o)) => match o.get("bytes") {
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .map(|x| x.as_u64().filter(|&n| n < 256).map(|n| n as u8).ok_or_else(|| "bytes no válidos".to_string()))
                .collect(),
            _ => Err("faltan los bytes del archivo".into()),
        },
        _ => Err("faltan los bytes del archivo".into()),
    }
}

async fn en_segundo_plano<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
            let m = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned());
            Err(format!("error interno: {}", m.unwrap_or_default()))
        })
    })
    .await
    .map_err(|e| format!("la tarea falló: {e}"))?
}

/// Detecta el formato. Cuerpo: los bytes; cabecera `x-ucx-nombre`.
#[tauri::command]
async fn detectar(request: Request<'_>) -> Result<Option<String>, String> {
    let bytes = cuerpo(&request)?;
    let nombre = cabecera(&request, "x-ucx-nombre");
    en_segundo_plano(move || Ok(Formato::detectar(&bytes, nombre.as_deref()).map(|f| f.extension().to_string()))).await
}

/// Destinos posibles desde una extensión.
#[tauri::command]
fn destinos(ext: String) -> Result<Vec<String>, String> {
    let f = Formato::de_extension(&ext).ok_or_else(|| format!("formato desconocido: «{ext}»"))?;
    Ok(ucx::destinos_de(f).into_iter().map(|d| d.extension().to_string()).collect())
}

/// Convierte. Cuerpo: los bytes; cabeceras `x-ucx-nombre`, `x-ucx-destino` y `x-ucx-opciones`
/// (JSON). Devuelve los bytes del resultado.
#[tauri::command]
async fn convertir(request: Request<'_>) -> Result<Response, String> {
    let bytes = cuerpo(&request)?;
    let nombre = cabecera(&request, "x-ucx-nombre");
    let destino = cabecera(&request, "x-ucx-destino").ok_or("falta el formato de destino")?;
    let destino = Formato::de_extension(&destino).ok_or_else(|| format!("formato de destino desconocido: «{destino}»"))?;
    let op: OpcionesUi = match cabecera(&request, "x-ucx-opciones") {
        Some(t) => serde_json::from_str(&t).map_err(|e| format!("opciones no válidas: {e}"))?,
        None => OpcionesUi::default(),
    };
    let op = op.a_opciones()?;
    let salida = en_segundo_plano(move || ucx::convertir(&bytes, nombre.as_deref(), destino, &op).map_err(|e| e.to_string())).await?;
    Ok(Response::new(salida))
}

/// Pide dónde guardar (diálogo nativo; en Android/iOS, el selector del sistema) y escribe ahí.
/// Cuerpo: los bytes; cabecera `x-ucx-nombre` (nombre sugerido). `None` si se canceló.
#[tauri::command]
async fn guardar<R: Runtime>(app: AppHandle<R>, request: Request<'_>) -> Result<Option<String>, String> {
    let bytes = cuerpo(&request)?;
    let nombre = cabecera(&request, "x-ucx-nombre").unwrap_or_else(|| "resultado".into());
    en_segundo_plano(move || {
        let mut dialogo = app.dialog().file().set_file_name(&nombre);
        if let Some((_, ext)) = nombre.rsplit_once('.') {
            dialogo = dialogo.add_filter(ext.to_uppercase(), &[ext]);
        }
        let Some(ruta) = dialogo.blocking_save_file() else { return Ok(None) };
        let texto = ruta.to_string();
        let mut opciones = OpenOptions::new();
        opciones.write(true).create(true).truncate(true);
        let mut f = app.fs().open(ruta, opciones).map_err(|e| format!("no se pudo abrir «{texto}»: {e}"))?;
        f.write_all(&bytes).and_then(|_| f.flush()).map_err(|e| format!("no se pudo escribir «{texto}»: {e}"))?;
        Ok(Some(texto))
    })
    .await
}

#[tauri::command]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Registra las órdenes de la interfaz (también lo usan las pruebas con el runtime simulado).
pub fn con_ordenes<R: Runtime>(b: tauri::Builder<R>) -> tauri::Builder<R> {
    b.invoke_handler(tauri::generate_handler![detectar, destinos, convertir, guardar, version])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    con_ordenes(tauri::Builder::default().plugin(tauri_plugin_fs::init()).plugin(tauri_plugin_dialog::init()))
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar Universal Converter PROMAX");
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn uri() {
        assert_eq!(decodificar_uri("informe%20final%C3%B1.pdf"), "informe finalñ.pdf");
        assert_eq!(decodificar_uri("100%"), "100%");
        assert_eq!(decodificar_uri("%zz"), "%zz");
    }

    #[test]
    fn opciones() {
        let op: OpcionesUi = serde_json::from_str(r#"{"modo_docx":"exacto","paginas":"1-2,4","ppp":300,"contrasena":""}"#).unwrap();
        let op = op.a_opciones().unwrap();
        assert_eq!(op.modo_docx, ModoDocx::Exacto);
        assert_eq!(op.paginas, vec![1, 2, 4]);
        assert_eq!(op.ppp, 300.0);
        assert!(op.contrasena.is_none());
        let op: OpcionesUi = serde_json::from_str(r#"{"modoDocx":"editable","paginas":[3]}"#).unwrap();
        assert_eq!(op.a_opciones().unwrap().paginas, vec![3]);
        let op: OpcionesUi = serde_json::from_str(r#"{"paginas":"0"}"#).unwrap();
        assert!(op.a_opciones().is_err());
    }

    #[test]
    fn destinos_de_pdf() {
        assert!(destinos("pdf".into()).unwrap().contains(&"docx".to_string()));
        assert!(destinos("nada".into()).is_err());
    }
}

/// Las órdenes de verdad a través del IPC de Tauri (runtime simulado, sin ventana): los mismos
/// cuerpos crudos y cabeceras `x-ucx-*` que manda `app/ui/app.js`.
#[cfg(test)]
mod pruebas_ipc {
    use tauri::http::{HeaderMap, HeaderName, HeaderValue};
    use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, Manager, WebviewWindow, WebviewWindowBuilder};

    const INFORME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../pruebas/archivos/informe.docx");

    fn app() -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
        // El contexto de verdad (tauri.conf.json y capabilities/): así también se comprueba que los
        // permisos dejan llamar a las órdenes desde la ventana `main`.
        let app = super::con_ordenes(mock_builder()).build(tauri::generate_context!()).expect("app simulada");
        let w = match app.get_webview_window("main") {
            Some(w) => w,
            None => WebviewWindowBuilder::new(&app, "main", Default::default()).build().expect("ventana simulada"),
        };
        (app, w)
    }

    fn invocar(w: &WebviewWindow<MockRuntime>, orden: &str, cuerpo: InvokeBody, cabeceras: &[(&'static str, &str)]) -> Result<InvokeResponseBody, serde_json::Value> {
        let mut h = HeaderMap::new();
        for (k, v) in cabeceras {
            h.insert(HeaderName::from_static(k), HeaderValue::from_str(v).unwrap());
        }
        get_ipc_response(
            w,
            InvokeRequest {
                cmd: orden.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                // El origen local de la app: Tauri solo deja llamar a las órdenes propias desde él.
                url: if cfg!(any(windows, target_os = "android")) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
                body: cuerpo,
                headers: h,
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
    }

    fn crudo(r: InvokeResponseBody) -> Vec<u8> {
        match r {
            InvokeResponseBody::Raw(b) => b,
            InvokeResponseBody::Json(j) => panic!("se esperaban bytes crudos, llegó JSON: {j}"),
        }
    }

    #[test]
    fn version_y_destinos() {
        let (_app, w) = app();
        let v: String = invocar(&w, "version", InvokeBody::default(), &[]).unwrap().deserialize().unwrap();
        assert_eq!(v, env!("CARGO_PKG_VERSION"));
        let d: Vec<String> = invocar(&w, "destinos", InvokeBody::Json(serde_json::json!({"ext": "docx"})), &[]).unwrap().deserialize().unwrap();
        assert!(d.iter().any(|x| x == "pdf"), "{d:?}");
        assert!(invocar(&w, "destinos", InvokeBody::Json(serde_json::json!({"ext": "nada"})), &[]).is_err());
    }

    #[test]
    fn detectar_y_convertir_docx_a_pdf() {
        let (_app, w) = app();
        let docx = std::fs::read(INFORME).unwrap();
        // Nombre con «ñ» y espacio, codificado como `encodeURIComponent`.
        let nombre = "informe%20a%C3%B1o.docx";
        let ext: Option<String> = invocar(&w, "detectar", InvokeBody::Raw(docx.clone()), &[("x-ucx-nombre", nombre)]).unwrap().deserialize().unwrap();
        assert_eq!(ext.as_deref(), Some("docx"));

        let pdf = crudo(invocar(&w, "convertir", InvokeBody::Raw(docx.clone()), &[("x-ucx-nombre", nombre), ("x-ucx-destino", "pdf")]).unwrap());
        assert!(pdf.starts_with(b"%PDF-"), "no es un PDF");
        assert!(pdf.len() > 1000);

        // Opciones en la cabecera (JSON codificado): solo la página 1, a PNG.
        let op = "%7B%22paginas%22%3A%221%22%2C%22ppp%22%3A72%7D";
        let png = crudo(invocar(&w, "convertir", InvokeBody::Raw(docx.clone()), &[("x-ucx-nombre", nombre), ("x-ucx-destino", "png"), ("x-ucx-opciones", op)]).unwrap());
        assert!(png.starts_with(b"\x89PNG"), "no es un PNG");
    }

    #[test]
    fn errores_claros() {
        let (_app, w) = app();
        let e = invocar(&w, "convertir", InvokeBody::Raw(b"%PDF-".to_vec()), &[]).unwrap_err();
        assert!(e.to_string().contains("falta el formato de destino"), "{e}");
        let e = invocar(&w, "convertir", InvokeBody::Raw(vec![1, 2, 3]), &[("x-ucx-destino", "pdf"), ("x-ucx-opciones", "%7B%22paginas%22%3A%220%22%7D")]).unwrap_err();
        assert!(e.to_string().contains("página no válida"), "{e}");
        let e = invocar(&w, "convertir", InvokeBody::default(), &[("x-ucx-destino", "pdf")]).unwrap_err();
        assert!(!e.to_string().is_empty());
    }
}
