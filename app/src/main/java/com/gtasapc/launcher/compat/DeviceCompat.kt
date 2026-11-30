package com.gtasapc.launcher.compat

import android.app.ActivityManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Process

data class DeviceInfo(
    val manufacturer: String,
    val model: String,
    val hardware: String,
    val sdkInt: Int,
    val androidRelease: String,
    val supportedAbis: List<String>,
    val supports64Bit: Boolean,
    val supportsArm64: Boolean,
    val processIs64Bit: Boolean,
    val totalRamBytes: Long,
    val availRamBytes: Long,
    /** Versión de OpenGL ES declarada por el dispositivo, p. ej. 0x00030002. */
    val glEsVersionRaw: Int,
    /** Versión de Vulkan (VK_MAKE_VERSION) o 0 si no hay soporte declarado. */
    val vulkanVersionRaw: Int,
) {
    val glEsVersionText: String get() = "${glEsVersionRaw shr 16}.${glEsVersionRaw and 0xffff}"
    val vulkanVersionText: String
        get() = if (vulkanVersionRaw == 0) "no" else "${vulkanVersionRaw shr 22}.${(vulkanVersionRaw shr 12) and 0x3ff}"
    val totalRamMb: Long get() = totalRamBytes / (1024 * 1024)
}

enum class CompatSeverity { INFO, WARN, BLOCKER }

data class CompatIssue(val severity: CompatSeverity, val code: String, val message: String)

object DeviceCompat {
    const val MIN_SDK = 30

    fun collect(context: Context): DeviceInfo {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val mem = ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }
        val pm = context.packageManager
        val vulkan = pm.systemAvailableFeatures
            .firstOrNull { it.name == PackageManager.FEATURE_VULKAN_HARDWARE_VERSION }?.version ?: 0
        return DeviceInfo(
            manufacturer = Build.MANUFACTURER,
            model = Build.MODEL,
            hardware = Build.HARDWARE,
            sdkInt = Build.VERSION.SDK_INT,
            androidRelease = Build.VERSION.RELEASE,
            supportedAbis = Build.SUPPORTED_ABIS.toList(),
            supports64Bit = Build.SUPPORTED_64_BIT_ABIS.isNotEmpty(),
            supportsArm64 = Build.SUPPORTED_64_BIT_ABIS.contains("arm64-v8a"),
            processIs64Bit = Process.is64Bit(),
            totalRamBytes = mem.totalMem,
            availRamBytes = mem.availMem,
            glEsVersionRaw = am.deviceConfigurationInfo.reqGlEsVersion,
            vulkanVersionRaw = vulkan,
        )
    }

    /** Lógica pura (testeable): decide qué avisos o bloqueos produce un dispositivo. */
    fun evaluate(info: DeviceInfo): List<CompatIssue> {
        val out = mutableListOf<CompatIssue>()
        if (!info.supportsArm64) {
            out += CompatIssue(CompatSeverity.BLOCKER, "NO_ARM64", "El dispositivo no soporta ARM64 (arm64-v8a). ABIs: ${info.supportedAbis}")
        }
        if (info.sdkInt < MIN_SDK) {
            out += CompatIssue(CompatSeverity.BLOCKER, "SDK_TOO_OLD", "Se requiere Android 11 (API 30) o superior; este es API ${info.sdkInt}")
        }
        if (info.sdkInt == 30) {
            out += CompatIssue(
                CompatSeverity.INFO, "ANDROID_11_STORAGE",
                "Android 11: el selector de carpetas no permite elegir la raíz del almacenamiento, la carpeta Download en sí ni Android/data (sí sus subcarpetas). " +
                    "Coloca el juego en una carpeta propia (p. ej. /sdcard/GTASA)."
            )
        }
        if (info.totalRamMb < 3000) {
            out += CompatIssue(CompatSeverity.WARN, "LOW_RAM", "RAM total ${info.totalRamMb} MB: por debajo de lo razonable para este juego")
        } else if (info.totalRamMb < 4600) {
            out += CompatIssue(CompatSeverity.INFO, "RAM_4GB", "RAM total ${info.totalRamMb} MB: se aplicará un perfil de memoria conservador por defecto")
        }
        if (info.glEsVersionRaw < 0x00030000) {
            out += CompatIssue(CompatSeverity.WARN, "NO_GLES3", "OpenGL ES ${info.glEsVersionText}: se esperaba 3.0 o superior")
        }
        if (info.vulkanVersionRaw == 0) {
            out += CompatIssue(CompatSeverity.INFO, "NO_VULKAN", "El dispositivo no declara soporte Vulkan")
        }
        if (!info.processIs64Bit) {
            out += CompatIssue(CompatSeverity.WARN, "PROCESS_32BIT", "El proceso de la app se ejecuta en 32 bits")
        }
        return out
    }

    fun blockers(issues: List<CompatIssue>) = issues.filter { it.severity == CompatSeverity.BLOCKER }
}
