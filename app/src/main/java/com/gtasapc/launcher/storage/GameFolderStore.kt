package com.gtasapc.launcher.storage

import android.content.Context
import android.net.Uri
import androidx.core.content.edit

/**
 * @param rootSubPath subcarpeta dentro del árbol elegido donde está realmente gta_sa.exe ("" si es la raíz).
 */
data class SelectedFolder(val treeUri: Uri, val rootSubPath: String) {
    val displayName: String get() = treeUri.lastPathSegment ?: treeUri.toString()
}

/** Persiste la carpeta elegida por el usuario. */
class GameFolderStore(context: Context) {
    private val prefs = context.getSharedPreferences("game_folder", Context.MODE_PRIVATE)

    fun load(): SelectedFolder? {
        val uri = prefs.getString(KEY_URI, null) ?: return null
        return SelectedFolder(Uri.parse(uri), prefs.getString(KEY_SUB, "") ?: "")
    }

    fun save(folder: SelectedFolder) = prefs.edit {
        putString(KEY_URI, folder.treeUri.toString())
        putString(KEY_SUB, folder.rootSubPath)
    }

    fun clear() = prefs.edit { clear() }

    private companion object {
        const val KEY_URI = "tree_uri"
        const val KEY_SUB = "root_sub_path"
    }
}
