import 'dart:async';
import 'dart:io';
import 'dart:math';
import 'package:ffmpeg_kit_flutter_new_min_gpl/ffmpeg_kit.dart';
import 'package:ffmpeg_kit_flutter_new_min_gpl/ffprobe_kit.dart';
import 'package:ffmpeg_kit_flutter_new_min_gpl/return_code.dart';

const videoTypes = ['mp4', 'mkv', 'mov', 'avi', 'webm', '3gp'];
const videoOutputs = ['mp4', 'mkv', 'mov'];

Future<void> cancelVideo() => FFmpegKit.cancel();

Future<Map<String, dynamic>> runVideo(String input, String outDir, String format, int quality, bool small, void Function(double) progress) async {
  final stem = input.split(RegExp(r'[/\\]')).last.replaceFirst(RegExp(r'\.[^.]*$'), '');
  var path = '$outDir/${stem}_forging.$format';
  for (var n = 2; await File(path).exists(); n++) {
    path = '$outDir/${stem}_forging$n.$format';
  }
  final probe = await FFprobeKit.getMediaInformation(input);
  final seconds = double.tryParse(probe.getMediaInformation()?.getDuration() ?? '') ?? 0;
  // Mode cepat di Android memakai encoder hardware.
  final encoder = !small && Platform.isAndroid
      ? ['-c:v', 'h264_mediacodec', '-b:v', '${500 + quality * 55}k']
      : ['-c:v', 'libx264', '-preset', small ? 'slow' : 'veryfast', '-crf', '${(40 - quality * 0.22).round()}'];
  final args = [
    '-i', input, ...encoder,
    '-vf', 'scale=trunc(iw/2)*2:trunc(ih/2)*2', '-pix_fmt', 'yuv420p',
    '-c:a', 'aac', '-b:a', '128k',
    '-map_metadata', '0', '-metadata', 'comment=Forging',
    if (format != 'mkv') ...['-movflags', '+faststart'],
    '-threads', '${max(1, Platform.numberOfProcessors - 2)}',
    path,
  ];
  final finished = Completer<bool>();
  await FFmpegKit.executeWithArgumentsAsync(
    args,
    (s) async => finished.complete(ReturnCode.isSuccess(await s.getReturnCode())),
    null,
    (st) {
      if (seconds > 0) progress((st.getTime() / 1000 / seconds).clamp(0, 1).toDouble());
    },
  );
  final ok = await finished.future;
  final out = File(path);
  final before = await File(input).length();
  String? error;
  if (!ok) {
    error = 'Dibatalkan atau video gagal diproses';
  } else if (input.toLowerCase().endsWith('.$format') && await out.length() >= before) {
    error = 'Video sudah optimal, tidak disimpan';
  }
  if (error != null) {
    if (await out.exists()) await out.delete();
    return {'error': error};
  }
  return {'path': path, 'before': before, 'after': await out.length()};
}
