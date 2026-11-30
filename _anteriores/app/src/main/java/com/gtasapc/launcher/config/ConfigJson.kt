package com.gtasapc.launcher.config

import com.gtasapc.launcher.controls.ControlAction
import org.json.JSONArray
import org.json.JSONObject

class ConfigParseResult(val config: GameConfig, val warnings: List<String>)

/**
 * (De)serialización tolerante de [GameConfig]:
 *  - JSON mal formado  → lanza org.json.JSONException (el llamador decide qué hacer).
 *  - Claves ausentes   → valor por defecto.
 *  - Claves desconocidas → ignoradas.
 *  - Valores fuera de rango o enumerados inválidos → se corrigen y se anota un aviso.
 */
object ConfigJson {

    fun toJsonObject(c: GameConfig): JSONObject = JSONObject().apply {
        put("schemaVersion", c.schemaVersion)

        put("storage", JSONObject().apply {
            put("mode", c.storage.mode.name)
            c.storage.treeUri?.let { put("treeUri", it) }
            c.storage.directPath?.let { put("directPath", it) }
            c.storage.importedPath?.let { put("importedPath", it) }
            put("subPath", c.storage.subPath)
        })

        put("graphics", JSONObject().apply {
            put("preset", c.graphics.preset.name)
            put("api", c.graphics.api.name)
            put("renderScale", num(c.graphics.renderScale))
            put("targetFps", c.graphics.targetFps)
            put("textureQuality", c.graphics.textureQuality)
            put("shadowQuality", c.graphics.shadowQuality)
            put("antialiasing", c.graphics.antialiasing)
        })

        put("audio", JSONObject().apply {
            put("masterVolume", num(c.audio.masterVolume))
            put("musicVolume", num(c.audio.musicVolume))
            put("sfxVolume", num(c.audio.sfxVolume))
        })

        put("memory", JSONObject().apply {
            put("streamingMemoryMb", c.memory.streamingMemoryMb)
            put("textureCacheMb", c.memory.textureCacheMb)
            put("maxHeapMb", c.memory.maxHeapMb)
        })

        put("input", JSONObject().apply {
            put("touchControlsEnabled", c.input.touchControlsEnabled)
            put("stickDeadzone", num(c.input.stickDeadzone))
            put("gamepadBindings", JSONObject().apply {
                c.input.gamepadBindings.entries
                    .sortedBy { it.key.ordinal }
                    .forEach { put(it.key.name, it.value) }
            })
        })

        put("engine", JSONObject().apply {
            c.engine.engineId?.let { put("engineId", it) }
            put("extraArgs", JSONArray(c.engine.extraArgs))
        })

        put("diagnostics", JSONObject().apply {
            put("verboseLogging", c.diagnostics.verboseLogging)
            put("hashKeyFiles", c.diagnostics.hashKeyFiles)
        })
    }

    fun toJson(c: GameConfig, indent: Int = 2): String = toJsonObject(c).toString(indent)

