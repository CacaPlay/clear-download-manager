# Auditoría de fiabilidad, rendimiento y mantenibilidad
**Actualizada:** 10 de diciembre de 2026  
**Rama:** codex/player-playlist-performance  
**PR:** [#76](https://github.com/CacaPlay/clear-download-manager/pull/76), que incluye los cambios previos del [#74](https://github.com/CacaPlay/clear-download-manager/pull/74)  
**Estado:** borrador; sin merge, release ni envío a Microsoft Store.

## Alcance y límites

Revisé las rutas de descargas HTTP, multimedia y torrent; pausa/reanudación; validación FFmpeg; progreso y errores; cálculo de tamaños de playlists; selección y fallback de calidad online; y estructura del código. MediaTools queda excluido porque el usuario confirmó que su instalación ya funciona.

El trabajo se hizo en la rama remota de GitHub. No abrí la app en el PC del usuario ni probé su URL real. Los E2E usan fuentes y archivos sintéticos. No se midió una descarga grande real ni se reprodujo exactamente el fallo al pausar y reanudar. Los mecanismos de código descritos no demuestran por sí solos la causa del incidente real.

## Cambios del PR #74

1. **Reanudación:** los workers HTTP, multimedia y torrent ya no reportan como fallido un trabajo que se puso en cola para reemplazar al worker anterior. Hay regresiones unitarias de la decisión de estado; falta una E2E runtime real de pausa/reanudación.
2. **Procesamiento:** la validación completa de paquetes FFmpeg muestra avance aproximado y se detiene tras 180 segundos sin progreso, dejando un error legible. La interfaz refleja los cambios.
3. **Errores:** la fila muestra el detalle guardado del fallo, escapado y limitado visualmente.
4. **E2E:** Windows CI descarga playlists sintéticas MP3 y MP4 y valida las salidas con FFprobe. El E2E ahora registra también el tiempo aproximado entre el primer estado de procesamiento observado y la finalización de cada elemento.
5. **Clippy:** se corrigió la condición de módulo que el gate rechazó.

## Verificación registrada

- Windows Quality #292 sobre fcd75818e8b5ab1441fb3d17ded2aedeef2ac2e1: **pasó**.
- Security #304 sobre el mismo commit: **pasó**.
- Frontend gates, cargo fmt, cargo check, Clippy y pruebas Rust: **pasaron**.
- Rust: 442 pruebas aprobadas, 0 fallidas, 1 ignorada.
- E2E MP3: tres salidas sintéticas completadas y validadas con FFprobe.
- E2E MP4: tres salidas sintéticas con video completadas y validadas con FFprobe.
- La compilación `microsoft-store` pasó en Quality #292.
- En el HEAD fe37f2cb818962998a0504e30af39cdf07400a4e, Security #308 pasó; Quality #296 sigue ejecutándose en Windows.
- CI avisó que acciones fijadas de checkout/setup-node usan un runtime Node 20 obsoleto y que algunos scripts/dependencias emitieron avisos de deprecación de Node. No bloquearon el resultado.

## Hallazgos revisados y riesgos pendientes

### Alta: tamaño final oculto tras una estimación

Corregido en la rama de este informe: el backend entrega `final_size` para trabajos HTTP completados, pero el modelo de la interfaz lo descartaba cuando `total_bytes_estimated` seguía marcado. Ahora se prefiere un `final_size` positivo confirmado y se usa `total_bytes` solo si no era estimado. Una regresión cubre ambos casos, incluido el caso que debe seguir sin inventar un tamaño exacto. Esto corrige los trabajos cuyo backend ya proporciona el tamaño final; no puede deducir el tamaño total de una descarga activa si el servidor no lo informa.

### Media: tamaño y bytes ocultos durante el procesamiento

Corregido en la rama de este informe: al entrar en validación, la interfaz ocultaba el área de transferencia aunque ya tuviera los bytes recibidos y el tamaño total. Ahora mantiene visibles esos datos junto al indicador de procesamiento, para que una validación larga no parezca una descarga congelada. La prueba dirigida comprueba estado, texto visible y la regla CSS que lo escondía.

### Alta: repintado lento de tamaños de playlist

Corregido en la rama de este informe: cuando llega un ID, paintPlaylistSizeDom actualiza solo esa fila; el recorrido general queda como respaldo si no se puede usar CSS.escape o no hay ID. También se retiró el mecanismo de pausa por desplazamiento que nunca se conectó correctamente. Se añadieron pruebas para ambas rutas. El CI está pendiente y todavía falta medir playlists grandes para cuantificar el beneficio.

### Alta: métrica de red vieja puede limitar calidad

Corregido en la rama de este informe: la capacidad guardada solo influye durante 30 minutos; se descartan valores vencidos, futuros o mal formados. Hay pruebas de regresión. El CI sigue pendiente y no se reprodujo la URL del usuario.

Los fallbacks de progresivo a adaptativo y luego a baja calidad son intencionales ante errores o timeouts. Esto puede explicar que el usuario vea otra alternativa con menor calidad, aunque la URL observada no se reprodujo. Sigue pendiente mostrar la calidad elegida y el motivo de cada fallback, y permitir volver a probar la calidad preferida. No hay evidencia de que este hallazgo sea la causa del cambio de calidad observado.

### Alta: validación de archivos grandes

La comprobación FFmpeg recorre el archivo completo. El PR hace visible ese avance, corta un bloqueo sin progreso y registra duración en el E2E. Esa prueba solo usa clips sintéticos cortos y no mide aún CPU, E/S ni archivos grandes; no conviene reducir esta validación hasta medir su costo y su cobertura de integridad.

### Media: espera al resolver enlaces

Cada perfil de extracción permite hasta 28 segundos, o 45 segundos para playlists/TikTok. Se prueban varios perfiles sin un presupuesto global compartido. Esto se refiere al botón Analizar y es distinto del procesamiento posterior a la descarga que describió el usuario. Medir primero con fuentes de prueba.

### Media: estimación de playlists

El análisis de tamaño es serial (concurrencia 1), con retraso inicial e intervalos entre elementos. Evita saturar proveedores, pero listas grandes tardarán en mostrar el total. El repintado por fila ya se corrigió en código; medir primero y después decidir si hace falta una concurrencia limitada.

### Mantenibilidad

- src-tauri/src/lib.rs tiene 3.806 líneas; media/resolver.rs, 1.397; media/download/worker.rs, 1.255; downloads/worker.rs, 1.122. Conviene extraer responsabilidades poco a poco y conservar contratos.
- lib.rs aplica allow(dead_code) a todo el crate, ocultando posibles avisos de código sin uso. Retirarlo exige compilar explícitamente GitHub y Store y resolver avisos localmente.
- package.json declara 157 scripts y 16 nombres heredados de fases. No aparecen referencias externas para algunos, pero pueden ser comandos manuales; no borrarlos sin comprobar su uso.
- No califico código como “IA slop” por su estilo o autoría. La limpieza debe basarse en duplicación, código sin referencias demostrables, límites de módulos y pruebas ausentes.

## Componentes y distribución

A 10 de diciembre, el proyecto fija yt-dlp 2026.08.19, Deno 2.9.8, FFmpeg SAFE LEAN 9.0.2 y aria2 1.37.0. Verifiqué estas candidatas en las fuentes oficiales:

- **yt-dlp 2026.12.06:** el ejecutable Windows x64 descargado en un área temporal coincide con el digest oficial `ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5` y devuelve la versión esperada. Con Deno 2.9.9 y `ejs:github`, resolvió formatos y ejecutó el solucionador JS en una prueba pública de YouTube sin descargar el video. Esto comprueba compatibilidad básica, no garantiza la URL del usuario ni todos los extractores.
- **Deno 2.9.9:** el ZIP Windows x64 descargado coincide con el digest oficial `efdeb5d780faba02b4af2dddaaae6b360c188f97e0f43774df56e0240b7aeade`; el ejecutable extraído tiene SHA-256 `0c4af03c7512cd49fb3133539a75d4df13359ea4dc60fbf0029c8303ec061b88` y reporta la versión esperada. La prueba anterior lo usó con yt-dlp/EJS.
- **FFmpeg 9.0.3:** candidato de parche dentro de la serie 9.0; el tag oficial `n9.0.3` tiene firma válida y apunta al commit `76c070aa057b590b75343e848f8b98b03c496572`. El proyecto aún debe reconstruir SAFE LEAN y verificar sus binarios y fuentes correspondientes. Aunque 9.1 también está publicado, 9.0.3 es el primer candidato de menor salto.
- **aria2:** la release oficial más reciente sigue siendo 1.37.0; no hay actualización que aplicar.

Estos resultados no bastan para distribuir una actualización: yt-dlp necesita validación con los sitios y flujos usados por la app, y FFmpeg requiere compilar el perfil SAFE LEAN, comprobar licencias y fuentes, validar multimedia y aprobar la revisión de distribución. Ningún binario candidato se instaló en la app ni se publicó.

No se cambió ningún pin ni se modificó o distribuyó un componente. El workflow de release necesita artefactos reproducibles y firma del catálogo protegido. PR #76 sigue en borrador; no hay actualización publicada en GitHub ni Microsoft Store.

Fuentes: [yt-dlp releases](https://github.com/yt-dlp/yt-dlp/releases), [Deno releases](https://github.com/denoland/deno/releases), [FFmpeg downloads](https://ffmpeg.org/download.html), [aria2 releases](https://github.com/aria2/aria2/releases).

## Plan recomendado

1. Revisar el nuevo gate Microsoft Store y mantener PR #76 como borrador hasta la revisión del propietario.
2. Añadir E2E de pausa/reanudación con servidor y archivos sintéticos; medir archivos pequeños, medianos y grandes incluyendo CPU/E/S.
3. Métricas antiguas: corrección añadida (30 minutos); verificar CI y reproducción con fuentes controladas. La calidad y el motivo del fallback siguen por instrumentar.
4. Repintado por fila y pausa desconectada: corrección añadida; medir con playlists grandes y luego decidir concurrencia.
5. Registrar duración por etapa y distinguir tamaños exactos, estimados y desconocidos.
6. Crear un candidato reproducible de yt-dlp 2026.12.06 y Deno 2.9.9; reconstruir FFmpeg SAFE LEAN 9.0.3; comprobar fuentes, licencias, hashes, compatibilidad y CI antes de cambiar el catálogo firmado. Mantener aria2 1.37.0.
7. Limpiar dead code de forma localizada y extraer módulos en pasos pequeños, validando ambas variantes.
8. Considerar una app nueva solo con contratos funcionales y migración gradual, manteniendo separados GitHub y Store; no reemplazar todo de golpe.
