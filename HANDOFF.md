# HANDOFF — Aether

Последнее обновление: 2026-12-30

## 1. Текущий статус
- **Этап 1 (Фундамент: workspace, домен, БД, спайк UI 1b) — ЗАВЕРШЁН** (`999fcfb`, `f3cb883`).
- **Этап 2 (Медиатека: `aether-library`, сканер, теги, приоритет `.flac`, обложки, watcher, `aether-cli scan`) — ЗАВЕРШЁН** (`b7008bd`).
- **Этап 3 (Аудио-движок `aether-audio`, Звуковая лаборатория `FxChain`, `aether-cli play`/`fx`, 7 DoD-тестов и 300-трековый soak-тест) — ЗАВЕРШЁН.**
- Все критерии DoD Этапов 1–3 подтверждены реальными замерами в `docs/PERF_BUDGET.md` (кроме ручной проверки горячего переподключения наушников на физическом `CpalOutput`).

## 2. Что создано и где точки входа
- Конфигурация workspace: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml`, `deny.toml` (добавлена лицензия `MPL-2.0` для `symphonia`), `clippy.toml`, `.gitignore`.
- `crates/aether-domain`: все доменные ID, перечисления, `format.rs` (FLAC-first `quality_rank` и `canonical_ext`), DTO, `sound.rs`, `events.rs`, `error.rs`, `normalize.rs`, `fractional_index.rs`.
- `crates/aether-db`: миграция `migrations/0001_init.sql` (25 таблиц, 25 индексов, 2 триггера, `track_fts`), поток писателя `writer.rs`, пул читателей `readers.rs` с `sqlite3_interrupt`, `fts.rs` и 15 репозиториев.
- `crates/aether-library`: `walk.rs`, `diff.rs`, `probe.rs`, `artwork.rs`, `ingest.rs`, `scanner.rs`, `watcher.rs`.
- `crates/aether-audio`:
  - `decode/{symphonia.rs, opus.rs}`: декодер `symphonia 0.6.1` + адаптер `opus2 0.4.0` (`libopus`) для FLAC 16/24-bit, ALAC/AAC `.m4a`, MP3, WAV/AIFF, OGG Vorbis, Ogg/WebM Opus.
  - `dsp/`: полная цепочка `FxChain` (`stretch.rs` на `signalsmith-stretch` + `rubato` для питча < 1 цента и темпа ±0.5%, `eq.rs` 10-полосный `biquad`, `dynamics.rs`, `delay.rs`, `reverb.rs`, `stereo.rs`, `gain.rs`, `limiter.rs`, `resample.rs`, `fade.rs`, `meter.rs`, `smooth.rs`) с побитовым нейтральным байпасом.
  - `ring.rs`, `shared.rs`, `loop_region.rs`, `pipeline.rs`, `engine.rs`, `render.rs`: lock-free RT-коллбэк (`rtrb` + атомики, протокол flush), gapless pre-open/переключение, A-B луп с кроссфейдом, отзывчивый режим (≤ 80 мс), автовосстановление устройства при `device_lost`.
  - `output/{cpal_out.rs, device.rs, capture.rs}`: `CpalOutput` (WASAPI на Windows) и `CaptureOutput`/`NullOutput` для тестов.
  - Интеграционные тесты: `tests/{decode_fixtures, dsp_neutral, dsp_response, gapless, loop_region, seek, soak}.rs`.
- `crates/aether-cli`: `bench-db`, `scan`, `bench-scan`, `play <files...>`, `fx <file>`.
- `crates/aether-ffi` + `app/`: спайк 1b на Flutter 3.50.4 + `flutter_rust_bridge` 2.13.0.
- `fixtures/` + `tools/make-fixtures.ps1`: 11 синтетических аудиофикстур (9 форматов + 2 части gapless FLAC).

## 3. Подтверждённые проверки и команды (все с кодом выхода 0)
- `cargo fmt --check` — 0
- `cargo clippy --offline --workspace --all-targets -- -D warnings` — 0
- `cargo test --offline --workspace` — 0 (23/23: 9 `aether-domain`, 4 `aether-db`, 1 `aether-library`, 9 `aether-audio` в 6 тест-сьютах; `soak` — ignored по умолчанию)
- `cargo test --offline --release -p aether-audio --test soak -- --ignored --nocapture` — 0 (`8.35 с`, `0` underrun, дрейф `WorkingSet +0.27 МБ`, пик `11.51 МБ`)
- `cargo deny check licenses bans sources` — 0 (`bans ok, licenses ok, sources ok`, GPL/LGPL отсутствуют)
- `aether-cli fx` (Release): нейтральный FLAC 16/44.1 = `0.15% CPU`, 24/96→48 кГц = `0.27% CPU`, полная FX-цепочка = `2.31% CPU` (44.1 кГц) / `5.00% CPU` (96→48 кГц)
- `aether-cli bench-db` и `aether-cli bench-scan --count 10000` (Release) — 0
- `flutter analyze`, `flutter test`, `flutter build windows --release` — 0

> Примечание по сборке `libopus_sys` в изолированном окружении: на Windows внутри sandbox `vswhere` COM и `mspdbsrv.exe` блокируются, поэтому CMake для `libopus_sys` собирался через `CMAKE_GENERATOR=Ninja`, `CC=clang-cl.exe`, `CXX=clang-cl.exe`, `CFLAGS=/arch:AVX2` из `vcvars64.bat`. В обычной оболочке Windows с установленной VS 2026 стандартный `cargo build` работает напрямую.

## 4. Следующий проверяемый шаг
- **Этап 4 (Ядро `aether-core`, полный FFI `aether-ffi` и полноценный локальный плеер в Flutter UI `app/`):**
  - Оркестратор `aether-core` (очередь, история, shuffle, repeat, пресеты Звуковой лаборатории, привязка FX к треку/сессии, сохранение и восстановление состояния).
  - Расширение `aether-ffi` + перегенерация Dart-биндингов (`flutter_rust_bridge_codegen`).
  - Полноценный десктопный UI во Flutter: вкладки медиатеки (треки/альбомы/исполнители/плейлисты/папки), живой FTS5-поиск, нижний бар плеера с обложкой и перемоткой, очередь воспроизведения, панель **Звуковой лаборатории** (скорость, питч, varispeed, 10-полосный EQ, компрессор, дилей, реверб, стерео, лимитер, A-B луп, пресеты), горячие клавиши и системные медиа-кнопки (SMTC).
