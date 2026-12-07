# Matriz de cobertura (tests/test_matriz.py y otros)

Todo con ADB y discos simulados (FakeAdb en tests/fakes.py). Nada probado aún con el Pixel real.

## A. Existencia (1 origen -> 1 destino)
| Caso | Resultado esperado | Test |
|---|---|---|
| En origen, no en destino | Se copia; origen intacto | A1_Existencia.test_A1_solo_en_origen_se_copia |
| En ambos, idéntico | No se duplica ni se reescribe | test_A2_en_ambos_identico_no_duplica_ni_pisa |
| En ambos, distinto (renombrar) | Se conservan las dos versiones | test_A3_en_ambos_distinto_renombrar_conserva_las_dos |
| En ambos, distinto (omitir) | Destino intacto | test_A3b_en_ambos_distinto_omitir_deja_el_destino_intacto |
| Solo en destino | Se mantiene (copiar y mover) | test_A4_solo_en_destino_se_mantiene_en_copia_y_en_mover |
| Mismo contenido, otro nombre | Copia por defecto; salta con la opción | test_A5_mismo_contenido_con_otro_nombre_... |
| Mover con idéntico ya en destino | Origen se borra solo tras verificar | test_A6_mover_con_contenido_ya_en_destino_... |
| Espejo: solo en destino | Se mantiene; con borrado activo va a cuarentena | test_A7_espejo_destino_solo_... |
| Espejo: en ambos | Distinto se actualiza, idéntico no se toca | test_A8_espejo_en_ambos_distinto_... |

## B. Topologías
**B1. 2 discos -> 1 disco** (clase B1_DosDiscosAUno): solo en A / solo en B / en ambos idéntico (1 copia) / en ambos distinto (ambas versiones) con destino vacío: B1a; destino ya relleno e idempotente: B1b; mover: B1c; secuencial sin colisiones: B1d; sin duplicar contenido con secuencial: B1e; un origen ilegible no bloquea al otro: B1f; origen = destino rechazado: B1g.
**B2. 2 móviles -> 1 disco** (B2_DosMovilesAUno): misma ruta en dos móviles no se pisa: B2a; al disco con lo común una vez: B2b; móvil intacto por defecto: B2c; borrado opcional solo del móvil elegido y verificado: B2d; un móvil falla y el otro se importa: B2e; staging hermano del destino y raíz rechazada: B2f.
**B3. 1 disco -> 2 móviles** (B3_DiscoADosMoviles, AndroidExporter nuevo): no existe en ninguno (envía a ambos verificado): B3a; igual en uno y no en el otro: B3b; distinto (sube con otro nombre sin pisar): B3c; solo en el móvil (se mantiene): B3d; repetir es idempotente: B3e; envío corrupto detectado sin restos: B3f.
**B4. 1 móvil -> 2 discos** (B4_MovilADosDiscos): no existe en ninguno: B4a; existe en uno: B4b; distinto en uno (ambas versiones): B4c; solo en destino se mantiene y móvil intacto: B4d; disco lleno no borra nada del móvil ni del volcado: B4e; espejo a 2 discos con estados distintos: B4f.

## C. Tamaños (clase C_Tamanos)
| Caso | Test |
|---|---|
| Copia + hash de vacío/pequeño/grande (20 MB) | C1 |
| Mover los tres con 2 destinos | C2 |
| Vacíos con mismo contenido NO se saltan con "mismo contenido" | C3 |
| Importar del móvil los tres con hash | C4 |
| Exportar al móvil los tres | C5 |
| Espejo de los tres y cambio de vacío a con contenido | C6 |
| **Duplicados: vacíos ignorados por defecto (criba por tamaño y modo completo)** | C7 |
| Vacíos incluidos con la opción: forman un grupo (tamaño 0) | C8 |
| Un vacío solo no forma grupo ni se confunde con 1 byte | C9 |
| Grandes idénticos vs casi idénticos (difieren en el medio) | C10 |
| Máscaras + vacíos | C11 |

## Decisión sobre ficheros vacíos
Con la criba por tamaño todos los ficheros de 0 bytes caerían en el mismo grupo (mismo tamaño, mismo hash). Por defecto se ignoran en la detección de duplicados (modo tamaño y completo): borrarlos no libera espacio y puede romper marcadores (.nomedia, __init__.py). Opción `incluir_vacios` (casilla en Motor avanzado) para tratarlos como duplicados. La copia, espejo y ADB los copian y verifican con normalidad; "no copiar si ya existe el mismo contenido" no se aplica a vacíos.
