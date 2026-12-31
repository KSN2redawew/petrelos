// SPDX-License-Identifier: GPL-3.0-or-later
package android.widget;
public abstract class AdapterView<T> extends android.view.ViewGroup {
    public AdapterView(android.content.Context c) { super(c); }
    public interface OnItemClickListener {
        void onItemClick(AdapterView<?> list, android.view.View view, int position, long id);
    }
    public native void setOnItemClickListener(OnItemClickListener listener);
}
