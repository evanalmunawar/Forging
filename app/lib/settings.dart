import 'dart:io';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/material.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'system.dart';

const modes = {
  'default': 'Default (folder Forging)',
  'custom': 'Folder pilihanku',
  'ask': 'Selalu tanya'
};

/// null berarti pengguna membatalkan.
Future<String?> resolveOutput(String folder) async {
  final prefs = await SharedPreferences.getInstance();
  final mode = prefs.getString('mode');
  if (mode == 'ask') return getDirectoryPath();
  final custom = prefs.getString('dir');
  if (mode == 'custom' && custom != null && await Directory(custom).exists())
    return custom;
  return outputDir(folder);
}

Future<void> showSettings(BuildContext context) async {
  final prefs = await SharedPreferences.getInstance();
  if (!context.mounted) return;
  final current = prefs.getString('mode') ?? 'default';
  final mode = await showDialog<String>(
    context: context,
    builder: (c) =>
        SimpleDialog(title: const Text('Simpan hasil ke'), children: [
      for (final m in modes.entries)
        ListTile(
          title: Text(m.value),
          subtitle: m.key == 'custom' && prefs.getString('dir') != null
              ? Text(prefs.getString('dir')!)
              : null,
          trailing: current == m.key ? const Icon(Icons.check) : null,
          onTap: () => Navigator.pop(c, m.key),
        ),
    ]),
  );
  if (mode == null) return;
  if (mode == 'custom') {
    if (!await askStorage()) return;
    final dir = await getDirectoryPath();
    if (dir == null) return;
    await prefs.setString('dir', dir);
  }
  await prefs.setString('mode', mode);
}
