# Requisitos versión completa (anotados, fuera de la POC)

Modelo: BAJO DEMANDA ("Copiar ahora"), sin sincronización continua. Aviso opcional "llevas un mes sin copia" (notificación local diaria barata); copiar solo automáticamente es opcional y solo en casa y cargando.

## Panel de administración (Ant es el administrador)
- Dispositivos sincronizados, última sincronización por dispositivo, estado de la sincronización en curso (ya hay base: /api/v1/status del receptor).
- Estado de los discos del PC/receptor: espacio libre y total, velocidad de lectura y escritura por disco (prueba sintética corta bajo petición, no constante), salud (SMART vía smartctl/Windows si está disponible), tasa de fallos de copia (errores / ficheros por dispositivo y por periodo), historial de sincronizaciones, alertas (poco espacio, errores repetidos, disco con SMART en aviso).
- Dónde vive: PROPUESTA: en el Organizador del PC (modo "Recibir de móviles"), porque los datos de discos solo existen allí, es donde Ant administra y el móvil puede estar fuera de casa. La app móvil muestra solo lo suyo: última copia, estado y botón copiar. Pendiente de confirmar con Ant.

## Seguridad
HTTPS con certificado fijado, emparejamiento por QR/código, token por móvil revocable, el receptor solo guarda dentro de su carpeta.

## Otros
Destino por móvil, borrar del móvil OFF por defecto y solo con confirmación del receptor, servicio en primer plano para copias largas, reanudación, mDNS para encontrar el PC.
