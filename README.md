<p align="center">
  <img src="app-ui/assets/brand/clear-download-manager-celeste.png" width="96" height="96" alt="">
</p>

<h1 align="center">Clear Download Manager</h1>
<p align="center">A desktop download manager for files, media, and torrents.</p>

<p align="center">
  <a href="https://github.com/CacaPlay/clear-download-manager/releases/latest/download/ClearDownloadManagerSetup.exe"><strong>Download for Windows</strong></a>
  · <a href="#linux-beta">Linux beta</a>
  · <a href="https://cdm.cacaplay.lat/">Website</a>
  · <a href="https://github.com/CacaPlay/clear-download-manager/releases">Release notes</a>
</p>

## Install

<p align="center">
  <a href="https://github.com/CacaPlay/clear-download-manager/releases/latest/download/ClearDownloadManagerSetup.exe">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/assets/download-buttons/windows-dark.png">
      <img src="docs/assets/download-buttons/windows-light.png" width="210" alt="Download the Windows installer">
    </picture>
  </a>&nbsp;
  <a href="https://apps.microsoft.com/detail/9NSTJ7JXM843?hl=es-mx&amp;gl=US&amp;ocid=pdpshare">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/assets/download-buttons/microsoft-store-dark.png">
      <img src="docs/assets/download-buttons/microsoft-store-light.png" width="210" alt="Get Clear Download Manager from Microsoft Store">
    </picture>
  </a>&nbsp;
  <a href="https://chromewebstore.google.com/detail/clear-download-manager/aonppfnabjnicjjeoofkfjofolfibggp">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/assets/download-buttons/chrome-web-store-dark.png">
      <img src="docs/assets/download-buttons/chrome-web-store-light.png" width="210" alt="Get the CDM browser extension from Chrome Web Store">
    </picture>
  </a>
</p>

| Platform | Package | Status |
| --- | --- | --- |
| Windows x64 | [Windows installer](https://github.com/CacaPlay/clear-download-manager/releases/latest/download/ClearDownloadManagerSetup.exe) · [Microsoft Store](https://apps.microsoft.com/detail/9NSTJ7JXM843) | Stable |
| Debian 13 x86-64 | [Find a release with a Linux beta package](https://github.com/CacaPlay/clear-download-manager/releases) | Beta testing |

### Windows

Run `ClearDownloadManagerSetup.exe` or install from the Microsoft Store. CDM uses Microsoft Edge WebView2. For a GitHub download, the release also provides `SHA256SUMS.txt` if you want to verify the installer first.

To send downloads from Chromium, install the optional [CDM extension](https://chromewebstore.google.com/detail/clear-download-manager/aonppfnabjnicjjeoofkfjofolfibggp). You do not need it to paste links into CDM.

### Linux beta

The first Linux target is **Debian 13 x86-64**. Use only a package explicitly labeled **Linux beta** in the release notes. If the release has no Linux beta package, there is no public build for that release. Ubuntu, other Debian versions, and ARM are not part of the tested target. Do not assume Windows auto-updates or the public browser extension apply to Linux.

Extract the download ZIP. From the folder containing the `.deb`, open it in your package manager or run:

```sh
sudo apt install "./downloaded-package.deb"
```

Replace `downloaded-package.deb` with the actual filename, in quotes if needed. Install optional components only as described in the instructions for that beta.

## Features

- **Direct downloads:** manage HTTP and HTTPS links with a persistent queue, pause/resume, and speed limits.
- **Media:** add video, audio, or playlist links, choose an output format, and preview supported sources. **MediaTools** supplies the optional media runtime.
- **Torrents:** use magnet links or `.torrent` files, select and prioritize individual files, and verify existing pieces. The optional **Torrent Engine** uses libtorrent.
- **Desktop controls:** switch between light and dark themes, use keyboard navigation, and choose English or Spanish. The queue and history are stored on this device.

<details>
  <summary>Screenshots</summary>

<table>
  <tr>
    <td align="center"><strong>Downloads · Dark</strong><br><img src="docs/assets/screenshots/main-dark.png" width="460" alt="Clear Download Manager downloads screen in dark theme"></td>
    <td align="center"><strong>Downloads · Light</strong><br><img src="docs/assets/screenshots/main-light.png" width="460" alt="Clear Download Manager downloads screen in light theme"></td>
  </tr>
  <tr>
    <td align="center"><strong>Appearance settings</strong><br><img src="docs/assets/screenshots/appearance.png" width="460" alt="Appearance settings with theme and color controls"></td>
    <td align="center"><strong>What’s new</strong><br><img src="docs/assets/screenshots/whats-new.png" width="460" alt="What's new screen with updates and extension information"></td>
  </tr>
</table>
</details>

## Build from source

CDM uses Tauri and Rust. Install Node.js, Rust, and the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your platform.

```sh
npm ci
npm run check:release
npm run tauri -- dev
```

The development build does not require production signing credentials. See the [build and packaging guide](docs/BUILD-AND-PACKAGING.md) for platform-specific tooling and the [runtime inventory](docs/THIRD-PARTY-RUNTIMES.md) for optional components.

## Support and license

- [Get help](SUPPORT.md) · [Report a bug](https://github.com/CacaPlay/clear-download-manager/issues) · [Report a security issue](SECURITY.md)
- [Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Extension privacy](docs/extension/PRIVACY.md)
- CDM source is [GPL-3.0-or-later](LICENSE.md). See [third-party notices](NOTICE.md) and the [trademark policy](TRADEMARKS.md).
