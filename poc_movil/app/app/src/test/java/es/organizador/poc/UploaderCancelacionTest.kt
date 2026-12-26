package es.organizador.poc

import com.sun.net.httpserver.HttpServer
import java.io.File
import java.io.RandomAccessFile
import java.net.InetSocketAddress
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.*
import org.junit.Test
import kotlin.concurrent.thread

class UploaderCancelacionTest {
    @Test fun cortaLaEsperaDeManifestYSaleSinSubirNiReintentar() {
        val servidor = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        val esperando = CountDownLatch(1)
        val liberar = CountDownLatch(1)
        val dir = Files.createTempDirectory("poc-cancelar").toFile()
        dir.resolve("datos.txt").writeText("prueba")
        servidor.createContext("/api/v1/manifest") { e ->
            e.requestBody.use { it.readBytes() }
            esperando.countDown()
            liberar.await(10, TimeUnit.SECONDS)
            e.close()
        }
        servidor.start()
        val u = Uploader("http://127.0.0.1:${servidor.address.port}", "", "Prueba", {}, { _, _ -> })
        val fin = AtomicReference<Throwable>()
        val trabajador = thread(isDaemon = true) { fin.set(runCatching { u.ejecutar(dir) }.exceptionOrNull()) }
        try {
            assertTrue(esperando.await(5, TimeUnit.SECONDS))
            u.detener()
            trabajador.join(2000)
            assertFalse("no espera al timeout HTTP", trabajador.isAlive)
            assertTrue(fin.get() is Uploader.CopiaCancelada)
            assertEquals(0, u.enviados)
            assertEquals(0, u.errores)
        } finally {
            liberar.countDown(); servidor.stop(0); dir.deleteRecursively()
        }
    }

    @Test fun cancelaPutRealYSuprimeElParcialSinBorrarElArchivoAnterior() {
        val repo = File(System.getProperty("user.dir")).parentFile.parentFile.parentFile
        val tmp = Files.createTempDirectory("poc-put-cancelado").toFile()
        val origen = tmp.resolve("movil").apply { mkdirs() }
        val destino = tmp.resolve("pc")
        val conservado = destino.resolve("Prueba/anterior.txt").apply { parentFile.mkdirs(); writeText("conservar") }
        RandomAccessFile(origen.resolve("grande.bin"), "rw").use { it.setLength(64L * 1024 * 1024) }
        // Receptor Python real. Solo se limita en el banco la lectura de trozos para hacer reproducible el punto de corte.
        val script = """
            import time, sys
            from pathlib import Path
            from poc_movil.receptor import receptor
            srv = receptor.crear_servidor(Path(sys.argv[1]), '', '127.0.0.1', 0)
            original = srv.RequestHandlerClass.do_PUT
            class Lento:
                def __init__(self, entrada): self.entrada = entrada
                def read(self, n):
                    time.sleep(.03)
                    return self.entrada.read(n)
            def put(self):
                anterior = self.rfile
                self.rfile = Lento(anterior)
                try: original(self)
                finally: self.rfile = anterior
            srv.RequestHandlerClass.do_PUT = put
            print(srv.server_address[1], flush=True)
            srv.serve_forever()
        """.trimIndent()
        val proc = ProcessBuilder("python3", "-c", script, destino.path).directory(repo).redirectErrorStream(true).start()
        try {
            val puerto = proc.inputStream.bufferedReader().readLine().toInt()
            val u = Uploader("http://127.0.0.1:$puerto", "", "Prueba", {}, { _, _ -> })
            val fin = AtomicReference<Throwable>()
            val trabajador = thread(isDaemon = true) { fin.set(runCatching { u.ejecutar(origen) }.exceptionOrNull()) }
            fun hayParcial() = destino.walkTopDown().any { it.isFile && it.name.endsWith(".part") }
            val iniciar = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
            while (!hayParcial() && trabajador.isAlive && System.nanoTime() < iniciar) Thread.sleep(5)
            assertTrue("el PUT abrió un .part en el receptor", hayParcial())
            u.detener()
            trabajador.join(2000)
            assertFalse("el PUT se cortó al pulsar Detener", trabajador.isAlive)
            assertTrue(fin.get() is Uploader.CopiaCancelada)
            val limpiar = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (hayParcial() && System.nanoTime() < limpiar) Thread.sleep(10)
            assertFalse("el receptor eliminó el parcial", hayParcial())
            assertFalse(destino.resolve("Prueba/grande.bin").exists())
            assertEquals("conservar", conservado.readText())
            assertEquals(0, u.enviados)
            assertEquals(0, u.errores)
        } finally {
            proc.destroyForcibly(); tmp.deleteRecursively()
        }
    }
}
