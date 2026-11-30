package com.gtasapc.launcher.core

import android.content.Context
import android.os.Environment
import androidx.core.content.ContextCompat
import java.io.File
import java.io.IOException

/**
 * Punto único para las rutas del propio launcher y utilidades de rutas seguras.
 * Todo lo que escribe el launcher vive en directorios privados de la app.
 */
class PathManager(private val context: Context) {

    fun logsDir(): File = File(context.filesDir, "logs")

    fun configFile(): File = File(context.filesDir, "config.json")

    /** Carpeta donde se escribe el payload que se entrega al motor (diagnóstico). */
    fun engineWorkDir(): File = File(context.filesDir, "engine_work")

    fun lastVerificationFile(): File = File(context.filesDir, "last_verification.txt")

    /** Archivos temporales a compartir mediante FileProvider (ver res/xml/file_paths.xml). */
    fun exportsDir(): File = File(context.cacheDir, "exports")

    fun crashFiles(): List<File> =
        logsDir().listFiles { f -> f.isFile && f.name.startsWith("crash_") }
            ?.sortedBy { it.name }
            ?: emptyList()

    /**
     * Destinos posibles para importar el juego: el directorio externo propio de la app
     * en cada volumen montado (almacenamiento interno y, si existe, tarjeta SD).
     * No requieren ningún permiso. OJO: Android los borra al desinstalar la app.
     */
    fun importTargets(): List<File> =
        ContextCompat.getExternalFilesDirs(context, null)
            .filterNotNull()
            .filter { Environment.getExternalStorageState(it) == Environment.MEDIA_MOUNTED }
            .map { File(it, "game") }

    companion object {
        /** Devuelve el nombre si es seguro como segmento de ruta; null si no. */
        fun sanitizeSegment(name: String): String? {
            if (name.isEmpty() || name == "." || name == "..") return null
            if (name.indexOf('/') >= 0 || name.indexOf('\\') >= 0 || name.indexOf('\u0000') >= 0) return null
            return name
        }

        /**
         * Resuelve [relative] dentro de [base] y garantiza que el resultado no escapa de [base]
         * (protección frente a "..", enlaces simbólicos y nombres maliciosos).
         */
        fun safeResolve(base: File, relative: String): File? {
            val segments = relative.split('/', '\\').filter { it.isNotEmpty() && it != "." }
            if (segments.any { it == ".." || it.indexOf('\u0000') >= 0 }) return null
            return try {
                var current = base
                for (s in segments) current = File(current, s)
                val canonicalBase = base.canonicalFile
                val canonical = current.canonicalFile
                if (canonical == canonicalBase || canonical.path.startsWith(canonicalBase.path + File.separator)) {
                    current
                } else {
                    null
                }
            } catch (e: IOException) {
                null
            }
        }
    }
}
