# CDM Test para Debian x64: aceptación

El paquete de diagnóstico no es un instalador para entregar al usuario.
Test comparte el frontend y los motores de CDM, pero tiene identificador,
archivos y puente de navegador separados. No cambia aplicaciones
predeterminadas ni consulta el actualizador público de Windows.

## Antes de entregar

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

Entregar el instalador Test x64, los complementos compatibles y las
sumas SHA-256. En Debian, comprobar el hash y luego instalar con
sudo apt install ./NOMBRE.deb. La prueba se hace en una cuenta o VM
desechable; no se instala nada a distancia.

### Chromium real en CI

El ensayo usa el Chromium de Debian en un perfil temporal, la extensión Test descomprimida y el host nativo Test. Instala Torrent Engine mediante el selector nativo. Una página de ensayo ofrece metadatos sintéticos con dos archivos diminutos y sin rastreador, fijados al commit exacto. Un clic en Chromium debe abrir en CDM el selector con ambos archivos marcados y cancelar la copia del navegador, sin encolar contenido. Con el selector aún abierto, un segundo clic debe recibir un rechazo de CDM y guardar en Chromium los mismos bytes originales.

Esto no instala la extensión pública ni prueba Chrome/Edge/Firefox, arranque en frío desde el navegador, enlaces magnet o pares externos. El programa y Chromium usan perfiles desechables y el ensayo no descarga ni comparte contenido del torrent.
