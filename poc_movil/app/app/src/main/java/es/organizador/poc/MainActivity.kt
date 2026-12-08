package es.organizador.poc

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.WindowManager
import android.widget.*
import java.io.File

class MainActivity : Activity() {
    private lateinit var log: TextView
    private lateinit var bar: ProgressBar
    private lateinit var boton: Button
    private lateinit var estado: TextView
    private lateinit var scrollLog: ScrollView
    private var up: Uploader? = null
    private val registro = SpannableStringBuilder()

    override fun onCreate(s: Bundle?) {
        super.onCreate(s)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val p = getSharedPreferences("poc", MODE_PRIVATE)
        val c = this

        val raiz = ScrollView(this).apply { setBackgroundColor(Ui.FONDO); isFillViewport = true }
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val pad = Ui.dp(c, 18)
        col.setPadding(pad, pad, pad, pad)
        raiz.addView(col)
        raiz.setOnApplyWindowInsetsListener { v, ins ->
            @Suppress("DEPRECATION")
            col.setPadding(pad + ins.systemWindowInsetLeft, pad + ins.systemWindowInsetTop,
                pad + ins.systemWindowInsetRight, pad + ins.systemWindowInsetBottom)
            ins
        }

        col.addView(Ui.texto(c, "Copia de seguridad", 26f, Ui.TEXTO, true))
        col.addView(Ui.texto(c, "Envía tus archivos al PC por WiFi, con verificación de cada fichero.", 14f, Ui.TEXTO2)
            .apply { setPadding(0, Ui.dp(c, 4), 0, Ui.dp(c, 16)) })

        // --- Conexión ---
        val cx = Ui.tarjeta(c, "Conexión")
        estado = Ui.texto(c, "Sin conexión configurada", 14f, Ui.TEXTO2).apply { setPadding(0, Ui.dp(c, 8), 0, 0) }
        cx.addView(estado)
        val buscar = Ui.botonSecundario(c, "Buscar PC en la red")
        cx.addView(buscar, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(c, 12) })
        val ayuda = Ui.texto(c, "Comprueba que el receptor está abierto en el PC y que el móvil está en el mismo WiFi (no en la red de invitados). " +
            "En Windows, permite Python en redes privadas (puertos UDP 8766 y TCP 8765). Si el router tiene " +
            "\"aislamiento de clientes\", desactívalo. Mientras tanto puedes escribir la dirección a mano.", 13f, Ui.TEXTO2)
            .apply { visibility = android.view.View.GONE; setPadding(0, Ui.dp(c, 8), 0, 0) }
        val enlaceAyuda = Ui.texto(c, "¿No aparece?", 13f, Ui.ACENTO).apply {
            setPadding(0, Ui.dp(c, 10), 0, Ui.dp(c, 4)); visibility = android.view.View.GONE
            setOnClickListener { ayuda.visibility = if (ayuda.visibility == android.view.View.GONE) android.view.View.VISIBLE else android.view.View.GONE }
        }
        cx.addView(enlaceAyuda); cx.addView(ayuda)
        val (fHost, host) = Ui.campo(c, "Dirección del PC (IP:puerto)", p.getString("host", "") ?: "", mono = true, pista = "192.168.1.20:8765")
        val (fTok, token) = Ui.campo(c, "Clave de acceso (opcional)", p.getString("token", "") ?: "", secreto = true, pista = "vacía = sin clave; si usas, mínimo 8")
        val (fDisp, disp) = Ui.campo(c, "Nombre de este móvil", p.getString("disp", Build.MODEL) ?: Build.MODEL)
        cx.addView(fHost); cx.addView(fTok); cx.addView(fDisp)
        col.addView(cx)
        col.addView(Ui.hueco(c, 12))

