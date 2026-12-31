import 'dart:io';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'engine.dart';
import 'settings.dart';
import 'system.dart';
import 'video.dart';

const heat = [Color(0xFFB3261E), Color(0xFFFF7A1A), Color(0xFFFFD166)];

void main() => runApp(MaterialApp(
      title: 'Forging',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(seedColor: heat[1], brightness: Brightness.dark, surface: const Color(0xFF1C2127)),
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

  List<String> get types => video ? videoTypes : pdf ? ['pdf'] : ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'];
  // Di Android, file pilihan satuan hanya salinan cache, jadi aslinya tidak bisa dihapus.
  bool get canDelete => !Platform.isAndroid || fromFolder;
  String name(String path) => path.split(RegExp(r'[/\\]')).last;

  void use(List<String> paths, {required bool folder}) => setState(() {
        files = paths; fromFolder = folder; results.clear(); done = 0;
        if (!canDelete) autoDelete = false;
      });

  Future<void> pick() async {
    final picked = await openFiles(acceptedTypeGroups: [
      XTypeGroup(label: kind, extensions: types, mimeTypes: [video ? 'video/*' : pdf ? 'application/pdf' : 'image/*']),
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
          if (f is File && types.contains(f.path.split('.').last.toLowerCase())) f.path
      ]..sort();
      use(found, folder: true);
      if (found.isEmpty) say('Tidak ada file yang cocok di folder itu');
    } catch (e) {
      say('Folder tidak bisa dibuka: $e');
    }
  }

  void say(String text) {
    if (mounted) ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(text)));
  }

  Future<void> start() async {
    if (!await askStorage()) return say('Izin akses file ditolak');
    if (autoDelete) {
      if (!mounted) return;
      final ok = await showDialog<bool>(
        context: context,
        builder: (c) => AlertDialog(
          title: const Text('Hapus file asli?'),
          content: Text('${files.length} file asli akan dihapus permanen setelah hasilnya tersimpan.'),
          actions: [
            TextButton(onPressed: () => Navigator.pop(c, false), child: const Text('Batal')),
            FilledButton(onPressed: () => Navigator.pop(c, true), child: const Text('Hapus setelah proses')),
          ],
        ),
      );
      if (ok != true) return;
    }
    final out = await resolveOutput(video ? 'Movies' : pdf ? 'Documents' : 'Pictures');
    if (out == null) return;
    setState(() { busy = true; cancel = false; done = 0; results.clear(); });
    try {
      for (final path in List.of(files)) {
        if (cancel) break;
        await background('${done + 1} dari ${files.length}: ${name(path)}');
        String line;
        try {
          final r = video
              ? await runVideo(path, out, vformat, quality.round(), small, (p) { if (mounted) setState(() => part = p); })
              : await runJob({'input': path, 'out_dir': out, 'format': pdf ? 'pdf' : format, 'quality': quality.round()});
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
      if (mounted) setState(() { busy = false; if (autoDelete) files = []; });
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
        appBar: AppBar(title: const Text('Forging'), actions: [
          IconButton(icon: const Icon(Icons.settings), tooltip: 'Pengaturan', onPressed: busy ? null : () => showSettings(context)),
        ]),
        body: SafeArea(
          child: ListView(padding: const EdgeInsets.all(20), children: [
            SegmentedButton<String>(
              segments: const [ButtonSegment(value: 'gambar', label: Text('Gambar')), ButtonSegment(value: 'pdf', label: Text('PDF')), ButtonSegment(value: 'video', label: Text('Video'))],
              selected: {kind},
              onSelectionChanged: busy ? null : (s) { setState(() => kind = s.first); use([], folder: false); },
            ),
            const SizedBox(height: 20),
            Row(children: [
              Expanded(child: OutlinedButton(onPressed: busy ? null : pick, child: const Text('Pilih file'))),
              const SizedBox(width: 12),
              Expanded(child: OutlinedButton(onPressed: busy ? null : pickFolder, child: const Text('Pilih folder'))),
            ]),
            Text('${files.length} file dipilih'),
            const SizedBox(height: 20),
            if (video) ...[
              SegmentedButton<String>(
                segments: [for (final f in videoOutputs) ButtonSegment(value: f, label: Text(f.toUpperCase()))],
                selected: {vformat},
                onSelectionChanged: busy ? null : (s) => setState(() => vformat = s.first),
              ),
              SwitchListTile(
                title: const Text('Ukuran kecil (lebih lama)'),
                value: small,
                onChanged: busy ? null : (v) => setState(() => small = v),
              ),
            ],
            if (kind == 'gambar') SegmentedButton<String>(
              segments: [for (final f in ['jpg', 'png', 'webp']) ButtonSegment(value: f, label: Text(f.toUpperCase()))],
              selected: {format},
              onSelectionChanged: busy ? null : (s) => setState(() => format = s.first),
            ),
            const SizedBox(height: 20),
            Text(lossless ? 'PNG disimpan tanpa mengurangi kualitas' : 'Kualitas ${quality.round()}'),
            Slider(value: quality, min: 10, max: 100, onChanged: busy || lossless ? null : (v) => setState(() => quality = v)),
            CheckboxListTile(
              value: autoDelete,
              title: const Text('Hapus file asli setelah berhasil'),
              subtitle: canDelete ? null : const Text('Di Android hanya untuk mode folder'),
              onChanged: busy || !canDelete ? null : (v) => setState(() => autoDelete = v!),
            ),
            FilledButton(
              onPressed: busy ? () { setState(() => cancel = true); if (video) cancelVideo(); } : files.isEmpty ? null : start,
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
                  child: const DecoratedBox(decoration: BoxDecoration(gradient: LinearGradient(colors: heat))),
                ),
              ),
              Text('$done dari ${files.length} selesai'),
            ],
            for (final r in results) ListTile(title: Text(r)),
          ]),
        ),
      );
}
