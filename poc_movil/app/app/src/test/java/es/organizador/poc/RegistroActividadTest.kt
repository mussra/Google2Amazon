package es.organizador.poc

import org.junit.Assert.*
import org.junit.Test

class RegistroActividadTest {
    @Test fun filtraErroresNoTruncaLineasAntiguasYExportaUnaInstantanea() {
        val r = RegistroActividad()
        r.agregar("❌ Documentos/primero.txt: HTTP 500")
        repeat(13_000) { r.agregar("✅ fotos/$it.jpg") }
        r.agregar("⚠️ aviso de reintento")
        r.agregar("❌ Documentos/último.txt: timeout")
        assertEquals(2, r.cantidad(true))
        assertTrue(r.linea(0, true).contains("primero"))
        val exportar = r.instantanea()
        r.limpiar()
        assertEquals(0, r.cantidad(false))
        assertEquals(13_003, exportar.size)
        assertTrue(exportar.last().contains("último"))
    }
}
