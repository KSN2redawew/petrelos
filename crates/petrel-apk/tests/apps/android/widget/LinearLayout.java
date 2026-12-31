// SPDX-License-Identifier: GPL-3.0-or-later
package android.widget;
public class LinearLayout extends android.view.ViewGroup {
    public LinearLayout(android.content.Context c) { super(c); }
    public native void setOrientation(int direction);
    public static final int VERTICAL = 1;
}
