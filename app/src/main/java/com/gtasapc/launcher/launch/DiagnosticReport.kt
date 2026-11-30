package com.gtasapc.launcher.launch

import android.content.Context
import com.gtasapc.launcher.BuildConfig
import com.gtasapc.launcher.config.ConfigJson
import com.gtasapc.launcher.config.ConfigRepository
import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.core.PathManager
import com.gtasapc.launcher.device.DeviceCompat
import com.gtasapc.launcher.storage.StorageAccess
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Informe de texto con todo lo útil para diagnosticar un problema (se comparte desde la pantalla de registros). */
object DiagnosticReport {

    private const val MAX_CRASH_CHARS = 20_000

    fun build(context: Context): String {
        val paths = PathManager(context)
        val configRepo = ConfigRepository(context)
        val loaded = configRepo.load()
        val compat = DeviceCompat.evaluate(DeviceCompat.collect(context))
        val stamp = SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(Date())

        return buildString {
            appendLine("=== GTA SA PC Android – Informe de diagnóstico ===")
            appendLine("Generado: $stamp")
            appendLine("Launcher: ${BuildConfig.VERSION_NAME} (código ${BuildConfig.VERSION_CODE})")
            appendLine()

            appendLine("--- Dispositivo y compatibilidad ---")
            appendLine(compat.toText())
            appendLine()

            appendLine("--- Almacenamiento ---")
            appendLine("Acceso a todos los archivos / lectura: ${StorageAccess.hasAllFilesAccess(context)}")
            val persisted = context.contentResolver.persistedUriPermissions
            appendLine("Permisos SAF persistentes: ${persisted.size}")
            persisted.forEach { appendLine("  - ${it.uri} (lectura=${it.isReadPermission})") }
            appendLine("Destinos de importación: ${paths.importTargets().joinToString { it.absolutePath }}")
            appendLine()

            appendLine("--- Motores ---")
            val engines = EngineLocator.discover(context)
            if (engines.isEmpty()) appendLine("Ninguno detectado.") else engines.forEach {
                appendLine("  - ${it.descriptor.id} (${it.descriptor.kind}) ${it.descriptor.displayName}")
            }
            appendLine()

            appendLine("--- Configuración ---")
            loaded.warnings.forEach { appendLine("AVISO: $it") }
            appendLine(ConfigJson.toJson(loaded.config))
            appendLine()

            appendLine("--- Última verificación de archivos ---")
            val ver = paths.lastVerificationFile()
            appendLine(if (ver.exists()) ver.readText() else "(todavía no se ha verificado)")
            appendLine()

            val crashes = paths.crashFiles()
            appendLine("--- Último cierre inesperado ---")
            if (crashes.isEmpty()) {
                appendLine("(ninguno registrado)")
            } else {
                appendLine(crashes.last().readText().take(MAX_CRASH_CHARS))
            }
            appendLine()

            appendLine("--- Registro (últimos 64 KB) ---")
            append(AppLog.readTail())
        }
    }

    /** Escribe el informe en cache/exports para compartirlo con FileProvider. */
    fun writeToExportFile(context: Context): File {
        val dir = PathManager(context).exportsDir()
        dir.mkdirs()
        dir.listFiles()?.forEach { if (it.name.startsWith("diagnostico_")) it.delete() }
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val file = File(dir, "diagnostico_$stamp.txt")
        file.writeText(build(context), Charsets.UTF_8)
        return file
    }
}
