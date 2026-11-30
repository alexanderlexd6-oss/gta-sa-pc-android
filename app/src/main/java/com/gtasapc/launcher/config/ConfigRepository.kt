package com.gtasapc.launcher.config

import android.content.Context
import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.core.PathManager
import org.json.JSONException
import java.io.File
import java.io.IOException

data class LoadResult(
    val config: GameConfig,
    val warnings: List<String>,
    /** true si el archivo estaba corrupto y se ha restaurado a valores por defecto. */
    val recoveredFromCorruption: Boolean
)

/** Lectura/escritura de config.json con escritura atómica y recuperación ante corrupción. */
class ConfigRepository(private val file: File) {

    constructor(context: Context) : this(PathManager(context).configFile())

    @Synchronized
    fun load(): LoadResult {
        if (!file.exists()) return LoadResult(GameConfig(), emptyList(), false)
        return try {
            val parsed = ConfigJson.parse(file.readText(Charsets.UTF_8))
            parsed.warnings.forEach { AppLog.w(TAG, "Configuración: $it") }
            LoadResult(parsed.config, parsed.warnings, false)
        } catch (e: JSONException) {
            handleCorrupt(e)
        } catch (e: IOException) {
            handleCorrupt(e)
        }
    }

    @Synchronized
    fun save(config: GameConfig) {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(ConfigJson.toJson(config), Charsets.UTF_8)
        if (!tmp.renameTo(file)) {
            // Fallback por si el renameTo falla en este sistema de archivos
            file.writeText(tmp.readText(Charsets.UTF_8), Charsets.UTF_8)
            tmp.delete()
        }
        AppLog.d(TAG, "Configuración guardada en ${file.absolutePath}")
    }

    @Synchronized
    fun update(transform: (GameConfig) -> GameConfig): GameConfig {
        val updated = transform(load().config)
        save(updated)
        return updated
    }

    private fun handleCorrupt(cause: Exception): LoadResult {
        AppLog.e(TAG, "config.json ilegible; se restaura la configuración por defecto", cause)
        try {
            val backup = File(file.parentFile, file.name + ".corrupt")
            backup.delete()
            file.renameTo(backup)
        } catch (ignored: Exception) {
        }
        return LoadResult(
            GameConfig(),
            listOf("La configuración guardada estaba dañada y se restauró (copia en config.json.corrupt)."),
            true
        )
    }

    private companion object {
        const val TAG = "ConfigRepository"
    }
}
