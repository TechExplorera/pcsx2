// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.retro

import android.content.Context
import java.io.File

/**
 * Ajustes de SNES / N64 que ARMSX2 muestra con sus propios controles y guarda en la configuración
 * de RetroArch (retroarch.cfg y, para el mando, la de cada núcleo). RetroArch los lee al abrir un
 * juego; lo demás se sigue cambiando en el menú de RetroArch.
 */
data class RetroSettings(
    /** 0 = mando de ARMSX2, 1 = mando clásico de RetroArch, 2 = sin mando táctil. */
    val overlayStyle: Int = 0,
    val overlayOpacity: Int = 70,
    val hideOverlayWithGamepad: Boolean = true,
    /** 0 = la del juego, 1 = 4:3, 2 = pantalla completa. */
    val aspect: Int = 0,
    val integerScale: Boolean = false,
    val smooth: Boolean = false,
    val showFps: Boolean = false,
    val rewind: Boolean = false,
    val autoSave: Boolean = false,
    val autoLoad: Boolean = false,
) {
    companion object {
        private const val ASPECT_CORE = 22 // ASPECT_RATIO_CORE en gfx/video_defines.h
        private const val ASPECT_4_3 = 0
        private const val ASPECT_FULL = 24

        fun load(context: Context): RetroSettings {
            val cfg = RetroLauncher.readConfig(RetroLauncher.configFile(context))
            val data = RetroLauncher.dataDir(context).path
            fun bool(key: String, def: Boolean) = cfg[key]?.let { it == "true" } ?: def
            val snesOverlay = RetroLauncher.readConfig(RetroLauncher.coreConfigFile(context, RetroSystem.SNES))["input_overlay"]
            val overlayStyle = when {
                !bool("input_overlay_enable", true) -> 2
                snesOverlay != null && snesOverlay.startsWith("$data/overlays/gamepads/") -> 1
                else -> 0
            }
            val aspect = when (cfg["aspect_ratio_index"]?.toIntOrNull()) {
                ASPECT_4_3 -> 1
                ASPECT_FULL -> 2
                else -> 0
            }
            return RetroSettings(
                overlayStyle = overlayStyle,
                overlayOpacity = ((cfg["input_overlay_opacity"]?.toFloatOrNull() ?: 0.7f) * 100).toInt().coerceIn(10, 100),
                hideOverlayWithGamepad = bool("input_overlay_hide_when_gamepad_connected", true),
                aspect = aspect,
                integerScale = bool("video_scale_integer", false),
                smooth = bool("video_smooth", false),
                showFps = bool("fps_show", false),
                rewind = bool("rewind_enable", false),
                autoSave = bool("savestate_auto_save", false),
                autoLoad = bool("savestate_auto_load", false),
            )
        }

        fun save(context: Context, s: RetroSettings) {
            val tf = { b: Boolean -> if (b) "true" else "false" }
            RetroLauncher.updateConfig(
                RetroLauncher.configFile(context),
                mapOf(
                    "input_overlay_enable" to tf(s.overlayStyle != 2),
                    "input_overlay_opacity" to "%.2f".format(java.util.Locale.ROOT, s.overlayOpacity / 100f),
                    "input_overlay_hide_when_gamepad_connected" to tf(s.hideOverlayWithGamepad),
                    "aspect_ratio_index" to when (s.aspect) { 1 -> ASPECT_4_3; 2 -> ASPECT_FULL; else -> ASPECT_CORE }.toString(),
                    "video_aspect_ratio_auto" to tf(s.aspect == 0),
                    "video_scale_integer" to tf(s.integerScale),
                    "video_smooth" to tf(s.smooth),
                    "fps_show" to tf(s.showFps),
                    "rewind_enable" to tf(s.rewind),
                    "savestate_auto_save" to tf(s.autoSave),
                    "savestate_auto_load" to tf(s.autoLoad),
                ),
                overwrite = true,
            )
            val data = RetroLauncher.dataDir(context).path
            for (system in RetroSystem.entries) {
                val overlay = if (s.overlayStyle == 1) system.oldOverlay else system.overlay
                RetroLauncher.updateConfig(
                    RetroLauncher.coreConfigFile(context, system),
                    mapOf("input_overlay" to "$data/overlays/$overlay"),
                    overwrite = true,
                )
            }
        }
    }
}

internal fun RetroLauncher.coreConfigFile(context: Context, system: RetroSystem): File =
    File(userDir(context), "config/${system.libraryName}/${system.libraryName}.cfg")
