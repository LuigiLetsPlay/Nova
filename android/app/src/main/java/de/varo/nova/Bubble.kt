package de.varo.nova

import android.animation.ValueAnimator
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
import android.view.animation.LinearInterpolator
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.sin

enum class Mood { IDLE, LISTENING, THINKING, SPEAKING }

/** Novas Augen als kleiner runder Kreis. */
class EyesView(context: Context) : View(context) {
    var mood = Mood.IDLE
        set(v) { field = v; invalidate() }
    var level = 0f
    private var t = 0f
    private var blinkUntil = 0L
    private var nextBlink = System.currentTimeMillis() + 3000
    private var look = 0f

    private val bg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.argb(235, 2, 3, 5) }
    private val eye = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.rgb(127, 227, 255) }
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; color = Color.rgb(127, 227, 255) }
    private val rect = RectF()

    private val anim = ValueAnimator.ofFloat(0f, 1f).apply {
        duration = 1000; repeatCount = ValueAnimator.INFINITE; interpolator = LinearInterpolator()
        addUpdateListener { t += 0.016f; invalidate() }
    }

    override fun onAttachedToWindow() { super.onAttachedToWindow(); anim.start() }
    override fun onDetachedFromWindow() { anim.cancel(); super.onDetachedFromWindow() }

    override fun onDraw(c: Canvas) {
        val w = width.toFloat(); val h = height.toFloat()
        val cx = w / 2; val cy = h / 2; val r = minOf(w, h) / 2
        c.drawCircle(cx, cy, r * 0.86f, bg)

        // Ring: atmet im Ruhezustand leicht, reagiert beim Zuhören/Sprechen auf die Lautstärke
        val pulse = when (mood) {
            Mood.IDLE -> 0.15f + 0.08f * sin(t * 1.5f)
            Mood.LISTENING -> 0.45f + level * 0.55f
            Mood.THINKING -> 0.3f + 0.25f * sin(t * 6f)
            Mood.SPEAKING -> 0.4f + 0.4f * abs(sin(t * 9f))
        }
        ring.strokeWidth = r * 0.07f
        ring.alpha = (pulse.coerceIn(0f, 1f) * 255).toInt()
        c.drawCircle(cx, cy, r * (0.86f + 0.06f * pulse), ring)

        // Augen: zwei abgerundete Rechtecke, blinzeln ab und zu, schauen beim Nachdenken umher
        val now = System.currentTimeMillis()
        if (now > nextBlink) { blinkUntil = now + 140; nextBlink = now + 2500 + (Math.random() * 4000).toLong() }
        val blink = now < blinkUntil
        look = if (mood == Mood.THINKING) sin(t * 2f) * r * 0.12f else look * 0.9f
        val ew = r * 0.24f
        val eh = if (blink) r * 0.06f else when (mood) {
            Mood.LISTENING -> r * 0.5f
            Mood.SPEAKING -> r * (0.38f + 0.06f * sin(t * 9f))
            else -> r * 0.42f
        }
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
        setPadding(dp(10f), dp(6f), dp(10f), dp(6f)); maxWidth = dp(240f); visibility = View.GONE
        background = GradientDrawable().apply { setColor(Color.argb(230, 14, 17, 23)); cornerRadius = dp(10f).toFloat() }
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

    fun show() = main.post {
        if (!shown) { runCatching { wm.addView(root, lp); shown = true } }
    }

    fun hide() = main.post {
        if (shown) { runCatching { wm.removeView(root) }; shown = false }
    }

    fun mood(m: Mood) = main.post { eyes.mood = m }
    fun level(l: Float) { eyes.level = max(l, eyes.level * 0.7f) }

    /** Zeigt kurz, was Nova sagt oder gehört hat. */
    fun say(text: String, ms: Long = 7000) = main.post {
        main.removeCallbacks(hideCaption)
        if (text.isBlank()) { caption.visibility = View.GONE; return@post }
        caption.text = text; caption.visibility = View.VISIBLE
        main.postDelayed(hideCaption, max(ms, text.length * 70L))
    }
}
