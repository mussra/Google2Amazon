package es.organizador.poc

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ClipDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.*

/** Tema oscuro de la app (sin librerías externas): colores, tarjetas, campos y botones. */
object Ui {
    val FONDO = Color.parseColor("#0F1218")
    val SUPERFICIE = Color.parseColor("#171B23")
    val BORDE = Color.parseColor("#2C3340")
    val TEXTO = Color.parseColor("#E8EAEE")
    val TEXTO2 = Color.parseColor("#A3ACBA")
    val HINT = Color.parseColor("#7C8594")
    val ACENTO = Color.parseColor("#6FA8FF")
    val SOBRE_ACENTO = Color.parseColor("#06101F")
    val OK = Color.parseColor("#5CD6A0")
    val ERROR = Color.parseColor("#FF8A80")
    val AVISO = Color.parseColor("#F2C14E")
    val DESHAB_BG = Color.parseColor("#232936")
    val DESHAB_TX = Color.parseColor("#8B94A3")

    fun dp(c: Context, v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), c.resources.displayMetrics).toInt()

    fun forma(c: Context, fondo: Int, borde: Int? = null, radio: Int = 14) = GradientDrawable().apply {
        setColor(fondo); cornerRadius = dp(c, radio).toFloat()
        if (borde != null) setStroke(dp(c, 1), borde)
    }

    private fun ripple(c: Context, base: GradientDrawable, color: Int = Color.argb(40, 255, 255, 255)) =
        RippleDrawable(ColorStateList.valueOf(color), base, null)

    fun texto(c: Context, t: String, tam: Float, color: Int, negrita: Boolean = false) = TextView(c).apply {
        text = t; textSize = tam; setTextColor(color)
        if (negrita) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    fun tarjeta(c: Context, titulo: String): LinearLayout {
        val l = LinearLayout(c).apply {
            orientation = LinearLayout.VERTICAL
            background = forma(c, SUPERFICIE, BORDE, 16)
            setPadding(dp(c, 16), dp(c, 14), dp(c, 16), dp(c, 16))
        }
        l.addView(texto(c, titulo.uppercase(), 11f, TEXTO2, true).apply { letterSpacing = 0.12f })
        return l
    }

    fun campo(c: Context, etiqueta: String, valor: String, secreto: Boolean = false, mono: Boolean = false, pista: String = ""): Pair<LinearLayout, EditText> {
        val et = EditText(c).apply {
            setText(valor); hint = pista; setSingleLine(); textSize = 15f
            setTextColor(TEXTO); setHintTextColor(HINT)
            background = forma(c, FONDO, BORDE, 10)
            setPadding(dp(c, 12), dp(c, 12), dp(c, 12), dp(c, 12))
            if (mono) typeface = Typeface.MONOSPACE
            if (secreto) inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            highlightColor = Color.argb(80, 111, 168, 255)
            setOnFocusChangeListener { v, f -> v.background = forma(c, FONDO, if (f) ACENTO else BORDE, 10) }
        }
        val l = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
        l.addView(texto(c, etiqueta, 12f, TEXTO2).apply { setPadding(0, dp(c, 12), 0, dp(c, 4)) })
        l.addView(et, LinearLayout.LayoutParams(-1, -2))
        return l to et
    }

    fun botonPrimario(c: Context, t: String) = Button(c).apply {
        text = t; isAllCaps = false; textSize = 16f; setTextColor(SOBRE_ACENTO)
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        stateListAnimator = null; elevation = 0f
        background = ripple(c, forma(c, ACENTO, null, 14), Color.argb(50, 0, 0, 0))
        minHeight = dp(c, 52)
    }

    fun estiloPrimarioDetener(b: Button, c: Context) {
        b.setTextColor(Color.parseColor("#1A0A09"))
        b.background = ripple(c, forma(c, ERROR, null, 14), Color.argb(50, 0, 0, 0))
    }

    fun estiloPrimarioNormal(b: Button, c: Context) {
        b.setTextColor(SOBRE_ACENTO)
        b.background = ripple(c, forma(c, ACENTO, null, 14), Color.argb(50, 0, 0, 0))
    }

    fun botonSecundario(c: Context, t: String) = Button(c).apply {
        text = t; isAllCaps = false; textSize = 14f; setTextColor(ACENTO)
        stateListAnimator = null; elevation = 0f
        background = ripple(c, forma(c, Color.TRANSPARENT, ACENTO, 12))
        minHeight = dp(c, 44)
    }

    fun deshabilitar(b: Button, c: Context, off: Boolean) {
        b.isEnabled = !off
        if (off) { b.setTextColor(DESHAB_TX); b.background = forma(c, DESHAB_BG, null, 12) }
        else { b.setTextColor(ACENTO); b.background = ripple(c, forma(c, Color.TRANSPARENT, ACENTO, 12)) }
    }

    fun hueco(c: Context, alto: Int) = View(c).apply { layoutParams = ViewGroup.LayoutParams(1, dp(c, alto)) }

    fun barra(c: Context) = ProgressBar(c, null, android.R.attr.progressBarStyleHorizontal).apply {
        // El drawable nativo puede dibujar una línea fina aunque la vista sea alta.
        // Estas capas ocupan el alto completo y distinguen avance y fondo.
        progressDrawable = LayerDrawable(arrayOf(
            forma(c, Color.parseColor("#424C60"), null, 7),
            ClipDrawable(forma(c, ACENTO, null, 7), Gravity.START, ClipDrawable.HORIZONTAL),
        )).apply {
            setId(0, android.R.id.background)
            setId(1, android.R.id.progress)
        }
    }
}
