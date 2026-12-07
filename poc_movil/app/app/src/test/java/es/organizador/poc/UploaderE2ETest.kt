package es.organizador.poc

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.security.MessageDigest

/** Prueba de extremo a extremo: el Uploader real (Kotlin) contra el receptor Python real. */
class UploaderE2ETest {
    private fun sha(f: File) = MessageDigest.getInstance("SHA-256").digest(f.readBytes()).joinToString("") { "%02x".format(it) }

    @Test fun copiaVerificaYEsIdempotente() {
        val repo = File(System.getProperty("user.dir")).parentFile.parentFile.parentFile  // .../app/app -> repo
        val tmp = createTempDir()
        val origen = File(tmp, "origen").apply { mkdirs() }
        val destino = File(tmp, "destino")
        File(origen, "DCIM").mkdirs()
        File(origen, "DCIM/grande.bin").writeBytes(ByteArray(5_000_000) { (it * 31).toByte() })
        File(origen, "DCIM/pequeno.txt").writeText("hola ñandú")
        File(origen, "vacio.txt").writeBytes(ByteArray(0))
        File(origen, "con espacios & raros.txt").writeText("x")
        val port = 18900 + (System.nanoTime() % 100).toInt()
        val udp = 8766
        val pb = ProcessBuilder("python3", "-m", "poc_movil.receptor.receptor", "--destino", destino.path,
            "--token", "secreto123", "--puerto", "$port").directory(repo).redirectErrorStream(true)
        val proc = pb.start()
        try {
            Thread.sleep(1500)
            val logs = mutableListOf<String>()
            val hallados = Discovery.buscar(rondasMs = listOf(800), destinos = listOf("127.0.0.1"), puertoUdp = udp)
            assertEquals(hallados.toString(), 1, hallados.size)
            assertEquals("127.0.0.1:$port", hallados[0].hostPuerto)
            val u = Uploader("http://127.0.0.1:$port", "secreto123", "PixelTest", { logs += it }, { _, _ -> })
            assertTrue(u.ping())
            u.ejecutar(origen)
            assertEquals(logs.joinToString("\n"), 4, u.enviados); assertEquals(0, u.errores)
            for (f in origen.walkTopDown().filter { it.isFile }) {
                val d = File(destino, "PixelTest/" + f.relativeTo(origen).invariantSeparatorsPath)
                assertTrue("falta ${d.path}", d.isFile); assertEquals(f.length(), d.length()); assertEquals(sha(f), sha(d))
            }
            val u2 = Uploader("http://127.0.0.1:$port", "secreto123", "PixelTest", { }, { _, _ -> })
            u2.ejecutar(origen)
            assertEquals(0, u2.enviados); assertEquals(4, u2.iguales)
            val u3 = Uploader("http://127.0.0.1:$port", "mal", "PixelTest", { }, { _, _ -> })
            assertFalse(u3.ping())
        } catch (e: AssertionError) { throw e } finally { proc.destroy(); tmp.deleteRecursively() }
    }

    @Test fun pruebaDelSistemaValidaEnAmbosLados() {
        val repo = File(System.getProperty("user.dir")).parentFile.parentFile.parentFile
        val tmp = createTempDir()
        val destino = File(tmp, "destino")
        val port = 19100 + (System.nanoTime() % 100).toInt()
        val proc = ProcessBuilder("python3", "-m", "poc_movil.receptor.receptor", "--destino", destino.path,
            "--token", "secreto123", "--puerto", "$port").directory(repo).redirectErrorStream(true).start()
        try {
            Thread.sleep(1500)
            val base = "http://127.0.0.1:$port"
            val logs = mutableListOf<String>()
            val dir = File(tmp, "movil/_prueba_sistema")
            val inf = Prueba.ejecutar(base, "secreto123", "PixelTest", dir, { logs += it }, { _, _ -> }, semilla = 42)
            assertTrue(logs.joinToString("\n") + inf.fallos, inf.ok)
            assertEquals(14, inf.total)
            // repetir la prueba contra el mismo PC (con datos de la anterior ya allí) también debe pasar
            val inf2 = Prueba.ejecutar(base, "secreto123", "PixelTest", dir, { logs += it }, { _, _ -> }, semilla = 43)
            assertTrue(logs.joinToString("\n") + inf2.fallos, inf2.ok)
            val inf3 = Prueba.ejecutar(base, "secreto123", "PixelTest", dir, { logs += it }, { _, _ -> }, semilla = 43)
            assertTrue("misma semilla, todo ya existe: debe fallar el envío esperado de aleatorios", !inf3.ok)
            // estado del PC: la prueba quedó registrada como correcta
            val estado = File(destino, "_receptor_estado.json").readText()
            assertTrue(estado, estado.contains("\"correcta\": true"))
            // si alguien altera o borra un fichero en el PC, la validación lo detecta
            val u = Uploader(base, "secreto123", "Otro (prueba)", { }, { _, _ -> })
            val esp = Prueba.crear(File(tmp, "movil/otra"), 7)
            u.ejecutar(File(tmp, "movil/otra"))
            val carp = destino.listFiles()!!.first { it.isDirectory && it.name.startsWith("Otro") }
            File(carp, "texto.txt").appendText("corrupto")
            File(carp, "docs/informe.pdf").delete()
            val r = u.verificar(esp.map { Triple(it.rel, it.size, it.sha) }, false).getJSONObject("resumen")
            assertEquals(1, r.getInt("distinto")); assertEquals(1, r.getInt("falta")); assertEquals(12, r.getInt("ok"))
        } finally { proc.destroy(); tmp.deleteRecursively() }
    }
}
