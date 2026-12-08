package es.organizador.poc

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest

/** Lógica de la POC: recorre una carpeta, pregunta al receptor qué falta y sube
 *  solo eso. Cada fichero lo confirma el receptor con su SHA-256. */
class Uploader(
    private val base: String, private val token: String, private val device: String,
    private val log: (String) -> Unit, private val progress: (Int, Int) -> Unit,
) {
    @Volatile var cancelado = false
    var enviados = 0; var iguales = 0; var errores = 0
    /** Fecha de modificación original (segundos Unix) de cada fichero visto, por ruta relativa. El PC la usa para
     *  conservarla y, si así está configurado, para nombrar el fichero; también debe llegar en verificar(). */
    private val mtimes = HashMap<String, Long>()
    private fun mtimeDe(f: File): Long = f.lastModified() / 1000

    private fun conn(path: String, method: String): HttpURLConnection {
        val c = URL(base + path).openConnection() as HttpURLConnection
        c.requestMethod = method
        c.connectTimeout = 8000; c.readTimeout = 60000
        c.setRequestProperty("X-Token", token)
        c.setRequestProperty("X-Device", device)
        return c
    }

    private fun sha256(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { i ->
            val buf = ByteArray(1 shl 20)
            while (true) { val n = i.read(buf); if (n < 0) break; md.update(buf, 0, n) }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    private fun leer(c: HttpURLConnection): JSONObject {
        val s = (if (c.responseCode < 400) c.inputStream else c.errorStream)?.bufferedReader()?.readText() ?: "{}"
        return try { JSONObject(s) } catch (e: Exception) { JSONObject().put("ok", false).put("error", s) }
    }

    fun ping(): Boolean {
        val c = conn("/api/v1/ping", "GET")
        return c.responseCode == 200
    }

    private fun subir(f: File, rel: String, sha: String): Boolean {
        val c = conn("/api/v1/file?path=" + URLEncoder.encode(rel, "UTF-8") +
            "&size=${f.length()}&sha256=$sha" + (mtimes[rel]?.takeIf { it > 0 }?.let { "&mtime=$it" } ?: ""), "PUT")
        c.doOutput = true
        c.setFixedLengthStreamingMode(f.length())
        f.inputStream().use { i -> c.outputStream.use { o ->
            val buf = ByteArray(1 shl 18)
            while (true) { val n = i.read(buf); if (n < 0) break; o.write(buf, 0, n) }
        } }
        val r = leer(c)
        return r.optBoolean("ok") && r.optString("sha256") == sha
    }

    /** Pide al receptor que recalcule el hash de lo guardado y lo compare con lo esperado.
     *  Cada elemento: (ruta, tamaño, sha256). Devuelve el JSON del receptor. */
    fun verificar(lista: List<Triple<String, Long, String>>, prueba: Boolean): JSONObject {
        val arr = JSONArray()
        lista.forEach { (rel, size, sha) -> arr.put(JSONObject().put("path", rel).put("size", size).put("sha256", sha).also { o -> mtimes[rel]?.takeIf { it > 0 }?.let { o.put("mtime", it) } }) }
        val c = conn("/api/v1/verify", "POST")
        c.doOutput = true
        val b = JSONObject().put("files", arr).put("prueba", prueba).toString().toByteArray()
        c.setFixedLengthStreamingMode(b.size)
        c.outputStream.use { it.write(b) }
        return leer(c)
    }

    /** Varias carpetas: cada una conserva su estructura bajo `prefijo` (p. ej. DCIM/Camera/...). Un solo "done" al final. */
    fun ejecutarVarias(carpetas: List<Pair<File, String>>) {
        for ((dir, pre) in carpetas) {
            if (cancelado) { log("Cancelado."); return }
            log("— Carpeta: ${dir.path} —")
            ejecutar(dir, pre, cerrar = false)
        }
        enviarFin()
    }

    private fun enviarFin() {
        val c = conn("/api/v1/done", "POST")
        c.doOutput = true
        val b = JSONObject().put("enviados", enviados).put("iguales", iguales).put("errores", errores).toString().toByteArray()
        c.setFixedLengthStreamingMode(b.size)
        c.outputStream.use { it.write(b) }
        leer(c)
        log("Fin: $enviados enviados, $iguales ya estaban, $errores errores.")
    }

    fun ejecutar(raiz: File, prefijo: String = "", cerrar: Boolean = true) {
        val ficheros = raiz.walkTopDown().filter { it.isFile && !it.name.endsWith(".part") }.toList()
        log("${ficheros.size} ficheros en ${raiz.path}")
        var hechos = 0
        for (lote in ficheros.chunked(100)) {
            if (cancelado) { log("Cancelado."); return }
            val info = lote.map { f ->
                val rel = (if (prefijo.isEmpty()) "" else prefijo.trimEnd('/') + "/") + f.relativeTo(raiz).invariantSeparatorsPath
                Triple(f, rel, sha256(f))
            }
            val arr = JSONArray()
            info.forEach { (f, rel, sha) ->
                mtimes[rel] = mtimeDe(f)
                arr.put(JSONObject().put("path", rel).put("size", f.length()).put("sha256", sha).also { o -> if (mtimes[rel]!! > 0) o.put("mtime", mtimes[rel]!!) })
            }
            val c = conn("/api/v1/manifest", "POST")
            c.doOutput = true
            val body = JSONObject().put("files", arr).toString().toByteArray()
            c.setFixedLengthStreamingMode(body.size)
            c.outputStream.use { it.write(body) }
            val r = leer(c)
            if (!r.optBoolean("ok")) { log("❌ manifest: ${r.optString("error")}"); errores += lote.size; continue }
            val acc = r.getJSONArray("resultado")
            for ((i, t) in info.withIndex()) {
                if (cancelado) { log("Cancelado."); return }
                val (f, rel, sha) = t
                if (acc.getJSONObject(i).getString("accion") == "igual") {
                    iguales++; log("⏭️ ya estaba: $rel")
                } else {
                    var ok = false
                    for (intento in 1..3) {
                        try { if (subir(f, rel, sha)) { ok = true; break } }
                        catch (e: Exception) { log("⚠️ $rel intento $intento: ${e.message}") }
                    }
                    if (ok) { enviados++; log("✅ $rel (verificado por el receptor)") }
                    else { errores++; log("❌ $rel") }
                }
                hechos++; progress(hechos, ficheros.size)
            }
        }
        if (cerrar) enviarFin()
    }
}
