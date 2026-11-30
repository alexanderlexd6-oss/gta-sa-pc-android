package com.gtasapc.launcher.launch

import com.gtasapc.launcher.config.ConfigJson
import org.json.JSONArray
import org.json.JSONObject

/**
 * Serializa una [LaunchRequest] a JSON. Es el formato que recibe el motor (extra
 * EXTRA_REQUEST_JSON) y el que se guarda en engine_work/launch_request.json para diagnóstico.
 */
object LaunchPayload {

    fun toJsonObject(r: LaunchRequest): JSONObject = JSONObject().apply {
        put("apiVersion", EngineContract.API_VERSION)
        put("launcherVersion", r.launcherVersion)
        put("createdAtMillis", r.createdAtMillis)

        put("device", JSONObject().apply {
            put("sdkInt", r.device.sdkInt)
            put("androidRelease", r.device.androidRelease)
            put("manufacturer", r.device.manufacturer)
            put("model", r.device.model)
            put("hardware", r.device.hardware)
            put("supportedAbis", JSONArray(r.device.supportedAbis))
            put("is64BitProcess", r.device.is64BitProcess)
            put("totalRamMb", r.device.totalRamMb)
            put("glEsVersion", r.device.glEsVersionText)
            put("vulkanVersion", r.device.vulkanVersionText)
        })

        put("game", JSONObject().apply {
            put("accessMode", r.access.mode.name)
            r.access.treeUri?.let { put("treeUri", it) }
            r.access.rootPath?.let { put("rootPath", it) }
            put("subPath", r.access.subPath)
        })

        put("verification", JSONObject().apply {
            put("complete", r.verification.isComplete)
            put("requiredOk", r.verification.requiredOk)
            put("requiredTotal", r.verification.requiredTotal)
            put("missingRecommended", JSONArray(r.verification.missingRecommended.map { it.entry.id }))
            r.verification.buildLabel?.let { put("buildLabel", it) }
            r.verification.exeSha256?.let { put("exeSha256", it) }
        })

        put("config", ConfigJson.toJsonObject(r.config))
    }

    fun toJson(r: LaunchRequest, indent: Int = 2): String = toJsonObject(r).toString(indent)
}
