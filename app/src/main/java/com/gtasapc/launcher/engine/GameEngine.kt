package com.gtasapc.launcher.engine

import android.content.Context
import com.gtasapc.launcher.config.GameConfig
import com.gtasapc.launcher.controls.ControlBindings
import com.gtasapc.launcher.storage.ResolvedAccess

enum class EngineKind { IN_PROCESS, EXTERNAL_APP }

data class EngineDescriptor(
    val id: String,
    val displayName: String,
    val version: String?,
    val apiVersion: Int,
    val kind: EngineKind,
)

/** Todo lo que el launcher entrega a un motor. */
data class LaunchRequest(
    val access: ResolvedAccess,
    val config: GameConfig,
    val bindings: ControlBindings,
)

sealed class EngineLaunchResult {
    /** El launcher entregó el control al motor. NO implica que el juego esté ejecutándose. */
    data class HandedOff(val engineName: String) : EngineLaunchResult()
    data class Failed(val reason: String, val cause: Throwable? = null) : EngineLaunchResult()
}

/**
 * Punto de conexión del motor. El launcher NO incluye ninguna implementación real: existe
 * [ExternalIntentEngine] (motor en otra app, descubierto por Intent) y [EngineRegistry.register]
 * para motores en proceso (p. ej. un módulo con librería nativa arm64) que se añadan más adelante.
 */
interface GameEngine {
    val descriptor: EngineDescriptor

    /** Problemas que impiden usar este motor con la solicitud dada (lista vacía = puede intentarse). */
    fun check(request: LaunchRequest): List<String>

    /** Debe llamarse desde el hilo principal con un contexto de Activity. */
    fun launch(context: Context, request: LaunchRequest): EngineLaunchResult
}
