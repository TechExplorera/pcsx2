#!/usr/bin/env bash
# SNES y N64 en ARMSX2 con RetroArch (libretro/RetroArch, frontend Android nativo).
#
# build.sh lo carga con `source` cuando RETRO=1 (por defecto en esta rama) y llama a
# retro_prepare "$SRC" antes de Gradle. Hace:
#   1. descarga RetroArch, los núcleos snes9x y mupen64plus-next y los assets en commits fijados;
#   2. compila los núcleos con ndk-build (arm64-v8a) como lib*_libretro_android.so;
#   3. prepara assets/retroarch (menú glui, fuentes, overlays SNES/N64, autoconfig, info);
#   4. añade al checkout de ARMSX2 el módulo :retroarch, la pantalla "SNES y N64" y sus textos;
#   5. deja en RETRO_GRADLE_ARGS las propiedades -P que necesita Gradle.
# Los núcleos no se modifican. A RetroArch solo se le añade el tema de color "ARMSX2" del
# menú MaterialUI (retroarch-armsx2-theme.patch), para que el menú del juego tenga el estilo de la app.

RETROARCH_REPO="https://github.com/libretro/RetroArch"
RETROARCH_REF="d573cf7b627f924f721e2ef7e426390c330bdaca"
SNES9X_REPO="https://github.com/libretro/snes9x"
SNES9X_REF="f79edacc82d318420d463403b02bd7f4c2582566"
MUPEN_REPO="https://github.com/libretro/mupen64plus-libretro-nx"
MUPEN_REF="8623e490a8773fcb6c10f424cebbdb0ac44e88ea"
ASSETS_REPO="https://github.com/libretro/retroarch-assets"
ASSETS_REF="b44ba03e1b9191d290f5d64ab474e18bc6b261f8"
OVERLAYS_REPO="https://github.com/libretro/common-overlays"
OVERLAYS_REF="e26497468beacb417cf45b6074655485f76ea76f"
AUTOCONFIG_REPO="https://github.com/libretro/retroarch-joypad-autoconfig"
AUTOCONFIG_REF="0a675f2e98bd43d2eff088a2dd580797d3a8e89f"
COREINFO_REPO="https://github.com/libretro/libretro-core-info"
COREINFO_REF="eac3a2784d428444aa2bd472039b5c5540141af1"

RETRO_HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# retro_fetch <dir> <repo> <commit> [ruta sparse...]
retro_fetch() {
  local dir="$1" repo="$2" ref="$3"; shift 3
  if [ ! -d "$dir/.git" ]; then
    git init -q "$dir"
    git -C "$dir" remote add origin "$repo"
  fi
  if [ "$(git -C "$dir" rev-parse -q --verify HEAD 2>/dev/null)" != "$ref" ]; then
    if [ "$#" -gt 0 ]; then
      git -C "$dir" sparse-checkout set --no-cone "$@"
    fi
    git -C "$dir" fetch -q --depth 1 --filter=blob:none origin "$ref"
    git -C "$dir" checkout -q --force FETCH_HEAD
  fi
}

# retro_core <checkout> <salida .so> [args de ndk-build...]
retro_core() {
  local dir="$1" out="$2"; shift 2
  if [ -f "$out" ] && [ "$out" -nt "$dir/.git/HEAD" ]; then return; fi
  log "Compilando núcleo $(basename "$out")"
  "$ANDROID_HOME/ndk/$NDK_VERSION/ndk-build" -C "$dir/libretro/jni" -j"$(nproc)" \
    APP_ABI=arm64-v8a APP_PLATFORM=android-26 "$@" >"$out.log" 2>&1 \
    || { tail -n 40 "$out.log" >&2; return 1; }
  cp "$dir/libretro/libs/arm64-v8a/libretro.so" "$out"
}

