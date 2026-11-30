package com.gtasapc.launcher.engine

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import androidx.core.content.edit
import com.gtasapc.launcher.diagnostics.AppLog

/** Guarda qué app instalada hace de motor (elegida por el usuario). */
class EngineStore(context: Context) {
    private val prefs: SharedPreferences = context.getSharedPreferences("engine", Context.MODE_PRIVATE)

    var chosenPackage: String?
        get() = prefs.getString("chosen_package", null)
        set(value) = prefs.edit { if (value == null) remove("chosen_package") else putString("chosen_package", value) }
}

/**
 * Motor = cualquier app instalada elegida por el usuario (p. ej. SanAndreasUnity). El launcher NO le pasa
 * datos: solo verifica la carpeta y abre la app, que pide la ruta del juego por su cuenta.
 */
class ChosenAppEngine private constructor(
    private val appContext: Context,
    private val packageName: String,
    override val descriptor: EngineDescriptor,
) : GameEngine {

    private fun launchIntent(): Intent? = appContext.packageManager.getLaunchIntentForPackage(packageName)

    override fun check(request: LaunchRequest): List<String> =
        if (launchIntent() == null) listOf("La app '${descriptor.displayName}' ya no está instalada o no se puede abrir") else emptyList()

    override fun launch(context: Context, request: LaunchRequest): EngineLaunchResult {
        val intent = launchIntent() ?: return EngineLaunchResult.Failed("No se pudo abrir $packageName")
        return try {
            context.startActivity(intent)
            AppLog.i("Engine", "Abierta la app de motor ${descriptor.displayName} ($packageName)")
            EngineLaunchResult.HandedOff(descriptor.displayName)
        } catch (e: ActivityNotFoundException) {
            EngineLaunchResult.Failed("No se pudo abrir la app: ${e.message}", e)
        } catch (e: SecurityException) {
            EngineLaunchResult.Failed("Android rechazó abrir la app: ${e.message}", e)
        }
    }

    companion object {
        fun create(context: Context): ChosenAppEngine? {
            val pkg = EngineStore(context).chosenPackage ?: return null
            val pm = context.packageManager
            return try {
                val label = pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString()
                val version = pm.getPackageInfo(pkg, 0).versionName
                ChosenAppEngine(
                    context.applicationContext, pkg,
                    EngineDescriptor(pkg, label, version, apiVersion = 0, kind = EngineKind.EXTERNAL_APP),
                )
            } catch (ignored: PackageManager.NameNotFoundException) {
                AppLog.w("Engine", "La app de motor elegida ($pkg) no está instalada")
                null
            }
        }
    }
}
