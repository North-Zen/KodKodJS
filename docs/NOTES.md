# Catatan Ide (belum dieksekusi)

> Hanya catatan arah. Bukan rencana kerja dan bukan klaim. Feature freeze di `PLAN.md` §3 tetap berlaku.

## 1. Positioning (2026-12-02)

Fokus: **memori kecil**, bukan kecepatan mentah. Target: layanan JS/TS di sekitar ~50 MB, mendekati footprint Go.
Performa dan p99 dicari lewat kompromi (win-win), bukan dikejar lebih dulu.

Pengukuran kasar awal (macOS, server HTTP idle, satu sampel, **build debug**, belum valid sebagai klaim):

| Runtime | RSS idle |
|---|---|
| Go `net/http` | ~10 MB |
| KodKodJS | ~23,5 MB |
| Node v24 | ~46 MB |

Belum diukur: build release, RSS setelah beban/GC, Bun, Linux/container.

## 2. Pengukuran yang perlu dibuat (TODO, belum dikerjakan)

- Ukur RSS per proses lewat `/proc/<pid>/status` (VmRSS, VmHWM) atau `ps`/`time -l`.
  Jangan pakai `RUSAGE_CHILDREN.ru_maxrss` (kumulatif, lihat PLAN A12).
- Skenario: limit memori container (mis. 128 MB), laju request tetap (2-5 ribu req/s), beberapa menit.
  Catat RSS puncak, p50/p99/p99.9, rasio error/503. Pembanding: Go, Node, Bun, Kod.
- Beban pakai `wrk2` atau `oha` dengan laju tetap (hindari coordinated omission).

## 3. Penamaan (belum final selain Mutant)

- Framework ala NestJS langsung di atas `node:http`: **Mutant** (tanpa lapisan Express).
- Struktur internal yang disarankan: `http/` (router + pipeline), `core/` (DI, modul, decorator), `common/` (guard, pipe, interceptor, filter).
- Cek dulu: dukungan `emitDecoratorMetadata` di transpiler oxc, dan PLAN 6.6 (http) harus selesai.
- Alternatif nama bila perlu: Chimera, Feral, Kaiju, Spore.
