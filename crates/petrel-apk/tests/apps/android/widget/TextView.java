// SPDX-License-Identifier: GPL-3.0-or-later
package android.widget;
public class TextView extends android.view.View {
    public TextView(android.content.Context c) { super(c); }
    public native void setText(CharSequence text);
    public native CharSequence getText();
}
