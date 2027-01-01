import 'dart:io';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'engine.dart';
import 'module_manager.dart';
import 'settings.dart';
import 'system.dart';
import 'video.dart';
import 'updater.dart';

const heat = [Color(0xFFB3261E), Color(0xFFFF7A1A), Color(0xFFFFD166)];

void main() => runApp(MaterialApp(
      title: 'Forging',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
            seedColor: heat[1],
            brightness: Brightness.dark,
            surface: const Color(0xFF1C2127)),
      ),
      home: const Home(),
    ));

class Home extends StatefulWidget {
  const Home({super.key});
  @override
  State<Home> createState() => _HomeState();
}

class _HomeState extends State<Home> {
  var files = <String>[];
  var kind = 'gambar';
  var vformat = 'mp4';
  var small = false;
  var part = 0.0;
  bool get pdf => kind == 'pdf';
  bool get video => kind == 'video';
  bool get lossless => kind == 'gambar' && format == 'png';
  var autoDelete = false;
  var fromFolder = false;
  final results = <String>[];
  var format = 'jpg';
  var quality = 75.0;
  var done = 0;
  var busy = false;
  var cancel = false;

  @override
  void initState() {
    super.initState();
    checkForUpdate();
  }

  Future<void> checkForUpdate() async {
    final update = await checkForgingUpdate();
    if (!mounted || update == null) return;
    final accepted = await showDialog<bool>(
      context: context,
      builder: (c) => AlertDialog(
        title: const Text('Update Forging tersedia'),
        content: Text(
            'Versi ${update.version} tersedia. Unduh dan pasang sekarang?'),
        actions: [
          TextButton(
              onPressed: () => Navigator.pop(c, false),
              child: const Text('Nanti')),
          FilledButton(
              onPressed: () => Navigator.pop(c, true),
              child: const Text('Update')),
        ],
      ),
    );
    if (accepted != true || !mounted) return;
    final progress = ValueNotifier<double?>(null);
    final download = downloadAndInstall(update, onProgress: (received, total) {
      progress.value = total > 0 ? (received / total).clamp(0.0, 1.0) : null;
    });
    final dialog = showDialog<void>(
      context: context,
      barrierDismissible: false,
      builder: (_) => ValueListenableBuilder<double?>(
        valueListenable: progress,
        builder: (context, value, _) => AlertDialog(
          title: const Text('Mengunduh update'),
          content: Column(mainAxisSize: MainAxisSize.min, children: [
            Text(value == null
                ? 'Mengunduh Forging…'
                : 'Mengunduh ${(value * 100).round()}%'),
            const SizedBox(height: 16),
            LinearProgressIndicator(value: value),
          ]),
        ),
      ),
    );
    try {
      await download;
    } catch (e) {
      if (mounted) say('Update gagal: $e');
    } finally {
      if (mounted) Navigator.of(context, rootNavigator: true).pop();
      await dialog;
      progress.dispose();
    }
  }

  List<String> get types => video
      ? videoTypes
      : pdf
          ? ['pdf']
          : ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'];
  // Di Android, file pilihan satuan hanya salinan cache, jadi aslinya tidak bisa dihapus.
  bool get canDelete => !Platform.isAndroid || fromFolder;
  String name(String path) => path.split(RegExp(r'[/\\]')).last;

  void use(List<String> paths, {required bool folder}) => setState(() {
        files = paths;
        fromFolder = folder;
        results.clear();
        done = 0;
        if (!canDelete) autoDelete = false;
      });

  Future<void> pick() async {
    final picked = await openFiles(acceptedTypeGroups: [
      XTypeGroup(label: kind, extensions: types, mimeTypes: [
        video
            ? 'video/*'
            : pdf
                ? 'application/pdf'
                : 'image/*'
      ]),
    ]);
    use([for (final f in picked) f.path], folder: false);
  }

  Future<void> pickFolder() async {
    if (!await askStorage()) return say('Izin akses file ditolak');
    try {
      final dir = await getDirectoryPath();
      if (dir == null) return;
      final found = [
        await for (final f in Directory(dir).list())
          if (f is File && types.contains(f.path.split('.').last.toLowerCase()))
            f.path
      ]..sort();
      use(found, folder: true);
      if (found.isEmpty) say('Tidak ada file yang cocok di folder itu');
    } catch (e) {
      say('Folder tidak bisa dibuka: $e');
    }
  }

