package com.gtasapc.launcher.ui

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.StatFs
import android.provider.Settings
import android.view.View
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.gtasapc.launcher.R
import com.gtasapc.launcher.compat.DeviceCompat
import com.gtasapc.launcher.databinding.ActivityMainBinding
import com.gtasapc.launcher.diagnostics.AppLog
import com.gtasapc.launcher.diagnostics.DiagnosticReport
import com.gtasapc.launcher.engine.EngineRegistry
import com.gtasapc.launcher.engine.EngineStore
import com.gtasapc.launcher.engine.LaunchCoordinator
import com.gtasapc.launcher.engine.LaunchOutcome
import com.gtasapc.launcher.engine.Preflight
import com.gtasapc.launcher.importer.GameImporter
import com.gtasapc.launcher.storage.GameAccessResolver
import com.gtasapc.launcher.storage.GameFolderStore
import com.gtasapc.launcher.storage.ImportLocation
import com.gtasapc.launcher.storage.SafGameFs
import com.gtasapc.launcher.storage.SelectedFolder
import com.gtasapc.launcher.storage.UriPathResolver
import com.gtasapc.launcher.verify.GameRootFinder
import com.gtasapc.launcher.verify.GameVerifier
import com.gtasapc.launcher.verify.VerificationReport
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Pantalla funcional mínima (sin diseño). Toda la lógica vive en los paquetes storage/verify/importer/engine;
 * esta clase solo conecta botones con ellos y muestra texto.
 */
class MainActivity : AppCompatActivity() {

    private lateinit var b: ActivityMainBinding
    private val store by lazy { GameFolderStore(this) }
    private val resolver by lazy { GameAccessResolver(this, store) }

    private val engineStore by lazy { EngineStore(this) }
    private var lastReport: VerificationReport? = null
    private var importJob: Job? = null
    private var busy = false

