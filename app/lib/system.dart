// Urusan sistem operasi: izin, folder hasil, dan proses background.
import 'dart:io';
import 'package:flutter_foreground_task/flutter_foreground_task.dart';
import 'package:permission_handler/permission_handler.dart';

Future<bool> askStorage() async {
  if (!Platform.isAndroid) return true;
  if (await Permission.manageExternalStorage.request().isGranted) return true;
  return Permission.storage.request().isGranted;
}

Future<String> outputDir(String folder) async {
  final base = Platform.isAndroid
      ? '/storage/emulated/0'
      : Platform.environment[Platform.isWindows ? 'USERPROFILE' : 'HOME']!;
  return (await Directory('$base/$folder/Forging').create(recursive: true))
      .path;
}

/// Di Android, layanan foreground menjaga proses tetap jalan saat pindah aplikasi.
Future<void> background(String text) async {
  if (!Platform.isAndroid) return;
  if (await FlutterForegroundTask.isRunningService) {
    await FlutterForegroundTask.updateService(notificationText: text);
    return;
  }
  FlutterForegroundTask.init(
    androidNotificationOptions: AndroidNotificationOptions(
        channelId: 'forging', channelName: 'Proses Forging'),
    iosNotificationOptions: const IOSNotificationOptions(),
    foregroundTaskOptions:
        ForegroundTaskOptions(eventAction: ForegroundTaskEventAction.nothing()),
  );
  await FlutterForegroundTask.requestNotificationPermission();
  await FlutterForegroundTask.startService(
      notificationTitle: 'Forging', notificationText: text);
}

Future<void> stopBackground() async {
  if (Platform.isAndroid) await FlutterForegroundTask.stopService();
}
