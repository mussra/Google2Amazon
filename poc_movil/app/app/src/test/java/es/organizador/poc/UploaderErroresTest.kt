package es.organizador.poc

import com.sun.net.httpserver.HttpServer
import java.net.InetSocketAddress
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class UploaderErroresTest {
    @Test fun muestraMotivoHttpTrasTresIntentosSinRegistrarLaClave() {
        val dir = Files.createTempDirectory("poc-documentos").toFile()
        val servidor = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        val clave = "clave-larga-prueba"
        try {
            dir.resolve("informe.txt").writeText("prueba")
            servidor.createContext("/api/v1") { e ->
                e.requestBody.use { it.readBytes() }
                val subir = e.requestMethod == "PUT"
                val json = when {
                    subir -> """{"ok":false,"error":"disco lleno $clave"}"""
                    e.requestURI.path.endsWith("/manifest") -> """{"ok":true,"resultado":[{"accion":"subir"}]}"""
                    else -> """{"ok":true}"""
                }.toByteArray(Charsets.UTF_8)
                e.sendResponseHeaders(if (subir) 500 else 200, json.size.toLong())
                e.responseBody.use { it.write(json) }
            }
            servidor.start()
            val log = mutableListOf<String>()
            val u = Uploader("http://127.0.0.1:${servidor.address.port}", clave, "Prueba", log::add) { _, _ -> }
            u.ejecutar(dir)
            assertEquals(0, u.enviados)
            assertEquals(1, u.errores)
            assertEquals(3, log.count { it.startsWith("⚠️ informe.txt intento") })
            assertTrue(log.any { it.startsWith("❌ informe.txt: HTTP 500: disco lleno") })
            assertTrue(log.none { it.contains(clave) })
        } finally {
            servidor.stop(0)
            dir.deleteRecursively()
        }
    }
}
