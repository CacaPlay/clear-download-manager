<p align="center">
  <img src="app-ui/assets/brand/clear-download-manager-celeste.png" width="96" height="96" alt="">
</p>

<h1 align="center">Clear Download Manager</h1>
<p align="center">A desktop download manager for files, media, and torrents.</p>

<p align="center">
  <a href="https://cdm.cacaplay.lat/">Website</a> ·
  <a href="#download">Download</a> ·
  <a href="https://github.com/CacaPlay/clear-download-manager/releases">Release notes</a> ·
  <a href="#support">Support</a>
</p>

## About

Clear Download Manager (CDM) keeps direct downloads, media, and torrents in one desktop app. The queue and history stay on your device. MediaTools and Torrent Engine are optional, so direct downloads don't require either component.

## Screenshots

<p align="center">
  <img src="docs/assets/screenshots/main-dark.png" width="760" alt="Download queue in Clear Download Manager, dark theme">
</p>

<details>
<summary>More screenshots</summary>

- [Downloads in light mode](docs/assets/screenshots/main-light.png)
- [Appearance settings](docs/assets/screenshots/appearance.png)
- [What's new](docs/assets/screenshots/whats-new.png)

</details>

## Download

- **Windows x64:** [Download installer (.exe)](https://github.com/CacaPlay/clear-download-manager/releases/latest/download/ClearDownloadManagerSetup.exe) · [Microsoft Store](https://apps.microsoft.com/detail/9NSTJ7JXM843)
- **Linux:** [Download Debian 13 x86-64 beta (.zip)](https://github.com/CacaPlay/clear-download-manager/releases/download/v1.1.6/ClearDownloadManager-1.1.6-Debian13-x64-Beta.zip)
- **Browser extension:** [Chrome Web Store](https://chromewebstore.google.com/detail/clear-download-manager/aonppfnabjnicjjeoofkfjofolfibggp) · Optional

**Windows:** Run `ClearDownloadManagerSetup.exe`. CDM uses Microsoft Edge WebView2. The release includes `SHA256SUMS.txt` if you want to verify the download.

**Linux beta:** The first package targets **Debian 13 x86-64**. Ubuntu and other Debian-based systems are untested; the package may not install if required libraries differ. This is not a native package for Arch-based distributions (including CachyOS), and ARM is not supported by this build. Windows auto-updates and the public browser extension are not part of this beta.

Extract the ZIP, then open the included `.deb` in your package manager or run this in the extracted folder:

```sh
sudo apt install "./downloaded-package.deb"
```

Replace `downloaded-package.deb` with the actual filename. Follow the included guide to set up any optional components.

## Features

- **Direct downloads:** manage HTTP and HTTPS links with a persistent queue, pause/resume, and speed limits.
- **Media:** add video, audio, or playlist links, choose an output format, and preview supported sources. **MediaTools** supplies the optional media runtime.
- **Torrents:** use magnet links or `.torrent` files, select and prioritize individual files, and verify existing pieces. The optional **Torrent Engine** uses libtorrent.
- **Desktop controls:** switch between light and dark themes, use keyboard navigation, and choose English or Spanish. The queue and history are stored on this device.

## Build from source

CDM uses Tauri and Rust. Install Node.js, Rust, and the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your platform.

```sh
npm ci
npm run check:release
npm run tauri -- dev
```

On Windows, use `npm.cmd run build:local` to compile the desktop app without building an installer.

The development build does not require production signing credentials. See the [build and packaging guide](docs/BUILD-AND-PACKAGING.md) for platform-specific tooling and the [runtime inventory](docs/THIRD-PARTY-RUNTIMES.md) for optional components.

## Support

- [Get help](SUPPORT.md) · [Report a bug](https://github.com/CacaPlay/clear-download-manager/issues) · [Report a security issue](SECURITY.md)
- [Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Extension privacy](docs/extension/PRIVACY.md)

## License

CDM source is [GPL-3.0-or-later](LICENSE.md). See [third-party notices](NOTICE.md) and the [trademark policy](TRADEMARKS.md).

<details>
  <summary>Previous README download artwork</summary>

- Windows: [light](docs/assets/download-buttons/windows-light.png) · [dark](docs/assets/download-buttons/windows-dark.png)
- Microsoft Store: [light](docs/assets/download-buttons/microsoft-store-light.png) · [dark](docs/assets/download-buttons/microsoft-store-dark.png)
- Chrome Web Store: [light](docs/assets/download-buttons/chrome-web-store-light.png) · [dark](docs/assets/download-buttons/chrome-web-store-dark.png)

</details>
