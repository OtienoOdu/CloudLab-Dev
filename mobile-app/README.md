# CloudLab Native Mobile Companion (Android & iOS)

Native Android (`.apk` / `.aab`) and iOS (Xcode) app wrapping the **CloudLab Mobile Companion** with built-in live Camera QR scanning, dark edge-to-edge native UI, and local Wi-Fi / Tailscale / Cloudflare Tunnel connectivity.

## Sync Web Assets After Editing `src/mobile/*`

```bash
cd mobile-app
npm run sync
```

## Build Installable Android APK (Windows / macOS / Linux)

Requires **JDK 17** and **Android SDK 35** (`android/local.properties` points to your SDK).

```bash
cd mobile-app/android
./gradlew assembleDebug
```

Output APK:

```text
mobile-app/android/app/build/outputs/apk/debug/app-debug.apk
```

Transfer `app-debug.apk` to your Android phone (or install via `adb install app-debug.apk`) and pair by scanning the QR code in **CloudLab Desktop → Settings → Mobile Companion**.

## Build Native iOS App (macOS + Xcode)

```bash
cd mobile-app
npm run ios:sync
cd ios/App && pod install
npx cap open ios
```

Select your iPhone or TestFlight target in Xcode and click **Run / Archive**.
