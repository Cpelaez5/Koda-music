package com.koda.player

import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.content.res.ColorStateList
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import com.journeyapps.barcodescanner.CaptureActivity
import com.journeyapps.barcodescanner.DecoratedBarcodeView
import com.journeyapps.barcodescanner.Size

/** The QR reader for invitations: ZXing underneath, Koda's look on top. */
class ScanActivity : CaptureActivity() {
    private var torch = false

    override fun initializeContent(): DecoratedBarcodeView {
        val scanner = DecoratedBarcodeView(this)
        scanner.viewFinder.visibility = View.GONE
        scanner.statusView.visibility = View.GONE
        // Reads a bit beyond the frame: aiming need not be exact.
        val side = (frameSide(resources.displayMetrics.widthPixels) * 1.2f).toInt()
        scanner.barcodeView.framingRectSize = Size(side, side)

        val buttons = LinearLayout(this).apply {
            gravity = Gravity.CENTER
            addView(pill("Cancelar") { finish() })
        }
        if (packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_FLASH)) {
            buttons.addView(pill("Linterna") {
                torch = !torch
                if (torch) scanner.setTorchOn() else scanner.setTorchOff()
                it.isSelected = torch
            })
        }
        val root = FrameLayout(this)
        root.setBackgroundColor(Color.BLACK)
        root.addView(scanner)
        root.addView(Frame(this))
        root.addView(buttons, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM).apply { bottomMargin = dp(64f).toInt() })
        setContentView(root)
        return scanner
    }

    private fun dp(value: Float) = value * resources.displayMetrics.density

    private fun pill(label: String, press: (View) -> Unit) = TextView(this).apply {
        text = label
        textSize = 16f
        gravity = Gravity.CENTER
        isClickable = true
        isFocusable = true
        minHeight = dp(48f).toInt()
        setPadding(dp(24f).toInt(), 0, dp(24f).toInt(), 0)
        val on = arrayOf(intArrayOf(android.R.attr.state_selected), intArrayOf())
        setTextColor(ColorStateList(on, intArrayOf(0xFF06201C.toInt(), 0xFFECECEF.toInt())))
        val shape = GradientDrawable().apply {
            cornerRadius = dp(24f)
            color = ColorStateList(on, intArrayOf(0xFF2DD4BF.toInt(), 0xE61E1E23.toInt()))
        }
        background = RippleDrawable(ColorStateList.valueOf(0x33FFFFFF), shape, null)
        layoutParams = LinearLayout.LayoutParams(-2, -2).apply { setMargins(dp(6f).toInt(), 0, dp(6f).toInt(), 0) }
        setOnClickListener(press)
    }

    /** Everything dimmed but a rounded square, with what to do written above it. */
    private class Frame(context: Context) : View(context) {
        private val density = resources.displayMetrics.density
        private val dim = Paint().apply { color = 0x99000000.toInt() }
        private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFECECEF.toInt()
            style = Paint.Style.STROKE
            strokeWidth = 3 * density
        }
        private val words = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFECECEF.toInt()
            textAlign = Paint.Align.CENTER
            textSize = android.util.TypedValue.applyDimension(android.util.TypedValue.COMPLEX_UNIT_SP, 18f, resources.displayMetrics)
        }
        private val hole = RectF()
        private val around = Path()

        override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
            val half = frameSide(w) / 2f
            hole.set(w / 2f - half, h / 2f - half, w / 2f + half, h / 2f + half)
            around.rewind()
            around.fillType = Path.FillType.EVEN_ODD
            around.addRect(0f, 0f, w.toFloat(), h.toFloat(), Path.Direction.CW)
            around.addRoundRect(hole, 28 * density, 28 * density, Path.Direction.CW)
        }

        override fun onDraw(canvas: Canvas) {
            canvas.drawPath(around, dim)
            canvas.drawRoundRect(hole, 28 * density, 28 * density, edge)
            canvas.drawText("Apunta al código QR de la sala", width / 2f, hole.top - 28 * density, words)
        }
    }

    private companion object {
        fun frameSide(width: Int) = (width * 0.7f).toInt()
    }
}
