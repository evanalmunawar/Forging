import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'package:ffi/ffi.dart';

typedef _Run = Pointer<Utf8> Function(Pointer<Utf8>);
typedef _FreeC = Void Function(Pointer<Utf8>);
typedef _Free = void Function(Pointer<Utf8>);

String _libPath() {
  if (Platform.isAndroid) return 'libforging_image.so';
  final dir = File(Platform.resolvedExecutable).parent.path;
  return Platform.isWindows ? '$dir/forging_image.dll' : '$dir/lib/libforging_image.so';
}

/// Jalan di isolate terpisah supaya UI tetap responsif.
Future<Map<String, dynamic>> runJob(Map<String, Object> job) {
  final input = jsonEncode(job);
  return Isolate.run(() {
    final lib = DynamicLibrary.open(_libPath());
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
