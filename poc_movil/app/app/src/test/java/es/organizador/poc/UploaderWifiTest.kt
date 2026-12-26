package es.organizador.poc

import java.io.IOException
import java.net.SocketTimeoutException
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class UploaderWifiTest {
    @Test fun repiteSoloUnaVezYUnicamenteTrasTimeout() {
        var peticiones = 0
        var avisos = 0
        assertEquals("ok", reintentarManifest({ avisos++ }) {
            if (++peticiones == 1) throw SocketTimeoutException("prueba")
            "ok"
        })
        assertEquals(2, peticiones)
        assertEquals(1, avisos)
        peticiones = 0; avisos = 0
        assertThrows(SocketTimeoutException::class.java) {
            reintentarManifest({ avisos++ }) { peticiones++; throw SocketTimeoutException("prueba") }
        }
        assertEquals(2, peticiones)
        assertEquals(1, avisos)
        peticiones = 0; avisos = 0
        assertThrows(IOException::class.java) {
            reintentarManifest({ avisos++ }) { peticiones++; throw IOException("prueba") }
        }
        assertEquals(1, peticiones)
        assertEquals(0, avisos)
    }

    @Test fun omiteSubcarpetasOcultasAunqueSeanAnidadasPeroRespetaRaizExplicita() {
        val raiz = Files.createTempDirectory("copiapoc").toFile()
        try {
            val pictures = raiz.resolve("Pictures").apply { mkdir() }
            val miniaturas = pictures.resolve(".thumbnails").apply { mkdir(); resolve("mini.jpg").writeText("caché") }
            val privada = pictures.resolve("Camera/.privada").apply { mkdirs(); resolve("original.jpg").writeText("original") }
            val camara = privada.parentFile
            val original = camara.resolve("visible.jpg").apply { writeText("original") }
            val archivoOculto = pictures.resolve(".indice").apply { writeText("no es una carpeta") }
            val parcial = pictures.resolve("datos.part").apply { writeText("no copiar") }
            val omitidas = mutableSetOf<java.io.File>()
            val copiadas = Carpetas.archivosCopia(pictures, {}, { omitidas.add(it) }).toSet()
            assertEquals(setOf(miniaturas, privada), omitidas)
            assertEquals(setOf(archivoOculto, original), copiadas)
            assertFalse(parcial in copiadas)
            assertEquals(listOf(pictures, privada), Carpetas.sinSolapes(listOf(pictures, camara, privada)))
            assertEquals(listOf(privada.resolve("original.jpg")), Carpetas.archivosCopia(privada, {}, {}).toList())
        } finally { raiz.deleteRecursively() }
    }
}
