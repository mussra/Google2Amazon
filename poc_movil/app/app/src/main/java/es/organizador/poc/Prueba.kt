package es.organizador.poc

import java.io.File
import java.security.MessageDigest
import java.util.Random

/** Prueba de extremo a extremo: crea datos de ejemplo, los envía con el flujo normal y
 *  los valida en los dos lados. Solo java.io, para poder probarla en la JVM. */
object Prueba {
    class Esperado(val rel: String, val size: Long, val sha: String)
    class Informe(val ok: Boolean, val fallos: List<String>, val total: Int, val bytes: Long)

    fun sha256(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { i ->
            val buf = ByteArray(1 shl 20)
            while (true) { val n = i.read(buf); if (n < 0) break; md.update(buf, 0, n) }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    /** Crea ficheros de ejemplo con contenido distinto en cada ejecución (semilla). */
    fun crear(dir: File, semilla: Long): List<Esperado> {
        if (dir.exists()) dir.deleteRecursively()
        dir.mkdirs()
        val r = Random(semilla)
        fun bytes(n: Int) = ByteArray(n).also { r.nextBytes(it) }
        val casos = listOf(
            "texto.txt" to "Prueba $semilla\nHola, línea con acentos y ñ.\n".toByteArray(),
            "vacio.dat" to ByteArray(0),
            "un byte.bin" to byteArrayOf((semilla % 251).toInt().toByte()),
            "fotos/IMG_0001.jpg" to bytes(180_000),
            "fotos/IMG_0002.jpg" to bytes(2_400_000),
            "fotos/verano 2026/ñandú (1).png" to bytes(65_536),
            "fotos/verano 2026/mismo_contenido_a.bin" to bytes(1000),
            "docs/informe.pdf" to bytes(500_000),
            "docs/sub/notas.md" to "# Notas\n- ${r.nextLong()}\n".toByteArray(),
            "videos/clip.mp4" to bytes(9_000_000),
            "limite_1MiB.bin" to bytes(1 shl 20),
            "limite_1MiB_mas1.bin" to bytes((1 shl 20) + 1),
        )
        val salida = ArrayList<Esperado>()
        for ((rel, datos) in casos) {
            val f = File(dir, rel); f.parentFile?.mkdirs(); f.writeBytes(datos)
            salida.add(Esperado(rel, f.length(), sha256(f)))
        }
        // dos ficheros con el mismo contenido en rutas distintas
        val dup = bytes(4096)
        for (rel in listOf("copias/igual_1.bin", "copias/otra/igual_2.bin")) {
            val f = File(dir, rel); f.parentFile?.mkdirs(); f.writeBytes(dup)
            salida.add(Esperado(rel, f.length(), sha256(f)))
        }
        return salida
    }

    /** Ejecuta la prueba completa. Registra solo avisos y el resumen; el detalle va en el Informe. */
    fun ejecutar(base: String, token: String, dispositivo: String, dir: File,
                 log: (String) -> Unit, progreso: (Int, Int) -> Unit,
                 semilla: Long = System.currentTimeMillis()): Informe {
        val fallos = ArrayList<String>()
        val disp = "$dispositivo (prueba)"
        val esp = crear(dir, semilla)
        val total = esp.size
        val bytes = esp.sumOf { it.size }
        log("1/5 Creados $total ficheros de ejemplo (${bytes / 1024} KB) en ${dir.path}")
        val silencioso: (String) -> Unit = { if (!it.startsWith("✅") && !it.startsWith("⏭")) log(it) }

        // 2. envío normal
        log("2/5 Enviando al PC con el flujo normal...")
        val u1 = Uploader(base, token, disp, silencioso, progreso)
        u1.ejecutar(dir)
        // En repeticiones el PC ya tiene los ficheros de contenido fijo (el vacío, y a veces el de un byte):
        // pueden contar como "ya estaban", pero nunca uno de los aleatorios.
        val fijos = esp.count { it.size <= 1L }
        if (u1.enviados + u1.iguales != total || u1.iguales > fijos)
            fallos.add("Envío: se esperaban $total entre enviados y ya existentes (máx. $fijos ya existentes) y fueron ${u1.enviados} enviados y ${u1.iguales} ya estaban")
        if (u1.errores != 0) fallos.add("Envío: ${u1.errores} ficheros con error")

        // 3. validación móvil <-> PC: el PC recalcula el hash de lo guardado
        log("3/5 Validando: el PC recalcula el hash de lo guardado...")
        val lista = esp.map { Triple(it.rel, it.size, it.sha) }
        val v = u1.verificar(lista, true)
        if (!v.optBoolean("ok")) fallos.add("PC: la validación falló (${v.optString("error")})")
        else {
            val rs = v.getJSONArray("resultado")
            for (i in 0 until rs.length()) {
                val o = rs.getJSONObject(i)
                val e = esp[i]
                when {
                    o.getString("path") != e.rel -> fallos.add("PC: orden inesperado en ${e.rel}")
                    o.getString("estado") == "falta" -> fallos.add("PC: falta ${e.rel}")
                    o.getString("estado") == "distinto" -> fallos.add("PC: contenido distinto en ${e.rel}")
                    o.getString("sha256") != e.sha -> fallos.add("PC: hash distinto al del móvil en ${e.rel}")
                }
            }
            val rsum = v.getJSONObject("resumen")
            if (rsum.getInt("total") != total) fallos.add("PC: validó ${rsum.getInt("total")} de $total")
        }

        // 4. el origen no ha cambiado y reenviar no duplica nada
        log("4/5 Comprobando el origen y que reenviar no duplica...")
        for (e in esp) {
            val f = File(dir, e.rel)
            if (!f.isFile || f.length() != e.size || sha256(f) != e.sha) fallos.add("Móvil: el original cambió: ${e.rel}")
        }
        val u2 = Uploader(base, token, disp, silencioso, { _, _ -> })
        u2.ejecutar(dir)
        if (u2.enviados != 0 || u2.iguales != total || u2.errores != 0)
            fallos.add("Reenvío: esperado 0 enviados y $total ya estaban; fue ${u2.enviados}/${u2.iguales}/${u2.errores} errores")

        // 5. el validador detecta una diferencia (hash falso)
        log("5/5 Comprobando que el validador detecta un fichero alterado...")
        val falso = listOf(Triple(esp[0].rel, esp[0].size, "0".repeat(64)))
        val d = u1.verificar(falso, false)
        val est = d.optJSONArray("resultado")?.optJSONObject(0)?.optString("estado")
        if (est != "distinto") fallos.add("Validador: no detectó un hash alterado (devolvió $est)")

        return Informe(fallos.isEmpty(), fallos, total, bytes)
    }
}
