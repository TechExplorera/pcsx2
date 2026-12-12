// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.i18n

/** English strings of the SNES / N64 (RetroArch) screen. Merged into EN by I18n.kt. */
val RETRO_EN: Map<String, String> = mapOf(
    "retro.title" to "SNES & N64",
    "retro.intro" to "Super Nintendo and Nintendo 64 games run in RetroArch (Snes9x and Mupen64Plus-Next cores). Press the menu combo or the overlay's menu button to open RetroArch's menu; saves are kept in Android/data/com.armsx2/files/retroarch.",
    "retro.folder" to "ROM folder",
    "retro.folder.none" to "No folder chosen",
    "retro.folder.pick" to "Choose folder",
    "retro.folder.change" to "Change folder",
    "retro.scan" to "Rescan",
    "retro.openMenu" to "Open RetroArch",
    "retro.opening" to "Opening %s…",
    "retro.empty" to "No SNES (.sfc .smc) or N64 (.z64 .n64 .v64) games were found in this folder.",
    "retro.error.folder" to "The folder could not be read: %s",
    "retro.error.open" to "%1\$s could not be opened: %2\$s",
    "retro.error.picker" to "This device has no folder picker. Enable the system \"Files\" app (DocumentsUI) and try again.",
    "retro.error.prepare" to "RetroArch could not be prepared: %s",
)
