package com.gtasapc.launcher.diagnostics

import android.content.Context
import android.util.Log
import java.io.File
import java.io.FileWriter
import java.io.IOException
import java.io.PrintWriter
import java.io.StringWriter
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Registro de diagnóstico a archivo con rotación (launcher.log, .1, .2) + Logcat.
 * Seguro para usar desde cualquier hilo. Si no se llama a [init] (p. ej. en tests) solo escribe en Logcat.
 */
object AppLog {
    enum class Level(val letter: Char) { DEBUG('D'), INFO('I'), WARN('W'), ERROR('E') }

    private const val MAX_FILE_BYTES = 1_000_000L
    private const val FILE_NAME = "launcher.log"
    private val TIME_FORMAT: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss.SSS")

    @Volatile private var logDir: File? = null
    private val executor = Executors.newSingleThreadExecutor { r -> Thread(r, "applog").apply { isDaemon = true } }

    fun init(context: Context) {
        val dir = (context.getExternalFilesDir("logs") ?: File(context.filesDir, "logs"))
        if (!dir.exists() && !dir.mkdirs()) {
            Log.w("AppLog", "No se pudo crear el directorio de logs: $dir")
            return
        }
        logDir = dir
    }

    fun logFile(): File? = logDir?.let { File(it, FILE_NAME) }

    fun d(tag: String, msg: String) = log(Level.DEBUG, tag, msg, null)
    fun i(tag: String, msg: String) = log(Level.INFO, tag, msg, null)
    fun w(tag: String, msg: String, t: Throwable? = null) = log(Level.WARN, tag, msg, t)
    fun e(tag: String, msg: String, t: Throwable? = null) = log(Level.ERROR, tag, msg, t)

    fun log(level: Level, tag: String, msg: String, t: Throwable?) {
        when (level) {
            Level.DEBUG -> Log.d(tag, msg, t)
            Level.INFO -> Log.i(tag, msg, t)
            Level.WARN -> Log.w(tag, msg, t)
            Level.ERROR -> Log.e(tag, msg, t)
        }
        val dir = logDir ?: return
        val line = buildString {
            append(LocalDateTime.now().format(TIME_FORMAT)).append(' ')
            append(level.letter).append('/').append(tag).append(": ").append(msg).append('\n')
            if (t != null) append(stackTrace(t))
        }
        try {
            executor.execute { write(dir, line) }
        } catch (ignored: Exception) {
            // executor cerrado: ignorar
        }
    }

    /** Espera a que se escriban las líneas pendientes (usado por el manejador de fallos). */
    fun flushBlocking(timeoutMs: Long = 2000) {
        try {
            executor.submit { }.get(timeoutMs, TimeUnit.MILLISECONDS)
        } catch (ignored: Exception) {
        }
    }

    /** Últimos [maxChars] caracteres del registro actual (para mostrar o adjuntar al diagnóstico). */
    fun readTail(maxChars: Int = 20_000): String {
        flushBlocking()
        val f = logFile() ?: return "(registro a archivo no inicializado)"
        if (!f.isFile) return "(registro vacío)"
        return try {
            val text = f.readText()
            if (text.length <= maxChars) text else "...\n" + text.takeLast(maxChars)
        } catch (e: IOException) {
            "(no se pudo leer el registro: ${e.message})"
        }
    }

    private fun write(dir: File, line: String) {
        try {
            val file = File(dir, FILE_NAME)
            if (file.length() > MAX_FILE_BYTES) rotate(dir)
            FileWriter(file, true).use { it.write(line) }
        } catch (e: IOException) {
            Log.w("AppLog", "No se pudo escribir en el registro", e)
        }
    }

    private fun rotate(dir: File) {
        File(dir, "$FILE_NAME.2").delete()
        File(dir, "$FILE_NAME.1").renameTo(File(dir, "$FILE_NAME.2"))
        File(dir, FILE_NAME).renameTo(File(dir, "$FILE_NAME.1"))
    }

    private fun stackTrace(t: Throwable): String {
        val sw = StringWriter()
        t.printStackTrace(PrintWriter(sw))
        return sw.toString()
    }
}
