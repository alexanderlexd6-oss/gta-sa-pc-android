package com.gtasapc.launcher.launch

import android.app.Activity
import com.gtasapc.launcher.config.GameConfig
import com.gtasapc.launcher.config.StorageMode
import com.gtasapc.launcher.device.DeviceInfo
import com.gtasapc.launcher.storage.GameAccess
import com.gtasapc.launcher.storage.VerificationReport
import java.io.File

/**
 * Contrato entre el launcher y un motor. El launcher NO incluye ningún motor: define
 * cómo se descubre y cómo se le entrega el juego. Ver docs/ENGINE_CONTRACT.md.
 */
object EngineContract {
    /** Versión del contrato; sube si cambia el formato del payload o los extras. */
    const val API_VERSION = 1

    /** Acción que debe declarar la activity de un motor externo para ser descubierta. */
    const val ACTION_LAUNCH = "com.gtasapc.engine.LAUNCH"

    const val EXTRA_API_VERSION = "com.gtasapc.extra.API_VERSION"

    /** JSON completo de la petición (ver [LaunchPayload]). */
    const val EXTRA_REQUEST_JSON = "com.gtasapc.extra.REQUEST_JSON"

    /** Solo en modo DIRECT_PATH: ruta absoluta de la raíz del juego. */
    const val EXTRA_GAME_ROOT_PATH = "com.gtasapc.extra.GAME_ROOT_PATH"

    /** Solo en modo SAF: subcarpeta dentro del árbol concedido en Intent.data. */
    const val EXTRA_GAME_SUBPATH = "com.gtasapc.extra.GAME_SUBPATH"
}

enum class EngineKind { IN_PROCESS, EXTERNAL_APP }

data class EngineDescriptor(
    val id: String,
    val displayName: String,
    val kind: EngineKind,
    val packageName: String? = null,
    /** ABIs que el motor declara soportar; vacío = no declarado. */
    val supportedAbis: List<String> = emptyList()
)

/** Todo lo necesario para que un motor arranque. */
data class LaunchRequest(
    val config: GameConfig,
    val access: GameAccess,
    val device: DeviceInfo,
    val verification: VerificationReport,
    val launcherVersion: String,
    val createdAtMillis: Long
)

sealed class EngineLaunchOutcome {
    /** La llamada al motor se realizó sin error. NO significa que el juego esté ejecutándose. */
    object HandedOff : EngineLaunchOutcome()

    data class Failed(val message: String, val cause: Throwable? = null) : EngineLaunchOutcome()
}

interface EngineBridge {
    val descriptor: EngineDescriptor

    /** Modos de acceso a los archivos que este motor puede usar. */
    fun supports(mode: StorageMode): Boolean

    /** Entrega la petición al motor. Se llama en el hilo principal. */
    fun launch(activity: Activity, request: LaunchRequest, payloadFile: File): EngineLaunchOutcome
}
