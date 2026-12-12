# CDM torrent engine

The Windows x64 download is a console sidecar: no Qt, service, Python, browser, or full torrent application. It uses libtorrent 2.1.3 with BitTorrent v1/v2/hybrid support. HTTPS and peer encryption remain available through OpenSSL; browser WebTorrent/WebRTC is not included.

From a Windows x64 runner with Visual Studio 2022 C++/Windows SDK, Git, CMake 3.25+, and PowerShell 7:

```powershell
pwsh -File tools/torrent-engine/build-windows.ps1 -Version 2.0.0 -BuildRoot "$env:RUNNER_TEMP/cdm-torrent-build" -OutputDir "$env:RUNNER_TEMP/cdm-torrent-dist"
```

The release script verifies the pinned upstream archive, links the static x64 dependency triplet (including MSVC runtime), checks the PE architecture and imports, and runs `--version` on the staged program without the build path. It writes a ZIP containing only the executable and notices, plus a companion JSON containing exact byte lengths, hash, and imports. The Windows Release ZIP, not a development wheel or source archive, determines the download size. This recipe does not publish or sign the files.

For local Linux CLI testing only, use CMake 3.25+, a C++20 toolchain, Boost headers and Boost.JSON 1.83+, and OpenSSL 3 headers/libraries. For a matching dependency baseline, provide the pinned vcpkg toolchain and use `-DVCPKG_TARGET_TRIPLET=x64-linux`.

```sh
cmake -S tools/torrent-engine -B /tmp/cdm-torrent-linux -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/cdm-torrent-linux --parallel 2 --target cdm-torrent-engine
/tmp/cdm-torrent-linux/cdm-torrent-engine --version
```

Linux output is for smoke tests only and is not a Windows package or size estimate.
