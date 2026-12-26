package es.organizador.poc

import android.app.Activity
import android.content.Intent
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.text.TextUtils
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.view.Gravity
import android.view.WindowManager
import android.widget.*
import java.io.File

class MainActivity : Activity() {
    private lateinit var bar: ProgressBar
    private lateinit var boton: Button
    private lateinit var estado: TextView
    private var up: Uploader? = null
    private val registro = RegistroActividad()
    private lateinit var ultimaActividad: TextView
    private lateinit var verErrores: Button
    private lateinit var exportarActividad: Button
    private var listaActividad: ListView? = null
    private var adaptador: AdaptadorActividad? = null
    private var soloErrores = false
    private var desplazando = false
    private var claveRegistro = ""
    private var exportandoActividad = false
    private val archivoExportacion get() = File(cacheDir, "actividad-pendiente.txt")
    private val ui = Handler(Looper.getMainLooper())
    private var redibujoPendiente = false
    private val redibujo = Runnable { redibujoPendiente = false; refrescarRegistro() }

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
        // Junto al contador, sin tener que bajar a Actividad. En reposo conserva su espacio.
        bar = Ui.barra(c).apply {
            visibility = android.view.View.INVISIBLE
            contentDescription = "Progreso de archivos"
        }
        cx.addView(bar, LinearLayout.LayoutParams(-1, Ui.dp(c, 14)).apply { topMargin = Ui.dp(c, 6) })
        val detenerArriba = Ui.botonSecundario(c, "Detener copia").apply { visibility = View.GONE }
        cx.addView(detenerArriba)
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
        qc.addView(Ui.texto(c, "Marca las carpetas del móvil que quieres enviar. Las subcarpetas ocultas se omiten.", 13f, Ui.TEXTO2).apply { setPadding(0, Ui.dp(c, 8), 0, Ui.dp(c, 4)) })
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
        for ((campo, clave) in listOf(host to "host", token to "token", disp to "disp", carpeta to "carpeta")) {
            campo.addTextChangedListener(object : android.text.TextWatcher {
                override fun afterTextChanged(e: android.text.Editable?) {
                    p.edit().putString(clave, e.toString()).apply()
                    validar()
                }
                override fun beforeTextChanged(a: CharSequence?, b: Int, c2: Int, d: Int) {}
                override fun onTextChanged(a: CharSequence?, b: Int, c2: Int, d: Int) {}
            })
        }
        alCambiar = { validar() }
        validar()

