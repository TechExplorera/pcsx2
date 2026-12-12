#!/usr/bin/env bash
# Compila el APK Android de ARMSX2 (fork de PCSX2 para ARM64/Android) desde el código fuente.
#
# PCSX2 oficial (github.com/PCSX2/pcsx2) NO tiene versión Android: en ARM64 sus
# recompiladores EE/IOP/VU están sin implementar (pcsx2/arm64/RecStubs.cpp), así que
# solo funcionaría con intérprete (inservible en un móvil). ARMSX2 es el port Android
# de código abierto (GPL-3.0) con JIT ARM64 propio, Vulkan/OpenGL ES y frontend Android.
#
# Uso:
#   ./build.sh                    # compila el commit fijado (ARMSX2_REF)
#   ARMSX2_REF=master ./build.sh  # último master
#   VARIANT=Debug ./build.sh      # variante debug
#   RETRO=0 ./build.sh            # sin la pantalla SNES / N64 (RetroArch)
#
# Requisitos: JDK 17, git, python3, curl, unzip, rustup (o cargo). El script instala
# Android SDK, NDK 29.0.14206865, CMake 3.31.6 y platform 37 si faltan.
set -euo pipefail

ARMSX2_REPO="${ARMSX2_REPO:-https://github.com/ARMSX2/ARMSX2}"
# master del 2026-12-12 (versionName 2.6.1). Cámbialo para actualizar.
ARMSX2_REF="${ARMSX2_REF:-3587306ea12950b16fc2573be0a1cddb50b0b97f}"
VARIANT="${VARIANT:-Release}"          # Release | Debug
FLAVOR="${FLAVOR:-Github}"             # Github (sideload, con actualizador) | Play
RETRO="${RETRO:-1}"                    # 1: añade SNES y N64 con RetroArch (retro/build-retro.sh)
NDK_VERSION="29.0.14206865"
CMAKE_VERSION="3.31.6"

HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="${WORK:-$HERE/work}"
SRC="$WORK/ARMSX2"
OUT="${OUT:-$HERE/releases}"
export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/android-sdk}}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"

log() { printf '\n==> %s\n' "$*"; }

install_sdk() {
  local sdkm="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
  if [ ! -x "$sdkm" ]; then
    log "Instalando Android command-line tools en $ANDROID_HOME"
    mkdir -p "$ANDROID_HOME/cmdline-tools"
    local tmp; tmp="$(mktemp -d)"
    curl -fsSLo "$tmp/clt.zip" https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip
    unzip -q "$tmp/clt.zip" -d "$tmp"
    rm -rf "$ANDROID_HOME/cmdline-tools/latest"
    mv "$tmp/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
    rm -rf "$tmp"
  fi
  log "Licencias y paquetes del SDK"
  yes | "$sdkm" --licenses >/dev/null 2>&1 || true
  "$sdkm" "platform-tools" "platforms;android-37.0" "build-tools;36.0.0" \
          "ndk;$NDK_VERSION" "cmake;$CMAKE_VERSION" >/dev/null
}

fetch_source() {
  if [ ! -d "$SRC/.git" ]; then
    log "Clonando $ARMSX2_REPO"
    mkdir -p "$WORK"
    git -C "$WORK" init -q ARMSX2
    git -C "$SRC" remote add origin "$ARMSX2_REPO"
  fi
  log "Descargando $ARMSX2_REF"
  git -C "$SRC" fetch -q --depth 1 origin "$ARMSX2_REF"
  git -C "$SRC" checkout -q --force FETCH_HEAD
  git -C "$SRC" submodule update --init --recursive --depth 1
  # shaderc baja SPIRV-Tools/glslang aparte (no son submódulos)
  (cd "$SRC/platforms/android" && python3 app/src/main/cpp/3rdparty/shaderc/utils/git-sync-deps)
}

main() {
  command -v java >/dev/null || { echo "Falta JDK 17" >&2; exit 1; }
  install_sdk
  fetch_source
  log "Target Rust para librashader"
  rustup target add aarch64-linux-android >/dev/null

  RETRO_GRADLE_ARGS=()
  if [ "$RETRO" = 1 ]; then
    # shellcheck source=retro/build-retro.sh
    source "$HERE/retro/build-retro.sh"
    retro_prepare "$SRC"
  fi

  cd "$SRC/platforms/android"
  echo "sdk.dir=$ANDROID_HOME" > local.properties
  log "Compilando :app:assemble${FLAVOR}${VARIANT}"
  # Maven Central a veces responde 429 (Too Many Requests): reintentar; lo compilado queda en caché
  local try
  for try in 1 2 3; do
    ./gradlew --no-daemon "${RETRO_GRADLE_ARGS[@]}" ":app:assemble${FLAVOR}${VARIANT}" && break
    [ "$try" -lt 3 ] || { echo "La compilación falló 3 veces" >&2; exit 1; }
    log "Reintentando en 60 s ($try/3)"; sleep 60
  done

  mkdir -p "$OUT"
  local flavor_lc variant_lc commit apk
  flavor_lc="$(printf '%s' "$FLAVOR" | tr '[:upper:]' '[:lower:]')"
  variant_lc="$(printf '%s' "$VARIANT" | tr '[:upper:]' '[:lower:]')"
  commit="$(git -C "$SRC" rev-parse --short HEAD)"
  apk="$(find app/build/outputs/apk/"$flavor_lc"/"$variant_lc" -name '*.apk' | head -n1)"
  [ -n "$apk" ] || { echo "No se generó el APK" >&2; exit 1; }
  local name="ARMSX2-${flavor_lc}-${variant_lc}-${commit}"
  [ "$RETRO" = 1 ] && name="${name}-retro"
  cp "$apk" "$OUT/${name}-arm64.apk"
  log "APK: $OUT/${name}-arm64.apk"
}

main "$@"
