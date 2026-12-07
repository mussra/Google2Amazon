# Incidencias de campo

## 1. Descubrimiento UDP falla a la primera (POC v0.6, Pixel 8, 7 dic 2026 16:17)
- Síntoma: la primera "Buscar PC en la red" da "Búsqueda sin resultados"; el reintento encuentra DESKTOP-LAIUJVA (192.168.31.111:8765).
- Código actual (Discovery.kt): un solo destino de difusión (255.255.255.255), 2 envíos, 2,5 s en total (1,25 s de escucha por envío).
- Causas probables (hipótesis, sin confirmar): el primer paquete lo pierde el Wi-Fi en ahorro de energía o antes de resolver ARP; la difusión global la filtran algunos routers/APs; el cortafuegos de Windows pide permiso en el primer arranque.
- Correcciones previstas (POC v0.7 y receptor Rust, fase 6):
  1. Enviar también a la difusión dirigida de la subred (IP|~máscara) y por cada interfaz.
  2. 3 rondas con espera creciente (1,5 / 2,5 / 4 s) y salir en cuanto haya respuesta.
  3. Reintento automático una vez antes de decir "sin resultados"; mensaje con pasos (¿PC encendido, receptor activo, misma Wi-Fi?).
  4. Mantener el campo de IP:puerto manual y recordar el último receptor encontrado, probándolo primero por TCP.
  5. Receptor: escuchar en todas las interfaces y responder también por unicast a la IP origen.
