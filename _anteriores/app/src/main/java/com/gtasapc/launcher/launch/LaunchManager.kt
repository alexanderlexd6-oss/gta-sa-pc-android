package com.gtasapc.launcher.launch

import android.app.Activity
import com.gtasapc.launcher.BuildConfig
import com.gtasapc.launcher.config.ConfigRepository
import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.core.PathManager
import com.gtasapc.launcher.device.DeviceCompat
import com.gtasapc.launcher.storage.GameAccess
import com.gtasapc.launcher.storage.GameNode
import com.gtasapc.launcher.storage.GameVerifier
import com.gtasapc.launcher.storage.GameAccessResolver
import com.gtasapc.launcher.storage.OpenResult
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

sealed class LaunchOutcome {
    /** Alguna comprobación previa falló. No se llamó a ningún motor. */
    data class Blocked(val reasons: List<String>) : LaunchOutcome()

    /** Todo está listo, pero no hay ningún motor instalado ni registrado. */
    object NoEngine : LaunchOutcome()

    data class NeedsEngineSelection(val candidates: List<EngineDescriptor>) : LaunchOutcome()

    /**
     * Se entregó la petición al motor sin errores. El launcher no puede saber si el juego
     * arranca o se ejecuta: eso es responsabilidad del motor.
     */
    data class HandedOff(val engineId: String, val payloadFile: File) : LaunchOutcome()

    data class Failed(val message: String, val cause: Throwable? = null) : LaunchOutcome()
}

/**
 * Orquesta el inicio: dispositivo → acceso a archivos → verificación → motor → payload → entrega.
 * Se detiene en la primera etapa que falla y lo dice; nunca simula que el juego se ejecuta.
 */
class LaunchManager(
    private val activity: Activity,
    private val configRepo: ConfigRepository
) {

    suspend fun launch(): LaunchOutcome {
        AppLog.i(TAG, "Inicio solicitado")
        val config = configRepo.load().config

        // 1. Dispositivo
        val device = DeviceCompat.collect(activity)
        val compat = DeviceCompat.evaluate(device)
        if (!compat.canProceed) {
            val reasons = compat.blockers.map { it.message }
            AppLog.w(TAG, "Bloqueado por compatibilidad: $reasons")
            return LaunchOutcome.Blocked(reasons)
        }

        // 2. Acceso a los archivos del juego
        val opened = withContext(Dispatchers.IO) { GameAccessResolver.open(activity, config.storage) }
        val ok = when (opened) {
            is OpenResult.Error -> {
                AppLog.w(TAG, "Bloqueado por acceso a archivos: ${opened.message}")
                return LaunchOutcome.Blocked(listOf(opened.message))
            }
            is OpenResult.Ok -> opened
        }
        val root: GameNode = ok.root
        val access: GameAccess = ok.access

        // 3. Verificación de archivos
        val report = GameVerifier.create(activity).verify(root, config.diagnostics.hashKeyFiles)
        try {
            PathManager(activity).lastVerificationFile().writeText(report.toText())
        } catch (e: Exception) {
            AppLog.w(TAG, "No se pudo guardar el informe de verificación", e)
        }
        if (!report.isComplete) {
            val reasons = if (report.accessError != null) {
                listOf(report.accessError)
            } else {
                listOf("Faltan ${report.missingRequired.size} archivos requeridos del juego (consulta el informe de verificación).")
            }
            AppLog.w(TAG, "Bloqueado por verificación: ${report.summaryLine()}")
            return LaunchOutcome.Blocked(reasons)
        }

        // 4. Motor
        val engines = EngineLocator.discover(activity)
        val engine = when (val selection = EngineLocator.select(engines, config.engine)) {
            is EngineSelection.Selected -> selection.engine
            EngineSelection.None -> {
                AppLog.w(TAG, "No hay ningún motor instalado ni registrado")
                return LaunchOutcome.NoEngine
            }
            is EngineSelection.Ambiguous -> return LaunchOutcome.NeedsEngineSelection(selection.candidates)
            is EngineSelection.NotFound ->
                return LaunchOutcome.Blocked(listOf("El motor configurado (${selection.requestedId}) no está disponible."))
        }

        if (!engine.supports(access.mode)) {
            return LaunchOutcome.Blocked(
                listOf("El motor '${engine.descriptor.displayName}' no puede usar el modo de acceso ${access.mode}. Cambia el modo en el launcher.")
            )
        }
        val abis = engine.descriptor.supportedAbis
        if (abis.isNotEmpty() && DeviceCompat.ARM64_ABI !in abis) {
            return LaunchOutcome.Blocked(listOf("El motor '${engine.descriptor.displayName}' no declara soporte para ${DeviceCompat.ARM64_ABI}."))
        }

        // 5. Payload (queda en disco para diagnóstico)
        val request = LaunchRequest(
            config = config,
            access = access,
            device = device,
            verification = report,
            launcherVersion = BuildConfig.VERSION_NAME,
            createdAtMillis = System.currentTimeMillis()
        )
        val payloadFile = try {
            withContext(Dispatchers.IO) {
                val dir = PathManager(activity).engineWorkDir()
                dir.mkdirs()
                File(dir, "launch_request.json").also { it.writeText(LaunchPayload.toJson(request)) }
            }
        } catch (e: Exception) {
            AppLog.e(TAG, "No se pudo escribir el payload", e)
            return LaunchOutcome.Failed("No se pudo preparar la petición para el motor: ${e.message}", e)
        }

        // 6. Entrega al motor (hilo principal)
        AppLog.i(TAG, "Entregando al motor ${engine.descriptor.id} (modo ${access.mode})")
        val outcome = withContext(Dispatchers.Main) {
            try {
                engine.launch(activity, request, payloadFile)
            } catch (e: Exception) {
                EngineLaunchOutcome.Failed("El motor lanzó una excepción: ${e.message}", e)
            }
        }
        return when (outcome) {
            is EngineLaunchOutcome.HandedOff -> {
                AppLog.i(TAG, "Petición entregada a ${engine.descriptor.id}")
                LaunchOutcome.HandedOff(engine.descriptor.id, payloadFile)
            }
            is EngineLaunchOutcome.Failed -> {
                AppLog.e(TAG, "Fallo al entregar al motor: ${outcome.message}", outcome.cause)
                LaunchOutcome.Failed(outcome.message, outcome.cause)
            }
        }
    }

    private companion object {
        const val TAG = "LaunchManager"
    }
}
