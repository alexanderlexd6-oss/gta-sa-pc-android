package com.gtasapc.launcher.storage

import java.io.IOException
import java.io.InputStream

data class FsEntry(val name: String, val isDirectory: Boolean, val size: Long)

/**
 * Vista de solo lectura de una carpeta de juego. Las rutas son relativas, con '/' (o '\'), y se resuelven
 * sin distinguir mayúsculas/minúsculas (los archivos vienen de Windows). "" es la raíz.
 * Implementaciones: [DirectGameFs] (java.io.File), [SafGameFs] (Storage Access Framework), [PrefixedGameFs].
 */
interface GameFs {
    val description: String
    fun stat(path: String): FsEntry?
    /** Hijos de un directorio, o null si no existe / no es directorio / no se puede leer. */
    fun list(path: String): List<FsEntry>?
    fun open(path: String): InputStream?
}

object GamePaths {
    fun split(path: String): List<String> = path.split('/', '\\').filter { it.isNotEmpty() }
    fun join(vararg parts: String): String = parts.flatMap { split(it) }.joinToString("/")
}

/** Lee hasta [count] bytes del inicio de un archivo. */
fun GameFs.readHead(path: String, count: Int): ByteArray? = try {
    open(path)?.use { s ->
        val buf = ByteArray(count)
        var n = 0
        while (n < count) {
            val r = s.read(buf, n, count - n)
            if (r < 0) break
            n += r
        }
        buf.copyOf(n)
    }
} catch (ignored: IOException) {
    null
}
