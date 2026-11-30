package com.gtasapc.launcher.device

import android.app.ActivityManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Process

/** Instantánea del dispositivo. Es un dato puro para poder evaluarlo en tests JVM. */
data class DeviceInfo(
    val sdkInt: Int,
    val androidRelease: String,
    val manufacturer: String,
    val model: String,
    val hardware: String,
    val supportedAbis: List<String>,
    val is64BitProcess: Boolean,
    val totalRamMb: Long,
    val availRamMb: Long,
    val lowRamDevice: Boolean,
    /** Versión de OpenGL ES en formato del sistema: (major shl 16) or minor. 0 si se desconoce. */
    val glEsVersionRaw: Int,
    /** Versión de Vulkan codificada (VK_MAKE_VERSION) o null si no hay Vulkan por hardware. */
    val vulkanVersionRaw: Int?
) {
    val glEsVersionText: String
        get() = if (glEsVersionRaw == 0) "desconocida" else "${glEsVersionRaw ushr 16}.${glEsVersionRaw and 0xFFFF}"

    val vulkanVersionText: String
        get() = vulkanVersionRaw?.let { "${it ushr 22}.${(it ushr 12) and 0x3FF}" } ?: "no disponible"

    fun describe(): String = buildString {
        appendLine("Dispositivo: $manufacturer $model ($hardware)")
        appendLine("Android $androidRelease (API $sdkInt)")
        appendLine("ABIs: ${supportedAbis.joinToString()} | proceso de 64 bits: ${if (is64BitProcess) "sí" else "no"}")
        appendLine("RAM: $totalRamMb MB totales, $availRamMb MB libres${if (lowRamDevice) " (dispositivo de poca RAM)" else ""}")
        append("OpenGL ES: $glEsVersionText | Vulkan: $vulkanVersionText")
    }
}

enum class Severity { INFO, WARNING, BLOCKER }

data class CompatIssue(val code: String, val severity: Severity, val message: String)

data class CompatReport(val info: DeviceInfo, val issues: List<CompatIssue>) {
    val blockers: List<CompatIssue> get() = issues.filter { it.severity == Severity.BLOCKER }
    val warnings: List<CompatIssue> get() = issues.filter { it.severity == Severity.WARNING }
    val canProceed: Boolean get() = blockers.isEmpty()

    fun toText(): String = buildString {
        appendLine(info.describe())
        if (issues.isEmpty()) {
            append("Compatibilidad: sin incidencias")
        } else {
            appendLine("Compatibilidad:")
            issues.forEachIndexed { i, issue ->
                if (i > 0) appendLine()
                append("  [${issue.severity}] ${issue.code}: ${issue.message}")
            }
        }
    }
}

object DeviceCompat {

    /** Debe coincidir con minSdk en app/build.gradle.kts. */
    const val MIN_SDK = 24
    const val ANDROID_11_SDK = 30
    const val ARM64_ABI = "arm64-v8a"

    private const val LOW_RAM_WARNING_MB = 3000L
    private const val GLES_3_0 = 0x00030000

    fun collect(context: Context): DeviceInfo {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val mem = ActivityManager.MemoryInfo()
        am.getMemoryInfo(mem)

        val glRaw = try {
            am.deviceConfigurationInfo.reqGlEsVersion
        } catch (ignored: Throwable) {
            0
        }

        val vulkan = try {
            val features = context.packageManager.systemAvailableFeatures
            features
                ?.firstOrNull { it.name == PackageManager.FEATURE_VULKAN_HARDWARE_VERSION }
                ?.version
        } catch (ignored: Throwable) {
            null
        }

        return DeviceInfo(
            sdkInt = Build.VERSION.SDK_INT,
            androidRelease = Build.VERSION.RELEASE ?: "?",
            manufacturer = Build.MANUFACTURER ?: "?",
            model = Build.MODEL ?: "?",
            hardware = Build.HARDWARE ?: "?",
            supportedAbis = Build.SUPPORTED_ABIS?.toList() ?: emptyList(),
            is64BitProcess = Process.is64Bit(),
            totalRamMb = mem.totalMem / (1024 * 1024),
            availRamMb = mem.availMem / (1024 * 1024),
            lowRamDevice = am.isLowRamDevice,
            glEsVersionRaw = glRaw,
            vulkanVersionRaw = vulkan
        )
    }

    fun evaluate(info: DeviceInfo): CompatReport {
        val issues = ArrayList<CompatIssue>()

        if (info.sdkInt < MIN_SDK) {
            issues += CompatIssue(
                "SDK_TOO_OLD", Severity.BLOCKER,
                "Android ${info.androidRelease} (API ${info.sdkInt}) es demasiado antiguo. Se requiere API $MIN_SDK o superior."
            )
        }

        if (ARM64_ABI !in info.supportedAbis) {
            issues += CompatIssue(
                "ABI_NO_ARM64", Severity.BLOCKER,
                "El dispositivo no soporta $ARM64_ABI (ABIs: ${info.supportedAbis.joinToString()})."
            )
        } else if (!info.is64BitProcess) {
            issues += CompatIssue(
                "PROCESS_32BIT", Severity.WARNING,
                "El dispositivo es ARM64 pero esta app se ejecuta como proceso de 32 bits; un motor de 64 bits no podría cargarse."
            )
        }

        if (info.totalRamMb in 1 until LOW_RAM_WARNING_MB) {
            issues += CompatIssue(
                "RAM_LOW", Severity.WARNING,
                "RAM total de ${info.totalRamMb} MB: por debajo de ${LOW_RAM_WARNING_MB} MB el juego puede cerrarse por falta de memoria."
            )
        }

        if (info.glEsVersionRaw in 1 until GLES_3_0) {
            issues += CompatIssue(
                "GLES_OLD", Severity.WARNING,
                "OpenGL ES ${info.glEsVersionText}: se recomienda 3.0 o superior."
            )
        }

        if (info.vulkanVersionRaw == null) {
            issues += CompatIssue("VULKAN_ABSENT", Severity.INFO, "Vulkan por hardware no disponible; solo se podría usar OpenGL ES.")
        }

        if (info.sdkInt >= ANDROID_11_SDK) {
            issues += CompatIssue(
                "SCOPED_STORAGE", Severity.INFO,
                "Android 11+: el selector de carpetas (SAF) no permite elegir la raíz del almacenamiento ni Android/data; " +
                    "la ruta directa requiere el permiso 'Acceso a todos los archivos'."
            )
        }

        return CompatReport(info, issues)
    }
}
