package es.organizador.poc

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.view.WindowManager
import android.widget.*
import java.io.File

class MainActivity : Activity() {
    private lateinit var log: TextView
    private lateinit var bar: ProgressBar
    private lateinit var boton: Button
    private var up: Uploader? = null

    override fun onCreate(s: Bundle?) {
        super.onCreate(s)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val p = getSharedPreferences("poc", MODE_PRIVATE)
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(32, 32, 32, 32) }
        fun campo(hint: String, v: String) = EditText(this).apply { this.hint = hint; setText(v); setSingleLine() }.also { col.addView(it) }
        val host = campo("IP:puerto del PC (ej. 192.168.1.20:8765)", p.getString("host", "") ?: "")
        val token = campo("Token", p.getString("token", "") ?: "")
        val disp = campo("Nombre de este móvil", p.getString("disp", Build.MODEL) ?: Build.MODEL)
        val carpeta = campo("Carpeta a copiar", p.getString("carpeta", "/sdcard/POC_copia") ?: "/sdcard/POC_copia")
        val buscar = Button(this).apply { text = "🔍 Buscar PC en la red" }.also { col.addView(it) }
        buscar.setOnClickListener { buscarPc(host, buscar) }
        boton = Button(this).apply { text = "Copiar ahora" }.also { col.addView(it) }
        bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).also { col.addView(it) }
        log = TextView(this).apply { textSize = 12f }
        col.addView(ScrollView(this).apply { addView(log) }, LinearLayout.LayoutParams(-1, 0, 1f))
        setContentView(col)

        if (host.text.isBlank()) buscarPc(host, buscar)
        boton.setOnClickListener {
            if (up != null) { up?.cancelado = true; return@setOnClickListener }
            if (!permiso()) return@setOnClickListener
            p.edit().putString("host", host.text.toString()).putString("token", token.text.toString())
                .putString("disp", disp.text.toString()).putString("carpeta", carpeta.text.toString()).apply()
            val raiz = File(carpeta.text.toString())
            if (!raiz.isDirectory) { escribir("La carpeta no existe: ${raiz.path}"); return@setOnClickListener }
            val u = Uploader("http://" + host.text.toString().trim(), token.text.toString().trim(),
                disp.text.toString().trim().ifEmpty { Build.MODEL }, { escribir(it) },
                { a, b -> runOnUiThread { bar.max = b; bar.progress = a } })
            up = u
            boton.text = "Detener"
            Thread {
                try {
                    if (!u.ping()) escribir("❌ El receptor no responde o el token es incorrecto.") else u.ejecutar(raiz)
                } catch (e: Exception) { escribir("❌ ${e.javaClass.simpleName}: ${e.message}") }
                runOnUiThread { up = null; boton.text = "Copiar ahora" }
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

    private fun buscarPc(host: EditText, btn: Button) {
        btn.isEnabled = false; btn.text = "Buscando..."
        Thread {
            val destinos = listOfNotNull("255.255.255.255", difusionSubred())
            val r = try { Discovery.buscar(destinos = destinos) } catch (e: Exception) { emptyList() }
            runOnUiThread {
                btn.isEnabled = true; btn.text = "🔍 Buscar PC en la red"
                when {
                    r.isEmpty() -> escribir("No se encontró ningún receptor. Comprueba que está abierto en el PC, que el móvil está en el mismo WiFi y que el firewall permite Python (UDP 8766). Puedes escribir IP:puerto a mano.")
                    r.size == 1 -> { host.setText(r[0].hostPuerto); escribir("Encontrado: ${r[0]}") }
                    else -> android.app.AlertDialog.Builder(this).setTitle("Elige el PC")
                        .setItems(r.map { it.toString() }.toTypedArray()) { _, i -> host.setText(r[i].hostPuerto); escribir("Elegido: ${r[i]}") }.show()
                }
            }
        }.start()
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

    private fun escribir(t: String) = runOnUiThread { log.append(t + "\n") }
}
