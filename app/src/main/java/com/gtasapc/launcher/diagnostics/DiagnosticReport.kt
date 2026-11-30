package com.gtasapc.launcher.diagnostics

import android.content.Context
import android.os.Build
import android.os.Environment
import android.os.StatFs
import com.gtasapc.launcher.BuildConfig
import com.gtasapc.launcher.compat.DeviceCompat
import com.gtasapc.launcher.config.ConfigPaths
import com.gtasapc.launcher.config.ConfigStore
import com.gtasapc.launcher.controls.BindingsStore
import com.gtasapc.launcher.engine.EngineRegistry
import com.gtasapc.launcher.storage.GameAccessResolver
import com.gtasapc.launcher.storage.GameFolderStore
import com.gtasapc.launcher.storage.ImportLocation
import com.gtasapc.launcher.verify.VerificationReport
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Informe de texto para soporte: dispositivo, compatibilidad, almacenamiento, verificación, motores y registro. */
object DiagnosticReport {

    fun build(context: Context, lastVerification: VerificationReport?): String = buildString {
        val device = DeviceCompat.collect(context)
        val store = GameFolderStore(context)
        val resolver = GameAccessResolver(context, store)

        appendLine("=== GTA SA PC Android - diagnóstico ===")
        appendLine("Generado: " + SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(Date()))
        appendLine("Launcher: ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE}) ${BuildConfig.BUILD_TYPE}")
        appendLine()
        appendLine("--- Dispositivo ---")
        appendLine("${device.manufacturer} ${device.model} (${device.hardware})")
        appendLine("Android ${device.androidRelease} (API ${device.sdkInt})  Parche: ${Build.VERSION.SECURITY_PATCH}")
        appendLine("ABIs: ${device.supportedAbis}  ARM64=${device.supportsArm64}  proceso64=${device.processIs64Bit}")
        appendLine("RAM total: ${device.totalRamMb} MB  libre ahora: ${device.availRamBytes / (1024 * 1024)} MB")
        appendLine("OpenGL ES: ${device.glEsVersionText}  Vulkan: ${device.vulkanVersionText}")
        appendLine()
        appendLine("--- Compatibilidad ---")
        DeviceCompat.evaluate(device).forEach { appendLine("[${it.severity}] ${it.code}: ${it.message}") }
        appendLine()
        appendLine("--- Almacenamiento ---")
        val folder = store.load()
        appendLine("Carpeta seleccionada: ${folder?.treeUri ?: "ninguna"}  subcarpeta='${folder?.rootSubPath ?: ""}'")
        appendLine("Permisos SAF persistentes: ${context.contentResolver.persistedUriPermissions.size}")
        appendLine("Acceso a todos los archivos: ${resolver.hasAllFilesAccess()}")
        val access = resolver.resolveSelected()
        appendLine("Modo de acceso efectivo: ${access?.mode ?: "n/a"}  ruta=${access?.path ?: "-"}")
        val imported = ImportLocation.dir(context)
        appendLine("Copia importada: ${if (ImportLocation.isComplete(imported)) "completa" else "no"} en $imported")
        appendLine("Espacio libre (app): ${freeMb(imported)} MB   (almacenamiento compartido: ${freeMb(Environment.getExternalStorageDirectory())} MB)")
        appendLine()
        appendLine("--- Verificación ---")
        appendLine(lastVerification?.toText() ?: "Aún no se ha verificado en esta sesión")
        appendLine()
        appendLine("--- Configuración ---")
        appendLine(ConfigStore(ConfigPaths.configFile(context)).loadOrDefault(device.totalRamBytes).toJson().toString(2))
        val problems = BindingsStore(ConfigPaths.controlsFile(context)).loadOrDefault().validate()
        appendLine("Conflictos de controles: ${if (problems.isEmpty()) "ninguno" else problems.joinToString("; ")}")
        appendLine()
        appendLine("--- Motores ---")
        val engines = EngineRegistry.discover(context)
        if (engines.isEmpty()) appendLine("Ninguno conectado")
        engines.forEach { appendLine("${it.descriptor.displayName} id=${it.descriptor.id} v=${it.descriptor.version} api=${it.descriptor.apiVersion} ${it.descriptor.kind}") }
        appendLine()
        appendLine("--- Registro (final) ---")
        appendLine(AppLog.readTail(15_000))
    }

    /** Guarda el informe en caché y devuelve el archivo (compartible vía FileProvider). */
    fun writeToCache(context: Context, text: String): File {
        val dir = File(context.cacheDir, "diagnostics").apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val name = "diagnostico-" + SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date()) + ".txt"
        return File(dir, name).also { it.writeText(text) }
    }

    private fun freeMb(path: File): Long = try {
        var p: File? = path
        while (p != null && !p.exists()) p = p.parentFile
        if (p == null) -1 else StatFs(p.path).availableBytes / (1024 * 1024)
    } catch (ignored: Exception) {
        -1
    }
}
