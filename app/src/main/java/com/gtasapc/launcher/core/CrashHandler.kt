package com.gtasapc.launcher.core

import android.content.Context
import com.gtasapc.launcher.device.DeviceCompat
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Captura excepciones no controladas, las guarda en logs/crash_*.txt (con resumen del
 * dispositivo) y cede el control al manejador anterior del sistema.
 */
object CrashHandler {

    private const val MAX_CRASH_FILES = 5
    private var installed = false

    fun install(context: Context) {
        if (installed) return
        installed = true
        val app = context.applicationContext
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            try {
                AppLog.e("Crash", "Excepción no controlada en el hilo '${thread.name}'", error)
                writeCrashFile(app, thread, error)
            } catch (ignored: Throwable) {
                // Nunca lanzar desde el manejador de fallos
            }
            previous?.uncaughtException(thread, error)
        }
    }

    private fun writeCrashFile(context: Context, thread: Thread, error: Throwable) {
        val paths = PathManager(context)
        val dir = paths.logsDir()
        dir.mkdirs()
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val file = File(dir, "crash_$stamp.txt")
        val device = try {
            DeviceCompat.collect(context).describe()
        } catch (ignored: Throwable) {
            "(no se pudo obtener información del dispositivo)"
        }
        file.writeText(
            buildString {
                appendLine("Cierre inesperado: $stamp")
                appendLine("Hilo: ${thread.name}")
                appendLine()
                appendLine(device)
                appendLine()
                appendLine(AppLog.stackTrace(error))
            }
        )
        paths.crashFiles().dropLast(MAX_CRASH_FILES).forEach { it.delete() }
    }
}
