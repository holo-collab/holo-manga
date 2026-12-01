package dev.mangareader.app

import android.graphics.Color
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.preference.PreferenceFragmentCompat
import eu.kanade.tachiyomi.animesource.ConfigurableAnimeSource
import eu.kanade.tachiyomi.source.ConfigurableSource

/**
 * An extension's own settings (quality, language, link type and so on), built by the
 * extension itself through setupPreferenceScreen and saved to its "source_<id>" file,
 * the same file the extension reads from.
 */
class ExtensionSettingsActivity : AppCompatActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getLongExtra(EXTRA_SOURCE_ID, 0L)
        val name = intent.getStringExtra(EXTRA_TITLE) ?: "Extension settings"
        val d = resources.displayMetrics.density
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#0C0C0C"))
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#141414"))
            setPadding((8 * d).toInt(), 0, (16 * d).toInt(), 0)
        }
        val back = TextView(this).apply {
            text = "←"
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
            setPadding((12 * d).toInt(), (10 * d).toInt(), (16 * d).toInt(), (10 * d).toInt())
            setOnClickListener { finish() }
        }
        val title = TextView(this).apply {
            text = name
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 19f)
            paint.isFakeBoldText = true
            maxLines = 1
        }
        bar.addView(back)
        bar.addView(title)
        root.addView(bar, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, (56 * d).toInt()))
        val line = View(this).apply { setBackgroundColor(Color.parseColor("#33B5E5")) }
        root.addView(line, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, (2 * d).toInt()))
        val box = FrameLayout(this).apply { this.id = View.generateViewId() }
        root.addView(box, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            val s = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            v.setPadding(s.left, s.top, s.right, s.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(root)
        if (savedInstanceState == null) {
            val frag = SourcePrefsFragment().apply { arguments = Bundle().apply { putLong(EXTRA_SOURCE_ID, id) } }
            supportFragmentManager.beginTransaction().replace(box.id, frag).commit()
        }
    }

    companion object {
        const val EXTRA_SOURCE_ID = "source_id"
        const val EXTRA_TITLE = "title"
    }
}

class SourcePrefsFragment : PreferenceFragmentCompat() {
    override fun onCreatePreferences(savedInstanceState: Bundle?, rootKey: String?) {
        val id = requireArguments().getLong(ExtensionSettingsActivity.EXTRA_SOURCE_ID)
        preferenceManager.sharedPreferencesName = "source_$id"
        val screen = preferenceManager.createPreferenceScreen(requireContext())
        try {
            when (val s = ExtensionHost.current?.sourceObject(id)) {
                is ConfigurableSource -> s.setupPreferenceScreen(screen)
                is ConfigurableAnimeSource -> s.setupPreferenceScreen(screen)
            }
        } catch (e: Throwable) {
            android.util.Log.e("HoloMangaExt", "Settings for source $id failed", e)
        }
        preferenceScreen = screen
    }
}
