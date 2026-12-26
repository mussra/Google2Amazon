# POC: copia bajo demanda móvil -> PC

Rama `poc/app-copia-demanda`. Solo POC; no toca el Organizador.

## Uso
PC: `python3 -m poc_movil.receptor.receptor --destino D:\Copias --token UNA_CLAVE_LARGA` (muestra las IPs; abrir el puerto 8765 en el firewall de Windows si pregunta).
Móvil: instalar `CopiaPOC-debug.apk` (permitir fuentes desconocidas), escribir IP:puerto, token, nombre del móvil y carpeta (por defecto /sdcard/POC_copia), conceder "Acceso a todos los archivos" y pulsar **Copiar ahora**.
Los ficheros quedan en `destino/<nombre del móvil>/...`. Se vuelve a pulsar sin problema: lo ya copiado se salta.

## Autodescubrimiento
El receptor responde por UDP 8766 a la consulta de la app (no envía el token). La app abre buscando sola si no hay IP guardada; botón **Buscar PC en la red**; el campo IP:puerto sigue como respaldo. Si no encuentra nada: mismo WiFi, firewall de Windows permitiendo Python (privada, UDP+TCP) y que el router no aísle clientes (AP isolation).

## Qué valida
Permiso de todos los archivos en Android 17, subida por WiFi con SHA-256 comprobado por el receptor, idempotencia, no pisar, vacíos, nombres con espacios/acentos, reintentos, velocidad real (se ve en el log).

## Límites de la POC (a propósito)
HTTP sin TLS (solo red doméstica), sin servicio en primer plano (mantener pantalla encendida; la app lo fuerza), sin descubrimiento mDNS, sin recordatorio mensual, sin panel de administración.

## Tests
- Receptor: `python3 -m unittest poc_movil.tests.test_receptor` (13 casos).
- App/protocolo: `cd poc_movil/app && gradle testDebugUnitTest` (el Uploader Kotlin real contra el receptor real).
- Compilar: JDK 17, Android SDK 34, Gradle 8.4, `gradle assembleDebug`.

### Comprobación visual en Android para el próximo APK
Con una copia WiFi de ejemplo que llene el registro de Actividad, comprueba que «Copiando X de Y» y la barra de 14 dp avanzan juntos en Conexión. Comprueba que se distingue el tramo relleno del fondo con poco avance y que no queda una segunda barra debajo de «Detener». Con varias carpetas, el contador y la barra son de la carpeta en curso. Mira la parte superior sin tocar la pantalla: las actualizaciones no deben desplazarla hacia Actividad ni cambiar el foco. Baja al registro: al estar al final debe seguir las nuevas líneas; si subes a leer líneas antiguas, no debe arrastrarte al final. Comprueba el resumen al terminar.

### Comprobación del registro y de la exportación en Android
Abre Actividad → «Ver registro» durante un lote de prueba. Desliza hacia las primeras líneas y verifica que la lista no te arrastra al final ni mueve el formulario principal. Después de un fallo, «Solo errores» debe mostrar el archivo o el lote y su motivo si el PC lo comunica. «Exportar registro (.txt)» abre el selector de Android y guarda una copia de todas las líneas de esa sesión en UTF-8; no comparte nada por su cuenta. Comprueba el fichero guardado, incluidas líneas antiguas y acentos. El registro mostrado se reinicia al comenzar una nueva copia/prueba y no se conserva al cerrar la aplicación; exporta antes si quieres guardarlo. El archivo puede incluir nombres y rutas, pero no la clave de acceso.

Para comprobar «Detener copia», inicia un envío con un archivo grande de prueba y pulsa Detener mientras se envía. Debe aparecer «Deteniendo…» al pulsar y «Cancelado» al cerrarse la petición; no se inicia otra copia antes del cierre. Comprueba que en el PC no queda el `.part` y que los archivos ya completos siguen allí. Reanuda la misma selección: se comprueban los archivos del PC, incluido uno que el receptor pudo terminar justo antes del corte aunque el móvil no recibiera su confirmación. El receptor actual puede registrar el corte como una incidencia de transporte; no implica que se haya guardado un archivo incompleto.

La copia Wi-Fi omite subcarpetas ocultas al recorrer la selección, incluida `Pictures/.thumbnails`. La Actividad indica qué carpetas omitió. Si necesitas una carpeta oculta concreta, añádela por su ruta en Avanzado; no se borran miniaturas ni se cambia lo ya copiado al PC. El manifiesto tiene un reintento si se agota el tiempo de espera. Manifiesto y envío de archivo toleran hasta 90 segundos sin actividad por lectura/escritura, sin cambiar el tiempo de conexión ni añadir reintentos del archivo.

Comprobación en Android: marca y quita carpetas, edita la dirección, la clave y el nombre del móvil, y cierra y vuelve a abrir la app sin iniciar una copia. Los cambios, incluida una clave borrada, deben permanecer. Si dejas la dirección vacía, puedes buscar el PC otra vez con el botón. Se conserva el almacén privado de la app, sin exportar la clave al registro.
