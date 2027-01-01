import 'package:flutter/material.dart';
import 'modules.dart';

class ModuleManagerPage extends StatefulWidget {
  const ModuleManagerPage({super.key});
  @override
  State<ModuleManagerPage> createState() => _ModuleManagerPageState();
}

class _ModuleManagerPageState extends State<ModuleManagerPage> {
  final manager = EngineModules();
  final installed = <EngineModule, bool>{};
  EngineModule? busy;
  double? progress;
  bool removing = false;
  String? error;

  @override
  void initState() {
    super.initState();
    refresh();
  }

  Future<void> refresh() async {
    for (final module in EngineModule.values) {
      installed[module] = await manager.isInstalled(module);
    }
    if (mounted) setState(() {});
  }

  Future<void> act(EngineModule module, bool remove) async {
    setState(() {
      busy = module;
      progress = null;
      removing = remove;
      error = null;
    });
    try {
      if (remove) {
        await manager.delete(module);
      } else {
        await manager.download(module, onProgress: (received, total) {
          if (!mounted) return;
          setState(() =>
              progress = total > 0 ? (received / total).clamp(0.0, 1.0) : null);
        });
      }
      await refresh();
    } catch (e) {
      error = '$e';
    } finally {
      if (mounted) setState(() => busy = null);
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
        appBar: AppBar(title: const Text('Manajer Modul')),
        body: ListView(
          padding: const EdgeInsets.all(16),
          children: [
            const Text(
                'Modul mesin disimpan di perangkat dan diverifikasi SHA-256 sebelum dipasang.'),
            if (error != null) ...[
              const SizedBox(height: 12),
              Semantics(
                  liveRegion: true,
                  child: Text(error!,
                      style: TextStyle(
                          color: Theme.of(context).colorScheme.error))),
            ],
            for (final module in EngineModule.values)
              Card(
                child: ListTile(
                  title: Text(module.name.toUpperCase()),
                  subtitle: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(busy == module
                          ? removing
                              ? 'Menghapus modul…'
                              : progress == null
                                  ? 'Menyiapkan unduhan…'
                                  : 'Mengunduh ${(progress! * 100).round()}%'
                          : installed[module] == true
                              ? 'Terpasang'
                              : 'Belum terpasang'),
                      if (busy == module) ...[
                        const SizedBox(height: 8),
                        LinearProgressIndicator(value: progress),
                      ],
                    ],
                  ),
                  leading: Icon(installed[module] == true
                      ? Icons.check_circle
                      : Icons.download),
                  trailing: busy == module
                      ? const SizedBox(
                          width: 24,
                          height: 24,
                          child: CircularProgressIndicator())
                      : installed[module] == true
                          ? Row(mainAxisSize: MainAxisSize.min, children: [
                              IconButton(
                                tooltip: 'Unduh ulang modul ${module.name}',
                                icon: const Icon(Icons.refresh),
                                onPressed: busy == null
                                    ? () => act(module, false)
                                    : null,
                              ),
                              IconButton(
                                tooltip: 'Hapus modul ${module.name}',
                                icon: const Icon(Icons.delete_outline),
                                onPressed: busy == null
                                    ? () => act(module, true)
                                    : null,
                              ),
                            ])
                          : FilledButton(
                              onPressed: busy == null
                                  ? () => act(module, false)
                                  : null,
                              child: const Text('Unduh')),
                ),
              ),
          ],
        ),
      );
}
