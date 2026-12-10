# Auditoría de fiabilidad, rendimiento y mantenibilidad
**Actualizada:** 10 de diciembre de 2026  
**Rama:** codex/media-resume-diagnostics  
**PR:** [#74](https://github.com/CacaPlay/clear-download-manager/pull/74)  
**Estado:** borrador; sin merge, release ni envío a Microsoft Store.

## Alcance y límites

Revisé las rutas de descargas HTTP, multimedia y torrent; pausa/reanudación; validación FFmpeg; progreso y errores; cálculo de tamaños de playlists; selección y fallback de calidad online; y estructura del código. MediaTools queda excluido porque el usuario confirmó que su instalación ya funciona.

El trabajo se hizo en la rama remota de GitHub. No abrí la app en el PC del usuario ni probé su URL real. Los E2E usan fuentes y archivos sintéticos. No se midió una descarga grande real ni se reprodujo exactamente el fallo al pausar y reanudar. Los mecanismos de código descritos no demuestran por sí solos la causa del incidente real.

## Cambios del PR #74

1. **Reanudación:** los workers HTTP, multimedia y torrent ya no reportan como fallido un trabajo que se puso en cola para reemplazar al worker anterior. Hay regresiones unitarias de la decisión de estado; falta una E2E runtime real de pausa/reanudación.
2. **Procesamiento:** la validación completa de paquetes FFmpeg muestra avance aproximado y se detiene tras 180 segundos sin progreso, dejando un error legible. La interfaz refleja los cambios.
3. **Errores:** la fila muestra el detalle guardado del fallo, escapado y limitado visualmente.
4. **E2E:** Windows CI descarga playlists sintéticas MP3 y MP4 y valida las salidas con FFprobe.
5. **Clippy:** se corrigió la condición de módulo que el gate rechazó.

## Verificación registrada

- Windows Quality #291 sobre 068d3f85b214d5e933a755e78bdc086f5effff1a: **pasó**.
- Security #303 sobre el mismo commit: **pasó**.
- Frontend gates, cargo fmt, cargo check, Clippy y pruebas Rust: **pasaron**.
- Rust: 442 pruebas aprobadas, 0 fallidas, 1 ignorada.
- E2E MP3: tres salidas sintéticas completadas y validadas con FFprobe.
- E2E MP4: tres salidas sintéticas con video completadas y validadas con FFprobe.
- En esta revisión se añadió un gate para compilar la edición Microsoft Store; su resultado debe leerse en el CI del commit más reciente.
- CI avisó que acciones fijadas de checkout/setup-node usan un runtime Node 20 obsoleto y que algunos scripts/dependencias emitieron avisos de deprecación de Node. No bloquearon el resultado.

## Hallazgos y riesgos pendientes

### Alta: repintado lento de tamaños de playlist

En app-ui/modules/playlists/index.js, paintPlaylistSizeDom recibe un ID y localiza la fila, pero luego reemplaza esa selección por todas las filas de la playlist. Cada estimación repinta toda la lista; con N elementos cambiantes, el trabajo puede crecer aproximadamente como N². Falta medirlo con playlists grandes.

La pausa por desplazamiento está definida pero nunca se invoca. Además, el pump programa una pausa y sigue procesando inmediatamente porque no retorna. Es un defecto visible en el flujo; falta medir el impacto de rendimiento real.

### Alta: métrica de red vieja puede limitar calidad

El reproductor persiste observedMbps junto con updatedAt, pero al leer la métrica solo usa observedMbps. Una medición antigua de una conexión lenta puede afectar la selección inicial y favorecer una resolución menor.

Los fallbacks de progresivo a adaptativo y luego a baja calidad son intencionales ante errores o timeouts. Esto puede explicar que el usuario vea otra alternativa con menor calidad, aunque la URL observada no se reprodujo. Próximo cambio: caducar métricas antiguas, mostrar la calidad y motivo del fallback y permitir volver a probar la calidad preferida.

### Alta: validación de archivos grandes

La comprobación FFmpeg recorre el archivo completo. El PR hace visible ese avance y corta un bloqueo sin progreso, pero no se midieron tiempo, CPU ni E/S por tamaño de archivo. No conviene reducir esta validación hasta medir su costo y su cobertura de integridad.

### Media: espera al resolver enlaces

Cada perfil de extracción permite hasta 28 segundos, o 45 segundos para playlists/TikTok. Se prueban varios perfiles sin un presupuesto global compartido. Esto se refiere al botón Analizar y es distinto del procesamiento posterior a la descarga que describió el usuario. Medir primero con fuentes de prueba.

### Media: estimación de playlists

El análisis de tamaño es serial (concurrencia 1), con retraso inicial e intervalos entre elementos. Evita saturar proveedores, pero listas grandes tardarán en mostrar el total. Corregir primero el repintado y después medir concurrencia limitada y caché.

### Mantenibilidad

- src-tauri/src/lib.rs tiene 3.807 líneas; media/resolver.rs, 1.398; media/download/worker.rs, 1.256; downloads/worker.rs, 1.123. Conviene extraer responsabilidades poco a poco y conservar contratos.
- lib.rs aplica allow(dead_code) a todo el crate, ocultando posibles avisos de código sin uso. Retirarlo exige compilar explícitamente GitHub y Store y resolver avisos localmente.
- package.json declara 157 scripts y 16 nombres heredados de fases. No aparecen referencias externas para algunos, pero pueden ser comandos manuales; no borrarlos sin comprobar su uso.
- No califico código como “IA slop” por su estilo o autoría. La limpieza debe basarse en duplicación, código sin referencias demostrables, límites de módulos y pruebas ausentes.

## Componentes y distribución

A 10 de diciembre, el proyecto fija yt-dlp 2026.08.19, Deno 2.9.8, FFmpeg SAFE LEAN 9.0.2 y aria2 1.37.0. Las fuentes oficiales publican yt-dlp 2026.12.06, Deno 2.9.9 y FFmpeg estable 9.1; aria2 sigue en 1.37.0. Una versión nueva requiere reconstruir binarios, verificar fuentes/licencias, hashes y pruebas, y firmar un catálogo coherente.

No se modificó ni distribuyó ningún componente. El workflow de release necesita artefactos reproducibles y firma del catálogo protegido. PR #74 sigue en borrador; no hay actualización publicada en GitHub ni Microsoft Store.

Fuentes: [yt-dlp releases](https://github.com/yt-dlp/yt-dlp/releases), [Deno releases](https://github.com/denoland/deno/releases), [FFmpeg downloads](https://ffmpeg.org/download.html), [aria2 releases](https://github.com/aria2/aria2/releases).

## Plan recomendado

1. Revisar el nuevo gate Microsoft Store y mantener PR #74 como borrador hasta la revisión del propietario.
2. Añadir E2E de pausa/reanudación con servidor y archivos sintéticos; medir archivos pequeños, medianos y grandes incluyendo CPU/E/S.
3. Caducar métricas de red y visibilizar el motivo/calidad del fallback del reproductor.
4. Repintar solo la fila modificada de playlist, conectar o eliminar la pausa muerta y luego medir concurrencia segura.
5. Registrar duración por etapa y distinguir tamaños exactos, estimados y desconocidos.
6. Preparar yt-dlp/FFmpeg como candidato reproducible; revisar aria2/Deno; no cambiar solo números o catálogo.
7. Limpiar dead code de forma localizada y extraer módulos en pasos pequeños, validando ambas variantes.
8. Considerar una app nueva solo con contratos funcionales y migración gradual, manteniendo separados GitHub y Store; no reemplazar todo de golpe.