package com.gtasapc.launcher.config

import com.gtasapc.launcher.diagnostics.AppLog
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** Lectura/escritura atómica de JSON. Un archivo corrupto se aparta como *.corrupt-<fecha> y se registra. */
object JsonFiles {
    fun read(file: File): JSONObject? {
        if (!file.isFile) return null
        return try {
            JSONObject(file.readText())
        } catch (e: Exception) {
            if (e !is JSONException && e !is IOException) throw e
            val backup = File(file.parentFile, file.name + ".corrupt-" + System.currentTimeMillis())
            AppLog.e("JsonFiles", "Archivo corrupto ${file.name}; se guarda copia en ${backup.name}", e)
            file.renameTo(backup)
            null
        }
    }

    @Throws(IOException::class)
    fun writeAtomic(file: File, json: JSONObject) {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(json.toString(2))
        if (!tmp.renameTo(file)) {
            file.delete()
            if (!tmp.renameTo(file)) throw IOException("No se pudo reemplazar ${file.name}")
        }
    }
}

internal inline fun <reified E : Enum<E>> JSONObject.optEnum(key: String, default: E): E =
    enumValues<E>().firstOrNull { it.name == optString(key, "") } ?: default
