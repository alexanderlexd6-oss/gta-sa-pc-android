package com.gtasapc.launcher.storage

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.Settings
import androidx.core.content.ContextCompat
import com.gtasapc.launcher.core.AppLog

/** Conversión de IDs de documento SAF a rutas reales. Lógica pura, probada en tests JVM. */
object SafPaths {

    private val VOLUME_REGEX = Regex("^[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}$")

    /**
     * "primary:Juegos/GTA"  → "<primaryRoot>/Juegos/GTA"
     * "1A2B-3C4D:GTA"       → "/storage/1A2B-3C4D/GTA"
     * "raw:/storage/..."    → la ruta tal cual
     * Cualquier otro proveedor (descargas "msd:", etc.) → null.
     */
    fun docIdToPath(docId: String, primaryRoot: String = "/storage/emulated/0"): String? {
        val idx = docId.indexOf(':')
        if (idx <= 0) return null
        val volume = docId.substring(0, idx)
        val rel = docId.substring(idx + 1).trim('/')
        if (rel.split('/').any { it == ".." }) return null

        return when {
            volume == "raw" -> docId.substring(idx + 1).takeIf { it.startsWith("/") && !it.contains("..") }
            volume == "primary" -> if (rel.isEmpty()) primaryRoot else "$primaryRoot/$rel"
            VOLUME_REGEX.matches(volume) -> if (rel.isEmpty()) "/storage/$volume" else "/storage/$volume/$rel"
            else -> null
        }
    }
}

object StorageAccess {

    private const val TAG = "StorageAccess"

    /** Conserva el permiso de lectura de la carpeta entre reinicios. */
    fun persistTreePermission(context: Context, treeUri: Uri): Boolean = try {
        context.contentResolver.takePersistableUriPermission(treeUri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        true
    } catch (e: Exception) {
        AppLog.e(TAG, "No se pudo conservar el permiso de $treeUri", e)
        false
    }

    fun hasPersistedRead(context: Context, treeUri: Uri): Boolean =
        context.contentResolver.persistedUriPermissions.any { it.uri == treeUri && it.isReadPermission }

    fun releaseTreePermission(context: Context, treeUri: Uri) {
        try {
            context.contentResolver.releasePersistableUriPermission(treeUri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (e: Exception) {
            AppLog.w(TAG, "No se pudo liberar el permiso de $treeUri", e)
        }
    }

    /**
     * Android 11+: "Acceso a todos los archivos" (MANAGE_EXTERNAL_STORAGE).
     * Android 10 o inferior: permiso de lectura de almacenamiento.
     */
    fun hasAllFilesAccess(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            ContextCompat.checkSelfPermission(context, Manifest.permission.READ_EXTERNAL_STORAGE) ==
                PackageManager.PERMISSION_GRANTED
        }

    /** Pantalla de ajustes para conceder "Acceso a todos los archivos"; null en Android 10 o inferior. */
    fun allFilesAccessIntent(context: Context): Intent? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:${context.packageName}")
            )
        } else {
            null
        }

    /** Ruta real equivalente a un URI de árbol, si se puede deducir. Heurístico: hay que comprobar que existe. */
    fun treeUriToPath(treeUri: Uri): String? = try {
        SafPaths.docIdToPath(
            android.provider.DocumentsContract.getTreeDocumentId(treeUri),
            Environment.getExternalStorageDirectory().absolutePath
        )
    } catch (ignored: Exception) {
        null
    }
}
