package com.gtasapc.launcher.engine

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import com.gtasapc.launcher.diagnostics.AppLog
import com.gtasapc.launcher.storage.AccessMode

/**
 * Motor instalado como otra app que declara una Activity con:
 *   <action android:name="com.gtasapc.engine.LAUNCH"/>  <category android:name="com.gtasapc.engine.ENGINE"/>
 *   <meta-data android:name="com.gtasapc.engine.API_VERSION" android:value="1"/>
 * Contrato v1 (BORRADOR, a acordar con el motor real que se conecte; ver docs/NOTAS_TECNICAS.md).
 */
class ExternalIntentEngine(
    private val component: ComponentName,
    override val descriptor: EngineDescriptor,
) : GameEngine {

    override fun check(request: LaunchRequest): List<String> {
        val problems = mutableListOf<String>()
        if (descriptor.apiVersion != SUPPORTED_API_VERSION) {
            problems += "El motor usa la API ${descriptor.apiVersion}; el launcher soporta la $SUPPORTED_API_VERSION"
        }
        if (request.access.mode == AccessMode.IMPORTED) {
            problems += "Una app externa no puede leer el almacenamiento propio de este launcher en Android 11"
        }
        if (request.access.folder == null) problems += "No hay carpeta de juego seleccionada"
        return problems
    }

    override fun launch(context: Context, request: LaunchRequest): EngineLaunchResult {
        val folder = request.access.folder
            ?: return EngineLaunchResult.Failed("No hay carpeta de juego seleccionada")
        val intent = Intent(ACTION_LAUNCH).apply {
            component = this@ExternalIntentEngine.component
            addCategory(CATEGORY_ENGINE)
            // Permiso de lectura sobre el árbol elegido (incluye descendientes)
            data = folder.treeUri
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PREFIX_URI_PERMISSION)
            putExtra(EXTRA_API_VERSION, SUPPORTED_API_VERSION)
            putExtra(EXTRA_ROOT_SUBPATH, folder.rootSubPath)
            putExtra(EXTRA_ACCESS_MODE, request.access.mode.name)
            request.access.path?.let { putExtra(EXTRA_GAME_DIR, it.absolutePath) }
            putExtra(EXTRA_CONFIG_JSON, request.config.toJson().toString())
            putExtra(EXTRA_CONTROLS_JSON, request.bindings.toJson().toString())
        }
        return try {
            context.startActivity(intent)
            AppLog.i("Engine", "Entregado a ${descriptor.displayName} (${component.flattenToShortString()})")
            EngineLaunchResult.HandedOff(descriptor.displayName)
        } catch (e: ActivityNotFoundException) {
            EngineLaunchResult.Failed("El motor ya no está instalado", e)
        } catch (e: SecurityException) {
            EngineLaunchResult.Failed("El motor rechazó el inicio: ${e.message}", e)
        }
    }

    companion object {
        const val SUPPORTED_API_VERSION = 1
        const val ACTION_LAUNCH = "com.gtasapc.engine.LAUNCH"
        const val CATEGORY_ENGINE = "com.gtasapc.engine.ENGINE"
        const val META_API_VERSION = "com.gtasapc.engine.API_VERSION"

        const val EXTRA_API_VERSION = "com.gtasapc.engine.extra.API_VERSION"
        const val EXTRA_ROOT_SUBPATH = "com.gtasapc.engine.extra.ROOT_SUBPATH"
        const val EXTRA_ACCESS_MODE = "com.gtasapc.engine.extra.ACCESS_MODE"
        const val EXTRA_GAME_DIR = "com.gtasapc.engine.extra.GAME_DIR"
        const val EXTRA_CONFIG_JSON = "com.gtasapc.engine.extra.CONFIG_JSON"
        const val EXTRA_CONTROLS_JSON = "com.gtasapc.engine.extra.CONTROLS_JSON"

        @Suppress("DEPRECATION")
        fun discover(context: Context): List<GameEngine> {
            val pm = context.packageManager
            val query = Intent(ACTION_LAUNCH).addCategory(CATEGORY_ENGINE)
            val infos = try {
                pm.queryIntentActivities(query, PackageManager.GET_META_DATA)
            } catch (e: Exception) {
                AppLog.e("Engine", "Error buscando motores externos", e)
                emptyList()
            }
            return infos.map { ri ->
                val ai = ri.activityInfo
                val component = ComponentName(ai.packageName, ai.name)
                val api = ai.metaData?.getInt(META_API_VERSION, 0) ?: 0
                val version = try {
                    pm.getPackageInfo(ai.packageName, 0).versionName
                } catch (ignored: PackageManager.NameNotFoundException) {
                    null
                }
                ExternalIntentEngine(
                    component,
                    EngineDescriptor(
                        id = ai.packageName,
                        displayName = ri.loadLabel(pm).toString(),
                        version = version,
                        apiVersion = api,
                        kind = EngineKind.EXTERNAL_APP,
                    ),
                )
            }
        }
    }
}
