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
