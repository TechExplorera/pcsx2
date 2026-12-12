// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.retro

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.provider.Settings
import android.system.Os
import android.util.Log
import java.io.File

/**
 * Abre RetroArch (módulo :retroarch, la actividad nativa de libretro/RetroArch) con un núcleo
 * y una ROM. Lo que prepara antes, una vez por versión instalada:
 *
 * - [dataDir] (files/retroarch): lo que RetroArch lee como DATADIR. Ahí se copian los assets
 *   empaquetados en assets/retroarch (menú MaterialUI, fuentes, overlays táctiles, perfiles de
 *   mandos, .info de los núcleos) y se enlazan los núcleos del APK en cores/.
 * - [userDir] (Android/data/<paquete>/files/retroarch): partidas, estados, capturas, system y
 *   config; RetroArch lo usa como carpeta del usuario porque se le pasa en EXTERNAL. Se ve desde
 *   el PC por USB.
 * - retroarch.cfg: las rutas se fijan en cada arranque; lo demás (menú, vídeo, overlay) solo se
 *   escribe si falta, para que los cambios hechos en el menú de RetroArch se respeten.
 */
object RetroLauncher {
    private const val TAG = "ARMSX2-Retro"
    private const val ACTIVITY = "com.retroarch.browser.retroactivity.RetroActivityFuture"
    private const val ASSETS_ROOT = "retroarch"
    /** MATERIALUI_THEME_ARMSX2 en menu_defines.h tras retroarch-armsx2-theme.patch. */
    private const val MENU_THEME_ARMSX2 = "25"

    fun dataDir(context: Context) = File(context.filesDir, "retroarch")
    fun userDir(context: Context): File =
        File(context.getExternalFilesDir(null) ?: context.filesDir, "retroarch")
    fun configFile(context: Context) = File(userDir(context), "config/retroarch.cfg")

    /** Copia los assets y enlaza los núcleos si la app se instaló o actualizó desde la última vez. */
    @Synchronized
    fun prepare(context: Context) {
        val data = dataDir(context)
        val stamp = File(data, ".armsx2-assets")
        val installed = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime.toString()
        if (!stamp.isFile || stamp.readText() != installed) {
            Log.i(TAG, "Extrayendo assets de RetroArch en $data")
            copyAssetTree(context, ASSETS_ROOT, data)
            stamp.writeText(installed)
        }
        linkCores(context, File(data, "cores"))
        writeConfig(context)
    }

    /** Los núcleos están en nativeLibraryDir (extraídos: useLegacyPackaging). RetroArch los busca
     *  en su carpeta cores/ con el nombre de su .info, así que se enlazan ahí. */
    private fun linkCores(context: Context, cores: File) {
        cores.mkdirs()
        val libDir = context.applicationInfo.nativeLibraryDir
        for (system in RetroSystem.entries) {
            val target = File(libDir, system.coreLib)
            val link = File(cores, system.coreFile)
            if (!target.isFile) {
                Log.w(TAG, "Falta el núcleo ${target.path}")
                continue
            }
            runCatching {
                val current = runCatching { Os.readlink(link.path) }.getOrNull()
                if (current != target.path) {
                    link.delete()
                    Os.symlink(target.path, link.path)
                }
            }.onFailure { Log.e(TAG, "No se pudo enlazar ${link.path}", it) }
        }
    }

    private fun writeConfig(context: Context) {
        val data = dataDir(context).path
        val user = userDir(context).path
        val cfg = configFile(context)
        // Rutas: siempre (dependen de dónde está instalada la app).
        val paths = linkedMapOf(
            "libretro_directory" to "$data/cores",
            "libretro_info_path" to "$data/info",
            "assets_directory" to "$data/assets",
            "overlay_directory" to "$data/overlays",
            "joypad_autoconfig_dir" to "$data/autoconfig",
            "rgui_config_directory" to "$user/config",
            "savefile_directory" to "$user/saves",
            "savestate_directory" to "$user/states",
            "system_directory" to "$user/system",
            "screenshot_directory" to "$user/screenshots",
            "playlist_directory" to "$user/playlists",
            "cache_directory" to "$user/temp",
            // Los assets los copia ARMSX2; la extracción propia de RetroArch volcaría todo el
            // assets/ del APK (también el de ARMSX2).
            "bundle_assets_extract_enable" to "false",
        )
        // Valores iniciales: solo si no están (el usuario puede cambiarlos en RetroArch).
        val defaults = linkedMapOf(
            "menu_driver" to "glui",
            // Tema "ARMSX2" del menú MaterialUI (lo añade retroarch-armsx2-theme.patch).
            "materialui_menu_color_theme" to MENU_THEME_ARMSX2,
            // GL: el núcleo de N64 (GLideN64) pide contexto GLES3.
            "video_driver" to "gl",
            "input_overlay_enable" to "true",
            "input_overlay" to "$data/overlays/gamepads/neo-retropad/neo-retropad.cfg",
            "input_overlay_opacity" to "0.700000",
            "config_save_on_exit" to "true",
            "savestate_auto_index" to "true",
            "menu_show_core_updater" to "true",
        )
        updateConfig(cfg, paths, overwrite = true)
        updateConfig(cfg, defaults, overwrite = false)
        // Overlay propio de cada sistema, como ajuste por núcleo de RetroArch. Una sola vez, la
        // primera vez que corre esta versión, se cambia el mando clásico de RetroArch que ponían
        // las primeras versiones por el de ARMSX2; después se respeta lo que elija el usuario
        // (en los ajustes de ARMSX2 o en el menú de RetroArch).
        val migrated = File(user, "config/.armsx2-overlay-v2")
        for (system in RetroSystem.entries) {
            val coreCfg = coreConfigFile(context, system)
            val current = readConfig(coreCfg)["input_overlay"]
            val replaceOld = !migrated.exists() && current == "$data/overlays/${system.oldOverlay}"
            updateConfig(coreCfg, mapOf("input_overlay" to "$data/overlays/${system.overlay}"), overwrite = replaceOld)
        }
        migrated.parentFile?.mkdirs()
        migrated.createNewFile()
        // Menú del juego con el estilo de ARMSX2: una sola vez también en configuraciones que ya
        // existían (traían el tema por defecto de RetroArch); después manda lo que elija el usuario.
        val menuMigrated = File(user, "config/.armsx2-menu-v1")
        if (!menuMigrated.exists()) {
            updateConfig(
                cfg,
                mapOf("menu_driver" to "glui", "materialui_menu_color_theme" to MENU_THEME_ARMSX2),
                overwrite = true,
            )
            menuMigrated.createNewFile()
        }
        listOf("saves", "states", "system", "screenshots", "playlists", "temp").forEach { File(user, it).mkdirs() }
    }

