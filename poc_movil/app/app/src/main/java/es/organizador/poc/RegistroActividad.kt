package es.organizador.poc

/** Registro de la sesión visible. Solo se modifica desde la interfaz. */
internal class RegistroActividad {
    private val lineas = ArrayList<String>()
    private val errores = ArrayList<String>()

    fun agregar(t: String) {
        lineas.add(t)
        if (t.startsWith("❌")) errores.add(t)
    }

    fun limpiar() { lineas.clear(); errores.clear() }
    fun cantidad(soloErrores: Boolean): Int = if (soloErrores) errores.size else lineas.size
    fun linea(n: Int, soloErrores: Boolean): String = if (soloErrores) errores[n] else lineas[n]
    fun ultima(): String = lineas.lastOrNull().orEmpty()
    fun instantanea(): List<String> = lineas.toList()
}
