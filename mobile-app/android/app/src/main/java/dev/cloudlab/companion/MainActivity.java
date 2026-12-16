package dev.cloudlab.companion;

import android.graphics.Color;
import android.os.Bundle;
import android.view.Window;
import com.getcapacitor.BridgeActivity;

public class MainActivity extends BridgeActivity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        Window window = getWindow();
        if (window != null) {
            int darkBg = Color.parseColor("#0f0f14");
            window.setStatusBarColor(darkBg);
            window.setNavigationBarColor(darkBg);
        }
    }
}
