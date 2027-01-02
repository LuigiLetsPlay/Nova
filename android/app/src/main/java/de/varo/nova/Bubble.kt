package de.varo.nova

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.animation.AccelerateInterpolator
import android.view.animation.DecelerateInterpolator
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sin

enum class Mood { IDLE, LISTENING, THINKING, SPEAKING }

/**
 * Novas Augen (wie am PC) mit einer glatten Schallwelle drumherum. Die Welle ist in Ruhe unsichtbar und leuchtet
 * erst, wenn wirklich jemand spricht, Nova nachdenkt oder redet. Gezeichnet wird nur, solange sich etwas bewegt
 * (spart Akku).
 */
class EyesView(context: Context) : View(context) {
    var mood = Mood.IDLE
        set(v) { field = v; kick() }
    /** Lautstärke 0..1 */
    var level = 0f
    /** Gerade erkannte Sprache (vom Mikrofon) */
    var hearing = false
        set(v) { if (field != v) { field = v; kick() } }

    private var glow = 0f
    private var lvl = 0f
    private var blinkStart = 0L
    private var look = 0f
    private var color = floatArrayOf(127f, 232f, 255f)
    private val bands = FloatArray(4)
    private val phase = floatArrayOf(0.3f, 1.9f, 4.1f, 2.7f)
    private var animating = false
    /** false = nur die Augen, ohne dunkle Scheibe dahinter (Startseite der App) */
    var scheibe = true

