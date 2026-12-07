package es.organizador.poc

import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException

data class Receptor(val nombre: String, val ip: String, val puerto: Int) {
    val hostPuerto get() = "$ip:$puerto"
    override fun toString() = "$nombre  ($ip:$puerto)"
}

/** Busca receptores en la red local: envía una consulta UDP por difusión y recoge las
 *  respuestas (cada receptor contesta con su nombre y puerto; nunca con el token). */
object Discovery {
    const val PUERTO_UDP = 8766
    private val CONSULTA = "CPOC1?".toByteArray()

    /** Rondas de espera crecientes: el primer paquete suele perderse (ahorro de energía del
     *  Wi-Fi, ARP), así que se reintenta antes de rendirse y se sale en cuanto hay respuesta. */
    val RONDAS_MS = listOf(1500, 2500, 4000)

    /** [destinos] permite probar contra 127.0.0.1; por defecto difusión general y la de la subred. */
    fun buscar(rondasMs: List<Int> = RONDAS_MS, destinos: List<String> = listOf("255.255.255.255"),
               puertoUdp: Int = PUERTO_UDP, alRonda: (Int) -> Unit = {}): List<Receptor> {
        val encontrados = LinkedHashMap<String, Receptor>()
        DatagramSocket().use { s ->
            s.broadcast = true
            s.soTimeout = 300
            for ((n, espera) in rondasMs.withIndex()) {
                alRonda(n + 1)
                repeat(2) { // dos envíos por ronda por si se pierde alguno
                    for (d in destinos) {
                        try { s.send(DatagramPacket(CONSULTA, CONSULTA.size, InetAddress.getByName(d), puertoUdp)) }
                        catch (e: Exception) { /* red sin difusión: se ignora ese destino */ }
                    }
                }
                val fin = System.currentTimeMillis() + espera
                val buf = ByteArray(512)
                while (System.currentTimeMillis() < fin) {
                    try {
                        val p = DatagramPacket(buf, buf.size)
                        s.receive(p)
                        val j = JSONObject(String(p.data, 0, p.length))
                        if (j.optString("app") != "copia-poc") continue
                        val r = Receptor(j.optString("n", "PC"), p.address.hostAddress ?: continue, j.getInt("p"))
                        encontrados[r.hostPuerto] = r
                    } catch (e: SocketTimeoutException) { /* seguir esperando */ }
                    catch (e: Exception) { /* paquete ajeno: ignorar */ }
                    // con respuesta, se deja un margen corto por si contestan más PCs y se sale
                    if (encontrados.isNotEmpty() && System.currentTimeMillis() + 500 < fin) {
                        val tope = System.currentTimeMillis() + 500
                        while (System.currentTimeMillis() < tope) {
                            try {
                                val p = DatagramPacket(buf, buf.size); s.receive(p)
                                val j = JSONObject(String(p.data, 0, p.length))
                                if (j.optString("app") == "copia-poc") {
                                    val r = Receptor(j.optString("n", "PC"), p.address.hostAddress ?: continue, j.getInt("p"))
                                    encontrados[r.hostPuerto] = r
                                }
                            } catch (e: Exception) { }
                        }
                        break
                    }
                }
                if (encontrados.isNotEmpty()) break
            }
        }
        return encontrados.values.toList()
    }
}
