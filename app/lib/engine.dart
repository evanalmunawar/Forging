import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'package:ffi/ffi.dart';
import 'modules.dart';
import 'package:path_provider/path_provider.dart';

typedef _Run = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _FreeC = Void Function(Pointer<Utf8>);
typedef _Free = void Function(Pointer<Utf8>);
typedef _ProgressNative = Void Function(Double);
typedef _RunProgress = Pointer<Utf8> Function(
    Pointer<Utf8>, Pointer<NativeFunction<_ProgressNative>>);
typedef _RunProgressDart = Pointer<Utf8> Function(
    Pointer<Utf8>, Pointer<NativeFunction<_ProgressNative>>);

Future<String> _libPath(Map<String, Object> job) async {
  final module = job['kind'] == 'video'
      ? EngineModule.video
      : job['format'] == 'pdf'
          ? EngineModule.pdf
          : EngineModule.image;
  final root = await getApplicationSupportDirectory();
  final file = File(
      '${root.path}/engines/${module.name}/libforging_${module.name}.${Platform.isWindows ? 'dll' : 'so'}');
  if (!await file.exists()) {
    throw StateError(
        'Engine ${module.name} belum terpasang. Buka Manajer Modul untuk mengunduhnya.');
  }
  return file.path;
}

/// Jalan di isolate terpisah supaya UI tetap responsif.
Future<Map<String, dynamic>> runJob(Map<String, Object> job) async {
  final input = jsonEncode(job);
  final path = await _libPath(job);
  return Isolate.run(() {
    final lib = DynamicLibrary.open(path);
    final run = lib.lookupFunction<_Run, _Run>('forging_run');
    final free = lib.lookupFunction<_FreeC, _Free>('forging_free');
    final arg = input.toNativeUtf8();
    final res = run(arg);
    final out = res.toDartString();
    free(res);
    malloc.free(arg);
    return jsonDecode(out) as Map<String, dynamic>;
  });
}

void _runVideoIsolate(List<Object> args) {
  final sendPort = args[0] as SendPort;
  final input = args[1] as String;
  final path = args[2] as String;
  Pointer<Utf8>? arg;
  NativeCallable<_ProgressNative>? callback;
  try {
    final lib = DynamicLibrary.open(path);
    final run = lib.lookupFunction<_RunProgress, _RunProgressDart>(
        'forging_run_with_progress');
    final free = lib.lookupFunction<_FreeC, _Free>('forging_free');
    callback = NativeCallable<_ProgressNative>.isolateLocal(
        (double value) => sendPort.send(value));
    arg = input.toNativeUtf8();
    final res = run(arg, callback.nativeFunction);
    try {
      sendPort.send({'result': res.toDartString()});
    } finally {
      free(res);
    }
  } catch (error) {
    sendPort.send({'error': error.toString()});
  } finally {
    if (arg != null) malloc.free(arg);
    callback?.close();
  }
}

Future<Map<String, dynamic>> runVideoJob(
  Map<String, Object> job,
  void Function(double) progress,
) async {
  final input = jsonEncode(job);
  final path = await _libPath(job);
  final port = ReceivePort();
  final errors = ReceivePort();
  final done = Completer<String>();
  var lastProgress = -1.0;
  final subscription = port.listen((value) {
    if (value is double && (value >= 1 || value - lastProgress >= 0.01)) {
      lastProgress = value;
      progress(value);
    } else if (value is Map && !done.isCompleted) {
      if (value['error'] case final String error) {
        done.completeError(StateError(error));
      } else if (value['result'] case final String result) {
        done.complete(result);
      }
    }
  });
  final errorSubscription = errors.listen((value) {
    if (!done.isCompleted) done.completeError(StateError('$value'));
  });
  try {
    await Isolate.spawn<List<Object>>(
      _runVideoIsolate,
      [port.sendPort, input, path],
      onError: errors.sendPort,
    );
    return jsonDecode(await done.future) as Map<String, dynamic>;
  } finally {
    await subscription.cancel();
    await errorSubscription.cancel();
    port.close();
    errors.close();
  }
}
