import 'dart:io';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'package:gal/gal.dart';
import 'engine.dart';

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
  var files = <XFile>[];
  final results = <String>[];
  var format = 'jpg';
  var quality = 75.0;
  var done = 0;
  var busy = false;
  var cancel = false;

  Future<void> pick() async {
    final picked = await openFiles(acceptedTypeGroups: const [
      XTypeGroup(label: 'Gambar', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'], mimeTypes: ['image/*']),
    ]);
    setState(() { files = picked; results.clear(); done = 0; });
  }

  Future<void> start() async {
    setState(() { busy = true; cancel = false; done = 0; results.clear(); });
    for (final f in files) {
      if (cancel || !mounted) break;
      String line;
      try {
        final temp = Platform.isAndroid ? await Directory.systemTemp.createTemp() : null;
        final r = await runJob({'input': f.path, 'out_dir': temp?.path ?? File(f.path).parent.path, 'format': format, 'quality': quality.round()});
        if (r['error'] != null) throw r['error'] as String;
        if (temp != null) {
          await Gal.putImage(r['path'] as String);
          await temp.delete(recursive: true);
        }
        String kb(Object? n) => '${((n as int) / 1024).round()} KB';
        line = '${f.name}: ${kb(r['before'])} menjadi ${kb(r['after'])}';
      } catch (e) {
        line = '${f.name} gagal: $e';
      }
      if (mounted) setState(() { results.add(line); done++; });
    }
    if (mounted) setState(() => busy = false);
  }

  @override
  Widget build(BuildContext context) => Scaffold(
        appBar: AppBar(title: const Text('Forging')),
        body: SafeArea(
          child: ListView(padding: const EdgeInsets.all(20), children: [
            OutlinedButton(onPressed: busy ? null : pick, child: Text(files.isEmpty ? 'Pilih gambar' : '${files.length} gambar dipilih')),
            const SizedBox(height: 20),
            SegmentedButton<String>(
              segments: [for (final f in ['jpg', 'png', 'webp']) ButtonSegment(value: f, label: Text(f.toUpperCase()))],
              selected: {format},
              onSelectionChanged: busy ? null : (s) => setState(() => format = s.first),
            ),
            const SizedBox(height: 20),
            Text(format == 'png' ? 'PNG disimpan tanpa mengurangi kualitas' : 'Kualitas ${quality.round()}'),
            Slider(value: quality, min: 10, max: 100, onChanged: busy || format == 'png' ? null : (v) => setState(() => quality = v)),
            FilledButton(
              onPressed: busy ? () => setState(() => cancel = true) : files.isEmpty ? null : start,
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
                  widthFactor: done / files.length,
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
