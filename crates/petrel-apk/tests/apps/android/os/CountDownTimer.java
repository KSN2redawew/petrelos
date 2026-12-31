// SPDX-License-Identifier: GPL-3.0-or-later
package android.os;
public abstract class CountDownTimer {
    public CountDownTimer(long duration, long interval) {}
    public native CountDownTimer start();
    public abstract void onTick(long left);
    public abstract void onFinish();
}
