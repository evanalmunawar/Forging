#!/usr/bin/env bash
# Menyetel proyek Android hasil `flutter create`: label, izin, tanda tangan.
set -euo pipefail
cd app/android/app
sed -i 's/android:label="forging"/android:label="Forging"/' src/main/AndroidManifest.xml
sed -i 's|<application|<uses-permission android:name="android.permission.WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="29"/>\n    <application|' src/main/AndroidManifest.xml
cat >> build.gradle.kts <<'KTS'

android {
    signingConfigs {
        create("forging") {
            storeFile = file(System.getenv("KEYSTORE_PATH"))
            storePassword = System.getenv("KEYSTORE_PASSWORD")
            keyAlias = System.getenv("KEY_ALIAS")
            keyPassword = System.getenv("KEY_PASSWORD")
        }
    }
    buildTypes.getByName("release") {
        signingConfig = signingConfigs.getByName("forging")
        if (System.getenv("FORGING_CHANNEL") == "dev") applicationIdSuffix = ".dev"
    }
}
KTS