  void say(String text) {
    if (mounted)
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(text)));
  }

  Future<void> start() async {
    if (!await askStorage()) return say('Izin akses file ditolak');
    if (autoDelete) {
      if (!mounted) return;
      final ok = await showDialog<bool>(
        context: context,
        builder: (c) => AlertDialog(
          title: const Text('Hapus file asli?'),
          content: Text(
              '${files.length} file asli akan dihapus permanen setelah hasilnya tersimpan.'),
          actions: [
            TextButton(
                onPressed: () => Navigator.pop(c, false),
                child: const Text('Batal')),
            FilledButton(
                onPressed: () => Navigator.pop(c, true),
                child: const Text('Hapus setelah proses')),
          ],
        ),
      );
      if (ok != true) return;
    }
    final out = await resolveOutput(video
        ? 'Movies'
        : pdf
            ? 'Documents'
            : 'Pictures');
    if (out == null) return;
    setState(() {
      busy = true;
      cancel = false;
      done = 0;
      results.clear();
    });
    try {
      for (final path in List.of(files)) {
        if (cancel) break;
        await background('${done + 1} dari ${files.length}: ${name(path)}');
        String line;
        try {
          final r = video
              ? await runVideo(path, out, vformat, quality.round(), small, (p) {
                  if (mounted) setState(() => part = p);
                })
              : await runJob({
                  'input': path,
                  'out_dir': out,
                  'format': pdf ? 'pdf' : format,
                  'quality': quality.round()
                });
          if (r['error'] != null) throw r['error'] as String;
          String kb(Object? n) => '${((n as int) / 1024).round()} KB';
          line = '${name(path)}: ${kb(r['before'])} menjadi ${kb(r['after'])}';
          if (autoDelete) await File(path).delete();
        } catch (e) {
          line = '${name(path)}: $e';
        }
        done++;
        part = 0;
        results.add(line);
        if (mounted) setState(() {});
      }
      say('Hasil ada di $out');
    } catch (e) {
      say('Gagal: $e');
    } finally {
      await stopBackground();
      if (mounted)
        setState(() {
          busy = false;
          if (autoDelete) files = [];
        });
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
        appBar: AppBar(title: const Text('Forging'), actions: [
          IconButton(
              icon: const Icon(Icons.extension),
              tooltip: 'Manajer Modul',
              onPressed: busy
                  ? null
                  : () => Navigator.push(
                      context,
                      MaterialPageRoute(
                          builder: (_) => const ModuleManagerPage()))),
          IconButton(
              icon: const Icon(Icons.settings),
              tooltip: 'Pengaturan',
              onPressed: busy ? null : () => showSettings(context)),
        ]),
        body: SafeArea(
          child: ListView(padding: const EdgeInsets.all(20), children: [
            TweenAnimationBuilder<double>(
              tween: Tween(begin: 0, end: 1),
              duration: const Duration(milliseconds: 650),
              curve: Curves.easeOutCubic,
              builder: (context, value, child) => Transform.translate(
                offset: Offset(0, 14 * (1 - value)),
                child: Opacity(opacity: value, child: child),
              ),
              child: Container(
                margin: const EdgeInsets.only(bottom: 22),
                padding: const EdgeInsets.all(22),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(24),
                  border: Border.all(color: heat[1].withOpacity(0.35)),
                  gradient: const LinearGradient(
                    begin: Alignment.topLeft,
                    end: Alignment.bottomRight,
                    colors: [
                      Color(0xFF332018),
                      Color(0xFF1B2027),
                      Color(0xFF15191E)
                    ],
                  ),
                  boxShadow: [
                    BoxShadow(
                        color: heat[0].withOpacity(0.16),
                        blurRadius: 26,
                        offset: const Offset(0, 12))
                  ],
                ),
                child: Row(children: [
                  Container(
                    width: 54,
                    height: 54,
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(17),
                      gradient: const LinearGradient(colors: heat),
                    ),
                    child: const Icon(Icons.local_fire_department_rounded,
                        color: Colors.white, size: 31),
                  ),
                  const SizedBox(width: 16),
                  const Expanded(
                      child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                        Text('FORGING',
                            style: TextStyle(
                                fontSize: 19,
                                fontWeight: FontWeight.w800,
                                letterSpacing: 2.2)),
                        SizedBox(height: 5),
                        Text('File tools, forged locally.',
                            style: TextStyle(color: Colors.white70)),
                      ])),
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                    decoration: BoxDecoration(
                        color: Colors.black26,
                        borderRadius: BorderRadius.circular(20)),
                    child: Text(
                        const String.fromEnvironment('FORGING_CHANNEL',
                                defaultValue: 'stable')
                            .toUpperCase(),
                        style: const TextStyle(
                            fontSize: 10,
                            letterSpacing: 1.1,
                            fontWeight: FontWeight.bold)),
                  ),
                ]),
              ),
            ),
            SegmentedButton<String>(
              segments: const [
                ButtonSegment(value: 'gambar', label: Text('Gambar')),
                ButtonSegment(value: 'pdf', label: Text('PDF')),
                ButtonSegment(value: 'video', label: Text('Video'))
              ],
              selected: {kind},
              onSelectionChanged: busy
                  ? null
                  : (s) {
                      setState(() => kind = s.first);
                      use([], folder: false);
                    },
            ),
            const SizedBox(height: 20),
            Row(children: [
              Expanded(
                  child: OutlinedButton(
                      onPressed: busy ? null : pick,
                      child: const Text('Pilih file'))),
              const SizedBox(width: 12),
              Expanded(
                  child: OutlinedButton(
                      onPressed: busy ? null : pickFolder,
                      child: const Text('Pilih folder'))),
            ]),
            Text('${files.length} file dipilih'),
            const SizedBox(height: 20),
            if (video) ...[
              SegmentedButton<String>(
                segments: [
                  for (final f in videoOutputs)
                    ButtonSegment(value: f, label: Text(f.toUpperCase()))
                ],
                selected: {vformat},
                onSelectionChanged:
                    busy ? null : (s) => setState(() => vformat = s.first),
              ),
              SwitchListTile(
                title: const Text('Ukuran kecil (lebih lama)'),
                value: small,
                onChanged: busy ? null : (v) => setState(() => small = v),
              ),
            ],
            if (kind == 'gambar')
              SegmentedButton<String>(
                segments: [
                  for (final f in ['jpg', 'png', 'webp'])
                    ButtonSegment(value: f, label: Text(f.toUpperCase()))
                ],
                selected: {format},
                onSelectionChanged:
                    busy ? null : (s) => setState(() => format = s.first),
              ),
            const SizedBox(height: 20),
            Text(lossless
                ? 'PNG disimpan tanpa mengurangi kualitas'
                : 'Kualitas ${quality.round()}'),
            Slider(
                value: quality,
                min: 10,
                max: 100,
                onChanged: busy || lossless
                    ? null
                    : (v) => setState(() => quality = v)),
            CheckboxListTile(
              value: autoDelete,
              title: const Text('Hapus file asli setelah berhasil'),
              subtitle: canDelete
                  ? null
                  : const Text('Di Android hanya untuk mode folder'),
              onChanged: busy || !canDelete
                  ? null
                  : (v) => setState(() => autoDelete = v!),
            ),
            FilledButton(
              onPressed: busy
                  ? () => setState(() => cancel = true)
                  : files.isEmpty
                      ? null
                      : start,
              child: Text(busy ? 'Batalkan' : 'Proses'),
            ),
            const SizedBox(height: 16),
            if (files.isNotEmpty) ...[
              // Batang progres seperti logam yang memanas.
              Container(
                height: 10,
                alignment: Alignment.centerLeft,
                color: Colors.white10,
                child: AnimatedFractionallySizedBox(
                  duration: const Duration(milliseconds: 300),
                  widthFactor: ((done + part) / files.length).clamp(0, 1),
                  heightFactor: 1,
                  child: const DecoratedBox(
                      decoration: BoxDecoration(
                          gradient: LinearGradient(colors: heat))),
                ),
              ),
              Text('$done dari ${files.length} selesai'),
            ],
            for (final r in results) ListTile(title: Text(r)),
          ]),
        ),
      );
}
