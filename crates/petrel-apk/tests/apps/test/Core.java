// SPDX-License-Identifier: GPL-3.0-or-later
package test;
import java.util.*;
public class Core {
    public static String run() {
        ArrayList<Integer> values = new ArrayList<>();
        values.add(Integer.parseInt("23"));
        values.add((int)Math.sqrt(49));
        Map<String, Integer> map = new HashMap<>();
        int sum = 0;
        for (int n : values) sum += n;
        map.put("sum", sum);
        return "total " + String.format("%03d", map.get("sum"));
    }
}
