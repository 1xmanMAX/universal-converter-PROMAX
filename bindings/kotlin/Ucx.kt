package com.forge.ucx

import org.json.JSONArray
import org.json.JSONObject

/**
 * Universal Converter PROMAX para Android: envoltorio fino sobre `libucx_ffi.so`
 * (compilada con `--features jni`).
 *
 * Todas las funciones son bloqueantes y pueden tardar: llámelas fuera del hilo principal
 * (por ejemplo `withContext(Dispatchers.Default) { Ucx.convertir(...) }`).
 */
object Ucx {
    init {
        System.loadLibrary("ucx_ffi")
    }

    /** Cómo se reconstruye un Word a partir de un PDF. */
    enum class ModoDocx(val json: String) {
        /** Párrafos y tablas de verdad: lo editable. */
        EDITABLE("flujo"),
        /** Cada bloque en su sitio exacto: lo idéntico. */
        EXACTO("exacto"),
    }

    data class Opciones(
        val modoDocx: ModoDocx = ModoDocx.EDITABLE,
        /** Páginas (desde 1); vacía = todas. */
        val paginas: List<Int> = emptyList(),
        val htmlExacto: Boolean = true,
        val ppp: Float = 150f,
        val contrasena: String? = null,
    ) {
        fun aJson(): String = JSONObject().apply {
            put("modo_docx", modoDocx.json)
            put("paginas", JSONArray(paginas))
            put("html_exacto", htmlExacto)
            put("ppp", ppp.toDouble())
            contrasena?.let { put("contrasena", it) }
        }.toString()
    }

    // --- Nativas (src/jni.rs) ---

    /** Convierte; lanza [IllegalStateException] con el mensaje del núcleo si falla. */
    @JvmStatic
    external fun convertir(bytes: ByteArray, nombre: String?, destino: String, opciones: String?): ByteArray

    /** Extensión del formato detectado ("pdf", "docx"...) o null. */
    @JvmStatic
    external fun detectar(bytes: ByteArray, nombre: String?): String?

    /** Destinos posibles desde una extensión, como arreglo JSON. */
    @JvmStatic
    external fun destinos(ext: String): String

    @JvmStatic
    external fun version(): String

    // --- Cómodas ---

    fun convertir(bytes: ByteArray, nombre: String?, destino: String, opciones: Opciones = Opciones()): ByteArray =
        convertir(bytes, nombre, destino, opciones.aJson())

    fun listaDestinos(ext: String): List<String> {
        val a = JSONArray(destinos(ext))
        return List(a.length()) { a.getString(it) }
    }
}
