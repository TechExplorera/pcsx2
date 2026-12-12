// SPDX-License-Identifier: GPL-3.0+
package com.armsx2.retro

import android.content.Context
import androidx.core.content.edit
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder

/**
 * Portadas de juegos de SNES y N64 desde los repositorios libretro-thumbnails (las mismas que usa
 * RetroArch), servidas por raw.githubusercontent.com (thumbnails.libretro.com está vacío).
 *
 * Las portadas llevan el nombre No-Intro ("Breath of Fire II (USA).png") y los ficheros del usuario
 * casi nunca ("Breath of Fire 2.smc"). Por eso se descarga una vez la lista de portadas de cada
 * sistema (API de GitHub, dos peticiones; se guarda 30 días) y se busca la que coincide al
 * normalizar los nombres: sin región ni etiquetas, números romanos como cifras, sin signos.
 * Si la lista no se puede bajar, se prueban unas cuantas variantes de región por HEAD.
 * El resultado (URL o que no hay) se guarda por juego.
 * Necesita revisarse con más juegos: nombres con errores o traducidos no tendrán portada.
 */
object RetroCovers {
    private const val RAW = "https://raw.githubusercontent.com/libretro-thumbnails"
    private const val API = "https://api.github.com/repos/libretro-thumbnails"
    private const val PREFS = "armsx2_retro_covers"
    private const val NONE = "-"
    private const val INDEX_MAX_AGE_MS = 30L * 24 * 3600 * 1000
    private val REGIONS = listOf("", " (USA)", " (USA, Europe)", " (Europe)", " (World)", " (Japan)", " (Spain)")
    /** Preferencia de región cuando varias portadas coinciden. */
    private val REGION_ORDER = listOf("usa", "world", "europe", "spain", "japan")
    private val ROMAN = mapOf("ii" to "2", "iii" to "3", "iv" to "4", "v" to "5", "vi" to "6", "vii" to "7", "viii" to "8", "ix" to "9")

    private fun repo(system: RetroSystem) = when (system) {
        RetroSystem.SNES -> "Nintendo_-_Super_Nintendo_Entertainment_System"
        RetroSystem.N64 -> "Nintendo_-_Nintendo_64"
    }

    private fun rawUrl(system: RetroSystem, name: String): String {
        val enc = URLEncoder.encode("$name.png", "UTF-8").replace("+", "%20")
        return "$RAW/${repo(system)}/master/Named_Boxarts/$enc"
    }

    /** Nombre para comparar: minúsculas, sin (región) ni [etiquetas], romanos a cifras, sin signos ni "the". */
    internal fun normalize(name: String): String =
        name.lowercase()
            .replace(Regex("""\([^)]*\)|\[[^\]]*]"""), " ")
            .replace("&", " and ")
            .replace("'", "")
            .split(Regex("""[^a-z0-9]+"""))
            .filter { it.isNotEmpty() && it != "the" }
            .joinToString(" ") { ROMAN[it] ?: it }

    /** La portada de [names] que mejor corresponde a [fileStem], o null. */
    internal fun bestMatch(fileStem: String, names: List<String>): String? {
        val key = normalize(fileStem)
        if (key.isEmpty()) return null
        val exact = names.filter { normalize(it) == key }
        // Sin coincidencia exacta: el fichero puede no llevar el subtítulo ("Zelda" frente a
        // "Legend of Zelda, The - A Link to the Past" no; "Chrono Trigger" frente a
        // "Chrono Trigger - ..." sí). Solo si el nombre del fichero tiene al menos dos palabras.
        val candidates = exact.ifEmpty {
            if (' ' in key) names.filter { normalize(it).startsWith("$key ") } else emptyList()
        }
        if (candidates.isEmpty()) return null
        fun rank(n: String): Int {
            val tags = Regex("""\(([^)]*)\)""").findAll(n).joinToString(" ") { it.groupValues[1].lowercase() }
            val region = REGION_ORDER.indexOfFirst { it in tags }.let { if (it < 0) REGION_ORDER.size else it }
            // Las variantes (Beta), (Proto), (Rev 1)... después.
            val extra = if (Regex("""beta|proto|demo|sample|rev|virtual console|hack""").containsMatchIn(tags)) 10 else 0
            return region + extra
        }
        return candidates.minWith(compareBy({ rank(it) }, { it.length }))
    }

