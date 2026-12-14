# CDM Test para Debian x64: aceptación

Este paquete de prueba está dirigido a Debian 13 x64, en una cuenta o VM
desechable. No es una versión pública ni sustituye la instalación normal de
CDM. Test comparte el frontend y los motores de CDM, pero tiene identificador,
archivos y puente de navegador separados. No cambia aplicaciones
predeterminadas ni consulta el actualizador público de Windows.

## Ruta de prueba

- En Debian 13 x64 limpio, instalar el .deb con apt y abrir la aplicación
  como usuario normal. Comprobar tema claro/oscuro, español e inglés,
  teclado, escalado y vistas multimedia, playlists y Torrents en WebKitGTK.
- Descargar por HTTP con Range y ETag fuerte. Cerrar CDM a mitad de la
  descarga, reabrir, completar y comprobar SHA-256. Cambiar el enlace
  y verificar que CDM no adopta un archivo distinto como si fuese el mismo.
- Instalar Torrent Engine Test. Probar v1, v2 puro, híbrido, reanudación,
  selección/prioridad y reutilización de un conjunto incompleto. Verificar
  que solo se vuelven a pedir las piezas necesarias y no se cambia el origen.
- Instalar MediaTools Test. Probar búsqueda en frío y repetida, vista
  previa con audio y vídeo, repetición y playlist. MP3 y MP4 deben abrir
  y reportar las pistas correctas. Verificar fuente y avisos de los paquetes.
- Con CDM cerrado y abierto, abrir un .torrent con espacios y Unicode y
  un enlace magnet: debe aparecer la revisión, sin iniciar una descarga.
- En Chromium, registrar solo la extensión Test sin empaquetar. Probar
  la captura HTTP, el traspaso de .torrent al selector y la conservación
  de la descarga en el navegador si CDM no confirma el traspaso.
- Verificar que se entregará el mismo .deb probado en Debian 13. No declarar
  compatibilidad con Debian 12, Ubuntu o ARM sin comprobarlos por separado.

## Entrega

El paquete de esta ejecución contiene el `.deb` exacto que se instaló en CI,
su Torrent Engine Test compatible y `SHA256SUMS`. No contiene MediaTools ni
una extensión de navegador. Verifica e instala desde la carpeta extraída:

```sh
sha256sum -c SHA256SUMS
sudo apt install ./*.deb
```

Abre **Clear Download Manager Test** como usuario normal. En **Complementos**,
instala Torrent Engine desde el archivo local `torrent-engine-*.cdmcomponent`.
Prueba primero con un torrent legítimo pequeño. Esta edición no configura
la extensión pública; el ensayo Chromium usa una extensión Test temporal.

### Multimedia en este paquete

Para pruebas multimedia manuales, el componente MediaTools se prepara
localmente en Debian; no redistribuimos los binarios de FFmpeg del sistema.
Descarga la fuente exacta indicada en `SOURCE.txt`, ábrela en una terminal
y ten disponible `MediaTools-expected-pin.json` del ZIP original:

```sh
sudo apt install ca-certificates curl unzip python3 ffmpeg
runtime="$(mktemp -d)"
scripts/prepare-linux-test-media.sh "$runtime"
python3 scripts/package-linux-test-components.py "$runtime" \
  "$runtime/versions.json" "$runtime/packages" --kind media-tools
sha256sum "$runtime"/packages/media-tools-*.cdmcomponent
```

Compáralo con `package_sha256` de `MediaTools-expected-pin.json`. Si no
coincide (por ejemplo, si Debian tiene otra versión de FFmpeg), **no** lo
instales: esa compilación Test solo acepta su paquete exacto. Si coincide,
instálalo desde **Complementos**. El CI ya prueba audio y vídeo con sus
propias herramientas verificadas; esto no instala herramientas a distancia.

### Chromium real en CI

El ensayo usa el Chromium de Debian en un perfil temporal, la extensión Test descomprimida y el host nativo Test. Instala Torrent Engine mediante el selector nativo. Una página de ensayo ofrece metadatos sintéticos con dos archivos diminutos y sin rastreador, fijados al commit exacto. Un clic en Chromium debe abrir en CDM el selector con ambos archivos marcados y cancelar la copia del navegador, sin encolar contenido. Con el selector aún abierto, un segundo clic debe recibir un rechazo de CDM y guardar en Chromium los mismos bytes originales.

Esto no instala la extensión pública ni prueba Chrome/Edge/Firefox, arranque en frío desde el navegador, enlaces magnet o pares externos. El programa y Chromium usan perfiles desechables y el ensayo no descarga ni comparte contenido del torrent.
