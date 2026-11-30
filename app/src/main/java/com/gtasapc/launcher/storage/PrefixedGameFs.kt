package com.gtasapc.launcher.storage

import java.io.InputStream

/** Trata una subcarpeta de otro [GameFs] como si fuera la raíz (el usuario eligió una carpeta padre). */
class PrefixedGameFs(private val inner: GameFs, val prefix: String) : GameFs {
    override val description: String get() = inner.description + "/" + prefix
    private fun map(path: String) = GamePaths.join(prefix, path)
    override fun stat(path: String): FsEntry? = inner.stat(map(path))
    override fun list(path: String): List<FsEntry>? = inner.list(map(path))
    override fun open(path: String): InputStream? = inner.open(map(path))
}
