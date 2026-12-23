package io.github.spreadsheets600.komado

import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.os.SystemClock
import android.util.AttributeSet
import android.view.View

/** The cat of src/mascot.rs, playing while a video loads. */
class CatView(context: Context, attributes: AttributeSet) : View(context, attributes) {
    private val strip = context.assets.open("play.png").use(BitmapFactory::decodeStream)
    // Its squares stay sharp.
    private val paint = Paint().apply { isFilterBitmap = false }
    private val from = Rect(0, 0, strip.height, strip.height)
    private val to = Rect()

    override fun onDraw(canvas: Canvas) {
        val frame = (SystemClock.uptimeMillis() / 70 % (strip.width / strip.height)).toInt()
        from.offsetTo(frame * strip.height, 0)
        to.set(0, 0, width, height)
        canvas.drawBitmap(strip, from, to, paint)
        postInvalidateDelayed(70)
    }
}