    private fun get(url: String): String? = runCatching {
        (URL(url).openConnection() as HttpURLConnection).run {
            connectTimeout = 8000
            readTimeout = 15000
            setRequestProperty("Accept", "application/vnd.github+json")
            setRequestProperty("User-Agent", "ARMSX2")
            try {
                if (responseCode == 200) inputStream.bufferedReader().readText() else null
            } finally { disconnect() }
        }
    }.getOrNull()

    /** Nombres (sin .png) de Named_Boxarts del sistema; de la caché si es reciente. */
    private fun index(context: Context, system: RetroSystem): List<String>? {
        val file = File(context.filesDir, "retroarch-covers/${system.id}.txt")
        if (file.isFile && System.currentTimeMillis() - file.lastModified() < INDEX_MAX_AGE_MS) {
            return file.readLines().filter { it.isNotBlank() }
        }
        val root = get("$API/${repo(system)}/git/trees/master")?.let(::JSONObject)
        val sha = root?.optJSONArray("tree")?.let { tree ->
            (0 until tree.length()).map { tree.getJSONObject(it) }
                .firstOrNull { it.optString("path") == "Named_Boxarts" }?.optString("sha")
        }
        val names = sha?.let { get("$API/${repo(system)}/git/trees/$it") }?.let(::JSONObject)
            ?.optJSONArray("tree")?.let { tree ->
                (0 until tree.length()).map { tree.getJSONObject(it).optString("path") }
                    .filter { it.endsWith(".png") }.map { it.removeSuffix(".png") }
            }
        if (names.isNullOrEmpty()) {
            // Sin red o sin cuota de la API: lo que hubiera, aunque sea viejo.
            return if (file.isFile) file.readLines().filter { it.isNotBlank() } else null
        }
        file.parentFile?.mkdirs()
        file.writeText(names.joinToString("\n"))
        return names
    }

    @Volatile private var indexes = emptyMap<RetroSystem, List<String>>()

    private fun cachedIndex(context: Context, system: RetroSystem): List<String>? =
        indexes[system] ?: synchronized(this) {
            indexes[system] ?: index(context, system)?.also { indexes = indexes + (system to it) }
        }

    /** URL ya conocida (null si nunca se buscó; "" si se buscó y no hay portada). */
    fun cached(context: Context, system: RetroSystem, fileStem: String): String? =
        context.getSharedPreferences(PREFS, 0).getString("${system.id}/$fileStem", null)
            ?.let { if (it == NONE) "" else it }

    /** Busca la portada (hilo de E/S). Devuelve la URL o null. */
    fun resolve(context: Context, system: RetroSystem, fileStem: String): String? {
        cached(context, system, fileStem)?.let { return it.ifEmpty { null } }
        val names = cachedIndex(context, system)
        val found: String?
        val definitive: Boolean
        if (names != null) {
            found = bestMatch(fileStem, names)?.let { rawUrl(system, it) }
            definitive = true
        } else {
            val r = probe(system, fileStem)
            found = r.first
            definitive = r.second
        }
        // Sin red no se guarda nada: se volverá a intentar la próxima vez.
        if (definitive || found != null) {
            context.getSharedPreferences(PREFS, 0).edit { putString("${system.id}/$fileStem", found ?: NONE) }
        }
        return found
    }

    /** Sin lista: prueba el nombre con varias regiones. (url, si la respuesta es fiable). */
    private fun probe(system: RetroSystem, fileStem: String): Pair<String?, Boolean> {
        val base = fileStem.replace(Regex("""\s*\[[^\]]*]"""), "").replace(Regex("""[&*/:`<>?\\|"]"""), "_").trim()
        val stem = base.substringBefore('(').trim()
        val candidates = (listOf(base) + REGIONS.map { stem + it }).distinct()
        for (name in candidates) {
            val u = rawUrl(system, name)
            val code = runCatching {
                (URL(u).openConnection() as HttpURLConnection).run {
                    requestMethod = "HEAD"
                    connectTimeout = 6000
                    readTimeout = 6000
                    try { responseCode } finally { disconnect() }
                }
            }.getOrElse { return null to false }
            if (code == 200) return u to true
        }
        return null to true
    }

    /** Olvida las búsquedas fallidas (para "Buscar de nuevo" tras renombrar ficheros). */
    fun forgetMisses(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, 0)
        prefs.edit { prefs.all.filterValues { it == NONE }.keys.forEach(::remove) }
    }
}
