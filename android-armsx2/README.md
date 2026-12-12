# PCSX2 para Android (ARMSX2)

Emulador de PS2 para Android compilado desde el código fuente de **ARMSX2**, el port de
código abierto de PCSX2 para ARM64.

## Por qué no se usa PCSX2 oficial directamente

[PCSX2](https://github.com/PCSX2/pcsx2) no tiene versión para Android. Revisado en el commit
`cf68d51` (10-dic-2026):

- Compila para ARM64 (lo usa en macOS con Apple Silicon), pero los **recompiladores EE, IOP y VU
  no están hechos para ARM64**. En `pcsx2/arm64/RecStubs.cpp` solo hay stubs
  (`pxFailRel("Not implemented.")`), así que funcionaría solo con el intérprete, que es demasiado
  lento para un móvil.
- No tiene interfaz Android: solo Qt para escritorio.

Hacer el port desde cero (JIT ARM64 para EE, IOP y VU, y además toda la app Android) son
meses de trabajo. **ARMSX2** ya lo tiene hecho, con la misma licencia (GPL-3.0):

| | PCSX2 oficial | ARMSX2 |
|---|---|---|
| App Android | No | Sí (Kotlin, Vulkan / OpenGL ES) |
| JIT ARM64 (EE/IOP/VU) | No, solo stubs | Sí, propio |
| Base | — | PCSX2, sincronizado con upstream |
| Repo | PCSX2/pcsx2 | [ARMSX2/ARMSX2](https://github.com/ARMSX2/ARMSX2) (`platforms/android`) |

## Compilar

```bash
./build.sh
```

Instala lo que falte (Android SDK, NDK `29.0.14206865`, CMake `3.31.6`, platform 37 y el target
Rust `aarch64-linux-android`), descarga ARMSX2 en el commit fijado, baja las dependencias de
shaderc y deja el APK en `releases/`.

Variables:

| Variable | Valor por defecto | Para qué sirve |
|---|---|---|
| `ARMSX2_REF` | `3587306e…` (master del 12-dic-2026, v2.6.1) | Commit, rama o tag a compilar |
| `VARIANT` | `Release` | `Release` o `Debug` |
| `FLAVOR` | `Github` | `Github` (sideload, con actualizador) o `Play` |
| `ANDROID_HOME` | `~/android-sdk` | Dónde está o se instala el SDK |

Necesitas JDK 17, git, python3, curl, unzip y rustup.

**GitHub Actions:** el workflow `.github/workflows/android_build_armsx2.yml` hace lo mismo. Ejecútalo a
mano (*Run workflow*), elige commit y variante si quieres, y descarga el APK desde los
*artifacts* de la ejecución.

## SNES y Nintendo 64 (RetroArch)

En esta rama el APK trae además una pantalla **SNES y N64** (menú lateral, 🕹️) que usa el
frontend Android de [RetroArch](https://github.com/libretro/RetroArch); a su código solo se le
añade un tema de color para el menú:

- `retro/build-retro.sh` descarga RetroArch, los núcleos **Snes9x** y **Mupen64Plus-Next (GLES3)**
  y los assets (menú glui, overlays SNES/N64, autoconfig de mandos, `.info` de los núcleos) en
  commits fijados, compila los núcleos con `ndk-build` y añade al checkout de ARMSX2:
  - el módulo Gradle `:retroarch` (`retro/retroarch-module`), que compila `libretroarch-activity.so`
    desde `pkg/android/phoenix-common/jni` y usa `RetroActivityFuture` de RetroArch;
  - la pantalla Compose (`retro/app/.../ui/retro`) y el lanzador (`retro/app/.../retro`);
  - `retro/armsx2-retro.patch`: ruta, menú, dependencia y textos en `settings.gradle.kts`,
    `app/build.gradle.kts`, navegación e `I18n.kt`.
- RetroArch corre en su propio proceso (`com.armsx2:retroarch`), así que no comparte memoria
  ni estado con el emulador de PS2.
- Uso: elige la carpeta de ROMs (`.sfc .smc .swc .fig .bs` para SNES, `.z64 .n64 .v64 .ndd` para
  N64), toca un juego y se abre en RetroArch con el overlay táctil del sistema. La ROM se copia a
  `Android/data/com.armsx2/files/retroarch/roms/`; las partidas, estados y la configuración
  quedan en `Android/data/com.armsx2/files/retroarch/`. **Abrir RetroArch** abre su menú sin juego.
- La pantalla funciona como la biblioteca de PS2: búsqueda, filtro por sistema, cuadrícula o lista,
  orden, portadas (libretro-thumbnails) y ajustes (⚙) de mando táctil, vídeo y partidas.
- Mandos táctiles propios de ARMSX2 para SNES y N64 (`retro/overlays/make_overlays.py`).
- Menú del juego (MaterialUI de RetroArch) con el tema de color **ARMSX2**: fondo azul noche,
  selección azul y acentos cian como la app (`retro/retroarch-armsx2-theme.patch`). Se puede
  cambiar en RetroArch: Ajustes → Interfaz de usuario → Apariencia → Tema de color.
- `RETRO=0 ./build.sh` compila el APK sin esta parte.
- No se incluyen ROMs: usa copias de tus propios cartuchos.

## Instalar y usar

1. Instala el APK. Si no hay keystore propio, la variante Release va firmada con la clave debug.
   Paquete: `com.armsx2`.
2. Necesitas el **BIOS de tu propia PS2**. No viene incluido y no se puede distribuir.
3. Pon los juegos (`.iso`, `.chd`, `.cso`) en una carpeta y elígela en la app.
4. Requisitos: Android 8.0 o superior (minSdk 26), arm64-v8a y GPU con Vulkan (recomendado) u
   OpenGL ES 3.x.

## Licencia

ARMSX2 y PCSX2 son GPL-3.0. Si distribuyes el APK, tienes que dar también el código fuente
(o el enlace al commit exacto).
