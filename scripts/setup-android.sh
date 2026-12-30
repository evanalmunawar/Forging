#!/usr/bin/env bash
# Menyetel proyek Android hasil `flutter create`: label, izin, tanda tangan.
set -euo pipefail
cd app/android/app
sed -i 's/android:label="forging"/android:label="Forging"/' src/main/AndroidManifest.xml
m=src/main/AndroidManifest.xml
perms=""
for p in MANAGE_EXTERNAL_STORAGE READ_EXTERNAL_STORAGE WRITE_EXTERNAL_STORAGE FOREGROUND_SERVICE FOREGROUND_SERVICE_DATA_SYNC POST_NOTIFICATIONS WAKE_LOCK; do
  perms+="<uses-permission android:name=\"android.permission.$p\"/>"
done
sed -i "s|<application|$perms\n    <application android:requestLegacyExternalStorage=\"true\"|" $m
sed -i 's|</application>|<service android:name="com.pravera.flutter_foreground_task.service.ForegroundService" android:foregroundServiceType="dataSync" android:exported="false"/>\n    </application>|' $m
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
