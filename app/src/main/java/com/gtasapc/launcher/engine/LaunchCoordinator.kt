package com.gtasapc.launcher.engine

import android.content.Context
import com.gtasapc.launcher.compat.DeviceCompat
import com.gtasapc.launcher.compat.DeviceInfo
import com.gtasapc.launcher.config.ConfigPaths
import com.gtasapc.launcher.config.ConfigStore
import com.gtasapc.launcher.controls.BindingsStore
import com.gtasapc.launcher.diagnostics.AppLog
import com.gtasapc.launcher.storage.AccessMode
import com.gtasapc.launcher.storage.GameAccessResolver
import com.gtasapc.launcher.storage.GameFolderStore
import com.gtasapc.launcher.verify.GameVerifier
import com.gtasapc.launcher.verify.VerificationReport

enum class ProblemCode { DEVICE_INCOMPATIBLE, NO_FOLDER, FOLDER_UNREADABLE, FILES_INCOMPLETE, NO_ENGINE, ENGINE_REJECTED }

data class LaunchProblem(val code: ProblemCode, val message: String)

sealed class Preflight {
    data class Blocked(val problems: List<LaunchProblem>, val report: VerificationReport?) : Preflight()
    data class Ready(val engine: GameEngine, val request: LaunchRequest, val report: VerificationReport) : Preflight()
}

sealed class LaunchOutcome {
    data class HandedOff(val engineName: String) : LaunchOutcome()
    data class Failed(val reason: String) : LaunchOutcome()
}

/**
 * Orquesta el inicio: comprueba dispositivo, carpeta, archivos y motor. Si no hay motor, devuelve
 * [Preflight.Blocked] con NO_ENGINE: nunca simula una ejecución.
 */
class LaunchCoordinator(private val context: Context) {

    /** Trabajo pesado de E/S: llamar desde un hilo de fondo. */
    fun preflight(): Preflight {
        AppLog.i("Launch", "Preflight iniciado")
        val problems = mutableListOf<LaunchProblem>()

        val device: DeviceInfo = DeviceCompat.collect(context)
        DeviceCompat.blockers(DeviceCompat.evaluate(device)).forEach {
            problems += LaunchProblem(ProblemCode.DEVICE_INCOMPATIBLE, it.message)
        }

        val store = GameFolderStore(context)
        val resolver = GameAccessResolver(context, store)
        val access = resolver.resolveSelected()
        var report: VerificationReport? = null
        if (access == null) {
            problems += LaunchProblem(ProblemCode.NO_FOLDER, "No hay carpeta de juego seleccionada")
        } else {
            report = GameVerifier().verify(access.fs)
            if (!report.isComplete) {
                problems += LaunchProblem(
                    ProblemCode.FILES_INCOMPLETE,
                    "Faltan ${report.criticalFailures.size} archivos críticos del juego",
                )
            }
        }

        val engines = EngineRegistry.discover(context)
        if (engines.isEmpty()) {
            problems += LaunchProblem(
                ProblemCode.NO_ENGINE,
                "No hay ningún motor conectado (ni en proceso ni app externa compatible instalada)",
            )
        }

        if (problems.isNotEmpty() || access == null || report == null) {
            logProblems(problems)
            return Preflight.Blocked(problems, report)
        }

        // Un motor externo solo puede usar SAF o ruta directa; uno en proceso puede usar además la copia importada.
        val request = LaunchRequest(
            access = access,
            config = ConfigStore(ConfigPaths.configFile(context)).loadOrDefault(device.totalRamBytes),
            bindings = BindingsStore(ConfigPaths.controlsFile(context)).loadOrDefault(),
        )
        val rejected = mutableListOf<LaunchProblem>()
        for (engine in engines) {
            val issues = engine.check(request)
            if (issues.isEmpty()) {
                AppLog.i("Launch", "Motor elegido: ${engine.descriptor.displayName} (modo ${request.access.mode})")
                return Preflight.Ready(engine, request, report)
            }
            issues.forEach { rejected += LaunchProblem(ProblemCode.ENGINE_REJECTED, "${engine.descriptor.displayName}: $it") }
        }
        logProblems(rejected)
        return Preflight.Blocked(rejected, report)
    }

    /** Hilo principal, con una Activity como contexto. */
    fun start(activityContext: Context, ready: Preflight.Ready): LaunchOutcome =
        when (val r = ready.engine.launch(activityContext, ready.request)) {
            is EngineLaunchResult.HandedOff -> LaunchOutcome.HandedOff(r.engineName)
            is EngineLaunchResult.Failed -> {
                AppLog.e("Launch", "Fallo al iniciar: ${r.reason}", r.cause)
                LaunchOutcome.Failed(r.reason)
            }
        }

    private fun logProblems(problems: List<LaunchProblem>) =
        problems.forEach { AppLog.w("Launch", "Bloqueado [${it.code}]: ${it.message}") }
}
