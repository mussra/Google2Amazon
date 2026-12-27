# Port a Rust + Tauri: arquitectura y fases

Rama `rust-port` (desde `feature/motor-reforzado`). El motor Python es la referencia de
comportamiento: cada test Python (108) tiene que tener su equivalente Rust antes de dar una fase por cerrada.

## Capas
1. **core** (`crates/core`, crate `organizador-core`): todo lo que toca ficheros. Sin UI, sin estado global,
   progreso por callbacks, cancelación por `AtomicBool`. Es la única parte con reglas de seguridad de datos.
2. **cli** (`crates/cli`, fase 3): binario para scripts y para probar el core sin interfaz.
3. **adb** (`crates/adb`, fase 4): cliente ADB (llama al ejecutable `adb`, como hoy) + importador/exportador.
4. **app** (`src-tauri` + `ui/`, fase 5): Tauri v2. Comandos `#[tauri::command]` finos que llaman al core en hilos
   y emiten eventos (`progreso`, `log`, `fin`). La UI es web (HTML/TS); no contiene lógica de ficheros.
5. **receptor** (fase 6): el receptor de móviles (poc_movil) pasa a ser un módulo del core (servidor HTTP) y su panel
   de administración (discos, velocidad, salud, fallos) vive en la app de escritorio.

## Qué va en el core (módulos)
| Módulo | Python de referencia | Fase |
|---|---|---|
| filters | filters.py | 1 (hecho) |
| dup_rules | dup_rules.py | 1 (hecho) |
| hashing, duplicates | duplicate_engine.py | 1 (hecho) |
| copy (sync, multidestino, varios orígenes, verificación, no pisar, secuencial) | sync_engine.py | 1b |
| mirror (cuarentena, protecciones) | mirror_engine.py | 1c |
| hash_cache / checkpoint | persistence.py | 1c |
| config, i18n | persistence.py, localization.py | 2 |
| adb | adb_source.py | 4 |
| espacio (espacio libre de las unidades usadas) | — (nuevo) | 1b |

## Fases entregables
- **Fase 1** (core de copiado y duplicados): 1a duplicados+reglas+máscaras; 1b copia verificada (multidestino, varios orígenes,
  colisiones idempotentes, staging); 1c espejo + cache/checkpoint; 1d matriz de casos completa en Rust (A1-C11) y benchmark contra Python.
- **Fase 2**: configuración compatible con la de Python (leer `config` existente), i18n, borrado a papelera.
- **Fase 3**: CLI y paridad total en consola (golden tests: misma carpeta, mismos resultados que Python).
- **Fase 4**: ADB (importar/exportar) con FakeAdb de tests.
- **Fase 5**: Tauri + UI, instalador Windows (.msi/.exe) por workflow manual.
- **Fase 6**: receptor de móviles y panel de administración.

## Decisiones y diferencias conocidas con Python
- Hash: SHA-256 (igual que la criba de Python en el hash completo); la cabecera/cola usa también SHA-256 (Python usaba MD5, solo es criba).
- Regex: el crate `regex` no admite lookahead/lookbehind ni retroreferencias. Las reglas con esas construcciones se rechazan al validar con mensaje claro.
- Rutas como `String` UTF-8 con conversión lossy en el core de fase 1; para nombres no UTF-8 (raro en Windows) se revisará en fase 2.
- Paralelismo con `rayon` (reemplaza ThreadPoolExecutor).
- Compilación cruzada a Windows: se hará en CI de Windows (workflow manual, sin artefactos, igual que el .exe actual); aquí solo se verifica Linux.
- Limitación de este entorno: no hay webkit/GTK, por lo que el esqueleto Tauri no se puede compilar aquí hasta la fase 5 (se compilará en el runner de Windows).

### Últimas opciones de la GUI

La interfaz recuerda automáticamente las carpetas, la fórmula, los filtros y las opciones habituales de cada pestaña en `ultimas-opciones-gui.json`, dentro de la carpeta local del Organizador. El archivo es independiente de las sesiones con nombre y se lee aunque el proceso se abra con otro puerto. Una lista vacía o una opción desmarcada también se recuerdan. Las carpetas se recuerdan por ruta; para identificar discos por volumen aunque cambie su letra se sigue usando una sesión con nombre. El borrador de Consola y la clave de Recibir no se guardan. Las opciones con riesgo (mover o borrar archivos, apagar, desactivar la verificación, escuchar sin clave) se desactivan al volver a abrir el programa; no se ejecuta nada automáticamente.

### Espacio libre de las unidades

Toda operación que copia indica el espacio libre de **todas** las unidades que usa (todos los orígenes y todos los destinos; si varias carpetas están en el mismo disco se muestra una sola vez, con sus papeles). Se escribe una línea al empezar y otra al terminar con lo que ha cambiado en cada unidad (`3,2 GB menos`), la interfaz tiene un panel que se refresca mientras avanza la copia, el informe HTML lo guarda y `organizador discos` enseña el espacio de cada disco conectado.

La consulta es una llamada al sistema (`statvfs` en Linux/macOS, `GetDiskFreeSpaceExW` en Windows; sin PowerShell ni procesos externos): no abre ni lee ningún fichero, así que la copia va igual de rápida. En la interfaz se refresca en un hilo aparte cada 1,5 s, para que una unidad de red lenta no retrase las respuestas. Si el destino aún no existe se consulta su primera carpeta existente. No se guarda nada entre sesiones: el espacio es siempre el del momento.
