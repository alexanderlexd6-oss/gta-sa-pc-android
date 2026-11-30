package com.gtasapc.launcher.storage

import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream

/** Acceso por ruta real. Resuelve nombres sin distinguir mayúsculas (el FS de Android sí las distingue). */
class DirectGameFs(private val root: File) : GameFs {
    override val description: String get() = root.absolutePath

    private fun resolve(path: String): File? {
        var cur = root
        for (part in GamePaths.split(path)) {
            if (part == ".") continue
            if (part == "..") return null
            if (!cur.isDirectory) return null
            val kids = cur.listFiles() ?: return null
            cur = kids.firstOrNull { it.name == part }
                ?: kids.firstOrNull { it.name.equals(part, ignoreCase = true) }
                ?: return null
        }
        return cur
    }

    private fun entry(f: File) = FsEntry(f.name, f.isDirectory, if (f.isDirectory) 0L else f.length())

    override fun stat(path: String): FsEntry? = resolve(path)?.takeIf { it.exists() }?.let(::entry)

    override fun list(path: String): List<FsEntry>? {
        val f = resolve(path) ?: return null
        if (!f.isDirectory) return null
        return f.listFiles()?.map(::entry)
    }

    override fun open(path: String): InputStream? {
        val f = resolve(path) ?: return null
        if (!f.isFile) return null
        return try {
            FileInputStream(f)
        } catch (ignored: IOException) {
            null
        }
    }
}
