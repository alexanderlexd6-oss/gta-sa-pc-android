package com.gtasapc.launcher.controls

import android.view.KeyEvent

/** En qué situación del juego tiene sentido la acción (el mismo botón puede significar cosas distintas). */
enum class InputContext { ON_FOOT, VEHICLE, ANY }

/** Botones de mando con el mapeo estándar de Android para mandos PlayStation/Xbox (A=✕, B=○, X=□, Y=△). */
enum class PadButton(val androidKeyCode: Int, val psLabel: String) {
    CROSS(KeyEvent.KEYCODE_BUTTON_A, "✕"),
    CIRCLE(KeyEvent.KEYCODE_BUTTON_B, "○"),
    SQUARE(KeyEvent.KEYCODE_BUTTON_X, "□"),
    TRIANGLE(KeyEvent.KEYCODE_BUTTON_Y, "△"),
}

/**
 * Las 20 acciones de la hoja de controles (docs/controles_referencia.png), en el mismo orden.
 * [defaultButton] sale de las insignias de la hoja. El [context] es una interpretación razonable
 * (p. ej. ✕ = Correr a pie y ✕ = Acelerar en vehículo) que se puede ajustar.
 */
enum class ControlAction(
    val id: String,
    val labelEs: String,
    val context: InputContext,
    val defaultButton: PadButton? = null,
) {
    DISPARAR("shoot", "Disparar", InputContext.ON_FOOT, PadButton.CIRCLE),
    GOLPE("punch", "Golpe", InputContext.ON_FOOT),
    APUNTAR("aim", "Apuntar", InputContext.ON_FOOT),
    SALTAR("jump", "Saltar", InputContext.ON_FOOT, PadButton.SQUARE),
    AGACHARSE("crouch", "Agacharse", InputContext.ON_FOOT),
    CORRER("sprint", "Correr", InputContext.ON_FOOT, PadButton.CROSS),
    ENTRAR("enter_vehicle", "Entrar", InputContext.ON_FOOT, PadButton.TRIANGLE),
    ARMA("weapon", "Arma", InputContext.ON_FOOT),
    RECARGAR("reload", "Recargar", InputContext.ON_FOOT),
    ACELERAR("accelerate", "Acelerar", InputContext.VEHICLE, PadButton.CROSS),
    FRENAR("brake", "Frenar", InputContext.VEHICLE, PadButton.SQUARE),
    IZQUIERDA("left", "Izquierda", InputContext.ANY),
    DERECHA("right", "Derecha", InputContext.ANY),
    FRENO_MANO("handbrake", "Freno de mano", InputContext.VEHICLE),
    CLAXON("horn", "Claxon", InputContext.VEHICLE),
    SALIR("exit_vehicle", "Salir", InputContext.VEHICLE, PadButton.TRIANGLE),
    RADIO("radio", "Radio", InputContext.VEHICLE),
    CAMARA("camera", "Cámara", InputContext.ANY),
    PAUSA("pause", "Pausa", InputContext.ANY),
    MAPA("map", "Mapa", InputContext.ANY);

    companion object {
        fun fromId(id: String): ControlAction? = entries.firstOrNull { it.id == id }
    }
}
