package com.gtasapc.launcher.ui

import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.gtasapc.launcher.R
import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.launch.DiagnosticReport
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class LogActivity : AppCompatActivity() {

    private lateinit var logText: TextView
    private lateinit var logScroll: ScrollView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_log)
        logText = findViewById(R.id.logText)
        logScroll = findViewById(R.id.logScroll)

        findViewById<Button>(R.id.btnRefresh).setOnClickListener { refresh() }
        findViewById<Button>(R.id.btnShare).setOnClickListener { shareReport() }
        findViewById<Button>(R.id.btnClear).setOnClickListener {
            AppLog.clear()
            refresh()
        }
        refresh()
    }

    private fun refresh() {
        logText.text = AppLog.readTail().ifEmpty { "(registro vacío)" }
        logScroll.post { logScroll.fullScroll(View.FOCUS_DOWN) }
    }

    private fun shareReport() {
        lifecycleScope.launch {
            try {
                val file = withContext(Dispatchers.IO) { DiagnosticReport.writeToExportFile(this@LogActivity) }
                val uri = FileProvider.getUriForFile(this@LogActivity, "$packageName.fileprovider", file)
                val send = Intent(Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(Intent.EXTRA_STREAM, uri)
                    putExtra(Intent.EXTRA_SUBJECT, "Diagnóstico GTA SA PC Android")
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                startActivity(Intent.createChooser(send, getString(R.string.log_share_chooser)))
            } catch (e: ActivityNotFoundException) {
                Toast.makeText(this@LogActivity, "No hay ninguna app para compartir el informe.", Toast.LENGTH_LONG).show()
            } catch (e: Exception) {
                AppLog.e(TAG, "No se pudo generar o compartir el informe", e)
                Toast.makeText(this@LogActivity, "Error: ${e.message}", Toast.LENGTH_LONG).show()
            }
        }
    }

    private companion object {
        const val TAG = "LogActivity"
    }
}
