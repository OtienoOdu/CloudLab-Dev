import type { CapacitorConfig } from "@capacitor/cli";

const config: CapacitorConfig = {
  appId: "dev.cloudlab.companion",
  appName: "CloudLab",
  webDir: "../mobile-dist",
  server: {
    // http://localhost is a Secure Context in Android WebView (enabling live QR camera + WebCrypto P-256)
    // while avoiding mixed-content blocks when connecting to local LAN Wi-Fi / Tailscale Desktop bridges.
    androidScheme: "http",
    cleartext: true,
    allowNavigation: ["*"],
  },
  android: {
    backgroundColor: "#0f0f14",
    allowMixedContent: true,
    webContentsDebuggingEnabled: false,
  },
  ios: {
    backgroundColor: "#0f0f14",
    contentInset: "automatic",
    preferredContentMode: "mobile",
  },
  plugins: {
    SplashScreen: {
      launchAutoHide: true,
      launchShowDuration: 600,
      backgroundColor: "#0f0f14",
      showSpinner: false,
    },
    StatusBar: {
      style: "DARK",
      backgroundColor: "#0f0f14",
      overlaysWebView: false,
    },
  },
};

export default config;
