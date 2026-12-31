// SPDX-License-Identifier: GPL-3.0-or-later
package android.content;
public abstract class Context {
    public native SharedPreferences getSharedPreferences(String name, int mode);
}
