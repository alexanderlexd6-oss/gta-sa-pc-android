package com.gtasapc.launcher.storage

import com.gtasapc.launcher.core.AppLog

data class RootDetection(
    val found: Boolean,
    /** Ruta relativa a la carpeta elegida donde está el juego ("" si es la propia carpeta). */
    val subPath: String,
    val node: GameNode?,
    val notes: List<String>
)

/**
 * La persona puede elegir la carpeta del juego, su carpeta padre (p. ej. "Descargas") o
 * incluso una subcarpeta. Esto localiza la raíz real buscando hasta [maxDepth] niveles.
 * Una carpeta se considera raíz del juego si contiene data/gta.dat o gta_sa.exe.
 */
object RootDetector {

    private const val TAG = "RootDetector"
    private val MARKERS = listOf("data/gta.dat", "gta_sa.exe")
    private const val MAX_LISTINGS = 300

    fun isGameRoot(node: GameNode): Boolean {
        if (!node.isDirectory) return false
        val resolver = NodeResolver(node)
        return MARKERS.any { marker ->
            val r = resolver.find(marker)
            r != null && !r.node.isDirectory
        }
    }

    fun detect(chosen: GameNode, maxDepth: Int = 2): RootDetection {
        val notes = ArrayList<String>()
        if (isGameRoot(chosen)) {
            notes += "La carpeta elegida es la raíz del juego."
            return RootDetection(true, "", chosen, notes)
        }

        // Búsqueda en anchura por subcarpetas
        var level: List<Pair<GameNode, String>> = listOf(chosen to "")
        var listings = 0
        for (depth in 1..maxDepth) {
            val next = ArrayList<Pair<GameNode, String>>()
            for ((dir, prefix) in level) {
                if (listings++ >= MAX_LISTINGS) {
                    notes += "Búsqueda interrumpida: demasiadas carpetas."
                    return RootDetection(false, "", null, notes)
                }
                val kids = try {
                    dir.listChildren()
                } catch (e: Exception) {
                    notes += "No se pudo listar '${dir.name}': ${e.message}"
                    continue
                }
                for (kid in kids) {
                    if (!kid.isDirectory) continue
                    val sub = if (prefix.isEmpty()) kid.name else "$prefix/${kid.name}"
                    if (isGameRoot(kid)) {
                        notes += "Raíz del juego encontrada en la subcarpeta '$sub'."
                        AppLog.i(TAG, notes.last())
                        return RootDetection(true, sub, kid, notes)
                    }
                    next += kid to sub
                }
            }
            level = next
        }
        notes += "No se encontró data/gta.dat ni gta_sa.exe en la carpeta elegida ni hasta $maxDepth niveles por debajo."
        return RootDetection(false, "", null, notes)
    }
}
