// SPDX-License-Identifier: GPL-3.0-or-later
package android.graphics;
public class Canvas {
    public Canvas(Bitmap target) {}
    public native void drawColor(int color);
    public native void drawBitmap(Bitmap image, float x, float y, Paint paint);
    public native void drawCircle(float x, float y, float radius, Paint paint);
    public native void drawText(String text, float x, float y, Paint paint);
}
