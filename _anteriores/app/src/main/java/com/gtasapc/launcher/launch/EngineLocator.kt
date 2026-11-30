package com.gtasapc.launcher.launch

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import com.gtasapc.launcher.config.EngineConfig
import com.gtasapc.launcher.config.StorageMode
import com.gtasapc.launcher.core.AppLog
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

/**
 * Registro de motores integrados en la propia app. Está VACÍO: el launcher no trae motor.
 * Un motor integrado se registra con EngineRegistry.register(...) (p. ej. desde LauncherApp).
 */
object EngineRegistry {
    private val engines = CopyOnWriteArrayList<EngineBridge>()

    fun register(engine: EngineBridge) {
        if (engines.none { it.descriptor.id == engine.descriptor.id }) engines += engine
    }

    fun inProcessEngines(): List<EngineBridge> = engines.toList()
}

/** Motor en otra app que declara la acción [EngineContract.ACTION_LAUNCH]. */
class ExternalAppEngine(
    private val packageName: String,
    private val activityName: String,
    label: String
) : EngineBridge {

    override val descriptor = EngineDescriptor(
        id = "app:$packageName",
        displayName = label,
        kind = EngineKind.EXTERNAL_APP,
        packageName = packageName
    )

    // Una app externa no puede leer el directorio privado de esta app (Android 11), así que IMPORTED no sirve.
    override fun supports(mode: StorageMode): Boolean =
        mode == StorageMode.SAF || mode == StorageMode.DIRECT_PATH

    override fun launch(activity: Activity, request: LaunchRequest, payloadFile: File): EngineLaunchOutcome {
        val intent = Intent(EngineContract.ACTION_LAUNCH).apply {
            component = ComponentName(packageName, activityName)
            putExtra(EngineContract.EXTRA_API_VERSION, EngineContract.API_VERSION)
            putExtra(EngineContract.EXTRA_REQUEST_JSON, LaunchPayload.toJson(request))
            putExtra(EngineContract.EXTRA_GAME_SUBPATH, request.access.subPath)
        }

        when (request.access.mode) {
            StorageMode.SAF -> {
                val uri = Uri.parse(request.access.treeUri ?: return EngineLaunchOutcome.Failed("Falta el URI de la carpeta."))
                intent.data = uri
                intent.clipData = ClipData.newRawUri("game_root", uri)
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            }
            StorageMode.DIRECT_PATH -> {
                intent.putExtra(
                    EngineContract.EXTRA_GAME_ROOT_PATH,
                    request.access.rootPath ?: return EngineLaunchOutcome.Failed("Falta la ruta de la carpeta.")
                )
            }
            else -> return EngineLaunchOutcome.Failed("Modo de acceso no soportado por motores externos: ${request.access.mode}")
        }

        return try {
            activity.startActivity(intent)
            EngineLaunchOutcome.HandedOff
        } catch (e: ActivityNotFoundException) {
            EngineLaunchOutcome.Failed("No se encontró la actividad del motor ($packageName/$activityName).", e)
        } catch (e: SecurityException) {
            EngineLaunchOutcome.Failed("El sistema rechazó el inicio del motor: ${e.message}", e)
        }
    }
}

sealed class EngineSelection {
    data class Selected(val engine: EngineBridge) : EngineSelection()
    object None : EngineSelection()
    data class Ambiguous(val candidates: List<EngineDescriptor>) : EngineSelection()
    data class NotFound(val requestedId: String) : EngineSelection()
}

object EngineLocator {

    private const val TAG = "EngineLocator"

    /** Motores registrados en la app + apps instaladas que responden a la acción del contrato. */
    fun discover(context: Context): List<EngineBridge> {
        val found = ArrayList<EngineBridge>(EngineRegistry.inProcessEngines())
        try {
            val pm = context.packageManager
            val matches = pm.queryIntentActivities(Intent(EngineContract.ACTION_LAUNCH), 0)
            for (info in matches) {
                val ai = info.activityInfo ?: continue
                if (ai.packageName == context.packageName) continue
                val label = try {
                    info.loadLabel(pm).toString()
                } catch (ignored: Exception) {
                    ai.packageName
                }
                found += ExternalAppEngine(ai.packageName, ai.name, label)
            }
        } catch (e: Exception) {
            AppLog.w(TAG, "No se pudo consultar motores externos", e)
        }
        AppLog.d(TAG, "Motores detectados: ${found.map { it.descriptor.id }}")
        return found
    }

    fun select(engines: List<EngineBridge>, config: EngineConfig): EngineSelection {
        val wanted = config.engineId
        if (wanted != null) {
            val match = engines.firstOrNull { it.descriptor.id == wanted }
            return if (match != null) EngineSelection.Selected(match) else EngineSelection.NotFound(wanted)
        }
        return when (engines.size) {
            0 -> EngineSelection.None
            1 -> EngineSelection.Selected(engines.first())
            else -> EngineSelection.Ambiguous(engines.map { it.descriptor })
        }
    }
}
