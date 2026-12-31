// SPDX-License-Identifier: GPL-3.0-or-later
package android.content;
public abstract class Context {
    public native java.io.FileInputStream openFileInput(String name) throws java.io.FileNotFoundException;
    public native java.io.FileOutputStream openFileOutput(String name, int mode) throws java.io.FileNotFoundException;
    public native SharedPreferences getSharedPreferences(String name, int mode);
}
