package es.organizador.poc

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit
import okhttp3.Call
import okhttp3.Headers
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okio.BufferedSink
import java.net.URLEncoder
import java.security.MessageDigest

/** Lógica de la POC: recorre una carpeta, pregunta al receptor qué falta y sube
 *  solo eso. Cada fichero lo confirma el receptor con su SHA-256. */
class Uploader(
    private val base: String, private val token: String, private val device: String,
    private val log: (String) -> Unit, private val progress: (Int, Int) -> Unit,
) {
    @Volatile var cancelado = false
        private set
    private val bloqueo = Any()
    private var activa: Call? = null
    var enviados = 0; var iguales = 0; var errores = 0
    /** Fecha original (segundos Unix), por ruta relativa. */
    private val mtimes = HashMap<String, Long>()
    private fun mtimeDe(f: File): Long = f.lastModified() / 1000

    companion object {
        private val http = OkHttpClient.Builder().connectTimeout(8, TimeUnit.SECONDS)
            .readTimeout(60, TimeUnit.SECONDS).writeTimeout(60, TimeUnit.SECONDS)
            .retryOnConnectionFailure(false).followRedirects(false).build()
        private val httpCopia = http.newBuilder().readTimeout(90, TimeUnit.SECONDS).writeTimeout(90, TimeUnit.SECONDS).build()
        private val json = "application/json; charset=utf-8".toMediaType()
    }

    class CopiaCancelada : IOException("Copia cancelada")

    fun detener() {
        val llamada = synchronized(bloqueo) { cancelado = true; activa }
        llamada?.cancel()
    }

    private fun comprobarCancelacion() { if (cancelado) throw CopiaCancelada() }

    private data class Respuesta(val codigo: Int, val json: JSONObject)

    private fun solicitar(path: String, method: String, body: RequestBody? = null): Respuesta {
        val h = Headers.Builder().add("X-Token", token)
            .addUnsafeNonAscii("X-Device", device.replace('\r', ' ').replace('\n', ' ')).build()
        val cliente = if (path.startsWith("/api/v1/file?") || path == "/api/v1/manifest") httpCopia else http
        val llamada = cliente.newCall(Request.Builder().url(base + path).headers(h).method(method, body).build())
        synchronized(bloqueo) { comprobarCancelacion(); activa = llamada }
        try {
            return llamada.execute().use { r ->
                val contenido = r.body?.string().orEmpty()
                comprobarCancelacion()
                Respuesta(r.code, runCatching { JSONObject(contenido) }.getOrElse { JSONObject().put("ok", false) })
            }
        } catch (e: IOException) {
            comprobarCancelacion()
            throw e
        } finally {
            synchronized(bloqueo) { if (activa === llamada) activa = null }
        }
    }

    private fun sha256(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { i ->
            val buf = ByteArray(1 shl 20)
            while (true) { comprobarCancelacion(); val n = i.read(buf); if (n < 0) break; md.update(buf, 0, n) }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    fun ping(): Boolean = solicitar("/api/v1/ping", "GET").codigo == 200

    private fun textoError(t: String): String =
        (if (token.isEmpty()) t else t.replace(token, "[clave oculta]")).take(300)

    private fun errorHttp(codigo: Int, json: JSONObject, defecto: String): String =
        "HTTP $codigo: " + textoError(json.optString("error").ifBlank { defecto })

    /** Devuelve el motivo del fallo o null si el receptor verificó el archivo. */
    private fun subir(f: File, rel: String, sha: String): String? {
        val size = f.length()
        val body = object : RequestBody() {
            override fun contentType() = "application/octet-stream".toMediaType()
            override fun contentLength() = size
            override fun isOneShot() = true
            override fun writeTo(sink: BufferedSink) {
                f.inputStream().use { i ->
                    val buf = ByteArray(1 shl 18)
                    while (true) {
                        comprobarCancelacion()
                        val n = i.read(buf)
                        if (n < 0) break
                        sink.write(buf, 0, n)
                    }
                }
            }
        }
        val (codigo, r) = solicitar("/api/v1/file?path=" + URLEncoder.encode(rel, "UTF-8") +
            "&size=$size&sha256=$sha" + (mtimes[rel]?.takeIf { it > 0 }?.let { "&mtime=$it" } ?: ""), "PUT", body)
        if (codigo !in 200..299 || !r.optBoolean("ok")) return errorHttp(codigo, r, "el receptor no confirmó el archivo")
        return if (r.optString("sha256") == sha) null else "HTTP $codigo: la huella de confirmación no coincide"
    }

    /** Pide al receptor que recalcule el hash de lo guardado y lo compare con lo esperado.
     *  Cada elemento: (ruta, tamaño, sha256). Devuelve el JSON del receptor. */
    fun verificar(lista: List<Triple<String, Long, String>>, prueba: Boolean): JSONObject {
        val arr = JSONArray()
        lista.forEach { (rel, size, sha) -> arr.put(JSONObject().put("path", rel).put("size", size).put("sha256", sha).also { o -> mtimes[rel]?.takeIf { it > 0 }?.let { o.put("mtime", it) } }) }
        val b = JSONObject().put("files", arr).put("prueba", prueba).toString().toRequestBody(json)
        return solicitar("/api/v1/verify", "POST", b).json
    }

    /** Varias carpetas: cada una conserva su estructura bajo `prefijo` (p. ej. DCIM/Camera/...). Un solo "done" al final. */
    fun ejecutarVarias(carpetas: List<Pair<File, String>>) {
        for ((dir, pre) in carpetas) {
            comprobarCancelacion()
            log("— Carpeta: ${dir.path} —")
            ejecutar(dir, pre, cerrar = false)
        }
        enviarFin()
    }

    private fun enviarFin() {
        val b = JSONObject().put("enviados", enviados).put("iguales", iguales).put("errores", errores).toString().toRequestBody(json)
        solicitar("/api/v1/done", "POST", b)
        log("Fin: $enviados enviados, $iguales ya estaban, $errores errores.")
    }

    fun ejecutar(raiz: File, prefijo: String = "", cerrar: Boolean = true) {
        val ficheros = Carpetas.archivosCopia(raiz, ::comprobarCancelacion) {
            log("⏭️ carpeta oculta omitida: ${it.path}")
        }.toList()
        log("${ficheros.size} ficheros en ${raiz.path}")
        var hechos = 0
        for (lote in ficheros.chunked(100)) {
            comprobarCancelacion()
            val info = lote.map { f ->
                val rel = (if (prefijo.isEmpty()) "" else prefijo.trimEnd('/') + "/") + f.relativeTo(raiz).invariantSeparatorsPath
                val digest = try { sha256(f) } catch (e: Exception) {
                    comprobarCancelacion()
                    throw IOException("No se pudo leer $rel: ${textoError(e.message ?: e.javaClass.simpleName)}", e)
                }
                Triple(f, rel, digest)
            }
            val arr = JSONArray()
            info.forEach { (f, rel, sha) ->
                mtimes[rel] = mtimeDe(f)
                arr.put(JSONObject().put("path", rel).put("size", f.length()).put("sha256", sha).also { o -> if (mtimes[rel]!! > 0) o.put("mtime", mtimes[rel]!!) })
            }
            val body = JSONObject().put("files", arr).toString().toRequestBody(json)
            val detalle = "manifest: lote de ${lote.size} archivos (${info.first().second} → ${info.last().second})"
            val (codigo, r) = try {
                reintentarManifest({ comprobarCancelacion(); log("⚠️ $detalle: tiempo de espera agotado; reintentando una vez") }) {
                    solicitar("/api/v1/manifest", "POST", body)
                }
            } catch (e: IOException) {
                comprobarCancelacion()
                throw IOException("$detalle: ${e.javaClass.simpleName}: ${textoError(e.message ?: "sin detalle")}", e)
            }
            if (codigo !in 200..299 || !r.optBoolean("ok")) {
                log("❌ $detalle: ${errorHttp(codigo, r, "el receptor no confirmó la lista")}")
                errores += lote.size
                hechos += lote.size
                progress(hechos, ficheros.size)
                continue
            }
            val acc = r.getJSONArray("resultado")
            for ((i, t) in info.withIndex()) {
                comprobarCancelacion()
                val (f, rel, sha) = t
                if (acc.getJSONObject(i).getString("accion") == "igual") {
                    iguales++; log("⏭️ ya estaba: $rel")
                } else {
                    var motivo: String? = null
                    for (intento in 1..3) {
                        motivo = try { subir(f, rel, sha) }
                        catch (e: Exception) { comprobarCancelacion(); "${e.javaClass.simpleName}: ${textoError(e.message ?: "sin detalle")}" }
                        if (motivo == null) break
                        log("⚠️ $rel intento $intento: $motivo")
                    }
                    if (motivo == null) { enviados++; log("✅ $rel (verificado por el receptor)") }
                    else { errores++; log("❌ $rel: $motivo") }
                }
                hechos++; progress(hechos, ficheros.size)
            }
        }
        if (cerrar) enviarFin()
    }
}

/** Solo el manifiesto se repite aquí: no vuelve a enviar ningún archivo ni repite la notificación de fin. */
internal fun <T> reintentarManifest(avisar: () -> Unit, pedir: () -> T): T = try {
    pedir()
} catch (_: SocketTimeoutException) {
    avisar()
    pedir()
}
