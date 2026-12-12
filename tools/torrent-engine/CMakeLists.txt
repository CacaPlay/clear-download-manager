cmake_minimum_required(VERSION 3.25)
project(cdm_torrent_engine LANGUAGES C CXX)

set(CDM_ENGINE_VERSION "0.0.0" CACHE STRING "CDM optional component version")
if(NOT CDM_ENGINE_VERSION MATCHES "^[0-9]+[.][0-9]+[.][0-9]+$")
  message(FATAL_ERROR "CDM_ENGINE_VERSION must be major.minor.patch")
endif()

# Keep /MT consistent with every library from the pinned x64-windows-static triplet.
if(WIN32)
  if(NOT MSVC OR NOT CMAKE_SIZEOF_VOID_P EQUAL 8 OR
     NOT VCPKG_TARGET_TRIPLET STREQUAL "x64-windows-static")
    message(FATAL_ERROR "Windows packages require MSVC x64 + x64-windows-static")
  endif()
  set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
  set(static_runtime ON CACHE BOOL "Link the static Microsoft runtime" FORCE)
  set(OPENSSL_USE_STATIC_LIBS TRUE)
  set(OPENSSL_MSVC_STATIC_RT TRUE)
endif()

find_package(Boost 1.83 CONFIG REQUIRED COMPONENTS json)
find_package(OpenSSL 3 REQUIRED)

set(BUILD_SHARED_LIBS OFF CACHE BOOL "Build static libtorrent" FORCE)
# The CDM component handles BitTorrent, not the browser/WebRTC protocol.
# This also avoids pulling in the unrelated WebRTC toolchain.
set(webtorrent OFF CACHE BOOL "No WebTorrent/WebRTC runtime" FORCE)

include(FetchContent)
FetchContent_Declare(libtorrent
  URL https://github.com/arvidn/libtorrent/releases/download/v2.1.3/libtorrent-rasterbar-2.1.3.tar.gz
  URL_HASH SHA256=de05681acc564651211b4351af7d633a7a225587f0604611d657729dec299ae6
  TLS_VERIFY TRUE
  DOWNLOAD_EXTRACT_TIMESTAMP FALSE)
FetchContent_MakeAvailable(libtorrent)

add_executable(cdm-torrent-engine main.cpp)
target_compile_features(cdm-torrent-engine PRIVATE cxx_std_20)
target_compile_definitions(cdm-torrent-engine PRIVATE CDM_ENGINE_VERSION="${CDM_ENGINE_VERSION}")
target_link_libraries(cdm-torrent-engine PRIVATE torrent-rasterbar Boost::json)
if(MSVC)
  target_compile_definitions(cdm-torrent-engine PRIVATE _WIN32_WINNT=0x0A00)
  target_compile_options(cdm-torrent-engine PRIVATE /utf-8 /Zc:__cplusplus /permissive-)
  target_link_options(cdm-torrent-engine PRIVATE $<$<CONFIG:Release>:/OPT:REF> $<$<CONFIG:Release>:/OPT:ICF>)
endif()
