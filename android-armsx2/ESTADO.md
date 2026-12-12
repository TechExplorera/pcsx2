# PCSX2 para Android (ARMSX2): estado

**Versión:** ARMSX2 2.6.1 (versionCode 1088), commit `3587306` de ARMSX2/ARMSX2 (master, 12-dic-2026)
**APK:** `releases/ARMSX2-github-release-3587306-arm64.apk`, 63,5 MB, compilado en GitHub Actions
(workflow del fork TechExplorera/pcsx2, commit `964404d`), **con FFmpeg** (`libps2media.so`)
SHA-256 `98facb471a4b72a20aa360311fa19dd1882bfa7f7bc8d6a25e903cb6b62c97a6`
**Dispositivo de pruebas del usuario:** Samsung con Exynos 1280 (Mali-G68), Android 15

## Hecho y verificado

- PCSX2 oficial (`cf68d51`) revisado: no tiene frontend Android y sus recompiladores ARM64 están
  sin implementar (`pcsx2/arm64/RecStubs.cpp`). Por eso se compila ARMSX2.
- **Compilado** aquí: `:app:assembleGithubRelease` con NDK 29.0.14206865, CMake 3.31.6,
  compileSdk 37 y JDK 21.
- **Comprobaciones estáticas del APK:**
  - paquete `com.armsx2`, arm64-v8a, minSdk 26
  - firmado con la clave **debug** (Android Debug)
  - `zipalign -P 16` correcto, y todas las `.so` con segmentos LOAD alineados a 16 KB
    (compatible con Android 15+ con páginas de 16 KB)
  - incluye `libemucore.so` (núcleo PCSX2 + JIT ARM64) y `liblibrashader_capi.so`

## Verificado en dispositivo (captura del usuario, 12-dic-2026)

- Móvil del usuario con **Mali-G68**: la app abre, carga el BIOS y arranca
  **Resident Evil 4 (SLES-53702, ISO)** con el renderizador **Vulkan**.
- La opción "Driver de GPU" (Mesa Turnip / Adreno) **no sirve en Mali**: solo es para GPUs Adreno.
  Hay que dejar el driver del sistema.

## Pendiente

- Medir FPS y estabilidad en partida (Vulkan frente a OpenGL) en el Mali-G68.
- Ya resuelto: el APK local no tenía FFmpeg (el proxy del entorno devolvía 403 al
  descargarlo). Se sustituyó por el APK de GitHub Actions, que sí lo incluye.

## Rama `claude/armsx2-retroarch-snes-n64`: SNES y N64 con RetroArch

**APK:** `releases/ARMSX2-github-release-3587306-retro-arm64.apk`, 79,2 MB, compilado aquí,
SHA-256 `8fa87ba2a024324153562e54c31368d10acf927332b379c688eab0d507a0944c` (versión 4: menú de RetroArch con el tema ARMSX2).
**Sin FFmpeg** (`libps2media.so`), igual que el primer APK local: el proxy de este entorno da 403
al descargarlo. El APK de GitHub Actions de esta rama sí lo traerá.

Versiones fijadas (`retro/build-retro.sh`):

| Componente | Commit |
|---|---|
| libretro/RetroArch (frontend `pkg/android`) | `d573cf7` |
| libretro/snes9x (núcleo SNES) | `f79edac` |
| libretro/mupen64plus-libretro-nx (núcleo N64, GLES3) | `8623e49` |
| retroarch-assets (glui, fuentes, sonidos) | `b44ba03` |
| common-overlays (neo-retropad, snes, n64) | `e264974` |
| retroarch-joypad-autoconfig (android) | `0a675f2` |
| libretro-core-info | `eac3a27` |

- **Implementado:** módulo `:retroarch` (RetroActivityFuture de RetroArch, proceso `:retroarch`),
  núcleos como `lib*_libretro_android.so`, assets en `assets/retroarch`, pantalla "SNES y N64"
  en el menú lateral (carpeta de ROMs, lista por sistema, "Abrir RetroArch"), textos EN/ES,
  configuración de RetroArch escrita por ARMSX2 (rutas, menú glui, overlay táctil por núcleo).
- **Compilado:** `:app:assembleGithubRelease` correcto (`BUILD SUCCESSFUL in 7m 11s`).
- **Comprobado en el APK:** `libretroarch-activity.so`, `libvulkan_driver_hook.so`,
  `libsnes9x_libretro_android.so`, `libmupen64plus_next_gles3_libretro_android.so` (enlaza
  `libGLESv3.so`), 511 ficheros en `assets/retroarch`, actividad `RetroActivityFuture` con
  `process=":retroarch"` en el manifiesto, todas las `.so` alineadas a 16 KB y `zipalign -P 16` OK.
- **Prueba en el móvil del usuario (versión 1, Galaxy A25 / Android 15):** la lista de ROMs cargaba,
  pero al abrir un juego el proceso `com.armsx2:retroarch` abortaba con
  `JNI DETECTED ERROR IN APPLICATION: mid == null in call to CallBooleanMethod` (desde `rarch_main`).
  Causa: R8 (minify de la variante Release de ARMSX2) quitaba o renombraba métodos Java de
  `RetroActivityCommon` que el código nativo busca por nombre. **Corregido** en la versión 2 con
  `retroarch-module/proguard-retroarch.pro` (`-keep class com.retroarch.**` y `com.libretro.**`),
  aplicado como `consumerProguardFiles`; el `mapping.txt` confirma que las clases conservan su nombre.
  También: si el sistema no tiene selector de carpetas (`OPEN_DOCUMENT_TREE`), se muestra un aviso
  en vez de cerrarse.
