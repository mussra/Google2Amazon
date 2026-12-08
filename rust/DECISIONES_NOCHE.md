# Decisiones tomadas de forma autónoma (noche del 7 al 8 dic)
Carta blanca de Ant: decidir sin bloquear. Fuera de ella: merge a main, publicar fuera de prereleases de rust-port, gastos.
1. Progreso por bytes: contador global en el núcleo (progreso.rs), copia por trozos de 1 MiB. Se muestra "X MB copiados · Y MB/s"; sin porcentaje porque el total no se conoce de antemano en copiar.
2. Vista previa: botón en Copiar y Espejo que lanza el MISMO comando con --simular. En Espejo la simulación lista el plan y resume "se copiarían N, se actualizarían N, se quitarían N (X MB)".
3. Ventana propia: Edge (Windows) o Chrome en modo aplicación (--app); si no hay, navegador por defecto. La consola sigue abierta detrás.
4. Android: APK, no AAB (Ant, 8 dic 00:12).
5. Sesiones: guardan varios orígenes/destinos (la rama solo tenía un origen) y las opciones de copiar. NO guardan --mover ni apagar: hay que pedirlos a propósito cada vez. Fichero ~/.organizador/sesiones.json (o ORGANIZADOR_HOME); escritura atómica; si está corrupto se conserva como .corrupto.
6. Informe: --informe RUTA (html/csv/ambos según extensión). En la GUI la ruta es tu carpeta personal con fecha y hora. No se guarda en sesiones (la ruta caducaría).
7. Apagado: solo sin errores, sin cancelar y sin simular; 60 s por defecto y comando cancelar-apagado.
8. Regex: se usa fancy-regex (admite lookahead como `re` de Python) en el asistente Y en el filtro --excluir; así "No contiene" y el operador Y funcionan. El bloque "Extensión" genera (?:^|\.)ext$ para valer con el campo extension y con el nombre completo (en Python solo valía con el nombre completo).
9. Se exponen por fin en copiar y en la GUI los filtros que el motor ya tenía: --excluir, --mascara-incluir/excluir, --tam-min/max, --renombrar-busca/reemplaza. Una expresión no válida se rechaza ANTES de copiar nada (el motor la ignoraba en silencio).
10. Las sesiones guardan también estos filtros.
11. Imágenes parecidas: pHash propio (32x32 gris, DCT, 64 bits, mediana, filas 0..8 y columnas 1..9 como imagehash) con la librería `image`. No da los mismos bits que imagehash (otro remuestreo) pero sí el mismo criterio: distancia de Hamming <= umbral (10 por defecto). Agrupa en cadena (Union-Find). Compara todos con todos (O(n²)): con decenas de miles de fotos será lento; ver pendiente.
12. HEIC no se decodifica todavía: se cuenta como "no se pudo leer" y se omite (apuntado como pendiente; en Android/Pixel las fotos suelen ser JPG).
13. Borrar parecidas: el plan lleva similar+umbral y antes de borrar se vuelve a comprobar el pHash contra una conservada; si ya no se parece, no se toca. Con borrado exacto nunca se borra una parecida no idéntica.
14. En grupos de parecidas la GUI muestra miniaturas (endpoint /api/miniatura, solo con token) y la regla "conservar la de mayor tamaño".

15. Omnidireccional (comando `sincronizar`, pestaña Sincronizar): N carpetas, todo acaba en todas, NUNCA borra.
16. Conflicto (misma ruta, contenido distinto): se conservan las dos versiones; la ajena se copia como `nombre_CONFLICTO_<hash8>.ext`. El nombre depende del contenido, así repetir no copia nada.
17. Comparación por defecto: tamaño, luego fecha (tolerancia 2 s), luego hash si hay duda. `--hash` fuerza hash; `--contenido` ignora nombres.
18. Cada copia va a .tmp, se verifica por tamaño y SHA-256 y se renombra; 3 intentos; 4 hilos en paralelo.

## Cierre imágenes parecidas (confirmado para el parte de las 7:00)
19. Opt-in: "Buscar también imágenes parecidas" (--similares) viene DESMARCADA por defecto. Nada se elimina sin selección deliberada de ficheros por grupo.
20. Papelera por defecto: la eliminación va a la papelera; el borrado directo solo con la opción explícita "definitivo".
21. Modo exacto: una imagen parecida pero no idéntica no se borra nunca. Solo se elimina un fichero marcado como parecido si, justo antes, se comprueba su pHash contra un fichero conservado; los grupos exactos exigen mismo SHA-256.

## Qué está probado y qué falta
- Probado con tests automáticos, headless (Chrome) y datos desechables en Linux: copia, verificación, duplicados, parecidas, sesiones, regex, omnidireccional, consola, API web.
- Falta validar en Windows real: apagado del equipo, detección de volúmenes, ventana propia, papelera de Windows, rendimiento de parecidas (O(n²), HEIC no se decodifica).

