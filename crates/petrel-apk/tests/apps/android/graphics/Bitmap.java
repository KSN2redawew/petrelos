// SPDX-License-Identifier: GPL-3.0-or-later
package android.graphics;
public class Bitmap {
    public enum Config { ARGB_8888 }
    public static native Bitmap createBitmap(int width, int height, Config config);
}
