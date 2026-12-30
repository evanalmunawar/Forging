# Forging

Alat file yang berjalan lokal (Android, Linux, Windows). Flutter + Rust. Tidak ada file yang diunggah.

## Struktur
- `app/lib/` UI (`main.dart`) dan jembatan ke Rust (`engine.dart`)
- `native/` mesin gambar Rust (kompres dan konversi)
- `scripts/setup-android.sh` label, izin, tanda tangan
- `.github/workflows/release.yml` satu workflow untuk dev dan stable

Folder `android/`, `linux/`, `windows/` dibuat otomatis oleh CI, jadi tidak disimpan di repo.

## Persiapan keystore (sekali saja)
    keytool -genkeypair -v -keystore forging.jks -alias forging -keyalg RSA -keysize 4096 -validity 10000
    base64 -w0 forging.jks

Isi di Settings > Secrets and variables > Actions:
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`.

Simpan cadangan `forging.jks` di luar repo. Kalau hilang, aplikasi terpasang tidak bisa di-update.

## Rilis
- **Dev:** push ke `main` (package `id.my.evanalmunawar.forging.dev`).
- **Stable:** Actions > Release > Run workflow (package `id.my.evanalmunawar.forging`).

Changelog diambil dari pesan commit, jadi tulis pesan yang dimengerti pengguna.

## Menambah format gambar
Tambah cabang di `match job.format` pada `native/src/lib.rs`, lalu tambah namanya di `SegmentedButton`.

## Lisensi
MIT
