# HANDOFF — Aether

Последнее обновление: 2026-12-30

## 1. Текущий статус
- **Этап 1 (Фундамент: workspace, домен, БД, спайк UI 1b) — ЗАВЕРШЁН** (`999fcfb`, `f3cb883`).
- **Этап 2 (Медиатека: `aether-library`, сканер, теги, приоритет `.flac`, обложки, watcher, `aether-cli scan`) — ЗАВЕРШЁН** (`b7008bd`).
- **Этап 3 (Аудио-движок `aether-audio`, Звуковая лаборатория `FxChain`, `aether-cli play`/`fx`, 7 DoD-тестов и 300-трековый soak-тест) — ЗАВЕРШЁН** (`c8673d4`).
- **Этап 4 (Ядро `aether-core`, полный FFI `aether-ffi` и десктопный локальный плеер + Звуковая лаборатория во Flutter `app/`) — ЗАВЕРШЁН.**
- Релизный исполняемый файл собран и готов к ручному запуску: `Aether/app/build/windows/x64/runner/Release/aether_app.exe` (рядом автоматически лежит `aether_ffi.dll`).

## 2. Что создано и где точки входа
- `crates/aether-domain`: доменные ID, перечисления, `format.rs` (FLAC-first `quality_rank` и `canonical_ext`), DTO, `sound.rs`, `events.rs`, `error.rs`, `normalize.rs`, `fractional_index.rs`.
- `crates/aether-db`: миграция `0001_init.sql` (25 таблиц, 25 индексов, FTS5), `writer.rs`, `readers.rs` (`sqlite3_interrupt`), `fts.rs` и 15 репозиториев (на Этапе 4 добавлены `queue::insert_after`/`list_entries`/`set_shuffle_keys`, `sound::get_preset`/`delete_track_sound`, `tracks::increment_play_count`/`remove_root_media`).
- `crates/aether-library`: `walk.rs`, `diff.rs`, `probe.rs`, `artwork.rs`, `ingest.rs`, `scanner.rs`, `watcher.rs`.
- `crates/aether-audio`: `symphonia 0.6.1` + `opus2 0.4.0`, `cpal 0.18.2`, `rubato 5.2.0`, `rtrb 0.4.1`, `biquad 0.6.0`, `signalsmith-stretch 0.1.3`, полная `FxChain` и `CaptureOutput`.
- `crates/aether-core`:
  - `lib.rs`, `apis.rs`: фасад `AetherCore` (`start`, `start_background_services`, `events`, 8 суб-API, `shutdown`).
  - `host.rs`, `desktop_host.rs`: `PlatformHost`, `TestHost`, `DesktopHost` (`dirs`, SMTC через `souvlaki` на скрытом Win32 HWND, нативный диалог выбора папки `pick_folder_dialog` через `IFileOpenDialog`).
  - `event_bus.rs`: коалесцирование и троттлинг событий (`Snapshot` при подписке, `Position` ≤ 4 Гц, `Scan` ≤ 5 Гц, `Levels` ≤ 20 Гц, `LibraryChanged` 250 мс).
  - `lists.rs`, `queue_mgr.rs`, `playback.rs`, `sound_ctrl.rs`: реестр `ListHandle`, очередь с персистентным shuffle/repeat/«играть следующим», ленивый запуск `AudioEngine` с gapless-предзагрузкой и автосохранением каждые 10 с, 7 встроенных пресетов Звуковой лаборатории и дисковый кэш пиков волн (`cache/waveforms/<blake3>.bin`).
  - `tests/core_integration.rs`: холодный старт на 20k БД (`22.38 мс`) + полный e2e цикл с проверкой восстановления после перезапуска.
- `crates/aether-ffi`: полный FFI-слой `src/api/core_api.rs` + сгенерированные биндинги `frb_generated.rs` и `app/lib/src/rust/`.
- `app/` (Flutter `3.50.4` + `material_ui` + `flutter_rust_bridge 2.13.0`):
  - `lib/core/{aether_state.dart, formatting.dart, theme/*}`, `lib/data/windowed_list_source.dart` (100-строчные окна, LRU 10 окон).
  - `lib/features/shell/app_shell.dart` (сайдбар, контент, правые док-панели, плеер-бар, горячие клавиши).
  - `lib/features/library/{library_page, track_row, albums_grid, artists_page}.dart`.
  - `lib/features/search/search_page.dart` (FTS5 с дебаунсом 150 мс).
  - `lib/features/playlists/playlist_page.dart` (drag-and-drop `ReorderableListView`).
  - `lib/features/queue/queue_panel.dart`, `lib/features/player/{player_bar, seek_bar, now_playing_page}.dart`.
  - `lib/features/sound_lab/{sound_lab_panel, level_meter, loop_waveform, eq_editor}.dart`.
  - `lib/features/settings/settings_page.dart`.

## 3. Подтверждённые проверки и команды (все с кодом выхода 0)
- `cargo fmt --check` — 0
- `cargo clippy --offline --workspace --all-targets -- -D warnings` — 0
- `cargo test --offline --workspace` — 0 (25/25: 9 `aether-domain`, 4 `aether-db`, 1 `aether-library`, 9 `aether-audio`, 2 `aether-core`)
- `cargo deny check licenses bans sources` — 0 (`bans ok, licenses ok, sources ok`, GPL/LGPL отсутствуют)
- `cargo build --offline --release -p aether-ffi` — 0 (`aether_ffi.dll` 11.10 МБ)
- `flutter analyze` — 0 (`No issues found!`)
- `flutter test` — 0 (`+1: All tests passed!`)
- `flutter build windows --release` — 0 (`aether_app.exe` с автоматически скопированной `aether_ffi.dll`)
- `tools/bench-startup.ps1` на БД 20 000 треков (Release, 3 прогона) — 0 (`Idle WorkingSet: 146.72 / 139.85 / 141.73 МБ` ≤ 150 МБ; окно: `1650.6 / 1160.2 / 1283.0 мс`)

## 4. Следующий проверяемый шаг
- **Этап 5 (Бесплатные онлайн-каталоги и каскад резолверов без API-ключей — `crates/aether-providers`):**
  - Общий HTTP-клиент с rate limit и отменой.
  - Бесключевые каталоги: `DeezerPublic` (с ISRC), резерв `ItunesPublic` и `MusicBrainz`, `SoundCloud Web v2` (автоизвлечение `client_id`), `Audius`, `Piped`.
  - Каскад `AudioResolver`: `LocalMatch` → опциональный `OpenSubsonic` → `Audius` / `Piped` / `SoundCloud Web v2` → опциональный `Cobalt` v10 / локальный `yt-dlp`.
  - `matcher.rs` + `quality.rs` (строгий приоритет честного `.flac`, отсев 30-секундных сниппетов SoundCloud Go+), `wiremock`-тесты, `SearchApi::remote`, вкладки онлайн-поиска в UI и `aether-cli search --remote`.
