# Recuperación de descargas y revisión del Test

## Qué protege este cambio

| Caso | Comportamiento |
| --- | --- |
| Reinicio durante una descarga directa | Se retoma desde el último punto confirmado en disco. Si hay bytes posteriores sin confirmar, se conservan aparte antes de volver a solicitarlos. |
| Enlace HTTP caducado | En una tarea pausada o fallida que ya tiene datos, **Renovar enlace** comprueba la misma representación, el tamaño completo, un ETag fuerte y el rango solicitado antes de cambiar la URL. Si el servidor no lo acredita, no se reemplaza la fuente ni se descarta el parcial. |
| Detención manual o programada | **Pausar y conservar** deja la tarea reanudable. Las programaciones antiguas de cancelación ahora pausan. Eliminar el almacenamiento sigue siendo una decisión explícita. |
| Limpiar historial | Solo quita registros completados; conserva las tareas fallidas y sus datos de reanudación. |
| Reintento multimedia | Conserva archivos de trabajo y pistas ya descargadas. Aparta resultados no verificados, sin confundirlos con el resultado final. |
| Torrent interrumpido | Al abrir de nuevo, se conservan los bytes contabilizados y se limpian velocidad y ETA obsoletas. Con libtorrent y un archivo `.torrent` local, la prioridad de cada archivo seleccionado se puede cambiar durante la transferencia. Es una preferencia, no un orden garantizado. |

El mecanismo de renovación manual usa registros nuevos que contienen la identidad verificable del archivo. Los trabajos antiguos pueden seguir reintentando la fuente original, pero no todos pueden aceptar un enlace de reemplazo. Para un origen sin rangos, una versión modificada, un torrent sin pares o un disco que falla, la aplicación no puede completar por su cuenta; la prioridad es conservar lo verificable y no mezclar bytes de archivos distintos.

## Rendimiento y mantenimiento

- Las actualizaciones en vivo ya no reconstruyen una lista vacía idéntica. Las filas tampoco vuelven a escribir selección, estado o progreso si no cambiaron. Una prueba del navegador conserva el foco y confirma 11 cambios reales de progreso con cero escrituras redundantes de selección y estado.
- Se concentró el flujo de renovación HTTP en un módulo de interfaz y las preferencias por archivo en un módulo del motor. Se retiró la ruta duplicada de cancelación destructiva programada.
- Las pruebas nuevas cubren una renovación rechazada y otra aceptada, protección de los registros en SQLite, navegación y conservación de datos de contexto. Los rangos de 1 TiB se simulan: no se escribe en disco un archivo de 1 TiB.
- Se conservaron avisos, licencias, nombres reales de proyectos externos, fuentes de distribución y el historial de Git. No se publicaron componentes ni se fusionó la rama de prueba.

## Ruta de aceptación Windows

Usar un entorno de prueba y archivos propios o sintéticos. Verificar en este orden:

1. Descargar un archivo con HTTP Range y ETag fuerte; pausar y comprobar que sigue en la lista. Reanudar y comparar el SHA-256 final con el original.
2. Interrumpir el proceso en otro archivo de prueba. Reiniciar, comprobar el avance confirmado, continuar y comparar el hash. Un cierre de proceso no sustituye una prueba física de pérdida eléctrica.
3. Para un enlace temporal, probar primero un reemplazo que sirva otro contenido: debe rechazarlo sin borrar el parcial. Repetir con un enlace válido al mismo archivo.
4. Instalar el motor de Torrents incluido en el Test. Añadir un `.torrent` con dos archivos y cambiar sus prioridades desde **Archivos** durante la descarga. Verificar que ambos siguen seleccionados. Pausar, reiniciar y volver a verificar los archivos.
5. Repetir un reintento multimedia con dos pistas y comprobar el resultado final. Alternar Descargas, Torrents y Novedades, y verificar el ancho de columnas, el separador y el foco con teclado.

No se afirma que el instalador o las condiciones de corte eléctrico estén validados hasta observar el resultado correspondiente.
