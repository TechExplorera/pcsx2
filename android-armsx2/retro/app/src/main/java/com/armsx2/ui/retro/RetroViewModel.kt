// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.ui.retro

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.edit
import androidx.documentfile.provider.DocumentFile
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.armsx2.i18n.I18n
import com.armsx2.retro.RetroLauncher
import com.armsx2.retro.RetroSystem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

data class RetroRom(val name: String, val uri: Uri, val system: RetroSystem, val size: Long)

data class RetroUiState(
    val folder: Uri? = null,
    val roms: List<RetroRom> = emptyList(),
    val scanning: Boolean = false,
    /** Nombre del juego que se está copiando para abrirlo, o null. */
    val opening: String? = null,
    val error: String? = null,
)

/** La carpeta de ROMs (elegida con el selector de Android) y lo que hay dentro, por sistema. */
class RetroViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("armsx2_retro", 0)
    val state = mutableStateOf(RetroUiState(folder = prefs.getString(KEY_FOLDER, null)?.let(Uri::parse)))

    init { rescan() }

    fun setFolder(uri: Uri) {
        val app = getApplication<Application>()
        runCatching {
            app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        prefs.edit { putString(KEY_FOLDER, uri.toString()) }
        state.value = state.value.copy(folder = uri)
        rescan()
    }

    fun rescan() {
        val folder = state.value.folder ?: return
        state.value = state.value.copy(scanning = true, error = null)
        viewModelScope.launch {
            val found = withContext(Dispatchers.IO) {
                runCatching { scan(folder) }
            }
            state.value = state.value.copy(
                scanning = false,
                roms = found.getOrDefault(emptyList()),
                error = found.exceptionOrNull()?.let { I18n.get("retro.error.folder").format(it.message ?: "") },
            )
        }
    }

    private fun scan(folder: Uri): List<RetroRom> {
        val root = DocumentFile.fromTreeUri(getApplication(), folder) ?: return emptyList()
        val out = mutableListOf<RetroRom>()
        fun walk(dir: DocumentFile, depth: Int) {
            for (file in dir.listFiles()) {
                if (out.size >= MAX_ROMS) return
                if (file.isDirectory) {
                    if (depth < MAX_DEPTH) walk(file, depth + 1)
                    continue
                }
                val name = file.name ?: continue
                val system = RetroSystem.forFile(name) ?: continue
                out += RetroRom(name.substringBeforeLast('.'), file.uri, system, file.length())
            }
        }
        walk(root, 0)
        return out.sortedWith(compareBy({ it.system.ordinal }, { it.name.lowercase() }))
    }

    fun play(rom: RetroRom) {
        if (state.value.opening != null) return
        val app = getApplication<Application>()
        state.value = state.value.copy(opening = rom.name, error = null)
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    RetroLauncher.prepare(app)
                    RetroLauncher.importRom(app, rom.uri, rom.system)
                }
            }
            state.value = state.value.copy(opening = null)
            result.onSuccess { file -> RetroLauncher.launch(app, rom.system, file) }
                .onFailure { state.value = state.value.copy(error = I18n.get("retro.error.open").format(rom.name, it.message ?: "")) }
        }
    }

    /** El menú principal de RetroArch, sin juego (ajustes, descargar otros núcleos, etc.). */
    fun openRetroArch() {
        val app = getApplication<Application>()
        viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) { runCatching { RetroLauncher.prepare(app) } }
            ok.onSuccess { RetroLauncher.launch(app, null, null) }
                .onFailure { state.value = state.value.copy(error = I18n.get("retro.error.prepare").format(it.message ?: "")) }
        }
    }

    fun showError(message: String) { state.value = state.value.copy(error = message) }

    fun dismissError() { state.value = state.value.copy(error = null) }

    private companion object {
        const val KEY_FOLDER = "romFolder"
        const val MAX_DEPTH = 3
        const val MAX_ROMS = 5000
    }
}
