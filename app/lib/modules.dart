import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';
import 'package:path_provider/path_provider.dart';

import 'updater.dart';

enum EngineModule { image, pdf, video }

extension on EngineModule {
  String get id => name;
}

class EngineModules {
  static const _abiChannel = MethodChannel('forging/updater');

  Future<String> _platform() async {
    if (Platform.isAndroid) {
      final abi = await _abiChannel.invokeMethod<String>('abi');
      if (!const {'arm64-v8a', 'armeabi-v7a', 'x86_64'}.contains(abi)) {
        throw const HttpException('Arsitektur Android tidak didukung');
      }
      return 'android-$abi';
    }
    if (Platform.isLinux) return 'linux-x64';
    if (Platform.isWindows) return 'windows-x64';
    throw const HttpException('Platform ini tidak didukung');
  }

  String _filename(EngineModule module) =>
      'libforging_${module.id}.${Platform.isWindows ? 'dll' : 'so'}';

  Future<File> _file(EngineModule module) async {
    final root = await getApplicationSupportDirectory();
    return File('${root.path}/engines/${module.id}/${_filename(module)}');
  }

  Future<bool> isInstalled(EngineModule module) async =>
      (await _file(module)).exists();

  Future<void> delete(EngineModule module) async {
    final file = await _file(module);
    if (await file.exists()) await file.delete();
  }

  Future<void> download(EngineModule module,
      {void Function(int received, int total)? onProgress}) async {
    final platform = await _platform();
    final assetName =
        'forging-module-${module.id}-$platform.${Platform.isWindows ? 'dll' : 'so'}';
    final client = HttpClient()..userAgent = 'Forging/$forgingBuild';
    File? temporary;
    try {
      final response = await client.getUrl(Uri.parse(forgingReleaseApi));
      response.headers
          .set(HttpHeaders.acceptHeader, 'application/vnd.github+json');
      final result = await response.close();
      if (result.statusCode != HttpStatus.ok) {
        throw const HttpException('Tidak bisa memeriksa rilis GitHub');
      }
      final releases =
          jsonDecode(await result.transform(utf8.decoder).join()) as List;
      Map<String, dynamic>? selected;
      Map<String, dynamic>? assets;
      for (final raw in releases) {
        final release = raw as Map<String, dynamic>;
        if (release['draft'] == true ||
            release['prerelease'] != (forgingChannel == 'dev')) continue;
        final candidateAssets =
            (release['assets'] as List).cast<Map<String, dynamic>>();
        final metadata =
            candidateAssets.where((a) => a['name'] == 'forging-update.json');
        if (metadata.isEmpty) continue;
        final meta = await _getText(
            client, metadata.first['browser_download_url'] as String);
        final info = jsonDecode(meta) as Map<String, dynamic>;
        if (info['channel'] == forgingChannel &&
            info['build'] is int &&
            (info['build'] as int) >= forgingBuild &&
            candidateAssets.any((a) => a['name'] == assetName) &&
            candidateAssets.any((a) => a['name'] == 'SHA256SUMS')) {
          selected = release;
          assets = {for (final a in candidateAssets) a['name'] as String: a};
          break;
        }
      }
      if (selected == null || assets == null) {
        throw HttpException(
            'Modul $module tidak tersedia untuk $platform / $forgingChannel');
      }
      final checksumText = await _getText(
          client, assets['SHA256SUMS']!['browser_download_url'] as String);
      final match = RegExp(
              r'^([0-9a-fA-F]{64})\s+\*?' + RegExp.escape(assetName) + r'$',
              multiLine: true)
          .firstMatch(checksumText);
      if (match == null)
        throw const HttpException('Hash modul tidak ditemukan di SHA256SUMS');
      final url =
          Uri.parse(assets[assetName]!['browser_download_url'] as String);
      if (url.scheme != 'https' || url.host != 'github.com') {
        throw const HttpException('URL aset GitHub tidak valid');
      }
      final file = await _file(module);
      await file.parent.create(recursive: true);
      temporary = File('${file.path}.download');
      final request = await client.getUrl(url);
      final download = await request.close();
      if (download.statusCode != HttpStatus.ok)
        throw const HttpException('Unduhan modul gagal');
      final sink = temporary.openWrite();
      final digestSink = _DigestSink();
      final hasher = sha256.startChunkedConversion(digestSink);
      var received = 0;
      final total = download.contentLength;
      try {
        await for (final chunk in download) {
          sink.add(chunk);
          hasher.add(chunk);
          received += chunk.length;
          onProgress?.call(received, total);
        }
        hasher.close();
        await sink.flush();
      } finally {
        await sink.close();
      }
      if (digestSink.value?.toString() != match.group(1)!.toLowerCase()) {
        await temporary.delete();
        throw const HttpException('SHA-256 modul tidak cocok');
      }
      if (await file.exists()) await file.delete();
      await temporary.rename(file.path);
    } finally {
      if (temporary != null && await temporary.exists())
        await temporary.delete();
      client.close(force: true);
    }
  }

  Future<String> _getText(HttpClient client, String rawUrl) async {
    final url = Uri.parse(rawUrl);
    if (url.scheme != 'https' || url.host != 'github.com') {
      throw const HttpException('URL aset GitHub tidak valid');
    }
    final request = await client.getUrl(url);
    final response = await request.close();
    if (response.statusCode != HttpStatus.ok)
      throw const HttpException('Aset rilis tidak bisa diunduh');
    return response.transform(utf8.decoder).join();
  }
}

class _DigestSink implements Sink<Digest> {
  Digest? value;
  @override
  void add(Digest digest) => value = digest;
  @override
  void close() {}
}
