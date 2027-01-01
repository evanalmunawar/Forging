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
