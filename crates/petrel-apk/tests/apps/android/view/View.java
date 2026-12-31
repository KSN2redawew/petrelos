// SPDX-License-Identifier: GPL-3.0-or-later
package android.view;
public class View {
    public View(android.content.Context c) {}
    public interface OnClickListener { void onClick(View view); }
    public native void setOnClickListener(OnClickListener listener);
    public native void invalidate();
    protected native void onDraw(android.graphics.Canvas canvas);
    public native boolean onTouchEvent(MotionEvent event);
}
