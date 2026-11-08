// Universal Converter PROMAX para iOS/macOS: envoltorio fino sobre la ABI de C (`ucx.h`).
//
// Requiere el módulo `UcxFFI` (UcxFFI.xcframework, con `ucx.h` y `module.modulemap` en sus
// cabeceras). Ver bindings/README.md.

import Foundation
import UcxFFI

public enum UcxError: Error, CustomStringConvertible {
    case argumento(String)
    case desconocido(String)
    case sinCamino(String)
    case lectura(String)
    case escritura(String)
    case falta(String)
    case interno(String)

    public var description: String {
        switch self {
        case .argumento(let m), .desconocido(let m), .sinCamino(let m), .lectura(let m),
             .escritura(let m), .falta(let m), .interno(let m):
            return m
        }
    }

    static func de(codigo: Int32) -> UcxError {
        let m = Ucx.ultimoError() ?? "error \(codigo)"
        switch codigo {
        case UCX_ERR_ARGUMENTO: return .argumento(m)
        case UCX_ERR_DESCONOCIDO: return .desconocido(m)
        case UCX_ERR_SIN_CAMINO: return .sinCamino(m)
        case UCX_ERR_LECTURA: return .lectura(m)
        case UCX_ERR_ESCRITURA: return .escritura(m)
        case UCX_ERR_FALTA: return .falta(m)
        default: return .interno(m)
        }
    }
}

public enum Ucx {
    public enum ModoDocx: String {
        /// Párrafos y tablas de verdad: lo editable.
        case editable = "flujo"
        /// Cada bloque en su sitio exacto: lo idéntico.
        case exacto
    }

    public struct Opciones {
        public var modoDocx: ModoDocx = .editable
        /// Páginas (desde 1); vacía = todas.
        public var paginas: [Int] = []
        public var htmlExacto = true
        public var ppp: Double = 150
        public var contrasena: String?

        public init() {}

        func json() -> String {
            var d: [String: Any] = [
                "modo_docx": modoDocx.rawValue,
                "paginas": paginas,
                "html_exacto": htmlExacto,
                "ppp": ppp,
            ]
            if let c = contrasena { d["contrasena"] = c }
            let datos = (try? JSONSerialization.data(withJSONObject: d)) ?? Data("{}".utf8)
            return String(decoding: datos, as: UTF8.self)
        }
    }

    public static var version: String { String(cString: ucx_version()) }

    /// Toma una cadena de la biblioteca y la libera.
    static func tomar(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { ucx_liberar_cadena(p) }
        return String(cString: p)
    }

    static func ultimoError() -> String? { tomar(ucx_ultimo_error()) }

    /// Convierte `datos` al formato de extensión `destino` ("pdf", "docx"...). Bloqueante.
    public static func convertir(_ datos: Data, nombre: String? = nil, destino: String,
                                 opciones: Opciones = Opciones()) throws -> Data {
        var salida = UcxBuffer(datos: nil, len: 0)
        let codigo: Int32 = datos.withUnsafeBytes { crudo in
            let p = crudo.bindMemory(to: UInt8.self).baseAddress
            return ucx_convertir(p, crudo.count, nombre, destino, opciones.json(), &salida)
        }
        guard codigo == UCX_OK else { throw UcxError.de(codigo: codigo) }
        defer { ucx_liberar_buffer(&salida) }
        guard let p = salida.datos else { return Data() }
        return Data(bytes: p, count: salida.len)
    }

    /// Extensión del formato detectado, o nil.
    public static func detectar(_ datos: Data, nombre: String? = nil) -> String? {
        datos.withUnsafeBytes { crudo in
            tomar(ucx_detectar(crudo.bindMemory(to: UInt8.self).baseAddress, crudo.count, nombre))
        }
    }

    /// Destinos posibles desde una extensión.
    public static func destinos(_ ext: String) -> [String] {
        guard let json = tomar(ucx_destinos(ext)),
              let lista = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String]
        else { return [] }
        return lista
    }
}
