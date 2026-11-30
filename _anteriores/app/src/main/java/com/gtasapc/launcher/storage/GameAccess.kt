package com.gtasapc.launcher.storage

import android.content.Context
import android.net.Uri
import com.gtasapc.launcher.config.StorageConfig
import com.gtasapc.launcher.config.StorageMode
import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.core.PathManager
import java.io.File

/**
 * Cómo se debe acceder al juego, ya resuelto y comprobado. Es lo que se entrega al motor.
 *  - SAF:          [treeUri] + [subPath]
 *  - DIRECT_PATH / IMPORTED: [rootPath] (ruta absoluta de la raíz real del juego)
 */
data class GameAccess(
    val mode: StorageMode,
    val treeUri: String?,
    val rootPath: String?,
    val subPath: String
)

sealed class OpenResult {
    data class Ok(val root: GameNode, val access: GameAccess) : OpenResult()
    data class Error(val message: String) : OpenResult()
}

/** Abre la raíz real del juego según la configuración de almacenamiento, validando todo. */
object GameAccessResolver {

    private const val TAG = "GameAccessResolver"

    fun open(context: Context, storage: StorageConfig): OpenResult = try {
        when (storage.mode) {
            StorageMode.NONE -> OpenResult.Error("No se ha seleccionado ninguna carpeta del juego.")
            StorageMode.SAF -> openSaf(context, storage)
            StorageMode.DIRECT_PATH -> openDirect(context, storage)
            StorageMode.IMPORTED -> openImported(storage)
        }
    } catch (e: Exception) {
        AppLog.e(TAG, "Error abriendo la carpeta del juego", e)
        OpenResult.Error("No se pudo abrir la carpeta del juego: ${e.message}")
    }

    private fun openSaf(context: Context, storage: StorageConfig): OpenResult {
        val uriText = storage.treeUri ?: return OpenResult.Error("Falta el URI de la carpeta seleccionada.")
        val uri = Uri.parse(uriText)
        if (!StorageAccess.hasPersistedRead(context, uri)) {
            return OpenResult.Error("Se perdió el permiso de acceso a la carpeta. Selecciónala de nuevo.")
        }
        val base = SafNode.root(context, uri)
        val node = if (storage.subPath.isEmpty()) {
            base
        } else {
            NodeResolver(base).find(storage.subPath)?.node?.takeIf { it.isDirectory }
                ?: return OpenResult.Error("La subcarpeta '${storage.subPath}' ya no existe dentro de la carpeta elegida.")
        }
        return OpenResult.Ok(node, GameAccess(StorageMode.SAF, uriText, null, storage.subPath))
    }

    private fun openDirect(context: Context, storage: StorageConfig): OpenResult {
        if (!StorageAccess.hasAllFilesAccess(context)) {
            return OpenResult.Error("El modo de ruta directa necesita el permiso 'Acceso a todos los archivos'.")
        }
        val basePath = storage.directPath ?: return OpenResult.Error("Falta la ruta directa de la carpeta.")
        val base = File(basePath)
        val dir = if (storage.subPath.isEmpty()) {
            base
        } else {
            PathManager.safeResolve(base, storage.subPath)
                ?: return OpenResult.Error("Subcarpeta no válida: '${storage.subPath}'.")
        }
        if (!dir.isDirectory) return OpenResult.Error("La ruta ${dir.absolutePath} no existe o no es una carpeta.")
        if (dir.listFiles() == null) return OpenResult.Error("No se puede leer ${dir.absolutePath} (permiso denegado).")
        return OpenResult.Ok(JavaFileNode(dir), GameAccess(StorageMode.DIRECT_PATH, null, dir.absolutePath, storage.subPath))
    }

    private fun openImported(storage: StorageConfig): OpenResult {
        val path = storage.importedPath ?: return OpenResult.Error("Todavía no hay una copia importada del juego.")
        val dir = File(path)
        if (!dir.isDirectory) return OpenResult.Error("La copia importada ya no existe en $path (¿se desinstaló la app?).")
        return OpenResult.Ok(JavaFileNode(dir), GameAccess(StorageMode.IMPORTED, null, dir.absolutePath, ""))
    }
}
