// SPDX-License-Identifier: GPL-3.0-or-later
package test;
import android.os.Bundle;
public class Unsupported extends Column {
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        button("Camera", view -> android.hardware.Camera.open());
        button("Continue", view -> output.setText("Still here"));
    }
}
