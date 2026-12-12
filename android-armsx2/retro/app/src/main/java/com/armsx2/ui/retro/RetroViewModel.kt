// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.ui.retro

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.edit
import androidx.documentfile.provider.DocumentFile
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.armsx2.i18n.I18n
import com.armsx2.retro.RetroCovers
import com.armsx2.retro.RetroLauncher
import com.armsx2.retro.RetroSettings
import com.armsx2.retro.RetroSystem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

data class RetroRom(val name: String, val uri: Uri, val system: RetroSystem, val size: Long, val modified: Long)

enum class RetroLayout { Grid, List }

enum class RetroSort { Name, System, Size, Recent }

data class RetroUiState(
    val folder: Uri? = null,
    val roms: List<RetroRom> = emptyList(),
    val scanning: Boolean = false,
    val query: String = "",
    /** null = todos los sistemas. */
    val system: RetroSystem? = null,
    val layout: RetroLayout = RetroLayout.Grid,
    val sort: RetroSort = RetroSort.Name,
    /** Nombre del juego que se está copiando para abrirlo, o null. */
    val opening: String? = null,
    val error: String? = null,
) {
    /** Lo que se ve: filtrado por sistema y búsqueda, y ordenado. */
    val visible: List<RetroRom>
        get() {
            val q = query.trim()
            val filtered = roms.filter { (system == null || it.system == system) && (q.isEmpty() || it.name.contains(q, ignoreCase = true)) }
            return when (sort) {
                RetroSort.Name -> filtered.sortedBy { it.name.lowercase() }
                RetroSort.System -> filtered.sortedWith(compareBy({ it.system.ordinal }, { it.name.lowercase() }))
                RetroSort.Size -> filtered.sortedByDescending { it.size }
                RetroSort.Recent -> filtered.sortedByDescending { it.modified }
            }
        }
}

/** La carpeta de ROMs (elegida con el selector de Android), lo que hay dentro y sus portadas. */
class RetroViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("armsx2_retro", 0)
    val state = mutableStateOf(
        RetroUiState(
            folder = prefs.getString(KEY_FOLDER, null)?.let(Uri::parse),
            layout = runCatching { RetroLayout.valueOf(prefs.getString(KEY_LAYOUT, null)!!) }.getOrDefault(RetroLayout.Grid),
            sort = runCatching { RetroSort.valueOf(prefs.getString(KEY_SORT, null)!!) }.getOrDefault(RetroSort.Name),
        ),
    )
    val settings = mutableStateOf(RetroSettings())

    /** Portada por ROM (clave: uri): URL, "" si no hay, o ausente mientras se busca. */
    val covers = mutableStateMapOf<String, String>()
    private val coverLookups = Semaphore(4)
    private val requested = HashSet<String>()

    init {
        rescan()
        viewModelScope.launch { settings.value = withContext(Dispatchers.IO) { RetroSettings.load(app) } }
    }

    fun setFolder(uri: Uri) {
        val app = getApplication<Application>()
        runCatching {
            app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        prefs.edit { putString(KEY_FOLDER, uri.toString()) }
        state.value = state.value.copy(folder = uri)
        rescan()
    }

    fun setQuery(q: String) { state.value = state.value.copy(query = q) }

    fun setSystem(system: RetroSystem?) { state.value = state.value.copy(system = system) }

    fun toggleLayout() {
        val next = if (state.value.layout == RetroLayout.Grid) RetroLayout.List else RetroLayout.Grid
        prefs.edit { putString(KEY_LAYOUT, next.name) }
        state.value = state.value.copy(layout = next)
    }

    fun setSort(sort: RetroSort) {
        prefs.edit { putString(KEY_SORT, sort.name) }
        state.value = state.value.copy(sort = sort)
    }

    fun rescan() {
        val folder = state.value.folder ?: return
        state.value = state.value.copy(scanning = true, error = null)
        viewModelScope.launch {
            val found = withContext(Dispatchers.IO) {
                RetroCovers.forgetMisses(getApplication())
                runCatching { scan(folder) }
            }
            requested.clear()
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
                out += RetroRom(name.substringBeforeLast('.'), file.uri, system, file.length(), file.lastModified())
            }
        }
        walk(root, 0)
        return out
    }

    /** Pide la portada de [rom] la primera vez que se dibuja su tarjeta. */
    fun requestCover(rom: RetroRom) {
        val key = rom.uri.toString()
        if (key in covers || !requested.add(key)) return
        val app = getApplication<Application>()
        RetroCovers.cached(app, rom.system, rom.name)?.let { covers[key] = it; return }
        viewModelScope.launch {
            val url = coverLookups.withPermit {
                withContext(Dispatchers.IO) { RetroCovers.resolve(app, rom.system, rom.name) }
            }
            covers[key] = url.orEmpty()
        }
    }

    fun updateSettings(change: (RetroSettings) -> RetroSettings) {
        val next = change(settings.value)
        settings.value = next
        val app = getApplication<Application>()
        viewModelScope.launch(Dispatchers.IO) {
            runCatching { RetroSettings.save(app, next) }
                .onFailure { withContext(Dispatchers.Main) { showError(I18n.get("retro.error.prepare").format(it.message ?: "")) } }
        }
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
        const val KEY_LAYOUT = "layout"
        const val KEY_SORT = "sort"
        const val MAX_DEPTH = 3
        const val MAX_ROMS = 5000
    }
}
