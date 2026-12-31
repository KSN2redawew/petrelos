// SPDX-License-Identifier: GPL-3.0-or-later
package android.app;
public class Activity extends android.content.Context {
    protected void onCreate(android.os.Bundle state) {}
    public native void setTitle(CharSequence title);
    public native void setContentView(android.view.View view);
}