    private val pickFolder = registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) onFolderPicked(uri) else AppLog.i("UI", "Selección de carpeta cancelada")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        b = ActivityMainBinding.inflate(layoutInflater)
        setContentView(b.root)

        b.btnSelect.setOnClickListener { pickFolder.launch(null) }
        b.btnVerify.setOnClickListener { runVerification() }
        b.btnPermission.setOnClickListener { requestAllFilesAccess() }
        b.btnImport.setOnClickListener { toggleImport() }
        b.btnEngine.setOnClickListener { showEnginePicker() }
        b.btnConfig.setOnClickListener { startActivity(Intent(this, ConfigActivity::class.java)) }
        b.btnLog.setOnClickListener { showLog() }
        b.btnDiagnostics.setOnClickListener { shareDiagnostics() }
        b.btnLaunch.setOnClickListener { launchGame() }
    }

    override fun onResume() {
        super.onResume()
        if (!busy) refreshStatus()
    }

    // ---------------------------------------------------------------- carpeta

    private fun onFolderPicked(uri: Uri) {
        AppLog.i("UI", "Carpeta elegida: $uri")
        try {
            contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            // Android limita a 128 permisos persistentes: liberar los de carpetas anteriores
            contentResolver.persistedUriPermissions.filter { it.uri != uri }.forEach {
                contentResolver.releasePersistableUriPermission(it.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
        } catch (e: SecurityException) {
            AppLog.e("UI", "No se pudo conservar el permiso de la carpeta", e)
            setBusy(false)
            b.tvStatus.text = "No se pudo conservar el permiso sobre la carpeta: ${e.message}"
            return
        }
        lifecycleScope.launch {
            setBusy(true)
            b.tvStatus.text = "Analizando carpeta..."
            val sub = withContext(Dispatchers.IO) { GameRootFinder.find(SafGameFs(contentResolver, uri)) }
            if (sub == null) AppLog.w("UI", "No se encontró gta_sa.exe (hasta 2 niveles)")
            else AppLog.i("UI", "Raíz del juego detectada en subcarpeta '$sub'")
            store.save(SelectedFolder(uri, sub ?: ""))
            setBusy(false)
            runVerification()
        }
    }

    private fun runVerification() {
        if (busy) return
        lifecycleScope.launch {
            setBusy(true)
            b.tvStatus.text = "Verificando archivos..."
            val report = withContext(Dispatchers.IO) {
                resolver.resolveSelected()?.let { GameVerifier().verify(it.fs) }
            }
            lastReport = report
            setBusy(false)
            refreshStatus()
        }
    }

    private fun requestAllFilesAccess() {
        val packageUri = Uri.parse("package:$packageName")
        try {
            startActivity(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, packageUri))
        } catch (ignored: ActivityNotFoundException) {
            try {
                startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            } catch (e: ActivityNotFoundException) {
                AppLog.e("UI", "No hay pantalla de permiso de acceso a archivos", e)
                toast("No se pudo abrir el ajuste de permisos")
            }
        }
    }

    // ---------------------------------------------------------------- importación

    private fun toggleImport() {
        if (importJob?.isActive == true) {
            importJob?.cancel()
            return
        }
        val report = lastReport
        if (report == null || !report.isComplete) {
            toast("Primero verifica una carpeta con el juego completo")
            return
        }
        val access = resolver.resolveSelected() ?: return
        val dest = ImportLocation.dir(this)
        val importer = GameImporter(access.fs, dest, freeSpace = { dir ->
            dir.mkdirs()
            StatFs(dir.path).availableBytes
        })

        b.btnImport.setText(R.string.btn_cancel_import)
        b.progressBar.visibility = View.VISIBLE
        b.tvProgress.visibility = View.VISIBLE
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setBusy(true, keepImportEnabled = true)

        importJob = lifecycleScope.launch {
            var message: String
            try {
                val result = importer.run { p ->
                    runOnUiThread {
                        b.progressBar.progress = if (p.totalBytes > 0) (p.copiedBytes * 1000 / p.totalBytes).toInt() else 0
                        b.tvProgress.text = "${p.filesDone}/${p.filesTotal} archivos  ${p.copiedBytes / MB}/${p.totalBytes / MB} MB\n${p.currentFile}"
                    }
                }
                message = when (result) {
                    is GameImporter.Result.Success ->
                        "Importación completa: ${result.files} archivos (${result.skipped} ya estaban) en $dest"
                    is GameImporter.Result.Failure -> "Importación fallida: ${result.reason}"
                }
            } catch (e: CancellationException) {
                AppLog.i("UI", "Importación cancelada por el usuario (reanudable)")
                message = "Importación cancelada. Se puede reanudar: los archivos ya copiados se conservan."
            }
            b.progressBar.visibility = View.GONE
            b.tvProgress.visibility = View.GONE
            b.btnImport.setText(R.string.btn_import)
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            setBusy(false)
            refreshStatus()
            b.tvStatus.text = message + "\n\n" + b.tvStatus.text
        }
    }

    // ---------------------------------------------------------------- inicio

    private fun launchGame() {
        if (busy) return
        lifecycleScope.launch {
            setBusy(true)
            b.tvStatus.text = "Comprobando requisitos de inicio..."
            val coordinator = LaunchCoordinator(this@MainActivity)
            val pre = withContext(Dispatchers.IO) { coordinator.preflight() }
            setBusy(false)
            when (pre) {
                is Preflight.Blocked -> {
                    lastReport = pre.report ?: lastReport
                    refreshStatus()
                    b.tvStatus.text = "No se puede iniciar:\n" +
                        pre.problems.joinToString("\n") { "- [${it.code}] ${it.message}" } +
                        "\n\n" + b.tvStatus.text
                }
                is Preflight.Ready -> {
                    lastReport = pre.report
                    val text = when (val out = coordinator.start(this@MainActivity, pre)) {
                        is LaunchOutcome.HandedOff -> "Abierta '${out.engineName}'. Si te pide la carpeta del juego, usa: ${gamePathHint() ?: "(elige la carpeta)"}"
                        is LaunchOutcome.Failed -> "Fallo al iniciar: ${out.reason}"
                    }
                    refreshStatus()
                    b.tvStatus.text = text + "\n\n" + b.tvStatus.text
                }
            }
        }
    }

    // ---------------------------------------------------------------- app de motor

    @Suppress("DEPRECATION")
    private fun showEnginePicker() {
        val pm = packageManager
        val query = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val apps = pm.queryIntentActivities(query, 0)
            .filter { it.activityInfo.packageName != packageName }
            .map { it.activityInfo.packageName to it.loadLabel(pm).toString() }
            .distinctBy { it.first }
            .sortedBy { it.second.lowercase() }
        val labels = (listOf("(ninguna)") + apps.map { "${it.second}\n${it.first}" }).toTypedArray()
        AlertDialog.Builder(this)
            .setTitle("App que hará de motor")
            .setItems(labels) { _, which ->
                engineStore.chosenPackage = if (which == 0) null else apps[which - 1].first
                AppLog.i("UI", "App de motor elegida: ${engineStore.chosenPackage}")
                refreshStatus()
            }
            .show()
    }

    /** Ruta real de la carpeta del juego, para escribirla en la app del motor si la pide. */
    private fun gamePathHint(): String? {
        val folder = store.load() ?: return null
        val base = UriPathResolver.treeUriToPath(folder.treeUri) ?: return null
        return if (folder.rootSubPath.isEmpty()) base else "$base/${folder.rootSubPath}"
    }

    // ---------------------------------------------------------------- diagnóstico

    private fun showLog() {
        lifecycleScope.launch {
            b.tvStatus.text = withContext(Dispatchers.IO) { AppLog.readTail(30_000) }
        }
    }

    private fun shareDiagnostics() {
        lifecycleScope.launch {
            val file = withContext(Dispatchers.IO) {
                DiagnosticReport.writeToCache(this@MainActivity, DiagnosticReport.build(this@MainActivity, lastReport))
            }
            val uri = FileProvider.getUriForFile(this@MainActivity, "$packageName.fileprovider", file)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(send, "Compartir diagnóstico"))
        }
    }

    // ---------------------------------------------------------------- estado

    private fun refreshStatus() {
        val device = DeviceCompat.collect(this)
        val issues = DeviceCompat.evaluate(device)
        val folder = store.load()
        val access = resolver.resolveSelected()
        val engines = EngineRegistry.discover(this)

        b.tvStatus.text = buildString {
            appendLine("Carpeta: " + (folder?.let { "${it.displayName}  (subcarpeta: '${it.rootSubPath}')" } ?: "no seleccionada"))
            appendLine("Acceso: " + (access?.let { "${it.mode}" + (it.path?.let { p -> "  $p" } ?: "") } ?: "-"))
            appendLine("Ruta para indicar al motor: " + (gamePathHint() ?: "-"))
            appendLine("Acceso a todos los archivos: " + if (resolver.hasAllFilesAccess()) "concedido" else "no concedido")
            val imported = ImportLocation.dir(this@MainActivity)
            appendLine("Copia importada: " + if (ImportLocation.isComplete(imported)) "completa ($imported)" else "no")
            appendLine()
            appendLine(lastReport?.toText() ?: "Verificación: pendiente")
            appendLine("Motores: " + if (engines.isEmpty()) "ninguno conectado" else engines.joinToString { "${it.descriptor.displayName} (API ${it.descriptor.apiVersion})" })
            appendLine()
            appendLine("Dispositivo: ${device.manufacturer} ${device.model}, Android ${device.androidRelease}, ARM64=${device.supportsArm64}, RAM ${device.totalRamMb} MB, GLES ${device.glEsVersionText}, Vulkan ${device.vulkanVersionText}")
            issues.forEach { appendLine("[${it.severity}] ${it.message}") }
        }
    }

    private fun setBusy(value: Boolean, keepImportEnabled: Boolean = false) {
        busy = value
        listOf(b.btnSelect, b.btnVerify, b.btnPermission, b.btnEngine, b.btnConfig, b.btnLaunch, b.btnDiagnostics, b.btnLog)
            .forEach { it.isEnabled = !value }
        b.btnImport.isEnabled = !value || keepImportEnabled
    }

    private fun toast(msg: String) = Toast.makeText(this, msg, Toast.LENGTH_LONG).show()

    private companion object {
        const val MB = 1024L * 1024L
    }
}
