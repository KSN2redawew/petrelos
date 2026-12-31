// SPDX-License-Identifier: GPL-3.0-or-later
package android.view;
import android.graphics.Canvas;
public interface SurfaceHolder {
    interface Callback {
        void surfaceCreated(SurfaceHolder holder);
        void surfaceChanged(SurfaceHolder holder, int format, int width, int height);
        void surfaceDestroyed(SurfaceHolder holder);
    }
    void addCallback(Callback listener);
    Canvas lockCanvas();
    void unlockCanvasAndPost(Canvas canvas);
}
