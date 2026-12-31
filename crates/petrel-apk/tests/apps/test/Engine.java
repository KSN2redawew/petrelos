// SPDX-License-Identifier: GPL-3.0-or-later
package test;
public class Engine {
    static int base = 7;
    interface Op { long apply(long x); }
    static class Twice implements Op {
        public long apply(long x) { return x * 2; }
    }
    public static long run(int x) {
        long[] a = {1, 2, 3, 4};
        Op op = new Twice();
        try {
            switch (x) {
                case 1: return op.apply(a[x]) + base;
                case 10: return 23;
                case 50: return 19;
                default: return 6 / x;
            }
        } catch (ArithmeticException e) { return -9; }
        finally { base++; }
    }
    public static int loop() { while (true) {} }
    public static int recurse() { return recurse() + 1; }
    static int[] sink; public static int array() { sink = new int[20000000]; return sink.length; }
}