22. Android (comando `android`): puerto de adb_source.py. Vuelca a CARPETA_android_staging/<serie>, luego se usa `copiar`. Copia siempre y verifica tamaño y SHA-256 (se puede quitar el hash con --sin-verificar-hash, pero borrar-tras-verificar lo fuerza). Borrar del móvil APAGADO por defecto.
23. Excluidos del móvil: Android/data, Android/obb, .thumbnails, .trash, .trashed-*, .pending-*.
24. Checkpoint atómico (tmp + rename) cada 25 ficheros y al final; ligado a móvil+carpeta. 10 fallos seguidos paran (móvil desconectado). 3 hilos por defecto (1 a 8).
25. adb se busca en ADB_PATH, platform-tools junto al exe, o PATH; --adb RUTA lo fuerza. No se incluye adb en el exe (decisión: licencia y tamaño); falta decidir si Rodeo lo publica aparte.
26. Tests con móvil simulado (sin móvil real). SIN PROBAR con un móvil real ni por WiFi real.
27. Exportar PC a móvil (`android exportar --origen DIR --remoto RUTA`): nunca pisa ni borra en el móvil. Ausente se envía, idéntico (tamaño+SHA-256) se salta, distinto se envía como nombre_CONFLICTO_<hash8>.ext. Envío a .part remoto, verificado, y mv. Idempotente.
28. Los casos de matriz de móviles (dos móviles a un disco, disco a dos móviles, móvil a dos discos, fallo de un móvil, corrupto sin restos, idempotencia) están cubiertos en adb::tests con móvil simulado; no son un port literal de los 14 tests Python, sino su equivalente por comportamiento.

29. Receptor (módulo `receptor` del núcleo, comando `recibir`, pestaña Recibir): mismo protocolo HTTP del POC (/api/v1/ping, status, manifest, verify, done, file) y descubrimiento UDP 8766 (no envía la clave). Sin dependencias nuevas (HTTP mínimo con std). Nunca pisa (_N), .part + SHA-256 + colocar, rutas saneadas, nunca borra.
30. Requisitos de revisión: (1) el núcleo se NIEGA a escuchar sin clave salvo `permitir_sin_clave`/`--sin-clave`; en la GUI es una casilla desmarcada con confirmación; no hay persistencia ni autoarranque de esa decisión. (2) estado visible "escuchando, sin clave, solo WiFi de casa" (banner rojo antes de empezar, línea ESTADO en el log y modo del receptor). (3) tests en ambos modos con datos desechables. (4) mover/espejo siguen separados; el receptor no borra.
31. Clave: mínimo 8 caracteres; no se guarda en disco (se escribe cada vez), campo enmascarado, el comando mostrado y la cabecera del log la ocultan. Apuesta: menos cómodo que el POC (que la guardaba en config) pero más seguro; revisar.
32. Limitaciones: HTTP sin TLS (red doméstica), IP mostrada = la de salida (puede no ser la del WiFi con varias redes), sin servicio en segundo plano ni autoarranque, sin panel de administración, la fila de clave del constructor de Consola sigue oculta (en Consola la clave iría en la línea escrita). No probado con la APK real ni en Windows (firewall).
33. Renombrado por ruta: `{ruta}` (alias `{path}`) = carpeta del fichero relativa al origen, sin el nombre, con `/` (los `\` se normalizan; se descartan `.`, `..`, vacíos y caracteres inválidos, así que no puede salir del destino). Vacía en la raíz del origen (se colapsan `//`). Uso típico: `{ruta}/{nombre_origen}` conserva la estructura. Apuesta: el nombre de la rama similar hablaba de "ruta completa"; elegí la carpeta relativa (sin unidad ni ruta absoluta) por seguridad y porque el nombre ya está en `{nombre_origen}`. 2 tests nuevos (173 en verde). Solo probado en Linux/headless, no en Windows real.
34. Paralelismo en copiar: NO implementado, decisión consciente. `SyncEngine::copiar_uno` decide por fichero con estado compartido mutable (secuencial por carpeta, índice de contenido, checkpoint, informe, resumen), así que paralelizarlo sin más rompería la numeración correlativa y la idempotencia. El paralelismo de adb.rs sí es seguro porque cada fichero es independiente (staging propio, lote atómico bajo candado). Diseño propuesto, para cuando Ant lo priorice: (1) fase de planificación secuencial que fija destino final y número de cada fichero; (2) fase de transferencia con pool rayon (hilos configurables, defecto 1) que hace solo copiar a .tmp + SHA-256 + colocar; (3) fase de cierre secuencial (checkpoint por lotes, informe, mover/borrar). Ojo: en disco mecánico o red, más hilos puede ir más lento, por eso defecto 1. Requiere medir en el PC real de Ant antes de prometer ganancia.
