# Prerelease: importación desde Android por ADB

Rama `feature/android-adb` (no está en main).

## Novedades
- Botón **📱 Importar desde Android (ADB)**: USB o WiFi (emparejar/conectar), todas las carpetas (`/sdcard`) o las que elijas.
- Copia con `adb pull` en varios hilos, verificación de tamaño y SHA-256, reintentos, reanudación con checkpoint, conserva fechas.
- Borrado del móvil: opción **apagada por defecto**; solo borra un fichero tras verificar SHA-256.
- Correcciones del motor: contador secuencial en memoria (antes relistaba la carpeta por fichero), prefijo del contador (antes los nombres colisionaban y se pisaban), modo mover verifica antes de borrar.

## Validado con móvil simulado (23 tests automáticos en `tests/`)
USB/WiFi (comandos pair/connect), copia completa DCIM/Pictures/WhatsApp con hash, exclusiones, reanudación tras corte, corrupción detectada, móvil desconectado, borrado opcional solo si verificado, flujo carpeta a carpeta, mover/copiar/dry-run, duplicados, configs antiguas.

## NO validable sin el Pixel (a confirmar por Ant)
1. `adb` detecta el Pixel 8 y la ventana lo lista (USB).
2. Emparejar/conectar por WiFi (Depuración inalámbrica).
3. `find ... -exec stat` y `sha256sum` funcionan en el Android del Pixel.
4. Velocidad real y estabilidad con miles de fotos.
5. Aspecto de la ventana nueva (no se pudo abrir la interfaz gráfica en el entorno de pruebas).
6. Arranque del .exe en Windows y que Windows Defender no lo bloquee.
