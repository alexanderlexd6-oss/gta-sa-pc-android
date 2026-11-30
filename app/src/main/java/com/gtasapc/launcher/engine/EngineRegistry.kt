package com.gtasapc.launcher.engine

import android.content.Context
import java.util.concurrent.CopyOnWriteArrayList

object EngineRegistry {
    private val inProcess = CopyOnWriteArrayList<GameEngine>()

    /** Registro de motores en proceso (llamar al inicio de la app, p. ej. desde LauncherApp). */
    fun register(engine: GameEngine) {
        inProcess.addIfAbsent(engine)
    }

    fun discover(context: Context): List<GameEngine> =
        listOfNotNull<GameEngine>(ChosenAppEngine.create(context)) + inProcess.toList() + ExternalIntentEngine.discover(context)
}
