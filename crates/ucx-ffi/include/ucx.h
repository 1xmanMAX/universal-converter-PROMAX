/*
 * Universal Converter PROMAX — ABI de C estable (biblioteca `ucx_ffi`).
 *
 * Enlace:  -lucx_ffi   (libucx_ffi.so / libucx_ffi.dylib / ucx_ffi.dll, o libucx_ffi.a)
 *
 * Reglas:
 *  - Toda cadena es UTF-8 terminada en NUL.
 *  - Lo que reserva la biblioteca lo libera la biblioteca:
 *      UcxBuffer -> ucx_liberar_buffer();  char* -> ucx_liberar_cadena().
 *  - Si una llamada falla, ucx_ultimo_error() (por hilo) da una copia del mensaje.
 *  - Ninguna función deja escapar un pánico de Rust: se devuelve UCX_ERR_PANICO / NULL.
 *  - Todas las funciones son seguras para llamarse desde varios hilos a la vez.
 */
#ifndef UCX_H
#define UCX_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(_WIN32) && !defined(UCX_STATIC)
#  define UCX_API __declspec(dllimport)
#else
#  define UCX_API
#endif

/* Códigos de retorno de ucx_convertir. */
#define UCX_OK               0
#define UCX_ERR_ARGUMENTO    1  /* puntero nulo, UTF-8/JSON mal formado, destino desconocido */
#define UCX_ERR_DESCONOCIDO  2  /* no se reconoce el formato de la entrada */
#define UCX_ERR_SIN_CAMINO   3  /* no hay conversión de ese formato al destino */
#define UCX_ERR_LECTURA      4  /* la entrada no se pudo leer (dañada, cifrada...) */
#define UCX_ERR_ESCRITURA    5  /* la salida no se pudo escribir */
#define UCX_ERR_FALTA        6  /* falta un componente externo */
#define UCX_ERR_PANICO       7  /* error interno de la biblioteca */

/* Bytes reservados por la biblioteca. Liberar con ucx_liberar_buffer(). */
typedef struct UcxBuffer {
    uint8_t *datos;
    size_t len;
} UcxBuffer;

/*
 * Convierte `len` bytes de `entrada` al formato de extensión `destino_ext` ("pdf", "docx",
 * "html", "png"...).
 *   nombre        nombre del archivo original (ayuda a detectar el formato); puede ser NULL.
 *   opciones_json objeto JSON, todos los campos opcionales; puede ser NULL:
 *                 {"modo_docx": "flujo"|"exacto", "paginas": [1,2] | "1-3,5",
 *                  "html_exacto": true, "ppp": 150, "contrasena": "..."}
 *   salida        se llena con el resultado si devuelve UCX_OK; si no, queda {NULL, 0}.
 */
UCX_API int32_t ucx_convertir(const uint8_t *entrada, size_t len, const char *nombre,
                              const char *destino_ext, const char *opciones_json,
                              UcxBuffer *salida);

/* Extensión del formato detectado ("pdf", "docx"...) o NULL. Liberar con ucx_liberar_cadena(). */
UCX_API char *ucx_detectar(const uint8_t *entrada, size_t len, const char *nombre);

/* Destinos posibles desde una extensión, como arreglo JSON: ["pdf","html",...]; NULL si la
 * extensión no se conoce. Liberar con ucx_liberar_cadena(). */
UCX_API char *ucx_destinos(const char *ext);

/* Libera un UcxBuffer devuelto por ucx_convertir y lo deja en {NULL, 0}. Admite NULL. */
UCX_API void ucx_liberar_buffer(UcxBuffer *buf);

/* Libera una cadena devuelta por la biblioteca. Admite NULL. */
UCX_API void ucx_liberar_cadena(char *s);

/* Copia del último error de este hilo, o NULL. Liberar con ucx_liberar_cadena(). */
UCX_API char *ucx_ultimo_error(void);

/* Versión de la biblioteca ("0.1.0"). Estática: NO se libera. */
UCX_API const char *ucx_version(void);

#ifdef __cplusplus
}
#endif

#endif /* UCX_H */
