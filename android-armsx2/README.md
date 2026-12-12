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