        // El registro completo se abre en una lista propia, sin ScrollViews anidados.
        val ac = Ui.tarjeta(c, "Actividad")
        ultimaActividad = Ui.texto(c, "Todavía no hay actividad", 13f, Ui.TEXTO2).apply {
            setSingleLine(); ellipsize = TextUtils.TruncateAt.END
            setPadding(0, Ui.dp(c, 8), 0, Ui.dp(c, 4))
        }
        ac.addView(ultimaActividad, LinearLayout.LayoutParams(-1, -2))
        val ver = Ui.botonSecundario(c, "Ver registro")
        verErrores = Ui.botonSecundario(c, "Solo errores (0)")
        exportarActividad = Ui.botonSecundario(c, "Exportar registro (.txt)").apply { isEnabled = false }
        for (b in listOf(ver, verErrores, exportarActividad)) {
            ac.addView(b, LinearLayout.LayoutParams(-1, -2).apply { topMargin = Ui.dp(c, 6) })
        }
        ver.setOnClickListener { abrirRegistro(false) }
        verErrores.setOnClickListener { abrirRegistro(true) }
        exportarActividad.setOnClickListener { guardarRegistro() }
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
        if (host.text.isBlank() && !p.contains("host")) buscarPc(host, buscar, enlaceAyuda)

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
            nuevaActividad("— Prueba del sistema —", tk)
            iniciarProgreso("Preparando prueba…")
            Thread {
                var inf: Prueba.Informe? = null
                try {
                    if (!up!!.ping()) escribir("❌ El receptor no responde o la clave no coincide (si el receptor tiene clave, escríbela; si no, déjala vacía).")
                    else inf = Prueba.ejecutar(base, tk, nombre, dir, { escribir(it) },
                        { a, b -> actualizarProgreso("Prueba:", a, b) })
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
                    bar.visibility = android.view.View.INVISIBLE
                    estado.text = when { inf == null -> "Prueba no completada"; inf.ok -> "Prueba correcta"; else -> "Prueba fallida" }
                    estado.setTextColor(if (inf?.ok == true) Ui.OK else Ui.ERROR)
                }
            }.start()
        }

        fun pedirDetener() {
            val u = up ?: return
            if (u.cancelado) return
            u.detener()
            estado.text = "Deteniendo la copia…"
            estado.setTextColor(Ui.AVISO)
            boton.text = "Deteniendo…"
            boton.isEnabled = false
            detenerArriba.isEnabled = false
            escribir("Deteniendo la copia…")
        }
        detenerArriba.setOnClickListener { pedirDetener() }
        boton.setOnClickListener {
            if (up != null) { pedirDetener(); return@setOnClickListener }
            if (!permiso()) return@setOnClickListener
            val destinos: List<File> = if (seleccion.isNotEmpty()) Carpetas.sinSolapes(seleccion) else listOf(File(carpeta.text.toString().trim()))
            val faltan = destinos.filter { !it.isDirectory }
            if (faltan.isNotEmpty()) { faltan.forEach { escribir("❌ La carpeta no existe: ${it.path}") }; return@setOnClickListener }
            val tk = token.text.toString().trim()
            val u = Uploader("http://" + host.text.toString().trim(), tk,
                disp.text.toString().trim().ifEmpty { Build.MODEL }, { escribir(it) },
                { a, b -> actualizarProgreso("Copiando", a, b) })
            up = u
            boton.text = "Detener"; Ui.estiloPrimarioDetener(boton, c)
            detenerArriba.visibility = View.VISIBLE
            detenerArriba.isEnabled = true
            nuevaActividad("— Nueva copia —", tk)
            iniciarProgreso("Preparando copia…")
            Thread {
                var interrumpida = false
                try {
                    if (!u.ping()) {
                        interrumpida = true
                        escribir("❌ El receptor no responde o la clave no coincide (si el receptor tiene clave, escríbela; si no, déjala vacía).")
                    } else if (seleccion.isNotEmpty()) u.ejecutarVarias(destinos.map { it to Carpetas.prefijo(almacen, it) })
                    else u.ejecutar(destinos[0])
                } catch (_: Uploader.CopiaCancelada) {
                    // Es una salida voluntaria; no contar el intento interrumpido como error.
                } catch (e: Exception) {
                    interrumpida = true
                    escribir("❌ ${e.javaClass.simpleName}: ${e.message}")
                }
                runOnUiThread {
                    up = null; boton.text = "Copiar ahora"; validar()
                    detenerArriba.visibility = View.GONE
                    bar.visibility = View.INVISIBLE
                    val fin = when { u.cancelado -> "Cancelado"; interrumpida -> "Copia interrumpida"; else -> "Terminado" }
                    val resumen = "$fin: ${u.enviados} enviados, ${u.iguales} ya estaban, ${u.errores} errores de archivo"
                    estado.text = resumen
                    estado.setTextColor(if (!interrumpida && !u.cancelado && u.errores == 0) Ui.OK else Ui.AVISO)
                    escribir(resumen)
                }
            }.start()
        }
    }

    private fun iniciarProgreso(mensaje: String) {
        estado.setTextColor(Ui.OK)
        estado.text = mensaje
        bar.progress = 0
        bar.visibility = android.view.View.VISIBLE
    }

    private fun actualizarProgreso(prefijo: String, hechos: Int, total: Int) = runOnUiThread {
        if (up?.cancelado == true) return@runOnUiThread
        if (bar.max != total) bar.max = total
        bar.progress = hechos
        estado.text = "$prefijo $hechos de $total"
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

    private inner class AdaptadorActividad : BaseAdapter() {
        private var n = 0
        fun carga() { n = registro.cantidad(soloErrores); notifyDataSetChanged() }
        override fun getCount(): Int = n
        override fun getItem(position: Int): String = registro.linea(position, soloErrores)
        override fun getItemId(position: Int): Long = position.toLong()
        override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
            val t = (convertView as? TextView) ?: Ui.texto(this@MainActivity, "", 13f, Ui.TEXTO).apply {
                typeface = Typeface.MONOSPACE
                setPadding(0, Ui.dp(this@MainActivity, 4), 0, Ui.dp(this@MainActivity, 4))
            }
            val linea = getItem(position)
            t.text = linea
            t.setTextColor(when {
                linea.startsWith("❌") -> Ui.ERROR
                linea.startsWith("⚠") -> Ui.AVISO
                linea.startsWith("✅") -> Ui.OK
                linea.startsWith("⏭") -> Ui.TEXTO2
                else -> Ui.TEXTO
            })
            return t
        }
    }

    private fun abrirRegistro(errores: Boolean) {
        soloErrores = errores
        desplazando = false
        val error = CheckBox(this).apply {
            text = "Solo errores"; setTextColor(Ui.TEXTO); isChecked = errores
        }
        val vacio = Ui.texto(this, "", 13f, Ui.TEXTO2)
        val lista = ListView(this).apply { isVerticalScrollBarEnabled = true; isScrollbarFadingEnabled = false }
        val datos = AdaptadorActividad()
        listaActividad = lista; adaptador = datos; lista.adapter = datos
        lista.setOnScrollListener(object : AbsListView.OnScrollListener {
            override fun onScrollStateChanged(view: AbsListView, state: Int) {
                desplazando = state != AbsListView.OnScrollListener.SCROLL_STATE_IDLE
            }
            override fun onScroll(view: AbsListView, first: Int, visible: Int, total: Int) = Unit
        })
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = Ui.dp(this@MainActivity, 16)
            setPadding(p, 0, p, p)
            addView(error); addView(vacio)
            addView(lista, LinearLayout.LayoutParams(-1, 0, 1f))
        }
        fun cargarFiltro() {
            vacio.text = if (soloErrores) "Fallos detectados en el registro" else "Desliza para consultar líneas anteriores"
            datos.carga(); lista.setSelection(if (soloErrores) 0 else (datos.count - 1).coerceAtLeast(0))
        }
        error.setOnCheckedChangeListener { _, marcado -> soloErrores = marcado; cargarFiltro() }
        cargarFiltro()
        android.app.AlertDialog.Builder(this, android.R.style.Theme_Material_Dialog_Alert)
            .setTitle("Registro de actividad").setView(panel).setPositiveButton("Cerrar", null)
            .show().apply {
                window?.setLayout(-1, (resources.displayMetrics.heightPixels * 0.80).toInt())
                setOnDismissListener { adaptador = null; listaActividad = null }
            }
    }

    private fun nuevaActividad(t: String, clave: String) {
        claveRegistro = clave
        registro.limpiar()
        adaptador?.carga()
        escribir(t)
    }

    private fun escribir(t: String) = runOnUiThread {
        registro.agregar(if (claveRegistro.isEmpty()) t else t.replace(claveRegistro, "[clave oculta]"))
        if (!redibujoPendiente) {
            redibujoPendiente = true
            ui.postDelayed(redibujo, 160)
        }
    }

    private fun refrescarRegistro() {
        ultimaActividad.text = registro.ultima().ifEmpty { "Todavía no hay actividad" }
        verErrores.text = "Solo errores (${registro.cantidad(true)})"
        exportarActividad.isEnabled = !exportandoActividad && registro.cantidad(false) > 0
        val lista = listaActividad ?: return
        val datos = adaptador ?: return
        val seguir = !desplazando && !lista.canScrollVertically(1) && (!soloErrores || datos.count == 0)
        if (datos.count != registro.cantidad(soloErrores)) {
            datos.carga()
            if (seguir && datos.count > 0) lista.setSelection(datos.count - 1)
        }
    }

    private fun guardarRegistro() {
        if (registro.cantidad(false) == 0) return
        val instantanea = registro.instantanea()
        exportarActividad.isEnabled = false
        exportandoActividad = true
        Thread {
            val archivo = archivoExportacion
            val escrita = runCatching {
                archivo.bufferedWriter(Charsets.UTF_8).use { w -> instantanea.forEach { w.write(it); w.newLine() } }
            }.isSuccess
            runOnUiThread {
                @Suppress("DEPRECATION")
                val selector = escrita && runCatching {
                    startActivityForResult(Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "text/plain"
                        putExtra(Intent.EXTRA_TITLE, "CopiaPOC-actividad.txt")
                    }, 21)
                }.isSuccess
                if (!selector) {
                    archivo.delete()
                    finExportacion(false)
                }
            }
        }.start()
    }

    @Deprecated("API de resultados sin dependencia externa")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != 21) return
        val archivo = archivoExportacion
        val uri = data?.data
        if (resultCode != RESULT_OK || uri == null) {
            archivo.delete()
            exportandoActividad = false
            refrescarRegistro()
            return
        }
        exportandoActividad = true
        refrescarRegistro()
        Thread {
            val ok = runCatching {
                archivo.inputStream().use { origen ->
                    val destino = contentResolver.openOutputStream(uri, "wt") ?: error("No se pudo abrir el archivo")
                    destino.use { origen.copyTo(it) }
                }
            }.isSuccess
            archivo.delete()
            runOnUiThread { finExportacion(ok) }
        }.start()
    }

    private fun finExportacion(ok: Boolean) {
        exportandoActividad = false
        refrescarRegistro()
        Toast.makeText(this, if (ok) "Registro exportado" else "No se pudo exportar el registro", Toast.LENGTH_LONG).show()
    }
}