        // --- Qué copiar ---
        val qc = Ui.tarjeta(c, "Qué copiar")
        val almacen = Environment.getExternalStorageDirectory()
        val seleccion = Carpetas.leer(p.getString("carpetas", "") ?: "").toMutableList()
        var alCambiar: () -> Unit = {}
        val zonaAtajos = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
        val zonaMarcadas = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
        fun guardarSel() { p.edit().putString("carpetas", Carpetas.serializar(seleccion)).apply() }
        fun pintar() {
            zonaAtajos.removeAllViews(); zonaMarcadas.removeAllViews()
            val marcadas = seleccion.map { try { it.canonicalPath } catch (e: Exception) { it.path } }.toSet()
            for (a in Carpetas.atajos(almacen)) {
                val cb = CheckBox(c).apply {
                    text = a.nombre; setTextColor(Ui.TEXTO); textSize = 15f
                    isChecked = (try { a.ruta.canonicalPath } catch (e: Exception) { a.ruta.path }) in marcadas
                    setOnCheckedChangeListener { _, on ->
                        if (on) { if (seleccion.none { it.path == a.ruta.path }) seleccion.add(a.ruta) } else seleccion.removeAll { it.path == a.ruta.path }
                        guardarSel(); pintar(); alCambiar()
                    }
                }
                zonaAtajos.addView(cb)
            }
            zonaMarcadas.addView(Ui.texto(c, if (seleccion.isEmpty()) "Ninguna carpeta marcada todavía" else "Se copiarán (${seleccion.size}):", 12f, Ui.TEXTO2)
                .apply { setPadding(0, Ui.dp(c, 10), 0, Ui.dp(c, 4)) })
            for (d in seleccion.toList()) {
                val fila = LinearLayout(c).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
                fila.addView(Ui.texto(c, d.path.removePrefix(almacen.path + "/"), 13f, Ui.TEXTO).apply { typeface = Typeface.MONOSPACE },
                    LinearLayout.LayoutParams(0, -2, 1f))
                fila.addView(Ui.texto(c, "Quitar", 13f, Ui.ACENTO).apply {
                    setPadding(Ui.dp(c, 12), Ui.dp(c, 10), 0, Ui.dp(c, 10))
                    setOnClickListener { seleccion.remove(d); guardarSel(); pintar(); alCambiar() }
                })
                zonaMarcadas.addView(fila)
            }
        }
        fun explorar(dir: File) {
            val hijos = Carpetas.subcarpetas(dir)
            val items = mutableListOf<String>()
            val sube = dir.path != almacen.path && dir.parentFile != null
            if (sube) items.add("⬆ Subir")
            items.add("✔ Marcar esta carpeta")
            hijos.forEach { items.add("📁 " + it.name) }
            android.app.AlertDialog.Builder(this, android.R.style.Theme_Material_Dialog_Alert)
                .setTitle(dir.path.removePrefix(almacen.path).ifEmpty { "/" }.let { "Almacenamiento$it" })
                .setItems(items.toTypedArray()) { _, i ->
                    val j = if (sube) i else i + 1
                    when {
                        j == 0 -> explorar(dir.parentFile!!)
                        j == 1 -> { if (seleccion.none { it.path == dir.path }) seleccion.add(dir); guardarSel(); pintar(); alCambiar() }
                        else -> explorar(hijos[j - 2])
                    }
                }
                .setNegativeButton("Cerrar", null).show()
        }
        qc.addView(Ui.texto(c, "Marca las carpetas del móvil que quieres enviar:", 13f, Ui.TEXTO2).apply { setPadding(0, Ui.dp(c, 8), 0, Ui.dp(c, 4)) })
        qc.addView(zonaAtajos)
        val explorarBtn = Ui.botonSecundario(c, "Explorar otras carpetas…")
        qc.addView(explorarBtn, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(c, 8) })
        qc.addView(zonaMarcadas)
        // Avanzado: ruta a mano (se añade a la lista; si la lista está vacía se usa tal cual al copiar)
        val (fCar, carpeta) = Ui.campo(c, "Avanzado: ruta a mano", p.getString("carpeta", "") ?: "", mono = true, pista = "/sdcard/POC_copia")
        val anadir = Ui.botonSecundario(c, "Añadir esta ruta a la lista")
        val avanzado = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL; visibility = android.view.View.GONE }
        avanzado.addView(fCar); avanzado.addView(anadir, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(c, 8) })
        qc.addView(Ui.texto(c, "Avanzado: escribir una ruta", 13f, Ui.ACENTO).apply {
            setPadding(0, Ui.dp(c, 14), 0, Ui.dp(c, 4))
            setOnClickListener { avanzado.visibility = if (avanzado.visibility == android.view.View.GONE) android.view.View.VISIBLE else android.view.View.GONE }
        })
        qc.addView(avanzado)
        explorarBtn.setOnClickListener { if (permiso()) explorar(almacen) }
        anadir.setOnClickListener {
            val d = File(carpeta.text.toString().trim())
            if (d.path.isEmpty() || !d.isDirectory) escribir("❌ La carpeta no existe: ${d.path}")
            else { if (seleccion.none { it.path == d.path }) seleccion.add(d); guardarSel(); pintar(); alCambiar(); carpeta.setText("") }
        }
        pintar()
        col.addView(qc)
        col.addView(Ui.hueco(c, 16))

        boton = Ui.botonPrimario(c, "Copiar ahora")
        col.addView(boton, LinearLayout.LayoutParams(-1, -2))
        val motivo = Ui.texto(c, "", 12f, Ui.TEXTO2).apply { gravity = Gravity.CENTER; setPadding(0, Ui.dp(c, 8), 0, 0) }
        col.addView(motivo, LinearLayout.LayoutParams(-1, -2))
        fun validar() {
            if (up != null) return
            val falta = when {
                host.text.isBlank() -> "Falta la dirección del PC"
                seleccion.isEmpty() && carpeta.text.isBlank() -> "Marca al menos una carpeta"
                token.text.isNotBlank() && token.text.trim().length < 8 -> "La clave, si la usas, debe tener al menos 8 caracteres"
                else -> ""
            }
            motivo.text = falta
            boton.isEnabled = falta.isEmpty()
            if (falta.isEmpty()) Ui.estiloPrimarioNormal(boton, c)
            else { boton.setTextColor(Ui.DESHAB_TX); boton.background = Ui.forma(c, Ui.DESHAB_BG, null, 14) }
        }
        val vigila = object : android.text.TextWatcher {
            override fun afterTextChanged(e: android.text.Editable?) = validar()
            override fun beforeTextChanged(a: CharSequence?, b: Int, c2: Int, d: Int) {}
            override fun onTextChanged(a: CharSequence?, b: Int, c2: Int, d: Int) {}
        }
        host.addTextChangedListener(vigila); token.addTextChangedListener(vigila); carpeta.addTextChangedListener(vigila)
        alCambiar = { validar() }
        validar()
        bar = Ui.barra(c).apply { visibility = android.view.View.INVISIBLE }
        col.addView(bar, LinearLayout.LayoutParams(-1, Ui.dp(c, 8)).apply { topMargin = Ui.dp(c, 12) })

        // --- Actividad ---
        val ac = Ui.tarjeta(c, "Actividad")
        log = TextView(this).apply {
            textSize = 12f; typeface = Typeface.MONOSPACE; setTextColor(Ui.TEXTO2); setTextIsSelectable(true)
            setPadding(0, Ui.dp(c, 8), 0, 0)
        }
        scrollLog = ScrollView(this)
        scrollLog.addView(log)
        ac.addView(scrollLog, LinearLayout.LayoutParams(-1, Ui.dp(c, 220)))
        col.addView(ac)

        // --- Diagnóstico (no estorba al flujo principal: va al final) ---
        col.addView(Ui.hueco(c, 12))
        val dg = Ui.tarjeta(c, "Prueba del sistema")
        dg.addView(Ui.texto(c, "Crea datos de ejemplo en la carpeta de la prueba, los envía al PC y comprueba la copia en el móvil y en el PC. " +
            "Si todo va bien, borra los datos de ejemplo.", 13f, Ui.TEXTO2).apply { setPadding(0, Ui.dp(c, 8), 0, Ui.dp(c, 4)) })
        val probar = Ui.botonSecundario(c, "Probar con datos de ejemplo")
        dg.addView(probar, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(c, 8) })
        col.addView(dg)
        setContentView(raiz)

        if (host.text.isNotBlank()) estado.text = "Último PC: ${host.text}"
        buscar.setOnClickListener { buscarPc(host, buscar, enlaceAyuda) }
        if (host.text.isBlank()) buscarPc(host, buscar, enlaceAyuda)

        probar.setOnClickListener {
            if (up != null) { escribir("⚠ Espera a que termine la copia en curso."); return@setOnClickListener }
            if (host.text.isBlank() || (token.text.isNotBlank() && token.text.trim().length < 8)) {
                escribir("⚠ Para probar, rellena la dirección del PC (y una clave válida si la usas)."); return@setOnClickListener
            }
            if (!permiso()) return@setOnClickListener
            val dir = File(carpeta.text.toString().trim().ifEmpty { "/sdcard/POC_copia" }, "_prueba_sistema")
            val base = "http://" + host.text.toString().trim()
            val tk = token.text.toString().trim()
            val nombre = disp.text.toString().trim().ifEmpty { Build.MODEL }
            // marcador para bloquear el botón principal y evitar dos tareas a la vez
            up = Uploader(base, tk, nombre, { }, { _, _ -> })
            Ui.deshabilitar(probar, this, true); probar.text = "Probando..."
            boton.isEnabled = false; Ui.estiloPrimarioNormal(boton, c); boton.setTextColor(Ui.DESHAB_TX); boton.background = Ui.forma(c, Ui.DESHAB_BG, null, 14)
            escribir("— Prueba del sistema —")
            bar.progress = 0; bar.visibility = android.view.View.VISIBLE
            Thread {
                var inf: Prueba.Informe? = null
                try {
                    if (!up!!.ping()) escribir("❌ El receptor no responde o la clave no coincide (si el receptor tiene clave, escríbela; si no, déjala vacía).")
                    else inf = Prueba.ejecutar(base, tk, nombre, dir, { escribir(it) },
                        { a, b -> runOnUiThread { bar.max = b; bar.progress = a; estado.text = "Prueba: $a de $b" } })
                } catch (e: Exception) { escribir("❌ ${e.javaClass.simpleName}: ${e.message}") }
                if (inf != null) {
                    if (inf.ok) {
                        dir.deleteRecursively()
                        escribir("✅ PRUEBA CORRECTA: ${inf.total} ficheros (${inf.bytes / 1024} KB) validados en el móvil y en el PC. Datos de ejemplo borrados del móvil.")
                    } else {
                        escribir("❌ PRUEBA FALLIDA: ${inf.fallos.size} problema(s). Los datos de ejemplo se conservan en ${dir.path}")
                        inf.fallos.forEach { escribir("❌ $it") }
                    }
                }
                runOnUiThread {
                    up = null; Ui.deshabilitar(probar, this, false); probar.text = "Probar con datos de ejemplo"; validar()
                    estado.text = when { inf == null -> "Prueba no completada"; inf.ok -> "Prueba correcta"; else -> "Prueba fallida" }
                    estado.setTextColor(if (inf?.ok == true) Ui.OK else Ui.ERROR)
                }
            }.start()
        }

        boton.setOnClickListener {
            if (up != null) { up?.cancelado = true; return@setOnClickListener }
            if (!permiso()) return@setOnClickListener
            p.edit().putString("host", host.text.toString()).putString("token", token.text.toString())
                .putString("disp", disp.text.toString()).putString("carpeta", carpeta.text.toString()).apply()
            val destinos: List<File> = if (seleccion.isNotEmpty()) Carpetas.sinSolapes(seleccion) else listOf(File(carpeta.text.toString().trim()))
            val faltan = destinos.filter { !it.isDirectory }
            if (faltan.isNotEmpty()) { faltan.forEach { escribir("❌ La carpeta no existe: ${it.path}") }; return@setOnClickListener }
            val u = Uploader("http://" + host.text.toString().trim(), token.text.toString().trim(),
                disp.text.toString().trim().ifEmpty { Build.MODEL }, { escribir(it) },
                { a, b -> runOnUiThread { bar.max = b; bar.progress = a; estado.text = "Copiando $a de $b" } })
            up = u
            boton.text = "Detener"; Ui.estiloPrimarioDetener(boton, c)
            bar.progress = 0; bar.visibility = android.view.View.VISIBLE
            Thread {
                try {
                    if (!u.ping()) escribir("❌ El receptor no responde o la clave no coincide (si el receptor tiene clave, escríbela; si no, déjala vacía).")
                    else if (seleccion.isNotEmpty()) u.ejecutarVarias(destinos.map { it to Carpetas.prefijo(almacen, it) })
                    else u.ejecutar(destinos[0])
                } catch (e: Exception) { escribir("❌ ${e.javaClass.simpleName}: ${e.message}") }
                runOnUiThread {
                    up = null; boton.text = "Copiar ahora"; validar()
                    estado.text = "Terminado: ${u.enviados} enviados, ${u.iguales} ya estaban, ${u.errores} errores"
                    estado.setTextColor(if (u.errores == 0) Ui.OK else Ui.AVISO)
                }
            }.start()
        }
    }

    /** Directed broadcast de la subred WiFi (algunas redes descartan 255.255.255.255). */
    private fun difusionSubred(): String? {
        return try {
            @Suppress("DEPRECATION")
            val d = (applicationContext.getSystemService(WIFI_SERVICE) as android.net.wifi.WifiManager).dhcpInfo
            if (d == null || d.ipAddress == 0) null else {
                val b = (d.ipAddress and d.netmask) or d.netmask.inv()
                "${b and 0xff}.${(b shr 8) and 0xff}.${(b shr 16) and 0xff}.${(b shr 24) and 0xff}"
            }
        } catch (e: Exception) { null }
    }

    private fun buscarPc(host: EditText, btn: Button, enlaceAyuda: TextView) {
        Ui.deshabilitar(btn, this, true); btn.text = "Buscando..."
        estado.setTextColor(Ui.TEXTO2); estado.text = "Buscando receptores en la red..."
        Thread {
            val destinos = listOfNotNull("255.255.255.255", difusionSubred())
            val r = try { Discovery.buscar(destinos = destinos, alRonda = { n -> if (n > 1) runOnUiThread { estado.text = "Buscando receptores en la red... (intento $n de ${Discovery.RONDAS_MS.size})" } }) } catch (e: Exception) { emptyList() }
            runOnUiThread {
                Ui.deshabilitar(btn, this, false); btn.text = "Buscar PC en la red"
                when {
                    r.isEmpty() -> {
                        estado.setTextColor(Ui.AVISO); estado.text = "No se encontró ningún PC tras ${Discovery.RONDAS_MS.size} intentos. Comprueba que el PC está encendido, el receptor abierto y que el móvil usa la misma Wi-Fi."
                        enlaceAyuda.visibility = android.view.View.VISIBLE
                        escribir("⚠ Búsqueda sin resultados.")
                    }
                    r.size == 1 -> elegido(host, r[0], enlaceAyuda)
                    else -> android.app.AlertDialog.Builder(this, android.R.style.Theme_Material_Dialog_Alert).setTitle("Elige el PC")
                        .setItems(r.map { it.toString() }.toTypedArray()) { _, i -> elegido(host, r[i], enlaceAyuda) }.show()
                }
            }
        }.start()
    }

    private fun elegido(host: EditText, r: Receptor, enlaceAyuda: TextView) {
        enlaceAyuda.visibility = android.view.View.GONE
        host.setText(r.hostPuerto)
        estado.setTextColor(Ui.OK); estado.text = "PC encontrado: ${r.nombre}"
        escribir("Encontrado: $r")
    }

    private fun permiso(): Boolean {
        if (Build.VERSION.SDK_INT >= 30 && !Environment.isExternalStorageManager()) {
            escribir("Concede 'Acceso a todos los archivos' a esta app y vuelve.")
            startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
            return false
        }
        if (Build.VERSION.SDK_INT < 30) requestPermissions(arrayOf(android.Manifest.permission.READ_EXTERNAL_STORAGE), 1)
        return true
    }

    private fun escribir(t: String) = runOnUiThread {
        val color = when {
            t.startsWith("✅") -> Ui.OK
            t.startsWith("❌") -> Ui.ERROR
            t.startsWith("⚠") -> Ui.AVISO
            t.startsWith("⏭") -> Ui.TEXTO2
            else -> Ui.TEXTO
        }
        val ini = registro.length
        registro.append(t).append('\n')
        registro.setSpan(ForegroundColorSpan(color), ini, registro.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        if (registro.length > 60000) registro.delete(0, registro.length - 40000)
        log.text = registro
        scrollLog.post { scrollLog.fullScroll(android.view.View.FOCUS_DOWN) }
    }
}
