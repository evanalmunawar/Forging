import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';

const _channel = MethodChannel('forging/updater');
const _repo = 'evanalmunawar/Forging';
const _releaseApi = 'https://api.github.com/repos/$_repo/releases?per_page=20';
const forgingBuild = int.fromEnvironment('FORGING_BUILD', defaultValue: 0);
const forgingChannel =
    String.fromEnvironment('FORGING_CHANNEL', defaultValue: 'stable');
const forgingReleaseApi = _releaseApi;

class _DigestSink implements Sink<Digest> {
  Digest? value;
  @override
  void add(Digest digest) => value = digest;
  @override
  void close() {}
}

class ForgingUpdate {
  const ForgingUpdate(this.url, this.name, this.sha256, this.version);

  final Uri url;
  final String name;
  final String sha256;
  final String version;
}

Future<ForgingUpdate?> checkForgingUpdate() async {
  if (!Platform.isAndroid || forgingBuild == 0) return null;
  final client = HttpClient()..userAgent = 'Forging/$forgingBuild';
  try {
    final request = await client.getUrl(Uri.parse(_releaseApi));
    request.headers
        .set(HttpHeaders.acceptHeader, 'application/vnd.github+json');
    final response = await request.close();
    if (response.statusCode != HttpStatus.ok) return null;
    final releases =
        jsonDecode(await response.transform(utf8.decoder).join()) as List;
    final release = releases.cast<Map<String, dynamic>>().firstWhere(
          (r) =>
              r['draft'] != true &&
              r['prerelease'] == (forgingChannel == 'dev'),
          orElse: () => <String, dynamic>{},
        );
    if (release.isEmpty) return null;
    final assets = (release['assets'] as List).cast<Map<String, dynamic>>();
    final metadata =
        assets.firstWhere((a) => a['name'] == 'forging-update.json');
    final metaResponse = await client
        .getUrl(Uri.parse(metadata['browser_download_url'] as String));
    final metaResult = await metaResponse.close();
    if (metaResult.statusCode != HttpStatus.ok) return null;
    final info = jsonDecode(await metaResult.transform(utf8.decoder).join())
        as Map<String, dynamic>;
    if (info['channel'] != forgingChannel ||
        (info['build'] as int) <= forgingBuild) return null;

    final abi = await _channel.invokeMethod<String>('abi');
    if (abi == null ||
        !const {'arm64-v8a', 'armeabi-v7a', 'x86_64'}.contains(abi))
      return null;
    final name = 'forging-$abi.apk';
    final apk = assets.firstWhere((a) => a['name'] == name);
    final checksums = assets.firstWhere((a) => a['name'] == 'SHA256SUMS');
    final sumRequest = await client
        .getUrl(Uri.parse(checksums['browser_download_url'] as String));
    final sumResponse = await sumRequest.close();
    if (sumResponse.statusCode != HttpStatus.ok) return null;
    final sumText = await sumResponse.transform(utf8.decoder).join();
    final prefix = RegExp(r'^([0-9a-f]{64})\s+\*?' + RegExp.escape(name) + r'$',
        multiLine: true);
    final match = prefix.firstMatch(sumText);
    final url = Uri.parse(apk['browser_download_url'] as String);
    if (match == null || url.scheme != 'https' || url.host != 'github.com')
      return null;
    return ForgingUpdate(url, name, match.group(1)!, info['version'] as String);
  } on Object {
    return null;
  } finally {
    client.close(force: true);
  }
}

Future<void> downloadAndInstall(ForgingUpdate update,
    {void Function(int received, int total)? onProgress}) async {
  final client = HttpClient()..userAgent = 'Forging/$forgingBuild';
  final file = File('${Directory.systemTemp.path}/${update.name}');
  try {
    final request = await client.getUrl(update.url);
    final response = await request.close();
    if (response.statusCode != HttpStatus.ok)
      throw const HttpException('Unduhan update gagal');
    final sink = file.openWrite();
    final digestSink = _DigestSink();
    final hash = sha256.startChunkedConversion(digestSink);
    var received = 0;
    final total = response.contentLength;
    try {
      await for (final chunk in response) {
        sink.add(chunk);
        hash.add(chunk);
        received += chunk.length;
        onProgress?.call(received, total);
      }
      hash.close();
      await sink.flush();
    } finally {
      await sink.close();
    }
    if (digestSink.value!.toString() != update.sha256) {
      await file.delete();
      throw const HttpException('Checksum APK tidak cocok');
    }
    await _channel.invokeMethod<void>('install', {'path': file.path});
  } finally {
    client.close(force: true);
  }
}
