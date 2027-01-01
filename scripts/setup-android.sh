#!/usr/bin/env bash
# Menyetel proyek Android hasil `flutter create`: label, izin, tanda tangan.
set -euo pipefail
cd app/android/app
label=Forging
if [[ "${FORGING_CHANNEL:-stable}" == dev ]]; then label=Forging-Dev; fi
sed -i "s/android:label=\"forging\"/android:label=\"$label\"/" src/main/AndroidManifest.xml
m=src/main/AndroidManifest.xml
perms=""
for p in MANAGE_EXTERNAL_STORAGE READ_EXTERNAL_STORAGE WRITE_EXTERNAL_STORAGE FOREGROUND_SERVICE FOREGROUND_SERVICE_DATA_SYNC POST_NOTIFICATIONS WAKE_LOCK INTERNET REQUEST_INSTALL_PACKAGES UPDATE_PACKAGES_WITHOUT_USER_ACTION; do
  perms+="<uses-permission android:name=\"android.permission.$p\"/>"
done
sed -i "s|<application|$perms\n    <application android:requestLegacyExternalStorage=\"true\"|" $m
sed -i 's|</application>|<service android:name="com.pravera.flutter_foreground_task.service.ForegroundService" android:foregroundServiceType="dataSync" android:exported="false"/><receiver android:name=".UpdateReceiver" android:exported="false"/>\n    </application>|' "$m"
mkdir -p src/main/kotlin/id/my/evanalmunawar/forging
cat > src/main/kotlin/id/my/evanalmunawar/forging/MainActivity.kt <<'KOTLIN'
package id.my.evanalmunawar.forging

import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.FileInputStream

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "forging/updater")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "abi" -> result.success(Build.SUPPORTED_ABIS.firstOrNull())
                    "install" -> {
                        val path = call.argument<String>("path")
                        if (path == null) result.error("missing_path", "APK path missing", null)
                        else try {
                            installUpdate(File(path))
                            result.success(null)
                        } catch (error: Exception) {
                            result.error("install_failed", error.message, null)
                        }
                    }
                    else -> result.notImplemented()
                }
            }
    }

    private fun installUpdate(apk: File) {
        require(apk.isFile && apk.length() > 0) { "APK tidak ditemukan" }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !packageManager.canRequestPackageInstalls()) {
            startActivity(Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
            throw IllegalStateException("Izinkan Forging memasang update, lalu tekan Update lagi")
        }
        val installer = packageManager.packageInstaller
        installer.mySessions.forEach { session ->
            runCatching { installer.abandonSession(session.sessionId) }
        }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(packageName)
        params.setSize(apk.length())
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            FileInputStream(apk).use { input ->
                session.openWrite("base.apk", 0, apk.length()).use { output ->
                    input.copyTo(output)
                    session.fsync(output)
                }
            }
            val intent = Intent(this, UpdateReceiver::class.java).setPackage(packageName)
            val callback = PendingIntent.getBroadcast(
                this, id, intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
            )
            session.commit(callback.intentSender)
        }
    }
}

class UpdateReceiver : android.content.BroadcastReceiver() {
    override fun onReceive(context: android.content.Context, intent: Intent) {
        if (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE) ==
            PackageInstaller.STATUS_PENDING_USER_ACTION
        ) {
            @Suppress("DEPRECATION")
            val confirmation = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
            confirmation?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            if (confirmation != null) context.startActivity(confirmation)
        }
    }
}
KOTLIN
if [[ -f build.gradle.kts ]]; then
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
else
  cat >> build.gradle <<'GROOVY'

android {
    signingConfigs {
        forging {
            storeFile file(System.getenv("KEYSTORE_PATH"))
            storePassword System.getenv("KEYSTORE_PASSWORD")
            keyAlias System.getenv("KEY_ALIAS")
            keyPassword System.getenv("KEY_PASSWORD")
        }
    }
    buildTypes {
        release {
            signingConfig signingConfigs.forging
            if (System.getenv("FORGING_CHANNEL") == "dev") applicationIdSuffix ".dev"
        }
    }
}
GROOVY
fi