retro_prepare() {
  local src="$1" retro="$WORK/retro"
  local android="$src/platforms/android"
  mkdir -p "$retro"
  log "RetroArch y núcleos libretro (SNES / N64)"
  retro_fetch "$retro/RetroArch" "$RETROARCH_REPO" "$RETROARCH_REF"
  git -C "$retro/RetroArch" submodule update --init --depth 1 2>/dev/null || true
  if ! git -C "$retro/RetroArch" apply --check -R "$RETRO_HERE/retroarch-armsx2-theme.patch" 2>/dev/null; then
    git -C "$retro/RetroArch" apply "$RETRO_HERE/retroarch-armsx2-theme.patch"
  fi
  retro_fetch "$retro/snes9x" "$SNES9X_REPO" "$SNES9X_REF"
  retro_fetch "$retro/mupen64plus-libretro-nx" "$MUPEN_REPO" "$MUPEN_REF"
  retro_fetch "$retro/retroarch-assets" "$ASSETS_REPO" "$ASSETS_REF" /glui/ /pkg/ /sounds/ /COPYING
  retro_fetch "$retro/common-overlays" "$OVERLAYS_REPO" "$OVERLAYS_REF" \
    /gamepads/neo-retropad/ /gamepads/snes/ /gamepads/n64/
  retro_fetch "$retro/retroarch-joypad-autoconfig" "$AUTOCONFIG_REPO" "$AUTOCONFIG_REF" /android/
  retro_fetch "$retro/libretro-core-info" "$COREINFO_REPO" "$COREINFO_REF" \
    /snes9x_libretro.info /mupen64plus_next_gles3_libretro.info

  # Núcleos: el nombre lib*.so hace que Android los extraiga a nativeLibraryDir.
  local stage="$retro/stage" jni="$retro/stage/jniLibs/arm64-v8a"
  mkdir -p "$jni"
  retro_core "$retro/snes9x" "$jni/libsnes9x_libretro_android.so"
  retro_core "$retro/mupen64plus-libretro-nx" "$jni/libmupen64plus_next_gles3_libretro_android.so" GLES3=1

  # Assets de RetroArch: los copia la app a filesDir/retroarch en el primer arranque.
  local a="$stage/assets/retroarch"
  rm -rf "$a"; mkdir -p "$a/assets" "$a/overlays/gamepads" "$a/autoconfig" "$a/info"
  cp -r "$retro/retroarch-assets/glui" "$retro/retroarch-assets/sounds" "$a/assets/"
  mkdir -p "$a/assets/pkg"
  cp "$retro/retroarch-assets/pkg/"*.ttf "$retro/retroarch-assets/pkg/"*.txt "$a/assets/pkg/"
  cp "$retro/retroarch-assets/COPYING" "$a/assets/COPYING"
  cp -r "$retro/common-overlays/gamepads/"{neo-retropad,snes,n64} "$a/overlays/gamepads/"
  # Mandos táctiles de ARMSX2 para SNES y N64 (PNG ya generados en el repositorio)
  cp -r "$RETRO_HERE/overlays/armsx2" "$a/overlays/armsx2"
  cp -r "$retro/retroarch-joypad-autoconfig/android" "$a/autoconfig/android"
  cp "$retro/libretro-core-info/"*.info "$a/info/"

  # Solo RetroActivityFuture.java de pkg/android/phoenix/src (lo demás usa recursos de phoenix).
  local java="$retro/activity-src/com/retroarch/browser/retroactivity"
  mkdir -p "$java"
  cp "$retro/RetroArch/pkg/android/phoenix/src/com/retroarch/browser/retroactivity/RetroActivityFuture.java" "$java/"

  log "Añadiendo la pantalla SNES y N64 a ARMSX2"
  if ! git -C "$src" apply --check -R "$RETRO_HERE/armsx2-retro.patch" 2>/dev/null; then
    git -C "$src" apply "$RETRO_HERE/armsx2-retro.patch"
  fi
  cp -r "$RETRO_HERE/app/src/main/java/com/armsx2/." "$android/app/src/main/java/com/armsx2/"
  mkdir -p "$android/retroarch-module"
  cp "$RETRO_HERE/retroarch-module/"* "$android/retroarch-module/"
  # Textos en español: se añaden al final de es.json las claves que falten.
  python3 - "$android/app/src/main/assets/i18n/es.json" "$RETRO_HERE/i18n/es.json" <<'PY'
import json, sys
path, extra_path = sys.argv[1], sys.argv[2]
text = open(path, encoding="utf-8").read().rstrip()
have = json.loads(text)
extra = {k: v for k, v in json.load(open(extra_path, encoding="utf-8")).items() if k not in have}
if extra:
    lines = ",\n".join(" " + json.dumps(k, ensure_ascii=False) + ": " + json.dumps(v, ensure_ascii=False)
                       for k, v in extra.items())
    text = text[:-1].rstrip() + ",\n" + lines + "\n}\n"
    json.loads(text)
    open(path, "w", encoding="utf-8").write(text)
PY

  RETRO_GRADLE_ARGS=(
    "-Parmsx2.retroarchDir=$retro/RetroArch"
    "-Parmsx2.retroarchJavaDir=$retro/activity-src"
    "-Parmsx2.retroStageDir=$stage"
  )
}
