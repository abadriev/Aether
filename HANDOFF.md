# HANDOFF — Aether

Последнее обновление: 2026-12-30

## 1. Текущий статус
- **Этап 1 (Фундамент: workspace, домен, БД, спайк UI 1b) — ЗАВЕРШЁН** (`999fcfb`, `f3cb883`).
- **Этап 2 (Медиатека: `aether-library`, сканер, теги, приоритет `.flac`, обложки, watcher, `aether-cli scan`) — ЗАВЕРШЁН.**
- Все критерии DoD Этапов 1 и 2 выполнены и зафиксированы реальными замерами в `docs/PERF_BUDGET.md`.

## 2. Что создано и где точки входа
- Конфигурация workspace: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml`, `deny.toml`, `clippy.toml`, `.gitignore`.
- `crates/aether-domain`: все доменные ID, перечисления (`ProviderId`, `Origin`, `ResolverId`, `Availability`, `SpeedMode` и др.), `format.rs` (FLAC-first `quality_rank` и `canonical_ext`), DTO, `sound.rs`, `events.rs`, `error.rs`, `normalize.rs`, `fractional_index.rs`.
- `crates/aether-db`: миграция `migrations/0001_init.sql` (25 таблиц, 25 индексов включая `ix_media_files_track_best`, 2 триггера, `track_fts`), поток писателя `writer.rs`, пул читателей `readers.rs` с `sqlite3_interrupt`, `fts.rs` и 15 репозиториев в `src/repo/` (включая `find_duplicate_match`, `list_for_root`, `update_moved`, `update_probed`, `list_all_hashes`).
- `crates/aether-library`:
  - `walk.rs`: параллельный обход `jwalk` с регистронезависимым фильтром расширений и отменой;
  - `diff.rs`: инкрементальный diff по `(path, size, mtime_ns)` + распознавание переносов по частичному BLAKE3-хэшу (первые + последние 64 КБ + размер);
  - `probe.rs`: `lofty` + magic-bytes классификация (включая WebM/Matroska, ALAC vs AAC, переименованные FLAC) под `catch_unwind`;
  - `artwork.rs`: дедупликация обложек по `blake3` до декодирования + генерация миниатюр 96/512 px через `fast_image_resize`;
  - `ingest.rs`: пакетные транзакции по 500 файлов, склейка дублей `.mp3`/`.flac` к одному `TrackId` с автоматическим приоритетом `.flac`;
  - `scanner.rs`: оркестрация `walk → diff → bounded rayon → bounded channel(64) → ingest` с троттлингом прогресса ≤ 5 Гц;
  - `watcher.rs`: `notify-debouncer-mini` с дебаунсом 2 с и обработкой `Rescan`.
- `crates/aether-cli`: `bench-db`, `scan <dir>`, `bench-scan`.
- `crates/aether-ffi` + `app/`: спайк 1b на Flutter 3.50.4 + `flutter_rust_bridge` 2.13.0 с оконным LRU-списком на 50 000 треков.

## 3. Подтверждённые проверки и команды (все с кодом выхода 0)
- `cargo fmt --check` — 0
- `cargo clippy --offline --workspace --all-targets -- -D warnings` — 0
- `cargo test --offline --workspace` — 0 (14/14 тестов: 9 в `aether-domain`, 4 в `aether-db`, 1 комплексный в `aether-library/tests/scanner.rs`)
- `cargo deny check licenses bans sources` — 0 (`bans ok, licenses ok, sources ok`, GPL/LGPL отсутствуют)
- `cargo run --offline --release -p aether-cli -- bench-db` — 0 (SQLite `3.55.0`, вставка 50k за `1.507 с`, FTS5 `p95 = 4.50 мс`)
- `aether-cli bench-scan --count 10000` (Release) — 0 (первичный скан `5.829 с`, повторный без изменений `1.142 с`, отмена `0.59 мс`, `PeakWorkingSet64 = 22.09 МБ`)
- `flutter analyze`, `flutter test`, `flutter build windows --release` — 0

## 4. Следующий проверяемый шаг
- **Этап 3 (`crates/aether-audio`):** `symphonia` + `libopus` (FLAC 16/24-bit до 192 кГц, ALAC/AAC `.m4a`, MP3, WAV/AIFF, OGG Vorbis, Ogg/WebM Opus), `cpal`, `rubato`, `rtrb` с протоколом flush, gapless, `CaptureOutput`, Звуковая лаборатория (`FxChain` со всеми блоками кроме стемов: `signalsmith-stretch`, 10-полосный `biquad` EQ, компрессор, дилей, реверб, стерео, true-peak лимитер, A-B луп, отзывчивый режим) + `tools/make-fixtures.ps1` и подкоманды `aether-cli play` / `fx`.
