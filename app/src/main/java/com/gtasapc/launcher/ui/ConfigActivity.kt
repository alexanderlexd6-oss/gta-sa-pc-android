package com.gtasapc.launcher.ui

import android.os.Bundle
import android.view.View
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import com.gtasapc.launcher.R
import com.gtasapc.launcher.compat.DeviceCompat
import com.gtasapc.launcher.config.ConfigPaths
import com.gtasapc.launcher.config.ConfigStore
import com.gtasapc.launcher.config.GameConfig
import com.gtasapc.launcher.config.GameLanguage
import com.gtasapc.launcher.config.GraphicsApi
import com.gtasapc.launcher.config.Quality
import com.gtasapc.launcher.controls.BindingsStore
import com.gtasapc.launcher.controls.ControlAction
import com.gtasapc.launcher.controls.ControlBindings
import com.gtasapc.launcher.controls.PadButton
import com.gtasapc.launcher.diagnostics.AppLog
import java.io.IOException

/**
 * Editor funcional mínimo de GameConfig y ControlBindings. Genera los controles por código a partir
 * de los datos, así que añadir un campo nuevo no exige tocar ningún layout. Se reemplazará por el diseño final.
 */
class ConfigActivity : AppCompatActivity() {

    private lateinit var configStore: ConfigStore
    private lateinit var bindingsStore: BindingsStore
    private var ramBytes = 0L
    private lateinit var config: GameConfig
    private lateinit var bindings: ControlBindings
    private lateinit var root: LinearLayout

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        configStore = ConfigStore(ConfigPaths.configFile(this))
        bindingsStore = BindingsStore(ConfigPaths.controlsFile(this))
        ramBytes = DeviceCompat.collect(this).totalRamBytes
        config = configStore.loadOrDefault(ramBytes)
        bindings = bindingsStore.loadOrDefault()

        root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(16)
            setPadding(p, p, p, p)
        }
        setContentView(ScrollView(this).apply { addView(root) })
        build()
    }

    private fun build() {
        root.removeAllViews()
        header("Gráficos")
        enumSpinner("API gráfica", GraphicsApi.entries, config.graphicsApi) { config = config.copy(graphicsApi = it) }
        seek("Escala de resolución (%)", 25, 100, 5, config.resolutionScalePercent) { config = config.copy(resolutionScalePercent = it) }
        enumSpinner("FPS objetivo", listOf(30, 60), config.targetFps) { config = config.copy(targetFps = it) }
        seek("Distancia de dibujado (%)", 20, 100, 5, config.drawDistancePercent) { config = config.copy(drawDistancePercent = it) }
        enumSpinner("Calidad de texturas", Quality.entries, config.textureQuality) { config = config.copy(textureQuality = it) }
        enumSpinner("MSAA", listOf(0, 2, 4), config.msaaSamples) { config = config.copy(msaaSamples = it) }

        header("Memoria")
        seek("Presupuesto de memoria (MB)", 256, 3072, 64, config.memoryBudgetMb) { config = config.copy(memoryBudgetMb = it) }

        header("Audio e idioma")
        check("Audio activado", config.audioEnabled) { config = config.copy(audioEnabled = it) }
        seek("Volumen general (%)", 0, 100, 5, config.masterVolumePercent) { config = config.copy(masterVolumePercent = it) }
        enumSpinner("Idioma del texto", GameLanguage.entries, config.language) { config = config.copy(language = it) }

        header("Entrada y depuración")
        seek("Opacidad de controles táctiles (%)", 0, 100, 5, config.touchControlsOpacityPercent) { config = config.copy(touchControlsOpacityPercent = it) }
        check("Vibración", config.hapticFeedback) { config = config.copy(hapticFeedback = it) }
        check("Mostrar FPS", config.showFpsCounter) { config = config.copy(showFpsCounter = it) }
        check("Registro detallado del motor", config.verboseEngineLog) { config = config.copy(verboseEngineLog = it) }

        header("Mando (botón por acción; ○ □ ✕ △ según la hoja de controles)")
        val none = "—"
        for (action in ControlAction.entries) {
            val options: List<PadButton?> = listOf<PadButton?>(null) + PadButton.entries
            spinner(
                "${action.labelEs}  [${action.context}]",
                options,
                bindings.buttonFor(action),
                display = { it?.psLabel ?: none },
            ) { bindings = bindings.withBinding(action, it) }
        }

        root.addView(Button(this).apply {
            setText(R.string.btn_save)
            setOnClickListener { save() }
        })
        root.addView(Button(this).apply {
            setText(R.string.btn_defaults)
            setOnClickListener {
                config = GameConfig.defaultsFor(ramBytes)
                bindings = ControlBindings.default()
                build()
            }
        })
    }

    private fun save() {
        val conflicts = bindings.validate()
        if (conflicts.isNotEmpty()) {
            Toast.makeText(this, conflicts.joinToString("\n"), Toast.LENGTH_LONG).show()
            return
        }
        try {
            configStore.save(config)
            bindingsStore.save(bindings)
            AppLog.i("Config", "Configuración guardada: ${config.sanitized().toJson()}")
            Toast.makeText(this, "Guardado", Toast.LENGTH_SHORT).show()
        } catch (e: IOException) {
            AppLog.e("Config", "No se pudo guardar la configuración", e)
            Toast.makeText(this, "Error al guardar: ${e.message}", Toast.LENGTH_LONG).show()
        }
    }

    // ------------------------------------------------------------ constructores de filas

    private fun header(text: String) {
        root.addView(TextView(this).apply {
            this.text = text
            textSize = 16f
            setPadding(0, dp(20), 0, dp(4))
        })
    }

    private fun <T> enumSpinner(label: String, values: List<T>, current: T, onChange: (T) -> Unit) =
        spinner(label, values, current, display = { it.toString() }, onChange = onChange)

    private fun <T> spinner(label: String, values: List<T>, current: T, display: (T) -> String, onChange: (T) -> Unit) {
        root.addView(TextView(this).apply { text = label })
        root.addView(Spinner(this).apply {
            adapter = ArrayAdapter(
                this@ConfigActivity,
                android.R.layout.simple_spinner_item,
                values.map(display),
            ).also { it.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item) }
            setSelection(values.indexOf(current).coerceAtLeast(0))
            onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
                override fun onItemSelected(parent: AdapterView<*>?, view: View?, position: Int, id: Long) = onChange(values[position])
                override fun onNothingSelected(parent: AdapterView<*>?) {}
            }
        })
    }

    private fun seek(label: String, min: Int, max: Int, step: Int, current: Int, onChange: (Int) -> Unit) {
        val title = TextView(this)
        fun show(v: Int) { title.text = "$label: $v" }
        show(current)
        root.addView(title)
        root.addView(SeekBar(this).apply {
            this.max = (max - min) / step
            progress = ((current - min) / step).coerceIn(0, this.max)
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(seekBar: SeekBar?, p: Int, fromUser: Boolean) {
                    val v = min + p * step
                    show(v)
                    if (fromUser) onChange(v)
                }
                override fun onStartTrackingTouch(seekBar: SeekBar?) {}
                override fun onStopTrackingTouch(seekBar: SeekBar?) {}
            })
        })
    }

    private fun check(label: String, current: Boolean, onChange: (Boolean) -> Unit) {
        root.addView(CheckBox(this).apply {
            text = label
            isChecked = current
            setOnCheckedChangeListener { _, checked -> onChange(checked) }
        })
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()
}
