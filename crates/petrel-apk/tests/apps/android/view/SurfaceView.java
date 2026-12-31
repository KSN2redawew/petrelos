// SPDX-License-Identifier: GPL-3.0-or-later
package android.view;
public class SurfaceView extends View {
    public SurfaceView(android.content.Context context) { super(context); }
    public native SurfaceHolder getHolder();
}
