package com.gtasapc.launcher.verify

import com.gtasapc.launcher.storage.GamePaths
import com.gtasapc.launcher.storage.GameFs

/** Busca dónde está realmente el juego si el usuario eligió una carpeta padre. */
object GameRootFinder {
    const val EXE_NAME = "gta_sa.exe"

    /**
     * Búsqueda en anchura de [EXE_NAME] hasta [maxDepth] niveles, con un tope de listados
     * ([maxListings]) para no recorrer carpetas enormes por SAF.
     * @return subruta relativa de la raíz del juego ("" si es la propia carpeta) o null si no aparece.
     */
    fun find(fs: GameFs, maxDepth: Int = 2, maxListings: Int = 200): String? {
        val queue = ArrayDeque<Pair<String, Int>>()
        queue.add("" to 0)
        var listings = 0
        while (queue.isNotEmpty()) {
            val (path, depth) = queue.removeFirst()
            val exe = fs.stat(GamePaths.join(path, EXE_NAME))
            if (exe != null && !exe.isDirectory) return path
            if (depth >= maxDepth || listings >= maxListings) continue
            listings++
            fs.list(path)?.filter { it.isDirectory }?.forEach {
                queue.add(GamePaths.join(path, it.name) to depth + 1)
            }
        }
        return null
    }
}