    /** Escribe claves en formato de RetroArch (clave = "valor") conservando el resto del fichero. */
    /** Claves de un .cfg de RetroArch (valores sin comillas). */
    internal fun readConfig(file: File): Map<String, String> =
        if (!file.isFile) emptyMap() else file.readLines()
            .filter { '=' in it && !it.trimStart().startsWith('#') }
            .associate { it.substringBefore('=').trim() to it.substringAfter('=').trim().trim('"') }

    internal fun updateConfig(file: File, values: Map<String, String>, overwrite: Boolean) {
        file.parentFile?.mkdirs()
        val lines = if (file.isFile) file.readLines().toMutableList() else mutableListOf()
        for ((key, value) in values) {
            val line = "$key = \"$value\""
            val index = lines.indexOfFirst { it.substringBefore('=').trim() == key }
            when {
                index < 0 -> lines += line
                overwrite -> lines[index] = line
            }
        }
        file.writeText(lines.joinToString("\n", postfix = "\n"))
    }

    private fun copyAssetTree(context: Context, path: String, dest: File) {
        val assets = context.assets
        val children = assets.list(path).orEmpty()
        if (children.isEmpty()) {
            dest.parentFile?.mkdirs()
            assets.open(path).use { input -> dest.outputStream().use { input.copyTo(it) } }
            return
        }
        dest.mkdirs()
        for (child in children) copyAssetTree(context, "$path/$child", File(dest, child))
    }

    /**
     * Copia la ROM (elegida con el selector de documentos) a la carpeta de RetroArch, que necesita
     * una ruta de fichero. Se conserva el nombre: RetroArch nombra así las partidas y los estados.
     * Si ya está con el mismo tamaño no se vuelve a copiar.
     */
    fun importRom(context: Context, uri: Uri, system: RetroSystem): File {
        val name = displayName(context, uri) ?: "rom.${system.extensions.first()}"
        val dest = File(userDir(context), "roms/${system.id}/${File(name).name}")
        val size = context.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else -1L
        } ?: -1L
        if (dest.isFile && size > 0 && dest.length() == size) return dest
        dest.parentFile?.mkdirs()
        val tmp = File(dest.path + ".part")
        context.contentResolver.openInputStream(uri)?.use { input ->
            tmp.outputStream().use { input.copyTo(it, 1 shl 20) }
        } ?: error("No se pudo abrir $uri")
        if (!tmp.renameTo(dest)) error("No se pudo guardar ${dest.path}")
        return dest
    }

    private fun displayName(context: Context, uri: Uri): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }

    /** Abre RetroArch con un juego. Sin [rom] abre el menú principal de RetroArch. */
    fun launch(context: Context, system: RetroSystem?, rom: File?) {
        prepare(context)
        val data = dataDir(context)
        val intent = Intent().setClassName(context.packageName, ACTIVITY)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .putExtra("CONFIGFILE", configFile(context).path)
            .putExtra("DATADIR", data.path)
            .putExtra("APK", context.applicationInfo.sourceDir)
            .putExtra("EXTERNAL", context.getExternalFilesDir(null)?.path ?: context.filesDir.path)
            .putExtra("IME", Settings.Secure.getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD) ?: "")
        if (system != null && rom != null) {
            intent.putExtra("LIBRETRO", File(data, "cores/${system.coreFile}").path)
            intent.putExtra("ROM", rom.path)
        }
        Log.i(TAG, "Abriendo RetroArch: ${system?.coreFile} ${rom?.path}")
        context.startActivity(intent)
    }
}
