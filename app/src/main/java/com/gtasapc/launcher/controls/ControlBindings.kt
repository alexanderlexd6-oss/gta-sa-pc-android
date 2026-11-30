package com.gtasapc.launcher.controls

import com.gtasapc.launcher.config.JsonFiles
import org.json.JSONObject
import java.io.File

/**
 * Asignación de botones de mando a acciones. Solo modela la lógica de entrada; la disposición
 * táctil en pantalla (posición/tamaño de los iconos) pertenece al diseño visual y no está aquí.
 */
data class ControlBindings(val padButtons: Map<ControlAction, PadButton>) {

    fun buttonFor(action: ControlAction): PadButton? = padButtons[action]

    fun withBinding(action: ControlAction, button: PadButton?): ControlBindings =
        copy(padButtons = if (button == null) padButtons - action else padButtons + (action to button))

    /** Acción que dispara [button] en el contexto actual, o null. */
    fun resolve(button: PadButton, context: InputContext): ControlAction? =
        padButtons.entries.firstOrNull { (a, b) -> b == button && overlaps(a.context, context) }?.key

    fun resolveKeyCode(keyCode: Int, context: InputContext): ControlAction? =
        PadButton.entries.firstOrNull { it.androidKeyCode == keyCode }?.let { resolve(it, context) }

    /** Conflictos: dos acciones con el mismo botón en contextos que se solapan. Lista vacía = válido. */
    fun validate(): List<String> {
        val problems = mutableListOf<String>()
        val entries = padButtons.entries.toList()
        for (i in entries.indices) for (j in i + 1 until entries.size) {
            val (a1, b1) = entries[i]
            val (a2, b2) = entries[j]
            if (b1 == b2 && overlaps(a1.context, a2.context)) {
                problems += "${b1.psLabel} está asignado a '${a1.labelEs}' y '${a2.labelEs}' a la vez"
            }
        }
        return problems
    }

    fun toJson(): JSONObject {
        val map = JSONObject()
        for ((a, b) in padButtons) map.put(a.id, b.name)
        return JSONObject().put("schemaVersion", 1).put("pad", map)
    }

    companion object {
        private fun overlaps(a: InputContext, b: InputContext) = a == b || a == InputContext.ANY || b == InputContext.ANY

        /** Valores de la hoja de controles aportada (insignias ○ □ ✕ △). */
        fun default() = ControlBindings(
            ControlAction.entries.mapNotNull { a -> a.defaultButton?.let { a to it } }.toMap()
        )

        fun fromJson(j: JSONObject): ControlBindings {
            val pad = j.optJSONObject("pad") ?: return default()
            val map = LinkedHashMap<ControlAction, PadButton>()
            for (key in pad.keys()) {
                val action = ControlAction.fromId(key) ?: continue
                val button = PadButton.entries.firstOrNull { it.name == pad.optString(key) } ?: continue
                map[action] = button
            }
            return ControlBindings(map)
        }
    }
}

class BindingsStore(private val file: File) {
    /** Si falta o está corrupto o tiene conflictos, devuelve los valores por defecto. */
    fun loadOrDefault(): ControlBindings {
        val loaded = JsonFiles.read(file)?.let { ControlBindings.fromJson(it) } ?: return ControlBindings.default()
        return if (loaded.validate().isEmpty()) loaded else ControlBindings.default()
    }

    fun save(bindings: ControlBindings) = JsonFiles.writeAtomic(file, bindings.toJson())
}
