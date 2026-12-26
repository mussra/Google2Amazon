package es.organizador.poc

import java.io.File

/** Lógica pura (sin Android) del selector de carpetas: atajos, prefijo en el PC, solapes. Se prueba en JVM. */
object Carpetas {
    data class Atajo(val nombre: String, val ruta: File)

    /** Atajos habituales que EXISTEN en `raiz` (almacenamiento interno). WhatsApp tiene dos sitios según la versión de Android. */
    fun atajos(raiz: File): List<Atajo> {
        val cand = listOf(
            "Galería (cámara)" to listOf("DCIM/Camera", "DCIM"),
            "Capturas de pantalla" to listOf("Pictures/Screenshots", "DCIM/Screenshots"),
            "WhatsApp (fotos y vídeos)" to listOf("Android/media/com.whatsapp/WhatsApp/Media", "WhatsApp/Media"),
            "WhatsApp Business" to listOf("Android/media/com.whatsapp.w4b/WhatsApp Business/Media", "WhatsApp Business/Media"),
            "Telegram" to listOf("Pictures/Telegram", "Telegram"),
            "Descargas" to listOf("Download"),
            "Imágenes" to listOf("Pictures"),
            "Vídeos" to listOf("Movies"),
            "Documentos" to listOf("Documents"),
            "Música" to listOf("Music"),
        )
        return cand.mapNotNull { (n, rutas) -> rutas.map { File(raiz, it) }.firstOrNull { it.isDirectory }?.let { Atajo(n, it) } }
    }

    /** Ruta relativa al almacenamiento (con /), para conservar la estructura en el PC y evitar choques entre carpetas. */
    fun prefijo(raiz: File, carpeta: File): String {
        val r = try { carpeta.canonicalFile.relativeTo(raiz.canonicalFile).invariantSeparatorsPath } catch (e: Exception) { "" }
        return if (r.isEmpty() || r.startsWith("..")) carpeta.name.ifEmpty { "carpeta" } else r
    }

    /** Quita duplicados y las carpetas contenidas en otra ya marcada (si no, se enviarían dos veces). */
    fun sinSolapes(lista: List<File>): List<File> {
        val c = lista.map { try { it.canonicalFile } catch (e: Exception) { it } }.distinct()
        return c.filter { a -> c.none { b ->
            b != a && a.path.startsWith(b.path + File.separator) &&
                a.relativeTo(b).invariantSeparatorsPath.split('/').none { it.startsWith(".") }
        } }
    }

    /** La raíz elegida se respeta, pero no se recorren subcarpetas ocultas por defecto. */
    fun archivosCopia(raiz: File, comprobarCancelacion: () -> Unit, omitir: (File) -> Unit): Sequence<File> =
        raiz.walkTopDown().onEnter { d ->
            comprobarCancelacion()
            (d == raiz || !d.name.startsWith(".")).also { if (!it) omitir(d) }
        }.filter { comprobarCancelacion(); it.isFile && !it.name.endsWith(".part") }

    fun subcarpetas(dir: File): List<File> =
        (dir.listFiles() ?: emptyArray()).filter { it.isDirectory && !it.name.startsWith(".") }.sortedBy { it.name.lowercase() }

    /** Guardado en preferencias: una ruta por línea. */
    fun serializar(l: List<File>) = l.joinToString("\n") { it.path }
    fun leer(s: String) = s.lines().map { it.trim() }.filter { it.isNotEmpty() }.map { File(it) }
}
