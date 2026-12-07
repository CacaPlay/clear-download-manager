# Auditoría inicial: descargas multimedia y calidad del proyecto
**Fecha:** 7 de diciembre de 2026  
**Rama revisada:** `codex/media-resume-diagnostics`  
**PR:** [#74](https://github.com/CacaPlay/clear-download-manager/pull/74)  
**Estado:** borrador; no combinado ni publicado.

## Alcance y límites

Esta pasada se concentró en la ruta de descarga multimedia, pausa/reanudación, validación posterior a la descarga, presentación del progreso y errores, resolución de enlaces, tamaños de playlist y selección de calidad del reproductor. MediaTools se excluye porque el usuario confirmó que su instalación ya funciona.

No se abrió la aplicación en el PC del usuario ni se probó con su enlace real. La validación automatizada en Windows GitHub Actions sigue pendiente al redactar este informe. Las causas descritas como confirmadas proceden de inspección de código y regresiones añadidas; no demuestran por sí solas que cada incidente observado por el usuario tenga una única causa.

## Hallazgos y cambios en PR #74

### Corregidos en la rama; pendientes de CI

1. **La reanudación podía terminar en error por una carrera entre trabajadores.** Al reanudar, el trabajo pasa a cola mientras espera a que el proceso anterior quede inactivo. Si ese trabajador antiguo fallaba al salir, podía marcar como fallido un trabajo que ya estaba en cola para reanudarse. Se agregó protección equivalente a HTTP, multimedia y torrent; la prueba unitaria cubre la decisión de estado.
2. **FFmpeg podía dejar una tarea de validación sin avance observable.** El recorrido completo de paquetes no informaba porcentaje y el supervisor usado no tenía un límite por falta de progreso. Ahora FFmpeg reporta progreso durante esa fase y se cancela el proceso si pasan 180 segundos sin nuevos datos de avance. El porcentaje se muestra como aproximado; las etapas sin medición siguen siendo indeterminadas.
3. **El detalle guardado del fallo quedaba oculto en la fila de descarga.** La fila ahora muestra una versión escapada y limitada del detalle para ayudar a distinguir errores. Se añadió regresión para verificar texto y escape HTML.
4. **La interfaz no reflejaba cambios de avance de procesamiento.** La firma de renderizado ahora incluye ese porcentaje para actualizar la fila mientras avanza.

El workflow de Windows también ejecuta las nuevas regresiones Node y los tests de Rust existentes. El chequeo de seguridad de la revisión anterior pasó; el workflow de calidad todavía debe terminar en el HEAD actual antes de declarar validado el PR.

## Riesgos y oportunidades aún abiertos

### Prioridad alta: motores multimedia desactualizados

El catálogo empaqueta yt-dlp **2026.08.19** y FFmpeg **9.0.2**. A fecha de este informe, yt-dlp upstream publicó **2026.12.06** y FFmpeg upstream ofrece la rama estable **9.1**. Actualizar un número de versión no basta: el paquete necesita binarios, fuentes correspondientes, avisos/licencias, hashes, evidencia de distribución y un catálogo firmado coherente. No se debe editar solo el catálogo ni anunciar una actualización de componentes hasta completar esas comprobaciones.

Fuentes: [yt-dlp releases](https://github.com/yt-dlp/yt-dlp/releases/), [FFmpeg download/releases](https://www.ffmpeg.org/download.html). El workflow existente de actualización de yt-dlp sirve para detectar versiones nuevas, no reconstruye ni publica el componente.

### Prioridad alta: comprobar el procesamiento con una descarga reproducible

La validación de archivo lee el contenido multimedia completo; para archivos grandes puede tardar aunque el porcentaje avance. La mejora del PR hace visible el avance y corta un bloqueo sin progreso, pero todavía no mide tiempo, CPU y E/S por tamaño de archivo ni prueba pausa/reanudación de punta a punta con un servidor controlado. Próximo paso: añadir una prueba reproducible de archivo local que simule pausas, reanudación, fallo y proceso FFmpeg sin progreso, conservando la validación completa hasta tener evidencia de que se puede abaratar sin perder integridad.

### Prioridad media: costo acumulado de resolver enlaces

El resolvedor prueba varios perfiles y permite hasta 28 segundos por intento regular o 45 segundos para playlists/TikTok. Hay cancelación y límites por intento, pero no un presupuesto total claramente compartido por todos los perfiles. Esto podría alargar el botón **Analizar** para algunas fuentes. Debe medirse por proveedor y distinguirse del procesamiento posterior a la descarga, que es el problema que describió el usuario.

### Prioridad media: tamaños de playlist

La interfaz calcula tamaños con concurrencia 1, espera inicial de 900 ms y pausa entre elementos. Evita lanzar muchos procesos y reduce presión sobre proveedores, pero listas grandes tardarán en mostrar totales. Una concurrencia limitada configurable requiere evidencia de rate limits y caché para no empeorar errores.

### Prioridad media: selección de calidad en reproducción online

El reproductor puede escoger automáticamente una calidad inferior a la preferida cuando la estima incompatible con la capacidad de red observada. Es un comportamiento adaptativo intencional; todavía no está demostrado que sea la causa de los cambios de calidad vistos por el usuario. Hace falta registrar calidad solicitada, elegida y motivo del fallback, probar con una fuente controlada y asegurar que la selección manual no quede reemplazada silenciosamente.

### Limpieza y mantenibilidad

- `src-tauri/src/lib.rs` aplica `#![allow(dead_code)]` a todo el crate. Eso reduce la visibilidad de código muerto; antes de retirarlo hay que comprobar las combinaciones de features (GitHub updater, Microsoft Store y QA) y resolver avisos legítimos de forma localizada.
- `package.json` contiene muchas tareas de validación con nombres de fases históricas. Antes de borrar aliases hay que buscar referencias en workflows, scripts, documentación y rutinas de mantenimiento.
- No se etiquetó código como «IA slop» por estilo o autoría. La siguiente pasada debe eliminar solo duplicación, wrappers o código muerto que se demuestren innecesarios y estén cubiertos por regresiones.

## Plan de trabajo recomendado

1. Esperar el resultado de Windows Quality para el HEAD del PR #74 y corregir cualquier fallo.
2. Añadir regresión runtime aislada para la carrera de pausa/reanudación y el timeout de FFmpeg; ejecutar en GitHub Actions.
3. Instrumentar el tiempo por etapa (resolución, transferencia, validación, conversión) sin registrar URLs privadas ni credenciales; mostrar errores útiles y tamaños exactos/estimados/desconocidos de forma consistente.
4. Medir el resolvedor con fixtures locales por proveedor y añadir un presupuesto global solo si conserva las alternativas necesarias.
5. Auditar selección de calidad con fuentes de prueba y documentar cuándo/por qué se elige una alternativa.
6. Preparar una actualización independiente de componentes: reconstrucción reproducible de yt-dlp y FFmpeg, revisión de aria2, hashes/licencias, pruebas de proveedores y paquete firmado. Publicarla solo después de aprobación.
7. Hacer limpieza estructural por módulos, empezando con supresión global de dead code y aliases de scripts ya verificados como no usados. Mantener una hoja de ruta separada para una reconstrucción limpia; no reescribir toda la app durante el arreglo de confiabilidad.

## Distribución

El PR #74 es borrador. No se fusionó, no se publicó una release de GitHub, no se publicó un componente y no se envió nada a Microsoft Store.