- **Versión 2 verificada en dispositivo (captura del usuario, 12-dic-2026, Galaxy A25 / Android 15,
  Mali-G68):** SNES funciona. **Chrono Trigger** corre en Snes9x dentro de ARMSX2 (proceso
  `com.armsx2:retroarch`) con el overlay táctil de SNES; "Abrir RetroArch" y ActRaiser 2 también
  arrancan sin errores en el log.
- **Versión 3 (compilada, sin probar en dispositivo):**
  - **Mandos táctiles propios** (`retro/overlays`, generados con `make_overlays.py`): estilo de
    ARMSX2 (cristal translúcido, borde fino, letras A/B/X/Y con los colores de SNES; stick, C
    amarillos y A/B azul/verde en N64). Sustituyen una vez al mando clásico de RetroArch; el
    clásico se puede volver a elegir en Ajustes.
  - **Biblioteca como la de PS2:** barra con el total de juegos, búsqueda con el teclado de
    ARMSX2, filtro Todos/SNES/N64, cuadrícula o lista (se recuerda), orden por nombre, sistema,
    tamaño o recientes, y **portadas** de libretro-thumbnails (raw.githubusercontent.com; la lista
    de cada sistema se baja por la API de GitHub y se empareja normalizando nombres, p. ej.
    "Breath of Fire 2" → "Breath of Fire II (USA)"). Sin coincidencia se muestra el título.
  - **Ajustes** (⚙) con los controles de ARMSX2: mando ARMSX2/RetroArch/oculto, opacidad,
    ocultar con mando físico, relación de aspecto, escalado entero, filtro bilineal, FPS,
    guardar estado al salir, continuar al abrir, rebobinar y acceso al menú de RetroArch.
    Se escriben en `retroarch.cfg` y en la configuración de cada núcleo.
- **Versión 4 (compilada, sin probar en dispositivo):** el menú del juego de RetroArch (MaterialUI)
  usa el tema de color nuevo **ARMSX2** (fondo `#0A1C36`, barras `#0F2342`, selección azul,
  interruptores e iconos activos cian, textos `#F2F6FF`/`#9BAAC0`), añadido a RetroArch con
  `retro/retroarch-armsx2-theme.patch` (`MATERIALUI_THEME_ARMSX2`, índice 25 de
  `materialui_menu_color_theme`). ARMSX2 lo pone por defecto y, una vez, en configuraciones que ya
  existían; después se respeta el tema que elija el usuario. Compilado (`BUILD SUCCESSFUL in 5m 23s`);
  comprobado en el APK: la tabla de colores y la etiqueta "ARMSX2" están en `libretroarch-activity.so`,
  la migración en el dex, `zipalign -P 16` y firma OK.
- **Pendiente:** probar las versiones 3 y 4 en el móvil y un juego de **N64** (Mupen64Plus-Next GLES3) y medir su rendimiento.
- Conocido: el menú y el juego de RetroArch van en otra tarea (taskAffinity propia); para volver a
  ARMSX2, sal de RetroArch desde su menú (Salir) o con Recientes.

## Problemas encontrados y soluciones

| Problema | Solución |
|---|---|
| El repo `kitakatashima/ARMSX2` está desfasado (1.0.8) | Usar el oficial `ARMSX2/ARMSX2` (`platforms/android`) |
| Maven Central respondió 429 al resolver `kotlin-build-tools-impl` | Reintentar; `build.sh` reintenta 3 veces |
| shaderc necesita SPIRV-Tools y glslang, que no son submódulos | `shaderc/utils/git-sync-deps` antes de compilar |
| librashader se compila con cargo | `rustup target add aarch64-linux-android` |

## Cómo retomar (punto de guardado, 12-dic-2026)

- Repositorio `TechExplorera/pcsx2`. Rama de PS2 (solo ARMSX2): `claude/friendly-dirac-pjntk6`;
  rama de SNES/N64: **`claude/armsx2-retroarch-snes-n64`** (último trabajo: tema ARMSX2 del menú de RetroArch, APK v4).
- Compilar: `cd android-armsx2 && ./build.sh` (descarga ARMSX2, RetroArch, núcleos y assets en los
  commits fijados, aplica los parches y genera el APK en `releases/`). `RETRO=0` lo omite.
- Dónde está cada cosa en `android-armsx2/retro/`:
  - `build-retro.sh`: descargas, núcleos, assets y parches;
  - `retroarch-armsx2-theme.patch`: tema de color "ARMSX2" del menú MaterialUI (índice 25);
  - `armsx2-retro.patch`: integración en ARMSX2 (Gradle, navegación, textos);
  - `app/.../retro/`: lanzador, ajustes, portadas; `app/.../ui/retro/`: pantalla Compose;
  - `overlays/make_overlays.py`: genera los mandos táctiles (`overlays/armsx2`).
- Siguiente paso: que el usuario pruebe la v4 (menú, mandos, biblioteca, portadas) y un juego de
  N64, y ajustar según sus capturas (posibles: letra/tamaño de filas del menú, rendimiento N64).
- Reglas: el AGENTS.md de PCSX2 prohíbe PRs, issues y comentarios automáticos en GitHub para este
  fork; solo se suben ramas. No subir BIOS, ROMs ni claves.