    fun parse(text: String): ConfigParseResult {
        val root = JSONObject(text)
        val w = ArrayList<String>()
        val d = GameConfig()

        val version = root.optInt("schemaVersion", GameConfig.SCHEMA_VERSION)
        if (version > GameConfig.SCHEMA_VERSION) {
            w += "La configuración es de una versión más nueva ($version); algunos campos pueden ignorarse."
        }

        val s = root.optJSONObject("storage") ?: JSONObject()
        val storage = StorageConfig(
            mode = enumOf(s.optString("mode", ""), d.storage.mode, "storage.mode", w),
            treeUri = s.str("treeUri"),
            directPath = s.str("directPath"),
            importedPath = s.str("importedPath"),
            subPath = s.optString("subPath", "")
        )

        val g = root.optJSONObject("graphics") ?: JSONObject()
        val dg = d.graphics
        val graphics = GraphicsConfig(
            preset = enumOf(g.optString("preset", ""), dg.preset, "graphics.preset", w),
            api = enumOf(g.optString("api", ""), dg.api, "graphics.api", w),
            renderScale = floatIn(g, "renderScale", dg.renderScale, 0.25f, 1.0f, "graphics.renderScale", w),
            targetFps = intIn(g, "targetFps", dg.targetFps, 15, 120, "graphics.targetFps", w),
            textureQuality = intIn(g, "textureQuality", dg.textureQuality, 0, 2, "graphics.textureQuality", w),
            shadowQuality = intIn(g, "shadowQuality", dg.shadowQuality, 0, 2, "graphics.shadowQuality", w),
            antialiasing = antialiasing(g, dg.antialiasing, w)
        )

        val a = root.optJSONObject("audio") ?: JSONObject()
        val audio = AudioConfig(
            masterVolume = floatIn(a, "masterVolume", 1f, 0f, 1f, "audio.masterVolume", w),
            musicVolume = floatIn(a, "musicVolume", 1f, 0f, 1f, "audio.musicVolume", w),
            sfxVolume = floatIn(a, "sfxVolume", 1f, 0f, 1f, "audio.sfxVolume", w)
        )

        val m = root.optJSONObject("memory") ?: JSONObject()
        val dm = d.memory
        val memory = MemoryConfig(
            streamingMemoryMb = intIn(m, "streamingMemoryMb", dm.streamingMemoryMb, 32, 2048, "memory.streamingMemoryMb", w),
            textureCacheMb = intIn(m, "textureCacheMb", dm.textureCacheMb, 32, 4096, "memory.textureCacheMb", w),
            maxHeapMb = intIn(m, "maxHeapMb", dm.maxHeapMb, 128, 8192, "memory.maxHeapMb", w)
        )

        val i = root.optJSONObject("input") ?: JSONObject()
        val bindings = LinkedHashMap<ControlAction, Int>()
        val bindingsObj = i.optJSONObject("gamepadBindings")
        if (bindingsObj == null) {
            bindings.putAll(d.input.gamepadBindings)
        } else {
            val keys = bindingsObj.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                val action = ControlAction.fromNameOrNull(key)
                if (action == null) {
                    w += "input.gamepadBindings: acción desconocida '$key' (ignorada)."
                } else {
                    bindings[action] = bindingsObj.optInt(key)
                }
            }
        }
        val input = InputConfig(
            gamepadBindings = bindings,
            touchControlsEnabled = i.optBoolean("touchControlsEnabled", true),
            stickDeadzone = floatIn(i, "stickDeadzone", d.input.stickDeadzone, 0f, 0.9f, "input.stickDeadzone", w)
        )

        val e = root.optJSONObject("engine") ?: JSONObject()
        val args = ArrayList<String>()
        e.optJSONArray("extraArgs")?.let { arr ->
            for (k in 0 until arr.length()) args += arr.optString(k)
        }
        val engine = EngineConfig(engineId = e.str("engineId"), extraArgs = args)

        val dd = root.optJSONObject("diagnostics") ?: JSONObject()
        val diagnostics = DiagnosticsConfig(
            verboseLogging = dd.optBoolean("verboseLogging", false),
            hashKeyFiles = dd.optBoolean("hashKeyFiles", false)
        )

        return ConfigParseResult(
            GameConfig(GameConfig.SCHEMA_VERSION, storage, graphics, audio, memory, input, engine, diagnostics),
            w
        )
    }

    // ---- ayudas ----

    private fun JSONObject.str(key: String): String? =
        if (isNull(key)) null else optString(key, "").takeIf { it.isNotEmpty() }

    /** Float → Double sin ruido binario (0.15f se guarda como 0.15, no 0.15000000596...). */
    private fun num(v: Float): Double = v.toString().toDouble()

    private inline fun <reified T : Enum<T>> enumOf(raw: String, default: T, field: String, w: MutableList<String>): T {
        if (raw.isEmpty()) return default
        val found = enumValues<T>().firstOrNull { it.name.equals(raw, ignoreCase = true) }
        if (found == null) {
            w += "$field: valor '$raw' no válido; se usa ${default.name}."
            return default
        }
        return found
    }

    private fun intIn(o: JSONObject, key: String, default: Int, min: Int, max: Int, field: String, w: MutableList<String>): Int {
        if (!o.has(key)) return default
        val v = o.optInt(key, default)
        if (v < min || v > max) {
            w += "$field: $v fuera de rango [$min, $max]; se corrige."
            return v.coerceIn(min, max)
        }
        return v
    }

    private fun floatIn(o: JSONObject, key: String, default: Float, min: Float, max: Float, field: String, w: MutableList<String>): Float {
        if (!o.has(key)) return default
        val raw = o.optDouble(key, default.toDouble())
        val v = if (raw.isNaN()) default else raw.toFloat()
        if (v < min || v > max) {
            w += "$field: $v fuera de rango [$min, $max]; se corrige."
            return v.coerceIn(min, max)
        }
        return v
    }

    private fun antialiasing(o: JSONObject, default: Int, w: MutableList<String>): Int {
        if (!o.has("antialiasing")) return default
        val v = o.optInt("antialiasing", default)
        if (v != 0 && v != 2 && v != 4) {
            w += "graphics.antialiasing: $v no válido (0, 2 o 4); se usa 0."
            return 0
        }
        return v
    }
}
