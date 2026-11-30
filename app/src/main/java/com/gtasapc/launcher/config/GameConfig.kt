package com.gtasapc.launcher.config

import org.json.JSONObject
import java.io.File

enum class GraphicsApi { AUTO, OPENGL_ES_3, VULKAN }
enum class Quality { LOW, MEDIUM, HIGH }

/** Idiomas de texto de GTA SA PC (archivo .gxt). */
enum class GameLanguage(val gxtName: String) {
    AMERICAN("american"), FRENCH("french"), GERMAN("german"), ITALIAN("italian"), SPANISH("spanish")
}

/**
 * Configuración técnica que el launcher entregará al motor. Es independiente del motor: cada motor
 * decidirá qué campos soporta. Siempre se usa a través de [sanitized] para garantizar rangos válidos.
 */
data class GameConfig(
    val schemaVersion: Int = SCHEMA_VERSION,
    val graphicsApi: GraphicsApi = GraphicsApi.AUTO,
    val resolutionScalePercent: Int = 75,
    val targetFps: Int = 30,
    val drawDistancePercent: Int = 60,
    val textureQuality: Quality = Quality.MEDIUM,
    val msaaSamples: Int = 0,
    val memoryBudgetMb: Int = 1024,
    val audioEnabled: Boolean = true,
    val masterVolumePercent: Int = 80,
    val language: GameLanguage = GameLanguage.AMERICAN,
    val touchControlsOpacityPercent: Int = 60,
    val hapticFeedback: Boolean = true,
    val showFpsCounter: Boolean = false,
    val verboseEngineLog: Boolean = false,
) {
    fun sanitized(): GameConfig = copy(
        schemaVersion = SCHEMA_VERSION,
        resolutionScalePercent = resolutionScalePercent.coerceIn(25, 100),
        targetFps = if (targetFps >= 45) 60 else 30,
        drawDistancePercent = drawDistancePercent.coerceIn(20, 100),
        msaaSamples = listOf(0, 2, 4).minByOrNull { kotlin.math.abs(it - msaaSamples) } ?: 0,
        memoryBudgetMb = memoryBudgetMb.coerceIn(256, 8192),
        masterVolumePercent = masterVolumePercent.coerceIn(0, 100),
        touchControlsOpacityPercent = touchControlsOpacityPercent.coerceIn(0, 100),
    )

    fun toJson(): JSONObject = JSONObject()
        .put("schemaVersion", schemaVersion)
        .put("graphicsApi", graphicsApi.name)
        .put("resolutionScalePercent", resolutionScalePercent)
        .put("targetFps", targetFps)
        .put("drawDistancePercent", drawDistancePercent)
        .put("textureQuality", textureQuality.name)
        .put("msaaSamples", msaaSamples)
        .put("memoryBudgetMb", memoryBudgetMb)
        .put("audioEnabled", audioEnabled)
        .put("masterVolumePercent", masterVolumePercent)
        .put("language", language.name)
        .put("touchControlsOpacityPercent", touchControlsOpacityPercent)
        .put("hapticFeedback", hapticFeedback)
        .put("showFpsCounter", showFpsCounter)
        .put("verboseEngineLog", verboseEngineLog)

    companion object {
        const val SCHEMA_VERSION = 1

        /** Tolerante: campos que faltan o son inválidos toman el valor de [base]. */
        fun fromJson(j: JSONObject, base: GameConfig = GameConfig()): GameConfig = GameConfig(
            graphicsApi = j.optEnum("graphicsApi", base.graphicsApi),
            resolutionScalePercent = j.optInt("resolutionScalePercent", base.resolutionScalePercent),
            targetFps = j.optInt("targetFps", base.targetFps),
            drawDistancePercent = j.optInt("drawDistancePercent", base.drawDistancePercent),
            textureQuality = j.optEnum("textureQuality", base.textureQuality),
            msaaSamples = j.optInt("msaaSamples", base.msaaSamples),
            memoryBudgetMb = j.optInt("memoryBudgetMb", base.memoryBudgetMb),
            audioEnabled = j.optBoolean("audioEnabled", base.audioEnabled),
            masterVolumePercent = j.optInt("masterVolumePercent", base.masterVolumePercent),
            language = j.optEnum("language", base.language),
            touchControlsOpacityPercent = j.optInt("touchControlsOpacityPercent", base.touchControlsOpacityPercent),
            hapticFeedback = j.optBoolean("hapticFeedback", base.hapticFeedback),
            showFpsCounter = j.optBoolean("showFpsCounter", base.showFpsCounter),
            verboseEngineLog = j.optBoolean("verboseEngineLog", base.verboseEngineLog),
        ).sanitized()

        /**
         * Valores iniciales según la RAM total. Son heurísticas CONSERVADORAS sin medir con ningún motor
         * real; hay que ajustarlas cuando exista uno.
         */
        fun defaultsFor(totalRamBytes: Long): GameConfig {
            val ramMb = (totalRamBytes / (1024 * 1024)).toInt()
            return when {
                ramMb <= 4600 -> GameConfig(
                    resolutionScalePercent = 70, targetFps = 30, drawDistancePercent = 50,
                    textureQuality = Quality.MEDIUM, memoryBudgetMb = (ramMb * 30 / 100).coerceIn(512, 1536),
                )
                ramMb <= 7000 -> GameConfig(
                    resolutionScalePercent = 85, targetFps = 30, drawDistancePercent = 70,
                    textureQuality = Quality.MEDIUM, memoryBudgetMb = (ramMb * 30 / 100).coerceIn(768, 2048),
                )
                else -> GameConfig(
                    resolutionScalePercent = 100, targetFps = 60, drawDistancePercent = 100,
                    textureQuality = Quality.HIGH, memoryBudgetMb = (ramMb * 30 / 100).coerceIn(1024, 3072),
                )
            }.sanitized()
        }
    }
}

class ConfigStore(private val file: File) {
    fun load(base: GameConfig = GameConfig()): GameConfig? = JsonFiles.read(file)?.let { GameConfig.fromJson(it, base) }
    fun save(config: GameConfig) = JsonFiles.writeAtomic(file, config.sanitized().toJson())
    fun loadOrDefault(totalRamBytes: Long): GameConfig {
        val defaults = GameConfig.defaultsFor(totalRamBytes)
        return load(defaults) ?: defaults
    }
}
