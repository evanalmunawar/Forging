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
  final result = await runJob({
    'kind': 'video',
    'input': input,
    'out_dir': outDir,
    'format': format,
    'quality': quality,
    'small': small,
  });
  progress(1);
  return result;
}
