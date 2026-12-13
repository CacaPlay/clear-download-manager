# CDM Test en Debian x64

La interfaz y las reglas de descarga siguen siendo compartidas con Windows.
Base de trabajo: CDM 1.1.0 Test, d2a2252. Canal público de Windows inalterado.

1. Baseline: ejecutar compilación web, regresiones JS, Cargo con WebKitGTK;
   registrar separadamente los errores de dependencias, enlace y aplicación.
2. Instalación: producir un .deb x64 con ID Test y sin actualizador público,
   recursos propios de la plataforma, dependencias WebKitGTK y perfil separado.
   Inspeccionar contenido y abrir el paquete instalado con escritorio virtual.
3. Escritorio: registrar .torrent y magnet como opciones, sin fijar un valor
   predeterminado. Probar ruta con espacios/Unicode, proceso cerrado y abierto;
   siempre mostrar la revisión antes de iniciar una transferencia.
4. Componentes: mantener firma, inventario y hash del formato de distribución;
   separar artefactos por plataforma y nunca aceptar ejecutables de Windows en
   Linux. Probar MediaTools nativo y libtorrent v1/v2/híbrido con reinicio y
   archivos existentes. Verificar que chmod se limite a ejecutables verificados.
5. Navegador: adaptar manifiesto de mensajería nativa Chromium al directorio
   del perfil y al ejecutable Test. Probar HTTP, revisión .torrent y devolución
   al navegador si CDM no puede encargarse. No cambiar la extensión pública.
6. Aceptación: HTTP local con caída y reanudación; búsqueda, preview y audio
   en WebKitGTK; descargas, playlists, accesibilidad y temas; validar actualización
   separada. Solo después entregar un .deb x64, SHA-256 y guía para Debian.
