# Forging

Aplikasi pemrosesan file lokal berbasis Flutter + Rust. File pengguna tidak diunggah.

## Fitur saat ini

- Foto: kompresi dan konversi JPG, PNG, WebP.
- PDF: kompresi stream dan gambar JPEG.
- Video: engine H.264 murni Rust, tanpa FFmpeg; input MP4/MOV H.264 (`avc1` atau `avc3`), output MP4. B-frame didukung dengan antrean POC maksimum 16 frame; profil yang tidak didukung ditolak. Edit list sederhana (satu edit media normal, opsional jeda kosong di awal) didukung. HEVC, VP9, AV1, MKV/WebM, dan format lain belum didukung. Track lain yang kompatibel disalin. H.264 dapat memiliki kewajiban lisensi paten saat distribusi.
- Android, Linux, Windows. Engine foto/PDF/video diunduh per modul lewat **Manajer Modul**; modul bisa dihapus untuk menghemat ruang.

## Struktur

- `app/lib/`: UI, pemilih file, pengaturan, updater.
- `native/`: engine Rust untuk foto, PDF, video.
- `scripts/setup-android.sh`: Android permissions, channel, signing, update installer.
- `.github/workflows/release.yml`: tes, build, Dev prerelease, stable release.

Folder platform dibuat oleh CI dan tidak disimpan di repo.

## Signing Android

Buat keystore sekali, simpan cadangan di luar repo:

```sh
keytool -genkeypair -v -keystore forging.jks -alias forging -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 forging.jks
```

Atur secrets Actions: `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`. Dev dan stable berbagi signing key; package ID berbeda.

## Rilis

- **Dev:** push ke `main`; build APK ditandatangani, diunggah sebagai prerelease `v0.1.<run>-dev`.
- **Stable:** Actions → Release → Run workflow; masukkan versi semver seperti `1.2.3`.
- Aplikasi cek kanalnya sendiri, verifikasi SHA-256 APK sebelum instalasi.

Android dapat memasang update tanpa dialog berulang bila sistem mengizinkan `USER_ACTION_NOT_REQUIRED` untuk aplikasi tersebut. Jika Android tidak menganggap Forging sebagai installer/update owner, installer sistem tetap dapat meminta konfirmasi. Izin “install unknown apps” perlu diaktifkan sekali.

Changelog rilis diambil dari pesan commit; tulis pesan yang jelas bagi pengguna.

## Lisensi

MIT
