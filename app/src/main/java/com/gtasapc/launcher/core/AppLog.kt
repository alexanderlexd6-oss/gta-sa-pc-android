package com.gtasapc.launcher.core

import android.content.Context
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream
import java.io.PrintWriter
import java.io.RandomAccessFile
import java.io.StringWriter
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Registro de diagnóstico: escribe en Logcat y en un archivo con rotación
 * (launcher.log, launcher.log.1 ... .3, 1 MB cada uno). Seguro entre hilos y
 * pensado para sobrevivir a un cierre inesperado (cada línea se vuelca al disco).
 */
object AppLog {

    enum class Level(val letter: Char) { VERBOSE('V'), DEBUG('D'), INFO('I'), WARN('W'), ERROR('E') }

    private const val FILE_NAME = "launcher.log"
    private const val MAX_FILE_BYTES = 1_000_000L
    private const val MAX_ROTATED = 3

    @Volatile
    var minLevel: Level = Level.INFO

    private val lock = Any()
    private var dir: File? = null
    private var stream: OutputStream? = null
    private var written = 0L
    private val dateFormat = SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US)

    fun init(context: Context) {
        synchronized(lock) {
            if (dir != null) return
            val d = PathManager(context).logsDir()
            d.mkdirs()
            dir = d
            openLocked()
        }
    }

    val logFile: File?
        get() = synchronized(lock) { dir?.let { File(it, FILE_NAME) } }

    fun v(tag: String, msg: String) = log(Level.VERBOSE, tag, msg, null)
    fun d(tag: String, msg: String) = log(Level.DEBUG, tag, msg, null)
    fun i(tag: String, msg: String, t: Throwable? = null) = log(Level.INFO, tag, msg, t)
    fun w(tag: String, msg: String, t: Throwable? = null) = log(Level.WARN, tag, msg, t)
    fun e(tag: String, msg: String, t: Throwable? = null) = log(Level.ERROR, tag, msg, t)

    fun log(level: Level, tag: String, msg: String, t: Throwable?) {
        if (level.ordinal < minLevel.ordinal) return
        val text = if (t == null) msg else msg + "\n" + stackTrace(t)
        try {
            when (level) {
                Level.VERBOSE -> Log.v(tag, text)
                Level.DEBUG -> Log.d(tag, text)
                Level.INFO -> Log.i(tag, text)
                Level.WARN -> Log.w(tag, text)
                Level.ERROR -> Log.e(tag, text)
            }
        } catch (ignored: Throwable) {
            // Tests JVM sin android.jar real
        }
        synchronized(lock) { writeLocked(level, tag, text) }
    }

    /** Últimos [maxBytes] del archivo de registro actual. */
    fun readTail(maxBytes: Int = 64 * 1024): String {
        val f = logFile ?: return ""
        if (!f.exists()) return ""
        return try {
            RandomAccessFile(f, "r").use { raf ->
                val len = raf.length()
                val start = maxOf(0L, len - maxBytes)
                raf.seek(start)
                val buf = ByteArray((len - start).toInt())
                raf.readFully(buf)
                var text = String(buf, Charsets.UTF_8)
                if (start > 0) text = text.substringAfter('\n', text)
                text
            }
        } catch (e: IOException) {
            ""
        }
    }

    fun clear() {
        synchronized(lock) {
            closeLocked()
            val d = dir ?: return
            d.listFiles { f -> f.name.startsWith(FILE_NAME) }?.forEach { it.delete() }
            openLocked()
        }
    }

    fun stackTrace(t: Throwable): String {
        val sw = StringWriter()
        PrintWriter(sw).use { t.printStackTrace(it) }
        return sw.toString().trimEnd()
    }

    // ---- internos (siempre con 'lock' tomado) ----

    private fun openLocked() {
        val d = dir ?: return
        try {
            d.mkdirs()
            val f = File(d, FILE_NAME)
            written = if (f.exists()) f.length() else 0L
            stream = FileOutputStream(f, true)
        } catch (e: IOException) {
            stream = null
            try {
                Log.e("AppLog", "No se pudo abrir el archivo de registro", e)
            } catch (ignored: Throwable) {
            }
        }
    }

    private fun closeLocked() {
        try {
            stream?.close()
        } catch (ignored: IOException) {
        }
        stream = null
    }

    private fun rotateLocked() {
        val d = dir ?: return
        closeLocked()
        File(d, "$FILE_NAME.$MAX_ROTATED").delete()
        for (i in MAX_ROTATED - 1 downTo 1) {
            File(d, "$FILE_NAME.$i").renameTo(File(d, "$FILE_NAME.${i + 1}"))
        }
        File(d, FILE_NAME).renameTo(File(d, "$FILE_NAME.1"))
        openLocked()
    }

    private fun writeLocked(level: Level, tag: String, text: String) {
        if (stream == null) return
        val line = dateFormat.format(Date()) + " " + level.letter + "/" + tag + ": " + text + "\n"
        val bytes = line.toByteArray(Charsets.UTF_8)
        try {
            if (written + bytes.size > MAX_FILE_BYTES) rotateLocked()
            val s = stream ?: return
            s.write(bytes)
            s.flush()
            written += bytes.size
        } catch (ignored: IOException) {
            // Un fallo de registro nunca debe tumbar la app
        }
    }
}
