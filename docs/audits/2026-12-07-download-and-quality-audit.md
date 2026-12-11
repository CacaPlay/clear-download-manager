# Auditoría de fiabilidad, rendimiento y mantenibilidad
**Actualizada:** 11 de diciembre de 2026
**Rama:** codex/player-playlist-performance  
**PR:** [#76](https://github.com/CacaPlay/clear-download-manager/pull/76), que incluye los cambios previos del [#74](https://github.com/CacaPlay/clear-download-manager/pull/74)  
**Estado:** PR #76 sigue en borrador; no se ha mezclado, publicado ni enviado a Microsoft Store. Security #317 pasó y Quality #305 pasó en Windows con E2E MP3/MP4, pausa/reanudación, 444 pruebas Rust aprobadas y compilación Store.

## Alcance y límites

Revisé las rutas de descargas HTTP, multimedia y torrent; pausa/reanudación; validación FFmpeg; progreso y errores; cálculo de tamaños de playlists; selección y fallback de calidad online; y estructura del código. MediaTools queda excluido porque el usuario confirmó que su instalación ya funciona.

El trabajo se realiza en una rama aislada; los cambios locales actuales no se han subido. No abrí la app en el PC del usuario ni probé su URL real. Los E2E usan fuentes y archivos sintéticos. No se midió una descarga grande real ni se reprodujo exactamente el fallo al pausar y reanudar. Los mecanismos de código descritos no demuestran por sí solos la causa del incidente real.

## Cambios del PR #74

1. **Reanudación:** los workers HTTP, multimedia y torrent ya no reportan como fallido un trabajo que se puso en cola para reemplazar al worker anterior. Se añadió una E2E de Windows que pausa y reanuda una playlist multimedia mediante los comandos reales de la app y exige que terminen sus tres elementos.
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
- En `cb16d52c174db9033e695578344c113ba744a9fb`, las puertas frontend de Quality #299 pasaron, pero el gate Rust falló en el E2E multimedia MP3. Ya leí el log del job de Windows: las tres salidas sintéticas fueron válidas y el postproceso midió 881, 888 y 1.356 ms; el ciclo de pausa/reanudación no llegó a ejecutarse (`pauseResumeCycleSucceeded:false`). El código remoto solo buscaba `validating`, mientras que la comprobación completa de FFmpeg publica la etapa `verifying`; por eso la prueba no alcanzaba la pausa. El controlador remoto tampoco informaba si lo intentó ni el error. En el árbol local añadí esos diagnósticos, cubrí `validating` y `verifying` y bajé el sondeo a 10 ms solo durante la aceptación. `media_e2e_pause_stage` tiene una regresión unitaria. Es una mejora de la prueba, no una causa confirmada del incidente del usuario. Se requiere una nueva corrida Windows para comprobarla; la rama remota sigue en el SHA anterior.
- Verificación local del árbol staged: `npm run test:media-download-regressions` aprobó 8/8 y `npm run test:identity-migrations` 13/13; `cargo fmt --check`, `git diff --check`, `git diff --cached --check`, `npm run check:manifest` y `npm run check:manifest:scope` pasaron. El manifiesto enumera 786 archivos.
- El intento actual de ejecutar `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib stale_worker_failure_cannot_overwrite_handoff_or_terminal_states` terminó antes de correr la prueba: falta `link.exe` del toolchain MSVC. No es un fallo de la prueba ni evidencia de que compile.
- GitHub Security #311 pasó y Quality #299 falló en el E2E antiguo que no alcanzaba a probar la pausa. El commit `51eccf33e5a4cafec02f2345d637553e7e86abda` quedó firmado; tras añadir la clave pública como clave de firma, GitHub verificó la firma (`valid`).
- En Quality #300, las puertas frontend pasaron, pero `check:catalog-tooling` no compiló debido a los cambios de API de `zip` 9.9.0 y al `u64` de `job_id` rechazado por `rusqlite` 0.41.1. Se adaptó la lectura de nombres de archivo para rechazar errores de UTF-8 y se convirtió el ID con comprobación de rango. Security #312 pasó.
- En `370d902041d8758375154cf089fead956337a8f9`, GitHub verifica la firma y Security #313 pasó. Quality #301 compiló y aprobó `check:catalog-tooling` (5/5); las puertas frontend también pasaron. El E2E MP3 preparó los runtimes, pero el monitor de aceptación agotó su tiempo y solo emitió un mensaje genérico. Se añadió al E2E la instantánea del lote por ID y la salida reciente del proceso para diagnosticar ese caso.
- En `821cb1ca69ea420051506cbfe5162291d8810411`, Quality #302 pasó las puertas frontend y reconstruyó/validó los binarios SAFE LEAN. El E2E MP3 terminó con timeout de aceptación. La instantánea final mostró los tres MP3 completos, válidos y sin errores, pero el ciclo de pausa/reanudación no se observó (`pauseResumeCycleAttempted:null`); por eso el gate falló. Esto identifica una prueba de aceptación incompleta, no demuestra que el problema original del usuario esté resuelto.
- En `6e4b4ba48fa10788e570984edd36abf260e2cc94`, Security #315 pasó. Quality #303 mostró el motivo del timeout: la consulta del monitor de aceptación seleccionaba `status` sin calificarla, aunque unía dos tablas que tienen esa columna. SQLite respondió `ambiguous column name: status`; la app completó los tres MP3, pero el monitor no pudo validar lote ni pausa/reanudación. El nuevo cambio califica la columna como `pb.status`. Pendiente confirmar en otra corrida de Windows.
- Quality #304 sobre `30b020a7d207a662066d9d73d569e8368c6f888d` confirmó la corrección: E2E MP3 pasó con pausa/reanudación intentada y exitosa, y E2E MP4 también pasó. De las 445 pruebas Rust, 440 pasaron y 4 fallaron porque los dos esquemas SQLite de prueba compartidos por esos casos no incluían `updated_at`, ahora requerido por las escrituras correctas. El ajuste local añade esa columna a los esquemas de prueba; necesita otra corrida Windows.
- Quality #305 sobre el commit `66661ece5d9df8a6c96e760d2af4544e1c2b2148` pasó: E2E MP3 y MP4 pasaron; la prueba MP3 intentó y completó pausa/reanudación; `cargo check`, 444 pruebas Rust (0 fallidas, 1 ignorada), Clippy sin warnings y `cargo check` con `microsoft-store` pasaron. Se corrigieron los esquemas SQLite de las pruebas para reflejar `updated_at` del código de producción. Security #317 también pasó. No es una prueba de la descarga exacta del usuario ni de instalación Store en un dispositivo.
- Revalidación local posterior: regresiones de descargas 8/8; comprobaciones estáticas del reproductor 19/19; verificación del gestor de componentes y de la separación GitHub/Store pasaron. El PR sigue en el mismo HEAD remoto. El catálogo público que sirve `main` sigue en secuencia 19: MediaTools 1.0.1 (yt-dlp 2026.08.19, Deno 2.9.8, FFmpeg/FFprobe 9.0.2) y Torrent Engine 1.0.0 (aria2 1.37.0), bajo release `components-47742868613-1`; no hay paquete nuevo publicado.
- En la revisión del cierre de errores multimedia encontré una carrera concreta: el worker consultaba el estado y luego `fail_media_job` marcaba siempre la tarea y sus hijos como fallidos. Una pausa/reanudación entre ambas operaciones podía ser sobrescrita por el worker antiguo. Ahora la escritura de error se hace en una transacción condicionada a que siga en `running`; el timeout solo puede fallar una tarea que siga `queued`; y el nuevo worker solo reclama una tarea aún `queued`. Añadí tres pruebas SQLite para conservar estados pausados/en cola y actualizar los registros de error juntos. Es una causa plausible del error de pausa/reanudación, pero falta que Windows CI ejecute estas pruebas y el E2E antes de atribuirle el incidente del usuario.
- Security #311 pasó, pero ese workflow solo ejecutaba controles de secretos y `npm audit`. Añadí a `.github/workflows/security.yml` el toolchain Rust estable con acción fijada por SHA y `cargo audit` 0.22.2 fijado; todavía falta que GitHub valide el workflow nuevo.
- Tras la limpieza del reproductor: `node --check` pasó para `app-ui/main.js` y `app-ui/player/player.js`; el gate estático de preview pasó 19/19; las regresiones de descarga pasaron 8/8; `check:store-edition`, `cargo fmt --check`, validación JSON de Tauri, `check:manifest` (786 archivos), `check:manifest:scope`, `git diff --check` y `npm audit --omit=dev --audit-level=high` (0 vulnerabilidades) también pasaron. No son pruebas de reproducción real, compilación Rust ni validación de instalación.
- Auditoría local de distribución: `check:component-manager`, `check:licenses`, `check:gpl-source`, `check:rights` pasaron y `test:release-artifacts` aprobó 41/41. `check:component-release-assets` no llegó a inspeccionar assets porque no se creó un directorio con paquetes de release; el gate exige esos paquetes. No se generó ni firmó una versión nueva de MediaTools.
- La corrida actual de `npm run check:quality` ejecutó i18n, Store, derechos, codificación, descargas HTTP y todos los gates Node de la interfaz; `test:identity-migrations` pasó 13/13, los contratos de componentes pasaron (48/48), los tests de actualización pasaron 6/6 y la preparación del archivo fuente pasó (798 archivos, sin binarios). Solo falló `check:catalog-tooling`: la compilación Rust de su herramienta de prueba no pudo enlazar porque falta `link.exe` de MSVC. Esta no valida el nuevo código Rust del producto; tampoco demuestra que ese código compile. El resultado completo de la puerta es FAIL hasta ejecutarla en Windows con el toolchain disponible.
- La compilación local de Rust no pudo terminar porque este entorno no tiene `link.exe`. Se requiere CI de Windows para verificar el cambio de dependencias.
- `npm run check:quality` volvió a pasar las comprobaciones de edición Store, frontend, descargas HTTP, recursos, manifiesto y preparación del archivo fuente. Primero encontró una aserción heredada que exigía `tauri-plugin-updater` 2.10.1; la corregí para verificar que el plugin siga siendo opcional sin atar el control a una versión y `npm run check:store-edition` ya pasa.
- `npm ci --ignore-scripts --no-audit --no-fund` instaló las cinco dependencias del lockfile que faltaban en este worktree; luego `npm run test:identity-migrations` pasó 13/13. La corrida completa posterior de `npm run check:quality` pasó los demás gates y `SOURCE RELEASE READINESS`; solo queda `check:catalog-tooling`, que no pudo compilar porque falta el enlazador MSVC `link.exe`. Este resultado debe confirmarse en Windows CI.
- Tras instalar dependencias: `npm run test:media-download-regressions` pasó 8/8, `npm run check:download-order` y `npm run check:store-edition` pasaron, y `npm audit --omit=dev --audit-level=high` encontró 0 vulnerabilidades. `cargo fmt --check`, `cargo metadata --locked --no-deps`, `cargo audit` y el manifiesto fuente también pasaron; no sustituyen la compilación ni las pruebas Rust de Windows.
- CI avisó que acciones fijadas de checkout/setup-node usan un runtime Node 20 obsoleto y que algunos scripts/dependencias emitieron avisos de deprecación de Node. No bloquearon el resultado.

## Revisión de seguridad

El pase Codex Security anterior revisó el árbol local anterior a la última limpieza del reproductor y terminó con **0 hallazgos reportables**. El pase nuevo `56f0f471-77ea-41f7-8a0d-169adfa1c448` revisó ocho superficies sensibles del snapshot local actual —DNS/redirecciones, catálogo y paquetes firmados, extracción, CSP/WebView, workers, errores, releases y dependencias— y también terminó con **0 hallazgos reportables**. Incluyó `components/distribution.rs`, `components.rs`, `app/network.rs`, los workers multimedia y los workflows de release. No abrió la app ni comprobó una instalación real; tampoco es una revisión línea por línea de cada archivo ni cubre las modificaciones locales con CI. Las reglas live de branch protection y secretos de GitHub quedan sin verificar.

## Hallazgos revisados y riesgos pendientes

### Alta: tamaño final oculto tras una estimación

Corregido en la rama de este informe: el backend entrega `final_size` para trabajos HTTP completados, pero el modelo de la interfaz lo descartaba cuando `total_bytes_estimated` seguía marcado. Ahora se prefiere un `final_size` positivo confirmado y se usa `total_bytes` solo si no era estimado. Una regresión cubre ambos casos, incluido el caso que debe seguir sin inventar un tamaño exacto. Esto corrige los trabajos cuyo backend ya proporciona el tamaño final; no puede deducir el tamaño total de una descarga activa si el servidor no lo informa.

### Media: tamaño y bytes ocultos durante el procesamiento

Corregido en la rama de este informe: al entrar en validación, la interfaz ocultaba el área de transferencia aunque ya tuviera los bytes recibidos y el tamaño total. Ahora mantiene visibles esos datos junto al indicador de procesamiento, para que una validación larga no parezca una descarga congelada. La prueba dirigida comprueba estado, texto visible y la regla CSS que lo escondía.

### Media: el log conservaba errores originales sin sanitizar

Corregido localmente, pendiente de Rust CI: `sanitize_media_error_for_display` sustituía tracebacks por un texto legible para la interfaz, pero además escribía el mensaje crudo completo en stderr. Las salidas de herramientas pueden incluir URLs con parámetros o rutas locales; no confirmé que un registro real contuviera credenciales, pero no hacía falta persistir el traceback para mostrar un error útil. Eliminé el log crudo y añadí una regresión con una URL de prueba para verificar que el valor sensible no aparece en el texto mostrado. La prueba Rust no se pudo ejecutar localmente porque falta `link.exe`.

### Alta: repintado lento de tamaños de playlist

Corregido en la rama de este informe: cuando llega un ID, paintPlaylistSizeDom actualiza solo esa fila; el recorrido general queda como respaldo si no se puede usar CSS.escape o no hay ID. También se retiró el mecanismo de pausa por desplazamiento que nunca se conectó correctamente. Se añadieron pruebas para ambas rutas. En una microprueba Node con DOM simulado, 100 repintados dieron medianas base/actual de 5,53/4,64 ms para 1.000 elementos, 27,16/22,75 ms para 5.000 y 50,92/41,53 ms para 10.000 (mejora de 16–18 % en este escenario). No incluye navegador, layout ni render real; el resumen todavía recorre los elementos seleccionados, así que el trabajo JavaScript sigue siendo lineal. El CI Windows está pendiente.

### Alta: métrica de red vieja puede limitar calidad

Corregido en la rama de este informe: la capacidad guardada solo influye durante 30 minutos; se descartan valores vencidos, futuros o mal formados. Hay pruebas de regresión. El CI sigue pendiente y no se reprodujo la URL del usuario.

Los fallbacks de progresivo a adaptativo y luego a baja calidad son intencionales ante errores o timeouts. Esto puede explicar que el usuario vea otra alternativa con menor calidad, aunque la URL observada no se reprodujo. Sigue pendiente mostrar la calidad elegida y el motivo de cada fallback, y permitir volver a probar la calidad preferida. No hay evidencia de que este hallazgo sea la causa del cambio de calidad observado.

### Alta: validación de archivos grandes

La comprobación de salida hace FFprobe, una pasada completa de FFmpeg copiando paquetes a `null` y después decodifica una muestra de cinco segundos al inicio, más una o dos muestras hacia el medio/final para archivos largos. Esa pasada completa lee el archivo entero; junto con las muestras protege la integridad/reproducibilidad, pero puede elevar la E/S tras descargas grandes. El PR hace visible el avance, corta un bloqueo sin progreso y registra duración en E2E. Los clips de CI tardaron 881–1.356 ms; no miden CPU, E/S ni archivos grandes y no demuestran que esta validación causara la espera del usuario. Antes de quitar una pasada hay que medir archivos grandes y conservar una cobertura de corrupción equivalente.

### Media: espera al resolver enlaces

Cada perfil de extracción permite hasta 28 segundos, o 45 segundos para playlists/TikTok. Se prueban varios perfiles sin un presupuesto global compartido. Esto se refiere al botón Analizar y es distinto del procesamiento posterior a la descarga que describió el usuario. Medir primero con fuentes de prueba.

### Media: estimación de playlists

El análisis de tamaño es serial (concurrencia 1), con retraso inicial e intervalos entre elementos. Evita saturar proveedores, pero listas grandes tardarán en mostrar el total. El repintado por fila ya se corrigió en código; medir primero y después decidir si hace falta una concurrencia limitada.

### Mantenibilidad

- src-tauri/src/lib.rs tiene 3.806 líneas; media/resolver.rs, 1.397; media/download/worker.rs, 1.255; downloads/worker.rs, 1.122. Conviene extraer responsabilidades poco a poco y conservar contratos.
- lib.rs aplica allow(dead_code) a todo el crate, ocultando posibles avisos de código sin uso. Retirarlo exige compilar explícitamente GitHub y Store y resolver avisos localmente.
- `package.json` declara 157 scripts. Una búsqueda literal entre archivos versionados encontró 66 nombres sin referencias fuera de `package.json`, incluidos varios comandos de fases 0.24.x/0.25.x y comandos manuales de build, release y diagnóstico. La búsqueda no cubre invocaciones privadas, historial de terminal ni favoritos personales; por eso son candidatos de archivo, no comandos demostrablemente obsoletos. Antes de borrarlos, revisar cada valor, su archivo destino, su uso por el dueño y por automatizaciones fuera del repo; entonces retirar en tandas con periodo de aviso y restauración sencilla.
- **Limpiado localmente:** `openEmbeddedYoutubePreview` y su cargador de YouTube IFrame API no tenían llamadas fuera de la propia función muerta; el reproductor conservaba un duplicado sin uso. Eliminé esos helpers y retiré `https://www.youtube.com` de `script-src`, manteniendo `youtube-nocookie.com` en `frame-src` para la ruta activa basada en iframe. `node --check` pasó en ambos archivos JS y el gate de preview pasó 19/19 condiciones, incluida esta frontera. Es una comprobación estática, no una prueba del reproductor en ambas ediciones de Windows; falta CI.
- El gate histórico de playlist que también llama `scripts/check.mjs` comparaba `package.json` con `0.45.0` aunque el proyecto ya declara `1.0.2`, y sobrescribía una comprobación anterior para `0.25.1`. Retiré esa aserción de versión, que no valida comportamiento; el gate sigue siendo estructural y no mide rendimiento real.
- No califico código como “IA slop” por su estilo o autoría. La limpieza debe basarse en duplicación, código sin referencias demostrables, límites de módulos y pruebas ausentes.

### Dependencias Rust y avisos de seguridad

La auditoría `cargo audit` encontró 17 avisos de vulnerabilidad en el lockfile antes de actualizar dependencias. La rama ahora actualiza `tauri-plugin-updater` de 2.10.1 a 2.14.1, `zip` de 4.6.1 a 9.9.0, `rusqlite` de 0.32 a 0.41 y SQLite; también `cookie`, `rustls`, `rustls-webpki`, certificados raíz, `serde_json`, `url` y `tokio`. Esto elimina del lockfile los avisos originales de ZIP, cookie, glib, rustls, SQLite, JSON, URL, certificados y QUIC.

Para quitar también RUSTSEC-2026-0620, subí `ed25519-dalek` de 2.2.0 a 3.0.0 y `curve25519-dalek` de 4.1.3 a 5.1.0. La migración conserva `verify_strict`, `SigningKey` y las funciones de firma; solo cambia la lectura de la firma a `Signature::try_from` y las features a `fast`/`zeroize`. `cargo audit` sobre el lockfile actual revisó 546 crates y encontró **0 vulnerabilidades**, con cuatro advertencias de paquetes sin mantenimiento: `chrono`, `zbus_names`, `zvariant` y `zvariant_derive`. No son vulnerabilidades y no los reemplacé sin una ruta de compatibilidad probada.

El chequeo de Rust actualizado no llegó a compilar el crate porque falta `link.exe` de MSVC en este entorno. Por eso la API y las pruebas criptográficas siguen pendientes: Windows CI debe compilar las variantes GitHub y Microsoft Store y ejecutar las pruebas Rust de GitHub. El nuevo gate `cargo audit` en Security CI tampoco sustituye esa compilación.

## Componentes y distribución

A 10 de diciembre, el proyecto fija yt-dlp 2026.08.19, Deno 2.9.8, FFmpeg SAFE LEAN 9.0.2 y aria2 1.37.0. Verifiqué estas candidatas en las fuentes oficiales:

- **yt-dlp 2026.12.06:** el ejecutable Windows x64 descargado en un área temporal coincide con el digest oficial `ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5` y devuelve la versión esperada. Con Deno 2.9.9 y `ejs:github`, resolvió formatos y ejecutó el solucionador JS en una prueba pública de YouTube sin descargar el video. Esto comprueba compatibilidad básica, no garantiza la URL del usuario ni todos los extractores.
- **Deno 2.9.9:** el ZIP Windows x64 descargado coincide con el digest oficial `efdeb5d780faba02b4af2dddaaae6b360c188f97e0f43774df56e0240b7aeade`; el ejecutable extraído tiene SHA-256 `0c4af03c7512cd49fb3133539a75d4df13359ea4dc60fbf0029c8303ec061b88` y reporta la versión esperada. La prueba anterior lo usó con yt-dlp/EJS.
- **FFmpeg 9.0.3 y 9.1:** `n9.0.3` es el parche más nuevo de la rama 9.0 y su tag firmado apunta al commit `76c070aa057b590b75343e848f8b98b03c496572`; upstream publicó FFmpeg 9.1 el 20 de noviembre de 2026 como última versión estable. Ninguno se ha reconstruido como SAFE LEAN. Para cumplir “actualizado”, probaría primero un candidato 9.1 y conservaría 9.0.3 como comparación de menor salto; solo recomendaría el que supere build reproducible, licencias, compatibilidad y E2E.
- **aria2:** la release oficial más reciente sigue siendo 1.37.0; no hay actualización que aplicar.

Estos resultados no bastan para distribuir una actualización: yt-dlp necesita validación con los sitios y flujos usados por la app, y FFmpeg requiere compilar el perfil SAFE LEAN, comprobar licencias y fuentes, validar multimedia y aprobar la revisión de distribución. Ningún binario candidato se instaló en la app ni se publicó.

La actualización previa del catálogo de componentes sí se publicó: PR #67 se fusionó el 6 de diciembre y la release `components-47742868613-1` contiene el paquete `media-tools-1.0.1.cdmcomponent` (88.96 MB) y `torrent-engine-1.0.0.cdmcomponent`. El catálogo actual ofrece MediaTools 1.0.1 con Deno 2.9.8, yt-dlp 2026.08.19 y FFmpeg/FFprobe SAFE LEAN 9.0.2. Esto confirma disponibilidad desde el catálogo, no que cada instalación de escritorio o Store ya haya descargado el componente.

Los cambios de esta rama no modifican esos pines ni publican un paquete de componentes. Para publicar nuevas versiones, el workflow requiere artefactos reproducibles y firma del catálogo protegido. PR #76 sigue en borrador; no se ha publicado una nueva versión de la aplicación en GitHub ni Microsoft Store.

Fuentes: [yt-dlp releases](https://github.com/yt-dlp/yt-dlp/releases), [Deno releases](https://github.com/denoland/deno/releases), [FFmpeg downloads](https://ffmpeg.org/download.html), [aria2 releases](https://github.com/aria2/aria2/releases).

## Plan recomendado

1. Revisar el nuevo gate Microsoft Store y mantener PR #76 como borrador hasta la revisión del propietario.
2. Añadir E2E de pausa/reanudación con servidor y archivos sintéticos; medir archivos pequeños, medianos y grandes incluyendo CPU/E/S.
3. Métricas antiguas: corrección añadida (30 minutos); verificar CI y reproducción con fuentes controladas. La calidad y el motivo del fallback siguen por instrumentar.
4. Repintado por fila y pausa desconectada: corrección añadida; medir con playlists grandes y luego decidir concurrencia.
5. Registrar duración por etapa y distinguir tamaños exactos, estimados y desconocidos.
6. Crear candidatos reproducibles de yt-dlp 2026.12.06 y Deno 2.9.9; reconstruir FFmpeg SAFE LEAN 9.1 y comparar con 9.0.3; comprobar fuentes, licencias, hashes, compatibilidad y CI antes de cambiar el catálogo firmado. Mantener aria2 1.37.0.
7. Limpiar dead code de forma localizada —incluidos los helpers de YouTube IFrame API sin caller—, revisar scripts de fase y quitar gradualmente `allow(dead_code)`; extraer módulos en pasos pequeños y validar ambas variantes.
8. Considerar una app nueva solo con contratos funcionales y migración gradual, manteniendo separados GitHub y Store; no reemplazar todo de golpe.

## Mapa de limpieza y decisión de reconstrucción

### Módulos y pruebas que deben conservar sus contratos

| Área | Archivos principales | Pruebas o dependencias |
|---|---|---|
| Entrada de comandos nativos y compatibilidad de ediciones | `src-tauri/src/lib.rs` | `scripts/validation/store-edition.mjs`; compilación de GitHub y Microsoft Store |
| Estado, errores y persistencia de tareas multimedia | `src-tauri/src/media/mod.rs` | `src-tauri/src/media/download/worker.rs`; pruebas Rust unitarias nuevas y migraciones SQLite existentes |
| Worker, pausa/reanudación y cola multimedia | `src-tauri/src/media/download/worker.rs` | `scripts/validation/phase30_media_e2e.mjs`; `scripts/validation/media-download-regressions.test.mjs` |
| Datos y presentación de descargas | `app-ui/download-manager/core/model.js`; `app-ui/modules/playlists/index.js` | `scripts/validation/media-download-regressions.test.mjs`; gates de progreso y playlists |
| Catálogo, inventario y firma de componentes | `src-tauri/src/components.rs`; `src-tauri/src/catalog_tooling.rs`; `src-tauri/src/tools/trust.rs` | `scripts/validation/component-manager.mjs`; `scripts/validation/component-release-assets.mjs`; `scripts/validation/catalog-tooling-safety.mjs` |
| Empaquetado y publicación de herramientas | `.github/workflows/release-components.yml`; `.github/workflows/release-windows.yml` | gates de artefactos, procedencia, firma y aislamiento entre ediciones |

### Ejecución por etapas

1. **Cerrar evidencia y contratos.** Registrar estados terminales, progreso exacto/estimado/desconocido y qué proceso posee cada tarea. Ejecutar CI GitHub y Store con el cambio firmado. Si no pasa, corregir antes de continuar; conservar el commit de base como rollback.
2. **Estabilizar el ciclo de vida de descargas.** Probar pause → queue → worker anterior detenido → resume → completar, además de cancelar/error durante cada transición. Usar servidor local y archivos sintéticos en CI Windows; afirmar tanto estados de base de datos como filas de UI. No tratar los unit tests nuevos como verificados hasta que MSVC los compile y ejecute.
3. **Medir antes de optimizar.** Tomar líneas base de descargas pequeñas, medianas y grandes; separar tiempo de resolución, descarga, postproceso y validación. Registrar CPU, memoria, E/S, bytes, ETA y fuente de calidad. Repetir en el mismo runner y con fixtures idénticos; comparar medianas y percentiles, no una sola ejecución.
4. **Corregir rendimiento y claridad de estados.** Atacar primero las etapas lentas que la medición confirme. Verificar que el tamaño final se distinga de estimaciones, que el progreso no se congele en procesamiento y que un fallback online muestre calidad y motivo. Mantener regresiones por cada bug confirmado.
5. **Actualizar componentes con cadena de confianza.** Construir cada runtime en un job reproducible; verificar upstream, licencia, inventario SAFE LEAN, arquitectura, hashes, compatibilidad y E2E. Cambiar el catálogo solo mediante el flujo firmado. Publicar primero candidato y verificar instalación/actualización desde una instalación limpia y una existente; revisar por separado desktop y Store.
6. **Limpiar el código por sectores pequeños.** Medir primero el uso real de scripts; retirar fases heredadas solo con búsqueda de consumidores. Eliminar `allow(dead_code)` gradualmente y resolver avisos. Borrar dead code demostrado, consolidar duplicación y extraer responsabilidades de `lib.rs`, `media/resolver.rs` y workers únicamente con pruebas de contrato. Un cambio por PR pequeño y rollback por revert.
7. **Decidir si reconstruir.** Antes de escribir una app nueva, inventariar comandos, formatos de base de datos, migraciones, componentes, extensiones, integraciones, identidad de Windows/Store y comportamiento de actualización. Crear una candidata aislada solo si el costo/riesgo de modularizar supera el de portar y mantener dos bases. Exigir paridad automatizada, importación de datos probada, instalación/upgrade de ambas ediciones y una ruta de vuelta antes de reemplazar la actual.
8. **Entrega.** Mantener la rama en borrador hasta que los gates estén verdes, la revisión del propietario esté hecha y este apruebe expresamente la acción externa. Merge, release de GitHub y envío a Microsoft Store son decisiones separadas.

### Rollback y límites

- Cada fase debe quedar en un commit pequeño y reversible; no mezclar una refactorización general con una actualización de runtime.
- Si falla una migración o instalación, conservar datos y volver al paquete anterior antes de reintentar; validar reinstalación/rollback en una máquina virtual de CI, nunca en el PC del usuario.
- Una compilación frontend, `cargo fmt`, `cargo audit` o pruebas simuladas no prueban la experiencia en Windows ni la publicación correcta. Se necesitan CI Windows para ambas ediciones, firma válida para el catálogo y pruebas de instalación/actualización antes de afirmar entrega.
- La candidata de reconstrucción no reemplaza código, releases ni listing de Store sin aprobación final y paridad funcional demostrada.
