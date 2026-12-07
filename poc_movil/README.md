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
