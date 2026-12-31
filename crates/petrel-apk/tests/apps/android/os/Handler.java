// SPDX-License-Identifier: GPL-3.0-or-later
package android.os;
public class Handler {
    public native boolean postDelayed(Runnable task, long delay);
    public native void removeCallbacks(Runnable task);
}
