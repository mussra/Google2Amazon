# Prerelease: importación desde Android por ADB + motor reforzado

Rama `feature/android-adb` (no está en main).

## Novedades
- Botón **📱 Importar desde Android (ADB)**: USB o WiFi (emparejar/conectar), todas las carpetas (`/sdcard`) o las que elijas.
- Copia con `adb pull` en varios hilos, verificación de tamaño y SHA-256, reintentos, reanudación con checkpoint, conserva fechas.
- Borrado del móvil: opción **apagada por defecto**; solo borra un fichero tras verificar SHA-256.
- Correcciones del motor: contador secuencial en memoria (antes relistaba la carpeta por fichero), prefijo del contador (antes los nombres colisionaban y se pisaban), modo mover verifica antes de borrar.

## Motor reforzado (paso 1)
- Duplicados: criba por tamaño CONFIGURABLE (modo `tamano` por defecto; `completo` fuerza hashear todo), comparación de cabecera+cola opcional, hash en paralelo por fichero, máscaras de nombre.
- Reglas regex para elegir qué copia se queda (preferir/evitar ruta o nombre, más antiguo/reciente, nombre/ruta corta/larga), regex de protección; nunca se elimina la última copia (motor y GUI).
- Copia múltiple a varios destinos con verificación (tamaño o SHA-256); en mover, el origen se borra solo si TODOS los destinos son idénticos.
- Copia en espejo con simulación previa; lo sobrante del destino solo se quita si se activa y va a cuarentena reversible; no borra si hubo errores o el origen está vacío.
- Ventana nueva "⚙️ Motor avanzado" en la pestaña principal.
- Bugs previos corregidos: contador secuencial nunca aplicado (todo _0001), colisiones que pisaban ficheros.
- Medido en 3031 ficheros sintéticos (30 duplicados) con caché de disco caliente: modo completo 0,70 s / 3031 hasheados; criba por tamaño 0,04 s / 88 hasheados; mismos 30 grupos.

## Validado con móvil simulado (63 tests automáticos en `tests/`, motor y ADB)
USB/WiFi (comandos pair/connect), copia completa DCIM/Pictures/WhatsApp con hash, exclusiones, reanudación tras corte, corrupción detectada, móvil desconectado, borrado opcional solo si verificado, flujo carpeta a carpeta, mover/copiar/dry-run, duplicados, configs antiguas.

## NO validable sin el Pixel (a confirmar por Ant)
1. `adb` detecta el Pixel 8 y la ventana lo lista (USB).
2. Emparejar/conectar por WiFi (Depuración inalámbrica).
3. `find ... -exec stat` y `sha256sum` funcionan en el Android del Pixel.
4. Velocidad real y estabilidad con miles de fotos.
5. Aspecto y funcionamiento de las ventanas nuevas (Android y Motor avanzado): en el entorno de pruebas no hay pantalla; solo se comprobó que se construyen con Tk simulado. Probar también que las reglas de duplicados se aplican en el árbol.
5b. Rendimiento real en su colección y discos (la medición de arriba es sintética).
6. Arranque del .exe en Windows y que Windows Defender no lo bloquee.
