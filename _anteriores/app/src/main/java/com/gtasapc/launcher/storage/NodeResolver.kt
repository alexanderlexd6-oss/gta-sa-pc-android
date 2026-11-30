package com.gtasapc.launcher.storage

/**
 * Resuelve rutas relativas ("data/gta.dat") dentro de un árbol de [GameNode] ignorando
 * mayúsculas/minúsculas. Importante porque el juego viene de Windows ("GTA3.IMG", "Data/")
 * y Android distingue mayúsculas. Cachea los listados (en SAF cada listado es una consulta).
 */
class NodeResolver(private val root: GameNode) {

    data class Resolved(val node: GameNode, val actualPath: String)

    private val cache = HashMap<String, List<GameNode>>()

    /** Errores de lectura encontrados al listar carpetas (para el informe de diagnóstico). */
    val errors: MutableList<String> = ArrayList()

    fun children(dir: GameNode): List<GameNode> = cache.getOrPut(dir.path) {
        try {
            dir.listChildren()
        } catch (e: Exception) {
            errors += "No se pudo listar '${dir.name}': ${e.message}"
            emptyList()
        }
    }

    /** Devuelve el nodo y la ruta con las mayúsculas reales, o null si no existe o la ruta es insegura. */
    fun find(relativePath: String): Resolved? {
        val segments = relativePath.split('/', '\\').filter { it.isNotEmpty() && it != "." }
        if (segments.any { it == ".." }) return null
        var current: GameNode = root
        val actual = ArrayList<String>(segments.size)
        for (segment in segments) {
            if (!current.isDirectory) return null
            val kids = children(current)
            val next = kids.firstOrNull { it.name == segment }
                ?: kids.firstOrNull { it.name.equals(segment, ignoreCase = true) }
                ?: return null
            actual += next.name
            current = next
        }
        return Resolved(current, actual.joinToString("/"))
    }
}
