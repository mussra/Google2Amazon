package es.organizador.poc

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class CarpetasTest {
    private fun raiz(): File = createTempDir().apply {
        File(this, "DCIM/Camera").mkdirs(); File(this, "Download").mkdirs()
        File(this, "Android/media/com.whatsapp/WhatsApp/Media").mkdirs()
    }

    @Test fun atajosSoloLosQueExistenYWhatsAppDeAndroid11() {
        val r = raiz()
        val a = Carpetas.atajos(r).associate { it.nombre to it.ruta.relativeTo(r).invariantSeparatorsPath }
        assertEquals("DCIM/Camera", a["Galería (cámara)"])
        assertEquals("Android/media/com.whatsapp/WhatsApp/Media", a["WhatsApp (fotos y vídeos)"])
        assertEquals("Download", a["Descargas"])
        assertNull(a["Música"]); assertNull(a["Telegram"])
    }

    @Test fun whatsappLegacyYGaleriaSinCamera() {
        val r = createTempDir().apply { File(this, "DCIM").mkdirs(); File(this, "WhatsApp/Media").mkdirs() }
        val a = Carpetas.atajos(r).associate { it.nombre to it.ruta.relativeTo(r).invariantSeparatorsPath }
        assertEquals("DCIM", a["Galería (cámara)"]); assertEquals("WhatsApp/Media", a["WhatsApp (fotos y vídeos)"])
    }

    @Test fun prefijoConservaLaEstructuraYNuncaSale() {
        val r = raiz()
        assertEquals("DCIM/Camera", Carpetas.prefijo(r, File(r, "DCIM/Camera")))
        assertEquals("fuera", Carpetas.prefijo(r, File(createTempDir(), "fuera").apply { mkdirs() }))
    }

    @Test fun sinSolapesQuitaHijasYDuplicadas() {
        val r = raiz()
        val l = Carpetas.sinSolapes(listOf(File(r, "DCIM"), File(r, "DCIM/Camera"), File(r, "Download"), File(r, "Download")))
        assertEquals(listOf("DCIM", "Download"), l.map { it.relativeTo(r.canonicalFile).path })
        // "DCIM2" no es hija de "DCIM"
        File(r, "DCIM2").mkdirs()
        assertEquals(2, Carpetas.sinSolapes(listOf(File(r, "DCIM"), File(r, "DCIM2"))).size)
    }

    @Test fun subcarpetasOrdenadasSinOcultas() {
        val r = createTempDir().apply { listOf("b", "A", ".oculta", "c").forEach { File(this, it).mkdirs() }; File(this, "f.txt").writeText("x") }
        assertEquals(listOf("A", "b", "c"), Carpetas.subcarpetas(r).map { it.name })
    }

    @Test fun serializarYLeer() {
        val l = listOf(File("/sdcard/DCIM"), File("/sdcard/Download"))
        assertEquals(l, Carpetas.leer(Carpetas.serializar(l) + "\n\n"))
    }

    @Test fun variasCarpetasEnElPcConPrefijo() {
        val repo = File(System.getProperty("user.dir")).parentFile.parentFile.parentFile
        val r = createTempDir(); val dest = File(createTempDir(), "destino")
        File(r, "DCIM/Camera").mkdirs(); File(r, "Download").mkdirs()
        File(r, "DCIM/Camera/a.jpg").writeText("foto"); File(r, "Download/a.jpg").writeText("otra con el mismo nombre")
        val port = 19100 + (System.nanoTime() % 100).toInt()
        val proc = ProcessBuilder("python3", "-m", "poc_movil.receptor.receptor", "--destino", dest.path, "--token", "secreto123", "--puerto", "$port")
            .directory(repo).redirectErrorStream(true).start()
        try {
            Thread.sleep(1500)
            val logs = mutableListOf<String>()
            val u = Uploader("http://127.0.0.1:$port", "secreto123", "Tel", { logs += it }, { _, _ -> })
            u.ejecutarVarias(listOf(File(r, "DCIM/Camera") to "DCIM/Camera", File(r, "Download") to "Download"))
            assertEquals(logs.joinToString("\n"), 2, u.enviados); assertEquals(0, u.errores)
            assertEquals("foto", File(dest, "Tel/DCIM/Camera/a.jpg").readText())
            assertEquals("otra con el mismo nombre", File(dest, "Tel/Download/a.jpg").readText())
        } finally { proc.destroy() }
    }
}
