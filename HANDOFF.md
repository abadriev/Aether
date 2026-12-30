# HANDOFF — Aether

Последнее обновление: 2026-12-30

## 1. Текущий статус
- **Этап 1 (Фундамент: workspace, домен, БД, спайк UI 1b) — ЗАВЕРШЁН.**
- Все критерии DoD Этапа 1 выполнены и зафиксированы реальными замерами в `docs/PERF_BUDGET.md` и `docs/adr/0001-stack.md`.

## 2. Что создано и где точки входа
- Конфигурация workspace: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml`, `deny.toml`, `clippy.toml`, `.gitignore`.
- `crates/aether-domain`: все доменные ID, перечисления (`ProviderId`, `Origin`, `ResolverId`, `Availability`, `SpeedMode` и др.), `format.rs` (FLAC-first `quality_rank` и `canonical_ext`), DTO, `sound.rs`, `events.rs`, `error.rs`, `normalize.rs`, `fractional_index.rs`.
- `crates/aether-db`: миграция `migrations/0001_init.sql` (25 таблиц, 25 индексов включая `ix_media_files_track_best`, 2 триггера, `track_fts`), выделенный поток писателя `writer.rs` (с коммитом до ответа), пул читателей `readers.rs` с `sqlite3_interrupt`, `fts.rs` и 15 репозиториев в `src/repo/`.
- `crates/aether-cli`: стенд `bench-db` (генерация N синтетических треков + замер вставки, FTS5 и выборки окон).
- `crates/aether-ffi` + `app/`: рабочий спайк 1b на Flutter 3.50.4 + `flutter_rust_bridge` 2.13.0 с оконным LRU-списком (`app/lib/data/windowed_list_source.dart`) на 50 000 треков и живым FTS5-поиском; `app/windows/CMakeLists.txt` автоматически копирует `aether_ffi.dll` рядом с `aether_app.exe`.
- Документация и скрипты: `docs/ARCHITECTURE.md`, `docs/PERF_BUDGET.md`, `docs/adr/0001..0003`, `fixtures/README.md`, `tools/*.ps1`.

## 3. Подтверждённые проверки и команды (все с кодом выхода 0)
- `cargo fmt --check` — 0
- `cargo clippy --offline --workspace --all-targets -- -D warnings` — 0
- `cargo test --offline --workspace` — 0 (13/13 тестов: 9 в `aether-domain`, 4 в `aether-db`)
- `cargo deny check licenses bans sources` — 0 (`bans ok, licenses ok, sources ok`, GPL/LGPL отсутствуют)
- `cargo run --offline --release -p aether-cli -- bench-db` — 0 (SQLite `3.55.0`, вставка 50k за `1.507 с`, FTS5 `p95 = 4.50 мс`, `fetch_rows(100) = 0.78 мс`)
- `flutter analyze` — 0 (`No issues found!`)
- `flutter test` — 0 (`+1: All tests passed!`)
- `flutter build windows --release` — 0 (`aether_app.exe` + `aether_ffi.dll` 2.54 МБ)
- `tools/bench-startup.ps1` (3 прогона на 50k БД) — 0 (окно `892.8–949.3 мс` на тёплом кэше, `Idle WorkingSet 115.6–116.9 МБ`)

## 4. Следующий проверяемый шаг
Этапы 2 и 3 независимы и готовы к старту:
- **Этап 2 (`crates/aether-library`):** сканер `walk → diff → probe (lofty) → ingest`, определение реального кодека/расширения с приоритетом `.flac`, распознавание переносов по частичному хэшу (первые+последние 64 КБ + размер), дедупликация обложек (`blake3`) и генерация миниатюр 96/512 px, `notify` watcher + подкоманда `aether-cli scan <dir>`.
- **Этап 3 (`crates/aether-audio`):** `symphonia` + `libopus` (все форматы включая `FLAC 24/96`, `ALAC/AAC .m4a`, `WebM/Opus`), `cpal`, `rubato`, `rtrb` с протоколом flush, gapless, `CaptureOutput`, Звуковая лаборатория (`FxChain` без стемов) + `tools/make-fixtures.ps1` и `aether-cli play` / `fx`.