    private val bg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.argb(235, 2, 3, 5) }
    private val eye = Paint(Paint.ANTI_ALIAS_FLAG)
    private val wave = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND }
    private val rect = RectF()
    private val path = android.graphics.Path()

    private val blinkTimer = object : Runnable {
        override fun run() {
            blinkStart = System.currentTimeMillis()
            kick()
            postDelayed(this, 2500 + (Math.random() * 4500).toLong())
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        postDelayed(blinkTimer, 2000)
        kick()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(blinkTimer)
        animating = false
        super.onDetachedFromWindow()
    }

    /** Animation anwerfen; sie hält sich selbst am Laufen, solange etwas passiert. */
    fun kick() {
        if (animating || !isAttachedToWindow) return
        animating = true
        postOnAnimation(frame)
    }

    private val frame = object : Runnable {
        override fun run() {
            invalidate()
            val busy = mood != Mood.IDLE || hearing || glow > 0.01f || lvl > 0.01f ||
                System.currentTimeMillis() - blinkStart < 220 || kotlin.math.abs(look) > 0.01f
            if (busy && isAttachedToWindow) postOnAnimation(this) else animating = false
        }
    }

    override fun onDraw(c: Canvas) {
        val t = System.currentTimeMillis() / 1000f
        val w = width.toFloat(); val h = height.toFloat()
        val cx = w / 2; val cy = h / 2; val r = minOf(w, h) / 2
        if (scheibe) c.drawCircle(cx, cy, r * 0.8f, bg)

        val active = mood == Mood.LISTENING || mood == Mood.SPEAKING || hearing
        val target = when (mood) {
            Mood.LISTENING -> floatArrayOf(120f, 255f, 205f)
            Mood.THINKING -> floatArrayOf(170f, 160f, 255f)
            else -> if (hearing) floatArrayOf(120f, 255f, 205f) else floatArrayOf(127f, 232f, 255f)
        }
        for (i in 0..2) color[i] += (target[i] - color[i]) * 0.12f
        val rgb = Color.rgb(color[0].toInt(), color[1].toInt(), color[2].toInt())
        val want = if (mood == Mood.SPEAKING) 0.35f + 0.35f * kotlin.math.abs(sin(t * 8.5f)) else if (active) level else 0f
        lvl += (want - lvl) * (if (want > lvl) 0.4f else 0.15f)
        for (j in bands.indices) bands[j] += ((lvl * (1f - j * 0.15f) * (0.6f + 0.4f * sin(t * (3f + j)))) - bands[j]) * 0.25f
        val wantGlow = when {
            mood == Mood.THINKING -> 0.5f
            mood == Mood.SPEAKING -> 0.5f + lvl * 0.5f
            hearing -> 0.35f + lvl * 0.65f
            else -> 0f
        }
        glow += (wantGlow - glow) * 0.12f

        // Schallwelle: glatter Ring, verformt sich mit der Stimme
        if (glow > 0.01f) {
            val base = r * 0.86f
            for (layer in 1 downTo 0) {
                path.reset()
                val n = 96
                for (k in 0..n) {
                    val a = (k.toFloat() / n) * 2 * Math.PI.toFloat()
                    var d = 0f
                    for (j in bands.indices) d += bands[j] * sin(a * (j + 2) + (if (layer == 0) 1 else -1) * t * (1.6f - j * 0.2f) + phase[j] + layer)
                    val rr = base + layer * r * 0.05f + d * r * (0.07f - layer * 0.02f)
                    val x = cx + kotlin.math.cos(a) * rr; val y = cy + sin(a) * rr
                    if (k == 0) path.moveTo(x, y) else path.lineTo(x, y)
                }
                path.close()
                wave.color = rgb
                wave.alpha = (glow * (if (layer == 0) 235 else 90)).toInt().coerceIn(0, 255)
                wave.strokeWidth = r * (if (layer == 0) 0.045f else 0.03f)
                c.drawPath(path, wave)
            }
            if (mood == Mood.THINKING) {
                val a0 = (t * 2.2f) % (2 * Math.PI.toFloat())
                rect.set(cx - r * 0.86f, cy - r * 0.86f, cx + r * 0.86f, cy + r * 0.86f)
                for (i in 0 until 10) {
                    wave.alpha = (220 * (1 - i / 10f)).toInt()
                    wave.strokeWidth = r * 0.07f
                    c.drawArc(rect, Math.toDegrees((a0 - i * 0.06f).toDouble()).toFloat(), 4f, false, wave)
                }
            }
        }

        // Augen (unverändert: zwei abgerundete Rechtecke), blinzeln, schauen beim Nachdenken umher
        val sinceBlink = System.currentTimeMillis() - blinkStart
        val blink = if (sinceBlink < 200) kotlin.math.abs(kotlin.math.cos(sinceBlink / 200f * Math.PI.toFloat())) else 1f
        look = if (mood == Mood.THINKING) sin(t * 2f) * r * 0.12f else look * 0.85f
        eye.color = rgb
        val ew = r * 0.24f
        val open = when (mood) {
            Mood.LISTENING -> 0.5f
            Mood.THINKING -> 0.3f
            Mood.SPEAKING -> 0.4f - lvl * 0.06f
            else -> if (hearing) 0.47f else 0.42f
        }
        val eh = max(r * 0.05f, r * open * blink)
        val gap = r * 0.18f
        for (side in listOf(-1, 1)) {
            val ex = cx + side * (gap + ew / 2) + look
            rect.set(ex - ew / 2, cy - eh / 2, ex + ew / 2, cy + eh / 2)
            c.drawRoundRect(rect, ew * 0.35f, ew * 0.35f, eye)
        }
    }
}

