// SPDX-License-Identifier: GPL-3.0-or-later
package android.widget;
public class ListView extends AdapterView<ListAdapter> {
    public ListView(android.content.Context c) { super(c); }
    public native void setAdapter(ListAdapter adapter);
}
