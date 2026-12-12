# PCSX2 para Android (ARMSX2): estado

**Versión:** ARMSX2 2.6.1 (versionCode 1088), commit `3587306` de ARMSX2/ARMSX2 (master, 12-dic-2026)
**APK:** `releases/ARMSX2-github-release-3587306-arm64.apk`, 61 MB
SHA-256 `4e5fc92df01a0567b27d24154de48feae9a9ff78ea1de01e26c34d70b63d552d`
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
- **FFmpeg desactivado en este APK local:** el proxy de este entorno devolvió 403 al descargar
  `github.com/ffmpeg/ffmpeg/archive/n8.1.1.tar.gz`. Solo afecta a los formatos multimedia extra
  del "PS2 Mode" (vídeo y música del menú tipo BIOS); la emulación no se ve afectada. Con el
  workflow de GitHub Actions sí se descarga.
- Ejecutar el workflow `android_build_armsx2.yml` en GitHub para tener un APK con FFmpeg.

## Problemas encontrados y soluciones

| Problema | Solución |
|---|---|
| El repo `kitakatashima/ARMSX2` está desfasado (1.0.8) | Usar el oficial `ARMSX2/ARMSX2` (`platforms/android`) |
| Maven Central respondió 429 al resolver `kotlin-build-tools-impl` | Reintentar; `build.sh` reintenta 3 veces |
| shaderc necesita SPIRV-Tools y glslang, que no son submódulos | `shaderc/utils/git-sync-deps` antes de compilar |
| librashader se compila con cargo | `rustup target add aarch64-linux-android` |