/** Das schwebende Symbol in der Bildschirmecke, mit kurzer Untertitel-Zeile für Novas Antworten. */
@SuppressLint("ClickableViewAccessibility")
class Bubble(private val context: Context, private val prefs: Prefs, private val onTap: () -> Unit, private val onLongPress: () -> Unit) {
    private val wm = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val main = Handler(Looper.getMainLooper())
    private fun dp(v: Float) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, context.resources.displayMetrics).toInt()

    val eyes = EyesView(context)
    private val caption = TextView(context).apply {
        setTextColor(Color.rgb(230, 237, 243)); textSize = 13f
        setPadding(dp(12f), dp(7f), dp(12f), dp(8f)); maxWidth = dp(240f); visibility = View.GONE
        // Glas wie auf der Brille: Verlauf hell → dunkel mit feiner heller Kante
        background = GradientDrawable(GradientDrawable.Orientation.TL_BR,
            intArrayOf(Color.argb(235, 76, 84, 98), Color.argb(240, 40, 44, 54), Color.argb(245, 22, 24, 30))).apply {
            cornerRadius = dp(16f).toFloat(); setStroke(dp(1f), Color.argb(80, 255, 255, 255))
        }
    }
    private val root = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        addView(eyes, LinearLayout.LayoutParams(dp(62f), dp(62f)))
        addView(caption, LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(4f) })
    }
    private val lp = WindowManager.LayoutParams(
        WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
        WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
        PixelFormat.TRANSLUCENT,
    )
    private var shown = false
    private val hideCaption = Runnable { caption.visibility = View.GONE }

    init {
        applyCorner()
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        var downX = 0f; var downY = 0f; var startX = 0; var startY = 0; var dragging = false
        val longPress = Runnable { if (!dragging) { dragging = true; onLongPress() } }
        eyes.setOnTouchListener { _, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = e.rawX; downY = e.rawY; dragging = false
                    val loc = IntArray(2); root.getLocationOnScreen(loc)
                    startX = loc[0]; startY = loc[1]
                    main.postDelayed(longPress, 600)
                }
                MotionEvent.ACTION_MOVE -> {
                    if (!dragging && (abs(e.rawX - downX) > slop || abs(e.rawY - downY) > slop)) {
                        dragging = true; main.removeCallbacks(longPress)
                        lp.gravity = Gravity.TOP or Gravity.START
                    }
                    if (dragging && lp.gravity == (Gravity.TOP or Gravity.START)) {
                        lp.x = startX + (e.rawX - downX).toInt(); lp.y = startY + (e.rawY - downY).toInt()
                        runCatching { wm.updateViewLayout(root, lp) }
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    main.removeCallbacks(longPress)
                    if (dragging) {
                        // in die nächste Ecke einrasten
                        val dm = context.resources.displayMetrics
                        val right = e.rawX > dm.widthPixels / 2; val bottom = e.rawY > dm.heightPixels / 2
                        prefs.corner = (if (bottom) 2 else 0) + (if (right) 1 else 0)
                        applyCorner(); runCatching { wm.updateViewLayout(root, lp) }
                    } else if (e.actionMasked == MotionEvent.ACTION_UP) onTap()
                }
            }
            true
        }
    }

    private fun applyCorner() {
        val c = prefs.corner
        val h = if (c % 2 == 1) Gravity.END else Gravity.START
        val v = if (c >= 2) Gravity.BOTTOM else Gravity.TOP
        lp.gravity = h or v
        lp.x = dp(8f); lp.y = if (c >= 2) dp(90f) else dp(36f)
        root.gravity = h
        (eyes.layoutParams as? LinearLayout.LayoutParams)?.gravity = h
    }

    /** Erscheinen: gleitet von oben herein (kommt vom PC). */
    fun show(animated: Boolean = true) = main.post {
        // Verschwindet er gerade noch (Wechsel hin und zurück)? Dann bleibt er einfach da.
        root.animate().cancel()
        root.alpha = 1f; root.translationY = 0f
        if (shown) return@post
        runCatching { wm.addView(root, lp); shown = true }
        if (animated) {
            root.alpha = 0f
            root.translationY = -dp(120f).toFloat()
            root.animate().alpha(1f).translationY(0f).setDuration(650).setInterpolator(DecelerateInterpolator(2f)).start()
        }
    }

    /** Verschwinden: wischt nach oben weg (geht zum PC). */
    fun hide(animated: Boolean = true) = main.post {
        if (!shown) return@post
        if (!animated) { runCatching { wm.removeView(root) }; shown = false; return@post }
        root.animate().alpha(0f).translationY(-dp(140f).toFloat()).setDuration(550).setInterpolator(AccelerateInterpolator(1.6f))
            .withEndAction { runCatching { wm.removeView(root) }; shown = false; root.translationY = 0f; root.alpha = 1f }.start()
    }

    fun mood(m: Mood) = main.post { eyes.mood = m }
    fun level(l: Float) { eyes.level = max(l, eyes.level * 0.7f); if (l > 0.05f) main.post { eyes.kick() } }
    fun hearing(on: Boolean) = main.post { eyes.hearing = on }

    /** Zeigt kurz, was Nova sagt oder gehört hat. */
    fun say(text: String, ms: Long = 7000) = main.post {
        main.removeCallbacks(hideCaption)
        if (text.isBlank()) { caption.visibility = View.GONE; return@post }
        caption.text = text; caption.visibility = View.VISIBLE
        main.postDelayed(hideCaption, max(ms, text.length * 70L))
    }
}
