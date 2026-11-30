package com.gtasapc.launcher.storage

import android.content.Context
import org.json.JSONException
import org.json.JSONObject

enum class EntryKind { FILE, DIR }

/** REQUIRED bloquea el inicio si falta; RECOMMENDED y OPTIONAL solo se informan. */
enum class EntryLevel { REQUIRED, RECOMMENDED, OPTIONAL }

/**
 * Un elemento esperado en la instalación. [paths] son alternativas equivalentes:
 * basta con que exista una (p. ej. un idioma de text/*.gxt).
 */
data class ManifestEntry(
    val id: String,
    val paths: List<String>,
    val kind: EntryKind,
    val level: EntryLevel,
    val minSizeBytes: Long = 0L,
    val minChildren: Int = 0,
    val hashContent: Boolean = false,
    val description: String = ""
)

data class GameManifest(val schema: Int, val title: String, val entries: List<ManifestEntry>) {

    companion object {
        const val ASSET_NAME = "game_manifest.json"

        /** @throws IllegalArgumentException si el manifiesto no es válido. */
        fun parse(text: String): GameManifest {
            val root = try {
                JSONObject(text)
            } catch (e: JSONException) {
                throw IllegalArgumentException("Manifiesto inválido: ${e.message}", e)
            }
            val arr = root.optJSONArray("entries")
                ?: throw IllegalArgumentException("Manifiesto sin la lista 'entries'")

            val entries = ArrayList<ManifestEntry>(arr.length())
            val ids = HashSet<String>()
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i)
                    ?: throw IllegalArgumentException("La entrada #$i no es un objeto")
                val id = o.optString("id", "")
                require(id.isNotEmpty()) { "La entrada #$i no tiene 'id'" }
                require(ids.add(id)) { "id duplicado en el manifiesto: $id" }

                val pathsArr = o.optJSONArray("paths")
                val paths = ArrayList<String>()
                if (pathsArr != null) {
                    for (k in 0 until pathsArr.length()) {
                        val p = pathsArr.optString(k, "")
                        if (p.isNotEmpty()) paths += p
                    }
                }
                require(paths.isNotEmpty()) { "La entrada '$id' no tiene 'paths'" }

                entries += ManifestEntry(
                    id = id,
                    paths = paths,
                    kind = EntryKind.valueOf(o.optString("kind", "FILE").uppercase()),
                    level = EntryLevel.valueOf(o.optString("level", "REQUIRED").uppercase()),
                    minSizeBytes = o.optLong("minSizeBytes", 0L),
                    minChildren = o.optInt("minChildren", 0),
                    hashContent = o.optBoolean("hashContent", false),
                    description = o.optString("description", "")
                )
            }
            return GameManifest(root.optInt("schema", 1), root.optString("title", ""), entries)
        }

        fun fromAssets(context: Context): GameManifest =
            parse(context.assets.open(ASSET_NAME).bufferedReader(Charsets.UTF_8).use { it.readText() })
    }
}

data class KnownBuild(val sha256: String, val label: String)

/**
 * Tabla opcional "SHA-256 del ejecutable → versión". Se entrega vacía a propósito: no se
 * incluyen hashes sin haberlos comprobado contra copias reales. Se rellena en known_builds.json.
 */
class KnownBuilds(private val builds: List<KnownBuild>) {

    fun labelFor(sha256: String): String? =
        builds.firstOrNull { it.sha256.equals(sha256, ignoreCase = true) }?.label

    companion object {
        const val ASSET_NAME = "known_builds.json"
        val EMPTY = KnownBuilds(emptyList())

        fun parse(text: String): KnownBuilds {
            val arr = JSONObject(text).optJSONArray("builds") ?: return EMPTY
            val list = ArrayList<KnownBuild>()
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                val hash = o.optString("sha256", "")
                val label = o.optString("label", "")
                if (hash.isNotEmpty() && label.isNotEmpty()) list += KnownBuild(hash, label)
            }
            return KnownBuilds(list)
        }

        fun fromAssets(context: Context): KnownBuilds = try {
            parse(context.assets.open(ASSET_NAME).bufferedReader(Charsets.UTF_8).use { it.readText() })
        } catch (ignored: Exception) {
            EMPTY
        }
    }
}
