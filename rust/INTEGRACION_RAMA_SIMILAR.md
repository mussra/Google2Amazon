# Integración de la rama SimilarImagesAndFullPathRenaming (f041365) en el port Rust

Decisión de Ant (7 dic 2026): incorporar TODO. La rama original no se toca.
Criterio: se mantiene nuestro motor (verificación obligatoria, multidestino, mover seguro,
matriz de tests) y se comprueba que no pierde casos frente al de esa rama.

## Inventario (leído en la rama, 15 commits sobre main, sin tests)

| Función de la rama | Dónde está | Qué hace | Estado en nuestro motor | Módulo Rust destino |
|---|---|---|---|---|
| Sesiones por ID de volumen | sessions.py | `DiskRef(path, volume_id, label)`, `Session(name, origen, destinos, config_snapshot, last_used)`, `SessionManager` en JSON. Si la letra de unidad cambia (Windows) busca el volumen por su serie (`vol`); en Linux/macOS por punto de montaje | No existe | `core::sessions` (+ `core::volumen`: serie de volumen vía API Win32 `GetVolumeInformationW`, en Linux `/dev/disk/by-uuid`) |
| Informe HTML/CSV | report.py + `ReportEntry` en sync_engine | Acumula entradas por archivo (copiado, omitido, error) y genera HTML y CSV; abre el archivo | No existe | `core::informe` (HTML/CSV sin dependencias); `SyncEngine` acumula `EntradaInforme` |
| Apagado programado | report.py | `shutdown` nativo con retardo y cancelación | No existe | `core::apagado` (Windows `shutdown /s /t`, Linux `shutdown +N`); GUI: casilla "Apagar al finalizar" con cuenta atrás cancelable. Nunca apagar si hubo errores graves (mejora sobre la rama) |
| Asistente de regex | regex_wizard.py | Constructor de patrones por bloques (empieza por, termina en, contiene, no contiene, extensión, número final, fecha YYYYMMDD), campos nombre/dir padre/ruta/extensión, vista previa en vivo sobre archivos de muestra | No existe (solo la ventana Tk) | Lógica en `core::regex_wizard` (bloques, evaluación, vista previa); ventana en la GUI |
| Imágenes similares (phash) | duplicate_engine.py | Modo `similar`: pHash perceptual con distancia de Hamming, agrupa tras el hash exacto | No existe (nuestro duplicados es exacto) | `core::similares` (crate `image_hasher`/`img_hash`); opción en duplicados y GUI |
| Sincronización omnidireccional | mirror_engine.py v2 | Espejo bajo demanda entre varios directorios en ambos sentidos, copia hasta igualar contenido, 4 hilos, verificación de tamaño tras cada copia, 3 reintentos con backoff, prefiltro por tamaño | Tenemos espejo unidireccional (B8/C) | `core::omni` como modo de `mirror` (N carpetas, nunca borra, conflictos: gana el más reciente y el otro se guarda renombrado). Verificar por hash, no solo tamaño |
| Paralelismo y progreso | sync_engine.py, mirror_engine.py | Copias en paralelo (hasta 4), progreso real por bytes | Copia secuencial con progreso | `core::paralelo`: pool de hilos acotado por destino, progreso por bytes |
| Checkpoint | sync_engine.py | Por destino, volcado cada 25 archivos, escritura atómica (.tmp + replace) | Checkpoint por origen, escritura simple | Adoptar volcado por lotes + escritura atómica en `sync` |
| Copia atómica entre discos | sync_engine.py | Copia a `.tmp` en el destino y `replace`; devuelve bytes | Ya copiamos con verificación | Comprobar si usamos `.tmp`+`rename`; si no, añadirlo |
| Renombrado por ruta completa | nombre de la rama | `ruta_relativa` y patrón global normalizado `\`→`/`; `{ruta}` en patrones | Pendiente de revisar la equivalencia con `naming.rs` | Caso de matriz nuevo |

Intento C# (último commit): no hay ficheros C# en el árbol; se ignora.

## Orden de trabajo (GUI primero)
1. **Fase 5a: esqueleto Tauri + pestañas Copiar, Duplicados y Espejo sobre el núcleo.** Sin lógica nueva. Probado como web aquí; la prueba real exige Windows.
2. **Fase 5b: funciones de la rama en el núcleo con sus tests y su pestaña/botón**, en este orden: sesiones, informe+apagado, regex_wizard, paralelismo+checkpoint atómico, imágenes similares, omnidireccional.
3. Fase 4 (ADB) e integración del comparador de ficheros, con las 14 pruebas de matriz aplazadas.
4. Fase 6: receptor de móviles como pestaña del mismo ejecutable + panel de administración.

## Pruebas
- Casos de la rama que nuestro motor debe cubrir se escriben primero como tests en `crates/core/tests/matriz_rama_similar.rs`, tomando el comportamiento leído en el Python de la rama como especificación.
- Sesiones: guardar/cargar, ruta cambiada con mismo volumen (simulado), sesión corrupta.
- Informe: una entrada por archivo, HTML escapado, CSV con comas y comillas.
- Omni: dos y tres carpetas, conflicto, sin borrados, reintentos.

## Requisitos de revisión de la fase 6 (receptor integrado), antes del merge a main
1. Clave vacía = decisión de Ant, pero visible e intencional en la GUI: nunca se escucha sin clave por defecto, ni en el primer arranque ni en el autoarranque. El usuario debe dejarla vacía a sabiendas (confirmación explícita).
2. Con el receptor escuchando sin clave, la interfaz lo muestra de forma clara: "escuchando, sin clave, solo WiFi de casa".
3. Pruebas en ambos modos (con y sin clave) con datos desechables.
4. Mover y espejo con borrado siguen siendo opt-in explícito y separados (el receptor nunca borra en el PC ni en el móvil sin esa opción).
