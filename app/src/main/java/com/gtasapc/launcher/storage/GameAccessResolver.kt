package com.gtasapc.launcher.storage

import android.content.Context
import android.os.Environment
import com.gtasapc.launcher.diagnostics.AppLog
import java.io.File

enum class AccessMode { SAF, DIRECT_PATH, IMPORTED }

/**
 * @param path ruta real a la raíz del juego (DIRECT_PATH e IMPORTED), o null en modo SAF.
 * @param folder carpeta seleccionada (null en IMPORTED si se resolviera sin selección).
 */
data class ResolvedAccess(val mode: AccessMode, val fs: GameFs, val path: File?, val folder: SelectedFolder?)

/** Decide cómo se accede a los archivos del juego en este momento. */
class GameAccessResolver(private val context: Context, private val store: GameFolderStore) {

    fun hasAllFilesAccess(): Boolean = Environment.isExternalStorageManager()

    /**
     * Carpeta seleccionada: ruta directa si hay permiso de acceso total y la ruta es legible;
     * si no, SAF. Devuelve null si no hay carpeta seleccionada.
     */
    fun resolveSelected(): ResolvedAccess? {
        val folder = store.load() ?: return null
        directDir(folder)?.let { dir ->
            return ResolvedAccess(AccessMode.DIRECT_PATH, DirectGameFs(dir), dir, folder)
        }
        val saf = SafGameFs(context.contentResolver, folder.treeUri)
        val fs = if (folder.rootSubPath.isEmpty()) saf else PrefixedGameFs(saf, folder.rootSubPath)
        return ResolvedAccess(AccessMode.SAF, fs, null, folder)
    }

    /** Siempre SAF (no requiere permiso especial). Es lo que se entrega a un motor externo vía URI. */
    fun resolveSaf(): ResolvedAccess? {
        val folder = store.load() ?: return null
        val saf = SafGameFs(context.contentResolver, folder.treeUri)
        val fs = if (folder.rootSubPath.isEmpty()) saf else PrefixedGameFs(saf, folder.rootSubPath)
        return ResolvedAccess(AccessMode.SAF, fs, null, folder)
    }

    /** Copia importada completa en el almacenamiento propio de la app, si existe. */
    fun resolveImported(): ResolvedAccess? {
        val dir = ImportLocation.dir(context)
        if (!ImportLocation.isComplete(dir)) return null
        return ResolvedAccess(AccessMode.IMPORTED, DirectGameFs(dir), dir, store.load())
    }

    private fun directDir(folder: SelectedFolder): File? {
        if (!hasAllFilesAccess()) return null
        val base = UriPathResolver.treeUriToPath(folder.treeUri) ?: return null
        val dir = if (folder.rootSubPath.isEmpty()) File(base) else File(base, folder.rootSubPath)
        return if (dir.isDirectory && dir.canRead() && dir.listFiles() != null) dir else {
            AppLog.w("Access", "Ruta directa no legible pese al permiso: $dir")
            null
        }
    }
}

object ImportLocation {
    const val MARKER = ".import_complete"

    /** Almacenamiento específico de la app (no requiere permisos). */
    fun dir(context: Context): File =
        File(context.getExternalFilesDir(null) ?: context.filesDir, "game")

    fun isComplete(dir: File): Boolean = File(dir, MARKER).isFile
}
