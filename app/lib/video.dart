import 'engine.dart';

const videoTypes = ['mp4', 'mov'];
const videoOutputs = ['mp4'];

Future<Map<String, dynamic>> runVideo(
  String input,
  String outDir,
  String format,
  int quality,
  bool small,
  void Function(double) progress,
) async {
  progress(0.05);
  final result = await runVideoJob({
    'kind': 'video',
    'input': input,
    'out_dir': outDir,
    'format': format,
    'quality': quality,
    'small': small,
  }, (value) => progress(0.05 + value * 0.95));
  progress(1);
  return result;
}
