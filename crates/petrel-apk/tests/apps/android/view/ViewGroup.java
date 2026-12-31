// SPDX-License-Identifier: GPL-3.0-or-later
package android.view;
public abstract class ViewGroup extends View {
    public ViewGroup(android.content.Context c) { super(c); }
    public native void addView(View child);
}
