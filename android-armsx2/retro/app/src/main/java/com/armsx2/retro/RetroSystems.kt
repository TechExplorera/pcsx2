// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.retro

/**
 * Sistemas que ARMSX2 abre con RetroArch. Cada uno lleva su núcleo libretro, compilado desde
 * el código fuente por build-retro.sh y empaquetado en el APK como biblioteca nativa.
 *
 * - [coreLib]: nombre en jniLibs (Android solo extrae ficheros "lib*.so").
 * - [coreFile]: nombre que RetroArch espera en su carpeta de núcleos; coincide con el .info,
 *   así el menú de RetroArch muestra el nombre y los datos del núcleo.
 * - [libraryName]: retro_system_info.library_name; RetroArch guarda los ajustes por núcleo
 *   en config/<libraryName>/<libraryName>.cfg.
 */
enum class RetroSystem(
    val id: String,
    val label: String,
    val coreLib: String,
    val coreFile: String,
    val libraryName: String,
    /** Mando táctil de ARMSX2 (overlays/armsx2, generado por overlays/make_overlays.py). */
    val overlay: String,
    /** Mando que ponían las primeras versiones; se cambia por [overlay] si sigue puesto. */
    val oldOverlay: String,
    val extensions: Set<String>,
) {
    SNES(
        id = "snes",
        label = "Super Nintendo",
        coreLib = "libsnes9x_libretro_android.so",
        coreFile = "snes9x_libretro_android.so",
        libraryName = "Snes9x",
        overlay = "armsx2/snes.cfg",
        oldOverlay = "gamepads/snes/snes.cfg",
        extensions = setOf("smc", "sfc", "swc", "fig", "bs", "st"),
    ),
    N64(
        id = "n64",
        label = "Nintendo 64",
        coreLib = "libmupen64plus_next_gles3_libretro_android.so",
        coreFile = "mupen64plus_next_gles3_libretro_android.so",
        libraryName = "Mupen64Plus-Next",
        overlay = "armsx2/n64.cfg",
        oldOverlay = "gamepads/n64/n64.cfg",
        extensions = setOf("n64", "v64", "z64", "ndd"),
    );

    companion object {
        /** El sistema de un fichero por su extensión, o null si no es una ROM conocida. */
        fun forFile(name: String): RetroSystem? {
            val ext = name.substringAfterLast('.', "").lowercase()
            if (ext.isEmpty()) return null
            return entries.firstOrNull { ext in it.extensions }
        }
    }
}
