# Aether — архитектура (v0.1, проект)

> Все цифры производительности в этом документе — **целевые бюджеты**, а не замеры. Реальные значения фиксируются в `docs/PERF_BUDGET.md` по мере прохождения этапов.
> Версии зависимостей здесь намеренно не закреплены: они фиксируются на Этапе 1 через `cargo add` / `flutter pub add` и `Cargo.lock` / `pubspec.lock`.

---

## 0. Решения в одной таблице

| Область | Выбор | Главная причина |
|---|---|---|
| Ядро (вся логика) | **Rust**, edition 2024, Cargo workspace | Нет GC → предсказуемая память и real-time-безопасный аудиопоток; один код компилируется под Windows/macOS/iOS/Android |
| UI | **Flutter** (Dart AOT, рендерер Impeller) + **flutter_rust_bridge v2** | Один UI-код на 4 платформы, GPU-рендер, виртуализированные списки; на порядок легче Electron/WebView |
| БД | **SQLite** (`rusqlite`, bundled) + **FTS5**, WAL, STRICT-таблицы | Встраиваемая, мгновенно открывается, полнотекстовый поиск по префиксам за миллисекунды |
| Декодирование | **symphonia** (включая MKV/WebM и ISO/MP4) + биндинг **`libopus`** | Lossless (**FLAC** 16/24-bit Hi-Res, ALAC, WAV, AIFF) и lossy (MP3, OGG Vorbis, AAC/M4A, Opus/WebM); gapless |
| Вывод звука | **cpal** | WASAPI / CoreAudio / AAudio из одного API |
| Метаданные/обложки | **lofty** | ID3v1/v2, Vorbis Comments, MP4, APE, FLAC Picture |
| Ресемплинг | **rubato** | Качественный ресемплер без аллокаций в рабочем цикле |
| Буфер RT-потока | **rtrb** (lock-free SPSC) | Без блокировок и аллокаций в аудиоколбэке |
| Сеть/асинхронность | **tokio** (ограниченный пул) + **reqwest** (rustls) | Загрузки и API никогда не трогают UI- и аудиопотоки |
| Онлайн-каталог и звук (0 ₽) | Бесключевые **Deezer / iTunes / MusicBrainz** + **SoundCloud Web v2 / Audius / Piped** + опц. **OpenSubsonic / Cobalt / yt-dlp** | Поиск, стриминг и офлайн-кэш работают сразу без платных API-ключей, с приоритетом честного **FLAC** |
| Системный плеер | **souvlaki** на десктопе | Windows SMTC (медиаклавиши, оверлей громкости), macOS Now Playing |
| Звуковая лаборатория | **signalsmith-stretch** (темп/тон), **biquad** (эквалайзер), свои компрессор/дилей/реверб/лимитер, **ort** (ИИ-разделение на стемы, опционально) | Настройки звука в духе [untitled]: скорость, тон, гейн, A-B луп, стемы, эффекты. Подробно — раздел 7 |

### Принцип бесплатного онлайна и приоритета FLAC (важно для этапов 3, 5 и 6)
1. **Ноль платных API-ключей и разделение ролей:** поиск метаданных (`CatalogProvider`) и получение самого аудиофайла (`AudioResolver`) полностью разделены. Базовый каталог работает из коробки без регистрации ключей и без OAuth через открытые публичные эндпоинты (**Deezer Public API**, резерв **iTunes Search API** и **MusicBrainz + Cover Art Archive** — отдают обложки `1000×1000`, длительность и `ISRC`), а для ремиксов и инди — через **SoundCloud Web v2** (автоизвлечение публичного `client_id` веб-плеера) и **Audius Open API**. Spotify Web API (где звук закрыт Widevine DRM, обход которого **не закладывается**, а Dev Mode требует подписки) вынесен в необязательный модуль импорта плейлистов.
2. **Каскад бесплатных резолверов звука:** при прослушивании или сохранении трека `ResolverRegistry` опрашивает бесплатные источники в порядке убывания качества: локальное совпадение (`LocalMatch`) → домашний сервер `OpenSubsonic` (`Navidrome`/`Gonic`, если подключён) → встроенные кроссплатформенные резолверы (`Audius`, `Piped/Invidious`, `SoundCloud Web v2`) → опциональные локальные усилители (`Cobalt` в Docker по `Api-Key` для десктопа/мобильных и `yt-dlp` sidecar на десктопе).
3. **Политика FLAC-first без фейкового апскейла:** среди всех доступных кандидатов и локальных дублей Aether всегда предпочитает **честный lossless, в первую очередь `.flac`** (`FLAC` > `ALAC .m4a` > `WAV`/`AIFF` > high-bitrate lossy > standard lossy). При этом lossy-потоки из сети (`MP3`, `Opus/WebM`, `AAC/M4A`) **никогда не перекодируются в `.flac`**, чтобы не раздувать кэш фальшивым lossless — они сохраняются в своём родном контейнере и каноническом расширении, определённом по сигнатуре файла через `symphonia`. Подробно — раздел 2.7.

---

## 1. Стек и обоснование

### 1.1 Ядро — Rust
- **Память**: детерминированное освобождение (RAII), нет пауз GC → аудиоколбэк не прерывается сборщиком мусора, RSS не «дышит».
- **Real-time аудио**: можно гарантировать отсутствие аллокаций и блокировок в колбэке (`assert_no_alloc` в debug-сборках).
- **Портируемость**: `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `aarch64-apple-ios`, `aarch64-linux-android` — одна кодовая база ядра; меняются только UI-оболочка и реализация `PlatformHost`.
- **Экосистема**: symphonia, cpal, lofty, rusqlite, tokio, reqwest закрывают 100% нужд ядра без C++.

### 1.2 UI — Flutter + flutter_rust_bridge v2
| Кандидат | Почему не выбран |
|---|---|
| Electron | Встроенный Chromium: самое высокое потребление RAM, медленный холодный старт |
| Tauri 2 | Мобильные платформы есть, но WebView2 — многопроцессный (несколько процессов msedgewebview2), DOM-виртуализация больших списков и JS GC; по RAM проигрывает Flutter |
| Compose Multiplatform | На десктопе это JVM: базовое потребление памяти JVM-процесса высокое |
| Avalonia / .NET MAUI | Второй управляемый рантайм с GC рядом с Rust-ядром; MAUI на Windows — поверх WinUI |
| Qt/QML | Зрелый и лёгкий, но ядро на C++ (нет безопасности памяти), JS-движок QML, ограничения LGPL при статической линковке на iOS |
| Slint | Самый низкий RAM, но поддержка iOS молодая; оставлен как запасной вариант «lite»-UI для десктопа — ядро от UI не зависит |
| Нативный UI ×4 (WinUI/SwiftUI/Compose) | Лучшее качество, но 4 UI-кодбазы — противоречит требованию «минимальные переделки» |

Flutter-выбор подтверждается **спайком на Этапе 1** (пустое окно + frb + список на 50k строк): замер idle RSS и времени до первого кадра на Windows. Если цифры не устроят — UI меняется без изменений в ядре, потому что весь контракт проходит через `aether-ffi`.

### 1.3 БД — SQLite
- Открытие файла + миграция `user_version` — единицы миллисекунд; сразу можно отдавать первую страницу списка.
- **FTS5** с токенайзером `unicode61 remove_diacritics 2` и префиксными индексами (`prefix='2 3'`) — поиск «по мере набора» по десяткам тысяч треков.
- WAL: читатели не блокируют писателя (сканер пишет пачками, UI в это время читает).
- STRICT-таблицы ловят ошибки типов на этапе вставки.
- Отклонены: KV-хранилища (redb/sled — нет реляционных запросов и FTS), БД на стороне Dart (данные оказались бы в UI-изоляте, а владелец данных — ядро).

### 1.4 Аудио
| Задача | Крейт | Примечание |
|---|---|---|
| Контейнеры и кодеки | `symphonia` | FLAC (16/24-bit, до 192 кГц), MP3, WAV/AIFF, OGG Vorbis, AAC, ALAC (`.m4a`), MKV/WebM; `enable_gapless` для MP3 (LAME) / AAC |
| Opus (`.opus`, `.webm`, `.ogg`) | биндинг к `libopus` | Обязателен с Этапа 3: лучшие бесплатные аудиопотоки из Piped/`yt-dlp`/`cobalt` приходят в `WebM/Opus` |
| Вывод | `cpal` | Windows WASAPI (shared mode), macOS/iOS CoreAudio, Android AAudio |
| Ресемплинг | `rubato` | Если частота файла ≠ частоте устройства |
| Кольцевой буфер | `rtrb` | Один производитель (поток декодера) → один потребитель (колбэк) |
| Метаданные | `lofty` | Теги + встроенные обложки |
| Контроль RT | `assert_no_alloc` | Только debug: паника при аллокации в колбэке |
| Темп и тон независимо | `signalsmith-stretch` | Обёртка над C++ Signalsmith Stretch, MIT. Rubber Band отклонён (GPL/коммерческая), SoundTouch — LGPL (проблема статической линковки на iOS) |
| Фильтры эквалайзера | `biquad` | Коэффициенты по RBJ Audio EQ Cookbook; пересчёт без аллокаций |
| БПФ (для стемов) | `rustfft` | STFT/iSTFT вне ONNX-графа |
| Инференс стемов | `ort` (ONNX Runtime) | Feature `stems`, по умолчанию выключен; модель скачивается по запросу |

### 1.5 Прочие крейты ядра
`tokio` (rt-multi-thread, 2 воркера), `tokio-util` (`CancellationToken`), `reqwest` (rustls), `serde`/`serde_json`, `thiserror`, `tracing` + `tracing-appender` (лог в файл с ротацией), `crossbeam-channel`, `parking_lot`, `rayon` (ограниченный пул для сканера), `jwalk` (параллельный обход каталогов), `notify` (+ debouncer), `blake3`, `fast_image_resize` + `image` (миниатюры), `unicode-normalization`, `keyring` (Windows Credential Manager / macOS Keychain), `oauth2` (PKCE), `async-trait`, `zeroize`, `souvlaki`, `dirs`.
Тесты: `criterion` (бенчмарки), `wiremock` (мок API провайдеров), `tempfile`.
Лицензии контролирует `cargo-deny` (для App Store недопустимы GPL-зависимости).

---

## 2. Архитектура

### 2.1 Слои и направление зависимостей

```mermaid
flowchart TD
    UI["Flutter UI (Dart): виджеты, контроллеры Riverpod, кэш строк"]
    FFI["aether-ffi: тонкие функции + DTO (flutter_rust_bridge)"]
    CORE["aether-core: фасад AetherCore, сервисы, EventBus, ListHandle"]
    LIB["aether-library: сканер, метаданные, обложки, watcher"]
    AUD["aether-audio: движок воспроизведения"]
    PROV["aether-providers: бесключевые каталоги, каскад резолверов, matcher"]
    DL["aether-downloads: менеджер загрузок, кэш, квоты"]
    DB["aether-db: SQLite, миграции, репозитории, FTS"]
    DOM["aether-domain: типы, ID, ошибки, нормализация (без IO)"]
    HOST["PlatformHost (трейт): пути, секреты, медиасессия, доступ к файлам"]

    UI --> FFI --> CORE
    CORE --> LIB & AUD & PROV & DL & DB
    CORE --> HOST
    LIB --> DB
    DL --> DB
    DL --> PROV
    LIB & AUD & PROV & DL & DB --> DOM
```

**Правила слоёв (обязательные для всех исполнителей):**
1. `aether-domain` не зависит ни от чего, кроме `serde`/`thiserror`. Никакого IO.
2. Нижние крейты не знают друг о друге, кроме явно нарисованных стрелок. `aether-audio` не знает о БД и сети — получает только `SourceSpec` и `SourceOpener`.
3. **Единственная публичная точка входа** для любого UI — `aether-core::AetherCore`. `aether-ffi` только переводит типы и не содержит логики.
4. Платформенные различия — только за трейтом `PlatformHost` (и feature-флагами `desktop` / `mobile` в `aether-core`).
5. UI никогда не получает «все треки»: только размер списка и окна строк по запросу.
6. UI не получает байты изображений через FFI — только относительные пути к готовым миниатюрам на диске.

### 2.2 Модель потоков

```mermaid
flowchart LR
    subgraph RT["Реальное время"]
        CB["Аудиоколбэк cpal: читает rtrb, громкость, fade; ноль аллокаций и блокировок"]
    end
    subgraph AE["aether-audio"]
        DEC["Поток декодера: symphonia → rubato → gain → rtrb"]
        CTL["Управляющий поток движка: команды, пересоздание потока cpal, события позиции"]
    end
    subgraph BG["Фон"]
        TOK["tokio, 2 воркера: HTTP, OAuth, загрузки"]
        SCAN["rayon, N = min(ядра-1, 4), пониженный приоритет: разбор тегов и обложек"]
        DBW["Поток писателя БД: пакетные транзакции"]
        DBR["Пул читателей БД: 2–4 соединения"]
    end
    UI2["UI-поток Flutter"]

    UI2 -- "команды (не блокируют)" --> CTL
    CTL --> DEC --> CB
    SCAN -- "ограниченный канал (backpressure)" --> DBW
    TOK --> DBW
    UI2 -- "async-запросы" --> DBR
    CTL & DBW & TOK -- "CoreEvent через EventBus (коалесцированные)" --> UI2
```

| Поток | Что делает | Чего не делает никогда |
|---|---|---|
| Аудиоколбэк | Копирует сэмплы из `rtrb` в буфер устройства, применяет громкость и короткий fade, увеличивает атомарный счётчик сыгранных фреймов | Не аллоцирует, не блокирует мьютексы, не шлёт в каналы, не логирует, не освобождает (drop) объекты |
| Декодер | Читает пакеты, декодирует, ресемплирует, пишет в кольцо; держит текущую и предзагруженную сессию | Не ходит в сеть и в БД |
| Управляющий поток движка | Принимает `EngineCommand`, пересоздаёт поток cpal при смене/потере устройства, выдаёт `Position` ≤ 4 Гц | Не декодирует |
| tokio | Сеть, OAuth, загрузки, таймеры | Не выполняет CPU-тяжёлую работу (для неё `spawn_blocking`/rayon) |
| rayon (сканер) | `lofty`-разбор, хэш, извлечение и масштабирование обложек | Не пишет в БД напрямую — только в ограниченный канал писателя |
| Писатель БД | Единственное соединение на запись, транзакции по 500 строк или 100 мс | Не обслуживает чтение UI |
| Читатели БД | Запросы списков, поиск, детали | Не пишут |

### 2.3 Ответственность крейтов

| Крейт | Отвечает за | Публикует |
|---|---|---|
| `aether-domain` | ID-ньютайпы, перечисления, строки DTO, `CoreError`, нормализация строк для поиска, дробные индексы порядка | Чистые типы и функции |
| `aether-db` | Схема, миграции, PRAGMA, писатель/читатели, репозитории, построение FTS-запросов | `Db`, `DbWriter`, `*Repo` |
| `aether-library` | Обход корней, инкрементальное сравнение, разбор тегов, обложки, наблюдение за ФС | `Scanner`, `ScanProgress` |
| `aether-audio` | Декодирование, вывод, ресемплинг, gapless, перемотка, устройства | `AudioEngine`, `EngineCommand`, `EngineEvent` |
| `aether-providers` | Бесключевые каталоги (Deezer, iTunes, MusicBrainz, SoundCloud Web v2, Audius, Piped), каскад резолверов звука (+ OpenSubsonic, Cobalt, десктопный `yt-dlp`, опц. Spotify), ранжирование форматов (FLAC-first), matcher | `CatalogProvider`, `AudioResolver`, `ProviderAuth` |
| `aether-downloads` | Очередь заданий, докачка (HTTP Range), HLS-сегменты, проверка файла, атомарная публикация, квота и LRU-вытеснение | `DownloadManager`, `CacheManager` |
| `aether-core` | Оркестрация: очередь ↔ движок, предзагрузка следующего трека, сохранение состояния, реестр `ListHandle`, EventBus | `AetherCore` и `*Api` |
| `aether-ffi` | Обёртки для flutter_rust_bridge, DTO-маппинг, `StreamSink` событий | Сгенерированный Dart API |
| `aether-stems` | ИИ-разделение трека на 4 стема (фоновая задача), загрузка и проверка модели, кодирование стемов в кэш | `StemSeparator`, `StemJob` |
| `aether-cli` | Безголовый стенд для каждого этапа: `scan`, `search`, `play`, `download`, `bench`, `fx`, `stems` | Бинарник для проверки ядра без UI |

### 2.4 Контракты модулей

Ниже — **замороженные сигнатуры**. Менять их можно только через ADR в `docs/adr/`. Тела функций пишут исполнители этапов.

#### 2.4.1 `aether-domain`
```rust
// ids.rs — все ID это ньютайпы над i64 (rowid SQLite), не взаимозаменяемы
pub struct TrackId(pub i64);       pub struct AlbumId(pub i64);
pub struct ArtistId(pub i64);      pub struct PlaylistId(pub i64);
pub struct PlaylistItemId(pub i64); pub struct QueueItemId(pub i64);
pub struct DownloadJobId(pub i64); pub struct ArtworkId(pub i64);
pub struct RootId(pub i64);

#[repr(u8)]
pub enum ProviderId {
    Deezer = 1, Itunes = 2, MusicBrainz = 3, SoundCloud = 4,
    Audius = 5, Piped = 6, OpenSubsonic = 7, Spotify = 8, Custom = 9,
}

#[repr(u8)]
pub enum Origin {
    Local = 0, Deezer = 1, Itunes = 2, MusicBrainz = 3, SoundCloud = 4,
    Audius = 5, Piped = 6, OpenSubsonic = 7, Spotify = 8, Custom = 9,
}

#[repr(u8)]
pub enum ResolverId {
    LocalMatch = 0, OpenSubsonic = 1, Audius = 2, Piped = 3,
    SoundCloudWeb = 4, Cobalt = 5, YtDlpSidecar = 6, CustomHttp = 7,
}

#[repr(u8)] pub enum Availability { Offline = 0, RemoteOnly = 1, Downloading = 2, Missing = 3, Unavailable = 4 }

#[repr(u8)]
pub enum AudioFormat { Flac = 0, Alac = 1, Wav = 2, Aiff = 3, Opus = 4, Aac = 5, Vorbis = 6, Mp3 = 7, Unknown = 255 }

#[repr(u8)]
#[derive(PartialOrd, Ord, PartialEq, Eq)]
pub enum QualityTier { LowLossy = 0, StandardLossy = 1, HighLossy = 2, Lossless = 3 }

#[repr(u8)]
pub enum FormatPreference {
    PreferFlacLossless = 0,  // по умолчанию: честный FLAC > прочий lossless > high lossy > standard lossy
    BalancedLossy = 1,       // для экономии кэша / мобильной сети (Opus/AAC/MP3 без тяжёлых FLAC)
}

pub struct FormatBadge {
    pub format: AudioFormat,
    pub file_ext: String,            // каноническое расширение без точки: "flac", "mp3", "m4a", "opus", "webm", "ogg", "wav"
    pub is_lossless: bool,
    pub bit_depth: Option<u8>,       // 16, 24 (для FLAC/ALAC/WAV)
    pub sample_rate_hz: Option<u32>, // 44100, 48000, 96000...
    pub bitrate_kbps: Option<u16>,   // для lossy
}

pub struct ExternalId { pub provider: ProviderId, pub id: String }

/// Строка для списков — минимальный набор для отрисовки одной строки.
pub struct TrackRow {
    pub id: TrackId,
    pub title: String,
    pub artist_display: String,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub origin: Origin,
    pub availability: Availability,
    pub format_badge: Option<FormatBadge>, // плашка "FLAC 24/96", "FLAC", "MP3 320", "OPUS" из лучшего media_file трека
    pub artwork_thumb: Option<String>,     // путь относительно cache_dir, 96 px
}

pub enum TrackScope { Library, Offline, Album(AlbumId), Artist(ArtistId), Playlist(PlaylistId) }
pub enum TrackSort { AddedDesc, Title, Artist, Album, Duration }
pub struct TrackQuery { pub scope: TrackScope, pub sort: TrackSort, pub filter: Option<String> }

/// Непрозрачный дескриптор снимка списка ID, живущего в ядре.
pub struct ListHandle(pub u64);
pub struct ListInfo { pub handle: ListHandle, pub len: u32, pub library_version: u64 }

#[derive(thiserror::Error)]
pub enum CoreError {
    NotFound, InvalidArgument(String), Db(String), Io(String),
    Audio(String), Network(String), Auth { provider: ProviderId },
    RateLimited { retry_after_ms: u64 }, Cancelled, Unsupported(String),
}

pub mod normalize { pub fn for_search(s: &str) -> String; } // NFKD, удаление диакритики, lower, «ё»→«е», схлопывание пробелов
pub mod fractional_index { pub fn between(a: Option<&str>, b: Option<&str>) -> String; } // base62-ключи порядка
```

#### 2.4.2 `aether-core` — публичный фасад (единственный вход для UI)
```rust
pub struct CoreConfig {
    pub cache_limit_bytes: u64,            // квота для неприколотого (pinned = 0) кэша
    pub download_concurrency: u8,          // по умолчанию 3
    pub scan_threads: Option<u8>,          // None = min(ядра-1, 4)
    pub format_pref: FormatPreference,     // по умолчанию PreferFlacLossless
}

pub struct AetherCore { /* Arc<Inner> */ }

impl AetherCore {
    /// Бюджет: ≤ 50 мс. Открыть БД, мигрировать, восстановить очередь и состояние.
    /// НЕ сканирует, НЕ ходит в сеть, НЕ открывает аудиоустройство (оно открывается лениво при первом Play).
    pub fn start(cfg: CoreConfig, host: Arc<dyn PlatformHost>) -> Result<Self, CoreError>;

    /// Поток событий. Первое сообщение для нового подписчика — CoreEvent::Snapshot.
    pub fn events(&self) -> EventStream;

    pub fn library(&self)   -> LibraryApi;
    pub fn search(&self)    -> SearchApi;
    pub fn playback(&self)  -> PlaybackApi;
    pub fn queue(&self)     -> QueueApi;
    pub fn playlists(&self) -> PlaylistApi;
    pub fn offline(&self)   -> OfflineApi;
    pub fn auth(&self)      -> AuthApi;
    pub fn sound(&self)     -> SoundApi;   // раздел 7

    /// Сохранить состояние, остановить движок и пулы; join потоков с таймаутом 2 с.
    pub fn shutdown(self) -> Result<(), CoreError>;
}

impl LibraryApi {
    pub async fn add_root(&self, loc: RootLocation) -> Result<RootId, CoreError>;
    pub async fn remove_root(&self, id: RootId) -> Result<(), CoreError>;
    pub fn scan(&self, mode: ScanMode) -> ScanTicket;          // мгновенно; прогресс — CoreEvent::Scan
    pub fn cancel_scan(&self, t: ScanTicket);
    pub async fn open_list(&self, q: TrackQuery) -> Result<ListInfo, CoreError>;
    pub async fn rows(&self, h: ListHandle, start: u32, count: u16) -> Result<Vec<TrackRow>, CoreError>; // count ≤ 256
    pub fn close_list(&self, h: ListHandle);
    pub async fn track_details(&self, id: TrackId) -> Result<TrackDetails, CoreError>;
    pub async fn albums(&self, sort: AlbumSort, start: u32, count: u16) -> Result<(u32, Vec<AlbumRow>), CoreError>;
    pub async fn artists(&self, start: u32, count: u16) -> Result<(u32, Vec<ArtistRow>), CoreError>;
}

impl SearchApi {
    /// Локальный FTS. Новый вызов прерывает предыдущий (sqlite3_interrupt). Бюджет p95 ≤ 10 мс на 50k треков.
    pub async fn local(&self, text: String, limit: u16) -> Result<LocalSearchResult, CoreError>;
    /// Удалённый поиск. Результаты по каждому провайдеру — CoreEvent::RemoteSearch. Новый тикет отменяет старый.
    pub fn remote(&self, text: String, providers: Vec<ProviderId>) -> SearchTicket;
}

impl PlaybackApi {                     // все методы мгновенные, подтверждение — через события
    pub fn play_list(&self, h: ListHandle, start_index: u32, origin: QueueOrigin);
    pub fn play_tracks(&self, ids: Vec<TrackId>, start_index: u32, origin: QueueOrigin);
    pub fn play_remote(&self, key: RemoteKey); // старт временной загрузки (pinned=0) и мгновенное воспроизведение через SourceSpec::Growing
    pub fn play_item(&self, item: QueueItemId);
    pub fn pause(&self); pub fn resume(&self); pub fn toggle(&self);
    pub fn next(&self); pub fn previous(&self);       // previous: >3 с → в начало трека
    pub fn seek(&self, ms: u64);
    pub fn set_volume(&self, v: f32);                 // 0.0..=1.0, кривая громкости — в ядре
    pub fn set_output_device(&self, id: Option<DeviceId>);
    pub fn output_devices(&self) -> Vec<OutputDevice>;
    pub fn snapshot(&self) -> PlaybackSnapshot;
}

impl QueueApi {
    pub async fn window(&self, start: u32, count: u16) -> Result<QueueWindow, CoreError>; // + version
    pub fn enqueue(&self, ids: Vec<TrackId>, at: EnqueuePos);   // Next | End
    pub fn move_item(&self, item: QueueItemId, before: Option<QueueItemId>);
    pub fn remove(&self, items: Vec<QueueItemId>);
    pub fn clear(&self);
    pub fn set_shuffle(&self, on: bool);
    pub fn set_repeat(&self, mode: RepeatMode);                 // Off | All | One
}

impl PlaylistApi {
    pub async fn list(&self) -> Result<Vec<PlaylistRow>, CoreError>;
    pub async fn create(&self, name: String) -> Result<PlaylistId, CoreError>;
    pub async fn rename(&self, id: PlaylistId, name: String) -> Result<(), CoreError>;
    pub async fn delete(&self, id: PlaylistId) -> Result<(), CoreError>;
    pub async fn add_tracks(&self, id: PlaylistId, ids: Vec<TrackId>, before: Option<PlaylistItemId>) -> Result<(), CoreError>;
    pub async fn move_items(&self, id: PlaylistId, items: Vec<PlaylistItemId>, before: Option<PlaylistItemId>) -> Result<(), CoreError>;
    pub async fn remove_items(&self, id: PlaylistId, items: Vec<PlaylistItemId>) -> Result<(), CoreError>;
    pub fn import(&self, url: String) -> ImportTicket;          // ссылка на открытый плейлист Deezer/SoundCloud/Audius/Piped (и опц. Spotify)
}

impl OfflineApi {
    /// Создаёт трек (RemoteOnly), external_ref и задание загрузки (с выбором лучшего формата по FormatPreference,
    /// предпочитая FLAC). Если трек уже играл во временном кэше (pinned=0), закрепляет файл (pinned=1) без перекачки
    /// (либо ставит фоновый апгрейд, если появился lossless-кандидат). Возвращается сразу.
    pub async fn add_remote_to_library(&self, key: RemoteKey) -> Result<TrackId, CoreError>;
    pub fn pause(&self, job: DownloadJobId);  pub fn resume(&self, job: DownloadJobId);
    pub fn cancel(&self, job: DownloadJobId); pub fn retry(&self, job: DownloadJobId);
    pub fn pause_all(&self); pub fn resume_all(&self);
    pub async fn jobs(&self, filter: JobFilter) -> Result<Vec<DownloadJobRow>, CoreError>;
    pub async fn cache_usage(&self) -> Result<CacheUsage, CoreError>;
    pub async fn set_cache_limit(&self, bytes: u64) -> Result<(), CoreError>;
}

impl AuthApi {
    pub async fn login(&self, p: ProviderId) -> Result<(), CoreError>;    // открывает браузер через host.open_url
    pub fn deliver_redirect(&self, url: String);                          // мобильные: deep link → ядро
    pub async fn logout(&self, p: ProviderId) -> Result<(), CoreError>;
    pub fn state(&self, p: ProviderId) -> AuthState;
}

pub enum CoreEvent {
    Snapshot(CoreSnapshot),
    Playback(PlaybackEvent),                 // смена состояния/трека; позиция ≤ 4 Гц, UI интерполирует сам
    QueueChanged { version: u64 },
    LibraryChanged { version: u64, scope: ChangeScope }, // коалесцируется за 250 мс
    Scan(ScanProgress),                      // ≤ 5 Гц
    Download(DownloadEvent),                 // прогресс по заданию ≤ 4 Гц, «последнее значение побеждает»
    RemoteSearch { ticket: SearchTicket, provider: ProviderId, result: Result<RemoteSearchPage, CoreError> },
    Import(ImportProgress),
    Auth { provider: ProviderId, state: AuthState },
    Notice(CoreError),                       // нефатальная ошибка для показа пользователю
    Sound(SoundState),                       // параметры звука применены (раздел 7)
    Levels { peak_l_db: f32, peak_r_db: f32, gain_reduction_db: f32 }, // только в отзывчивом режиме, ≤ 20 Гц
    Stems(StemProgress),
    Export(ExportProgress),
}

/// RemoteTrack — результат удалённого поиска. key указывает в LRU-кэш ядра (в памяти, ≤ 2000 записей),
/// поэтому UI не гоняет полные метаданные обратно через FFI.
pub struct RemoteTrack {
    pub key: RemoteKey, pub provider: ProviderId, pub title: String, pub artist_display: String,
    pub album_title: Option<String>, pub duration_ms: u32, pub artwork_url: Option<String>,
    pub playable_offline: OfflineAbility,   // Resolvable | NeedsMatch | NotAvailable
}
```

#### 2.4.3 `PlatformHost` — всё платформенное
```rust
pub trait PlatformHost: Send + Sync + 'static {
    fn paths(&self) -> PlatformPaths;                                      // data_dir, cache_dir, temp_dir
    fn secrets(&self) -> Arc<dyn SecretStore>;
    fn media_session(&self) -> Arc<dyn MediaSessionBridge>;
    fn open_url(&self, url: &str) -> Result<(), CoreError>;
    /// Android SAF (content://) и iOS security-scoped bookmarks. На десктопе не используется.
    fn open_platform_media(&self, r: &PlatformMediaRef) -> Result<Box<dyn MediaSource>, CoreError>;
    fn network_state(&self) -> NetworkState;                               // Offline | Metered | Unmetered
    fn power_state(&self) -> PowerState;                                   // энергосбережение → троттлинг сканера
    fn request_background_audio(&self) -> Result<(), CoreError>;           // iOS AVAudioSession / Android foreground service
}

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<zeroize::Zeroizing<String>>, CoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), CoreError>;
    fn delete(&self, key: &str) -> Result<(), CoreError>;
}

pub trait MediaSessionBridge: Send + Sync {
    fn set_now_playing(&self, np: &NowPlaying);         // название, исполнитель, путь к обложке, длительность
    fn set_status(&self, s: PlaybackStatus, position_ms: u64);
    fn set_handler(&self, h: Box<dyn Fn(MediaKey) + Send + Sync>); // Play/Pause/Next/Prev/Seek
}
```
На Windows/macOS реализация полностью на Rust (`desktop_host.rs`: `dirs` + `keyring` + `souvlaki`). На iOS/Android часть методов реализуется тонкими модулями на Swift/Kotlin, которые Dart вызывает через platform channels и передаёт результат в ядро через FFI-функции `host_*`.

| Задача | Windows | macOS | iOS | Android |
|---|---|---|---|---|
| Вывод звука | cpal WASAPI | cpal CoreAudio | cpal CoreAudio + AVAudioSession | cpal AAudio |
| Медиаклавиши / «сейчас играет» | souvlaki → SMTC | souvlaki → Now Playing | MPNowPlayingInfoCenter | MediaSession |
| Фоновое воспроизведение | не нужно | не нужно | Background Audio mode | Foreground service |
| Секреты | Credential Manager | Keychain | Keychain | Keystore |
| Доступ к файлам | прямые пути | пути / bookmarks (если App Store) | document picker + bookmarks | SAF `content://` → fd |
| Наблюдение за ФС | notify (ReadDirectoryChangesW) | notify (FSEvents) | нет — пересканирование при возврате в приложение | нет — MediaStore / пересканирование |

#### 2.4.4 `aether-audio`
```rust
pub trait MediaSource: std::io::Read + std::io::Seek + Send + Sync + 'static {
    fn byte_len(&self) -> Option<u64>;
    fn is_seekable(&self) -> bool;
    fn hint(&self) -> FormatHint;              // расширение / mime
}

pub enum SourceSpec {
    File(PathBuf),
    /// Файл, который ещё докачивается (.part). Чтение за пределами скачанного блокирует ПОТОК ДЕКОДЕРА
    /// (не колбэк) на condvar и шлёт EngineEvent::Buffering.
    Growing { path: PathBuf, progress: Arc<DownloadProgressCell> },
    Platform(PlatformMediaRef),
    /// 4 стема одного трека, декодируются синхронно и сводятся в потоке декодера (раздел 7).
    Stems { files: [PathBuf; 4] },
}

pub trait SourceOpener: Send + Sync { fn open(&self, s: &SourceSpec) -> Result<Box<dyn MediaSource>, AudioError>; }

/// Абстракция вывода — нужна для офлайн-тестов (рендер в память без устройства).
pub trait AudioOutput: Send {
    fn start(&mut self, consumer: rtrb::Consumer<f32>, shared: Arc<RtShared>) -> Result<StreamFormat, AudioError>;
    fn stop(&mut self);
}
// Реализации: CpalOutput (рабочая), CaptureOutput (тесты: пишет всё в Vec<f32>), NullOutput.

pub struct EngineConfig { pub ring_ms: u32 /* 300 */, pub device: Option<DeviceId>, pub resample: ResampleQuality }

pub struct AudioEngine { /* cmd_tx */ }
impl AudioEngine {
    pub fn spawn(cfg: EngineConfig, opener: Arc<dyn SourceOpener>, output: Box<dyn AudioOutput>,
                 events: crossbeam_channel::Sender<EngineEvent>) -> Result<Self, AudioError>;
    pub fn send(&self, cmd: EngineCommand);    // try_send в ограниченный канал; повторные Seek схлопываются
    pub fn shutdown(self);                     // join потоков; поток cpal уничтожается на управляющем потоке
}

pub enum EngineCommand {
    Load { session: SessionId, source: SourceSpec, start_ms: u64, autoplay: bool, gain_db: f32 },
    Preload { session: SessionId, source: SourceSpec, gain_db: f32 },   // следующий трек для gapless
    CancelPreload,
    Play, Pause, Stop,
    Seek { ms: u64 },
    SetVolume(f32),
    SetDevice(Option<DeviceId>),
    SetDsp(Box<DspParams>),            // применяется потоком декодера между блоками, с интерполяцией
    SetLoop(Option<LoopRegion>),
    SetResponsive(bool),               // true: держать заполнение кольца ≤ 60 мс (открыта Звуковая лаборатория)
}

pub enum EngineEvent {
    State { session: Option<SessionId>, state: EngineState },          // Idle | Loading | Playing | Paused | Stopped
    Started { session: SessionId, duration_ms: Option<u64>, format: StreamFormat },
    Position { session: SessionId, ms: u64, at: std::time::Instant },
    Transitioned { from: SessionId, to: SessionId },                    // gapless-переход фактически прозвучал
    Ended { session: SessionId },
    Buffering { session: SessionId, on: bool },
    Error { session: Option<SessionId>, error: AudioError },
    DeviceLost, DevicesChanged,
    Stats(EngineStats),                                                 // underruns, заполненность кольца
    Levels { peak_l_db: f32, peak_r_db: f32, gain_reduction_db: f32 },  // только в отзывчивом режиме
    LoopWrapped { session: SessionId },
}
```

#### 2.4.5 `aether-providers`
```rust
#[async_trait::async_trait]
pub trait CatalogProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    async fn search(&self, q: &str, kinds: SearchKinds, page: PageReq, cancel: CancellationToken) -> Result<RemoteSearchPage, ProviderError>;
    async fn track(&self, id: &str) -> Result<RemoteTrackMeta, ProviderError>;       // включая ISRC, если есть
    async fn playlist(&self, id: &str, cancel: CancellationToken) -> Result<RemotePlaylist, ProviderError>; // постранично внутри
    fn parse_url(&self, url: &str) -> Option<RemoteEntityRef>;
}

#[async_trait::async_trait]
pub trait AudioResolver: Send + Sync {
    fn id(&self) -> ResolverId;
    /// Кандидаты со скорингом совпадения и качества формата. Дескриптор стабилен (без протухающих подписанных URL).
    async fn resolve(&self, meta: &RemoteTrackMeta, pref: FormatPreference, cancel: CancellationToken)
        -> Result<Vec<AudioCandidate>, ProviderError>;
    /// Свежий URL/план загрузки непосредственно перед скачиванием (подписанные URL протухают).
    async fn fetch_plan(&self, c: &AudioCandidate) -> Result<FetchPlan, ProviderError>; // Progressive{url,headers} | Hls{segments} | LocalFile{path}
}

pub struct AudioCandidate {
    pub resolver: ResolverId,
    pub locator: String,             // стабильный ID трека/видео/файла у резолвера (не подписанный URL)
    pub format: AudioFormat,         // ожидаемый кодек (Flac, Opus, Aac, Mp3...)
    pub expected_ext: Option<String>,// ожидаемое расширение ("flac", "webm", "m4a", "mp3"); фактическое уточнит symphonia
    pub tier: QualityTier,           // Lossless > HighLossy > StandardLossy > LowLossy
    pub bitrate_kbps: Option<u16>,
    pub match_score: f32,            // 0.0..=1.0 от matcher.rs
}

/// Опциональная авторизация: нужна только для пользовательских серверов (OpenSubsonic, свой Cobalt с Api-Key)
/// или необязательного Spotify PKCE. Базовые каталоги и резолверы работают без ProviderAuth.
#[async_trait::async_trait]
pub trait ProviderAuth: Send + Sync {
    async fn login(&self, host: &dyn PlatformHost, cancel: CancellationToken) -> Result<(), ProviderError>;
    async fn access_token(&self) -> Result<AccessToken, ProviderError>;  // refresh по требованию, single-flight
    async fn logout(&self) -> Result<(), ProviderError>;
}
```
Matcher и выбор лучшего кандидата (`matcher.rs` + `quality.rs`):
1. **Совпадение трека (`match_score`):** точное совпадение `ISRC` → `1.0`; иначе нормализованные «исполнитель + название» (без `feat.`, `Remastered`, скобок) + длительность `±3 с` (30-секундные сниппеты SoundCloud Go+ с флагом `snipped` отбраковываются сразу). Ниже порога — `NeedsMatch`, пользователь подтверждает вручную.
2. **Ранжирование качества среди валидных кандидатов (`FormatPreference::PreferFlacLossless`):** кандидаты с `match_score ≥ порога` сортируются по ключу `(QualityTier, format_priority, bitrate_kbps, match_score)`, где `format_priority` строго ставит **честный `.flac` на первое место**: `FLAC > ALAC (.m4a) > WAV/AIFF > Opus (≥128k) > MP3 (320k) / AAC (≥256k) > AAC/MP3/Vorbis (128–192k)`.

#### 2.4.6 `aether-downloads`
```rust
pub struct DownloadManager { /* ... */ }
impl DownloadManager {
    pub fn start(db: DbWriter, resolvers: Arc<ResolverRegistry>, http: HttpClient,
                 store: CacheStore, cfg: DownloadConfig, events: EventSink) -> Self;
    pub fn enqueue(&self, track: TrackId, candidate: AudioCandidate, priority: i32) -> Result<DownloadJobId, CoreError>;
    pub fn control(&self, job: DownloadJobId, op: JobOp);    // Pause | Resume | Cancel | Retry | Prioritize
    pub fn progress_cell(&self, job: DownloadJobId) -> Option<Arc<DownloadProgressCell>>; // для SourceSpec::Growing
}

pub struct CacheManager { /* ... */ }
impl CacheManager {
    pub fn usage(&self) -> CacheUsage;
    pub fn touch(&self, entry: CacheEntryId);                // дебаунс, пакетная запись last_access_at
    pub fn enforce_quota(&self) -> Result<u64, CoreError>;   // вытесняет только pinned = 0, по LRU
}
```
Машина состояний задания: `Queued → Resolving → Downloading → Verifying → Done`, побочные `Paused`, `Failed(attempts, next_attempt_at)`, `Cancelled`. Повторы — экспоненциальная задержка с джиттером, учёт `Retry-After`.

### 2.5 Ключевые потоки данных

**Добавление удалённого трека в медиатеку с автозагрузкой:**
```mermaid
sequenceDiagram
    participant UI
    participant Core as aether-core
    participant DB as писатель БД
    participant DL as DownloadManager
    participant R as AudioResolver
    participant Net as HTTP

    UI->>Core: offline.add_remote_to_library(key)
    Core->>DB: tx: tracks(RemoteOnly) + external_refs + download_jobs(Queued)
    Core-->>UI: TrackId (сразу)
    Core-->>UI: LibraryChanged
    DL->>R: resolve(meta, PreferFlacLossless) → кандидаты → лучший (FLAC > lossless > lossy)
    DL->>R: fetch_plan(кандидат) → свежий URL
    DL->>Net: GET (Range с bytes_done) → файл .part, хэш blake3 на лету
    DL-->>UI: Download(progress) ≤ 4 Гц
    DL->>DL: Verifying: probe symphonia → (container, codec) → каноническое расширение file_ext
    DL->>DL: атомарный rename .part → cache/audio/ab/cd/<hash>.<file_ext>
    DL->>DB: tx: media_files + cache_entries(pinned=1) + tracks.availability=Offline + job Done
    Core-->>UI: LibraryChanged + Download(Done)
```

**Холодный старт (цель ≤ 400 мс до интерактивного окна при БД на 20k треков):**
1. Flutter показывает каркас окна (без данных) — первый кадр не ждёт ядро.
2. `AetherCore::start`: открыть БД, PRAGMA, миграция, загрузить `playback_state` и окно очереди.
3. UI делает `open_list(Library)` → получает `len` и запрашивает только видимые ~40 строк.
4. После первого кадра, с задержкой ~2 с: инкрементальный скан корней, запуск `notify`, восстановление незавершённых загрузок, ленивое обновление токенов провайдеров.
5. Аудиоустройство открывается лениво — при первом `Play`.

### 2.6 Узкие места и как они устранены

#### A. Утечки и рост памяти в аудиоподсистеме
| Риск | Решение |
|---|---|
| Аллокации в колбэке → фрагментация, рост RSS, щелчки | Колбэк владеет только `rtrb::Consumer<f32>` и `Arc<RtShared>` (атомики). `assert_no_alloc` в debug. Все буферы декодера (`SampleBuffer`, буфер ресемплера) выделяются при открытии сессии и переиспользуются |
| Освобождение объектов в RT-потоке | Колбэк никогда не делает drop. Сессии декодеров живут и уничтожаются на потоке декодера. Поток cpal пересоздаётся/уничтожается на управляющем потоке |
| Незакрытые дескрипторы файлов / сессии | Одна `PlaybackSession` = один `MediaSource` + один `FormatReader` + один `Decoder` с RAII. Максимум 2 сессии одновременно (текущая + предзагруженная); третья невозможна по типу (`Option<Session>` × 2) |
| Неограниченный буфер | Кольцо фиксированного размера (300 мс ≈ 115 КБ для 48 кГц стерео f32). Декодер ждёт, если кольцо полное — нет «декодирования всего трека в память» |
| Перемотка/пауза зависят от размера кольца | Пауза: колбэк сам делает fade-out 5–10 мс и пишет тишину, не дожидаясь опустошения кольца. Перемотка: декодер ставит атомарный флаг `flush`, колбэк сбрасывает всё доступное (`read_chunk(n).commit_all()`) и снимает флаг; декодер пишет новые данные только после снятия флага |
| Смена частоты между треками | Ресемплер пересоздаётся на потоке декодера при переходе; поток устройства не трогается |
| Потеря устройства (отключили наушники) | Ошибка cpal → управляющий поток пересоздаёт поток на устройстве по умолчанию, кольцо и сессия сохраняются → `DeviceLost`/`DevicesChanged` |
| Позиция воспроизведения | Колбэк увеличивает `AtomicU64 frames_played`; управляющий поток читает его и шлёт `Position` 4 раза в секунду. UI анимирует ползунок сам по `ms + (now - at)` |
| Проверка | `tests/soak.rs`: 300 треков через `CaptureOutput`/`NullOutput` в ускоренном режиме; дрейф RSS ≤ 2 МБ, 0 аллокаций в колбэке, 0 underrun |

#### B. Блокировка UI при загрузках, сканировании и поиске
| Риск | Решение |
|---|---|
| Сетевые операции в UI-изоляте | Вся сеть — в tokio внутри ядра. Dart получает только `Future` результата и события |
| Шторм событий прогресса через FFI | EventBus коалесцирует: прогресс загрузки по ключу задания (последнее значение) раз в 250 мс, скан — раз в 200 мс, изменения медиатеки — пачкой за 250 мс |
| Сканер забивает диск/CPU и БД | Ограниченный пул rayon с пониженным приоритетом; ограниченный канал до писателя БД (backpressure); транзакции по 500 строк; FTS обновляется в той же транзакции |
| Повторный скан 10k файлов | Инкрементальность: сравнение `(path, size, mtime_ns)`; переносы файлов распознаются по частичному хэшу (первые+последние 64 КБ + размер) — теги заново не читаются |
| Битые файлы | Каждый файл разбирается под `catch_unwind` + таймаут; ошибка → запись в лог и счётчик `failed`, скан продолжается |
| Длинные списки (50k строк) | В ядре — снимок `Vec<TrackId>` (50k × 8 Б = 400 КБ). UI знает только `len`, строит `ListView` с фиксированной высотой строки (`itemExtent`), запрашивает окна по 100 строк, держит LRU из ~10 окон. Прокрутка ползунком в любое место — O(1) |
| Поиск «по мере набора» | Дебаунс 150 мс в UI; новый запрос прерывает предыдущий через `sqlite3_interrupt`; FTS-запрос строится из нормализованных токенов как `"tok1"* "tok2"*` с экранированием кавычек; ранжирование `bm25(track_fts, 10, 5, 2)` |
| Обложки в памяти Flutter | Ядро заранее генерирует миниатюры 96 и 512 px на диск; UI загружает по пути с `cacheWidth`/`ResizeImage`; лимит `imageCache` ~30 МБ / 300 изображений; никаких байтов обложек через FFI |
| Сохранение позиции | Не на каждый тик: при паузе, смене трека, каждые 10 с воспроизведения и при выходе |
| Блокировка писателя БД долгими чтениями | WAL + отдельный пул читателей; `PRAGMA busy_timeout = 2000` |

#### C. Прочие риски
- **Подписанные URL протухают** → в БД хранится стабильный дескриптор кандидата; URL запрашивается заново (`fetch_plan`) перед каждой попыткой.
- **Падение во время загрузки** → при старте задания в `Downloading/Verifying` → `Queued`; `.part`-файлы без задания удаляются; докачка с `bytes_done` через `Range`.
- **Смена пути контейнера на iOS после обновления** → все пути в БД хранятся относительно `data_dir` / `cache_dir` / корня медиатеки.
- **Паники через FFI** → `panic = "unwind"` в release (flutter_rust_bridge перехватывает панику на границе и превращает в ошибку Dart).
- **Секреты** → токены и ключи пользовательских серверов (OpenSubsonic, свой Cobalt `Api-Key`, опциональный Spotify PKCE) хранятся только в `SecretStore`, никогда в SQLite и логах; базовый онлайн-поиск и скачивание вообще не требуют секретов.

### 2.7 Политика аудиоформатов, расширений файлов и приоритета FLAC

| Ранг (`quality_rank`) | Категория | Формат / кодек | Каноническое расширение (`file_ext`) | Декодер в `aether-audio` |
|---|---|---|---|---|
| **1000+** | Lossless (предпочтительный) | **FLAC** (16/24-bit, 44.1–192 кГц) | `flac` | `symphonia` (`flac`) |
| **900+** | Lossless | **ALAC** (Apple Lossless в MP4) | `m4a` | `symphonia` (`isomp4` + `alac`) |
| **850+** | Lossless (несжатый PCM) | **WAV / AIFF** | `wav`, `aiff` | `symphonia` (`wav`, `aiff`) |
| **500–599** | High-bitrate Lossy | **Opus** ≥ 128 кбит/с (Ogg или WebM/Matroska) | `opus` (Ogg) / `webm` (Matroska) | `symphonia` демуксер + `libopus` |
| **450–499** | High-bitrate Lossy | **AAC** ≥ 256 кбит/с, **MP3** 320 кбит/с, **Vorbis** ≥ 256 кбит/с | `m4a`, `mp3`, `ogg` | `symphonia` (`aac`, `mp3`, `vorbis`) |
| **200–449** | Standard / Low Lossy | **Opus** 64–96k, **AAC** 128–192k, **MP3** 128–256k, **Vorbis** < 256k | `opus`/`webm`, `m4a`, `mp3`, `ogg` | `symphonia` / `libopus` |

**Обязательные инженерные правила работы с расширениями и качеством:**
1. **Предпочтение честного `.flac` во всех контурах:**
   - При сканировании локальных папок, если один и тот же трек найден в двух форматах (например, `track.mp3` и `track.flac`) либо к ранее скачанному кэшированному `.webm`/`.mp3` позже добавлен локальный `.flac`, оба файла привязываются к записи `tracks` через `media_files`, а `source_opener.rs` всегда выбирает запись с максимальным `quality_rank` (при равенстве ранга — локальный файл `kind = 0` предпочтительнее кэшированного `kind = 1`).
   - При онлайн-резолвинге (`ResolverRegistry`) кандидаты из `LocalMatch`, домашнего `OpenSubsonic` (`raw` без транскодинга), `Cobalt` (`audioFormat: "best"` на lossless-источниках вроде Bandcamp) и `yt-dlp` (`bestaudio[acodec=flac]/bestaudio`) всегда побеждают lossy-потоки.
   - Стемы (`aether-stems`) и экспорт трека с эффектами (`SoundApi::export`) по умолчанию сохраняются в **`.flac`**.
2. **Запрет на фальшивый FLAC (никакого lossy → FLAC транскодинга):**
   - Если бесплатный онлайн-источник отдаёт lossy-поток (`MP3 128/320`, `WebM/Opus 160`, `M4A/AAC 128`), загрузчик сохраняет его **в исходном контейнере без перекодирования**. Перегонять `MP3` или `Opus` в `.flac` запрещено: это увеличивает расход диска в 4–5 раз без добавления информации и обманывает плашку `FormatBadge` в UI.
3. **Расширение в кэше определяется по сигнатуре файла, а не по URL:**
   - Входные фильтры сканера (`aether-library/walk.rs`) пропускают регистронезависимый список расширений: `flac`, `mp3`, `wav`, `aiff`, `aif`, `ogg`, `oga`, `opus`, `m4a`, `mp4`, `aac`, `webm`, `mka`.
   - При скачивании из сети URL часто не содержит расширения, а HTTP `Content-Type` бывает `application/octet-stream` или `video/webm`. Поэтому `aether-downloads/verify.rs` открывает `.part` через `symphonia`, определяет фактическую пару `(container, codec)` по magic bytes, вычисляет каноническое `file_ext` по таблице выше и только затем переименовывает файл в `cache/audio/ab/cd/<blake3>.<file_ext>`. Нераспознанный или битый контейнер не публикуется в кэш и переводит задание на следующий кандидат каскада.

---

## 3. Схема базы данных

PRAGMA каждого соединения: `journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=2000`, `cache_size=-8000` (8 МБ), `temp_store=MEMORY`, `mmap_size=67108864`.
Время — `INTEGER` (Unix-миллисекунды). Перечисления — `INTEGER` с `CHECK`. Пути — относительные.

```sql
-- migrations/0001_init.sql

CREATE TABLE library_roots (
  id            INTEGER PRIMARY KEY,
  path          TEXT    NOT NULL UNIQUE,      -- абсолютный путь или платформенный URI (SAF / bookmark id)
  bookmark      BLOB,                          -- macOS/iOS security-scoped bookmark
  enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  watch         INTEGER NOT NULL DEFAULT 1 CHECK (watch IN (0,1)),
  last_scan_at  INTEGER
) STRICT;

CREATE TABLE artworks (
  id                INTEGER PRIMARY KEY,
  hash              BLOB    NOT NULL UNIQUE,  -- blake3 исходных байтов: одна обложка альбома = одна запись
  mime              TEXT    NOT NULL,
  width             INTEGER,
  height            INTEGER,
  original_path     TEXT    NOT NULL,         -- относительно cache_dir
  thumb_small_path  TEXT,                     -- 96 px
  thumb_large_path  TEXT,                     -- 512 px
  size_bytes        INTEGER NOT NULL
) STRICT;

CREATE TABLE artists (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL,
  name_norm   TEXT    NOT NULL UNIQUE,        -- MVP: одноимённые исполнители сливаются; разделение — через external_refs позже
  sort_name   TEXT,
  artwork_id  INTEGER REFERENCES artworks(id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE albums (
  id               INTEGER PRIMARY KEY,
  title            TEXT    NOT NULL,
  title_norm       TEXT    NOT NULL,
  album_artist_id  INTEGER REFERENCES artists(id) ON DELETE SET NULL,
  year             INTEGER,
  artwork_id       INTEGER REFERENCES artworks(id) ON DELETE SET NULL,
  created_at       INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX ux_albums_identity ON albums(title_norm, IFNULL(album_artist_id, 0));

CREATE TABLE tracks (
  id                   INTEGER PRIMARY KEY,
  title                TEXT    NOT NULL,
  title_norm           TEXT    NOT NULL,
  artist_display       TEXT    NOT NULL,      -- «A feat. B», денормализовано для отрисовки строки
  album_id             INTEGER REFERENCES albums(id) ON DELETE SET NULL,
  track_no             INTEGER,
  disc_no              INTEGER,
  year                 INTEGER,
  genre                TEXT,
  duration_ms          INTEGER NOT NULL DEFAULT 0,
  isrc                 TEXT,
  origin               INTEGER NOT NULL CHECK (origin BETWEEN 0 AND 9),       -- 0 local, 1 deezer, 2 itunes, 3 musicbrainz, 4 soundcloud, 5 audius, 6 piped, 7 opensubsonic, 8 spotify, 9 custom
  availability         INTEGER NOT NULL CHECK (availability BETWEEN 0 AND 4), -- 0 offline, 1 remote_only, 2 downloading, 3 missing, 4 unavailable
  in_library           INTEGER NOT NULL DEFAULT 1 CHECK (in_library IN (0,1)), -- 0 = есть только в импортированном плейлисте
  artwork_id           INTEGER REFERENCES artworks(id) ON DELETE SET NULL,
  replaygain_track_db  REAL,
  replaygain_album_db  REAL,
  play_count           INTEGER NOT NULL DEFAULT 0,
  last_played_at       INTEGER,
  rating               INTEGER CHECK (rating BETWEEN 0 AND 5),
  added_at             INTEGER NOT NULL,
  updated_at           INTEGER NOT NULL
) STRICT;
CREATE INDEX ix_tracks_album  ON tracks(album_id, disc_no, track_no);
CREATE INDEX ix_tracks_added  ON tracks(in_library, added_at DESC);
CREATE INDEX ix_tracks_title  ON tracks(in_library, title_norm);
CREATE INDEX ix_tracks_avail  ON tracks(availability) WHERE availability <> 0;
CREATE INDEX ix_tracks_isrc   ON tracks(isrc) WHERE isrc IS NOT NULL;

CREATE TABLE track_artists (
  track_id   INTEGER NOT NULL REFERENCES tracks(id)  ON DELETE CASCADE,
  artist_id  INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
  role       INTEGER NOT NULL DEFAULT 0 CHECK (role BETWEEN 0 AND 3),  -- 0 main, 1 featured, 2 composer, 3 remixer
  position   INTEGER NOT NULL,
  PRIMARY KEY (track_id, artist_id, role)
) STRICT, WITHOUT ROWID;
CREATE INDEX ix_track_artists_artist ON track_artists(artist_id);

-- Физический файл отделён от логического трека: у трека может быть локальный файл, скачанный файл или оба.
CREATE TABLE media_files (
  id             INTEGER PRIMARY KEY,
  track_id       INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind           INTEGER NOT NULL CHECK (kind IN (0,1)),   -- 0 local (файл пользователя), 1 cached (скачан Aether)
  root_id        INTEGER REFERENCES library_roots(id) ON DELETE CASCADE, -- только для kind = 0
  path           TEXT    NOT NULL,                         -- kind 0: относительно корня; kind 1: относительно cache_dir
  size_bytes     INTEGER NOT NULL,
  mtime_ns       INTEGER NOT NULL,
  partial_hash   BLOB,                                     -- первые+последние 64 КБ + размер: распознавание переносов
  file_ext       TEXT    NOT NULL,                         -- каноническое расширение без точки в нижнем регистре: 'flac','mp3','m4a','opus','webm','ogg','wav','aiff'
  codec          TEXT    NOT NULL,
  container      TEXT,
  is_lossless    INTEGER NOT NULL DEFAULT 0 CHECK (is_lossless IN (0,1)),
  quality_rank   INTEGER NOT NULL DEFAULT 0,               -- FLAC (1000+) > ALAC (900+) > WAV/AIFF (850+) > lossy по кодеку/битрейту
  sample_rate    INTEGER,
  channels       INTEGER,
  bit_depth      INTEGER,
  bitrate_kbps   INTEGER,
  scanned_at     INTEGER NOT NULL,
  CHECK ((kind = 0 AND root_id IS NOT NULL) OR (kind = 1 AND root_id IS NULL))
) STRICT;
CREATE UNIQUE INDEX ux_media_files_path ON media_files(IFNULL(root_id, 0), path);
CREATE INDEX ix_media_files_track_best  ON media_files(track_id, quality_rank DESC, kind ASC);
CREATE INDEX ix_media_files_hash        ON media_files(partial_hash) WHERE partial_hash IS NOT NULL;

-- Связь сущностей с внешними каталогами (полиморфная, без FK; очистка триггерами).
CREATE TABLE external_refs (
  provider     INTEGER NOT NULL CHECK (provider BETWEEN 1 AND 9), -- 1 deezer..9 custom (см. ProviderId)
  entity_kind  INTEGER NOT NULL CHECK (entity_kind BETWEEN 0 AND 3), -- 0 track, 1 album, 2 artist, 3 playlist
  external_id  TEXT    NOT NULL,
  entity_id    INTEGER NOT NULL,
  url          TEXT,
  payload      TEXT,                                             -- JSON-снимок метаданных провайдера
  fetched_at   INTEGER NOT NULL,
  PRIMARY KEY (provider, entity_kind, external_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX ix_external_refs_entity ON external_refs(entity_kind, entity_id);

CREATE TRIGGER trg_tracks_del_refs AFTER DELETE ON tracks BEGIN
  DELETE FROM external_refs WHERE entity_kind = 0 AND entity_id = OLD.id;
END;

CREATE TABLE playlists (
  id           INTEGER PRIMARY KEY,
  name         TEXT    NOT NULL,
  kind         INTEGER NOT NULL DEFAULT 0 CHECK (kind IN (0,1,2)), -- 0 manual, 1 imported, 2 smart
  smart_rule   TEXT,                                                 -- JSON для kind = 2
  artwork_id   INTEGER REFERENCES artworks(id) ON DELETE SET NULL,
  track_count  INTEGER NOT NULL DEFAULT 0,                           -- поддерживается репозиторием в той же транзакции
  duration_ms  INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
) STRICT;

CREATE TRIGGER trg_playlists_del_refs AFTER DELETE ON playlists BEGIN
  DELETE FROM external_refs WHERE entity_kind = 3 AND entity_id = OLD.id;
END;

CREATE TABLE playlist_items (
  id           INTEGER PRIMARY KEY,                -- идентичность элемента: один трек может стоять дважды
  playlist_id  INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  track_id     INTEGER NOT NULL REFERENCES tracks(id)    ON DELETE CASCADE,
  sort_key     TEXT    NOT NULL,                   -- дробный индекс: перестановка = UPDATE одной строки
  added_at     INTEGER NOT NULL,
  UNIQUE (playlist_id, sort_key)
) STRICT;
CREATE INDEX ix_playlist_items_track ON playlist_items(track_id);

CREATE TABLE queue_items (
  id           INTEGER PRIMARY KEY,
  track_id     INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  sort_key     TEXT    NOT NULL UNIQUE,            -- исходный порядок
  shuffle_key  TEXT,                               -- порядок при shuffle (генерируется при включении)
  is_priority  INTEGER NOT NULL DEFAULT 0 CHECK (is_priority IN (0,1)), -- секция «Играть следующим»
  origin_kind  INTEGER NOT NULL CHECK (origin_kind BETWEEN 0 AND 5),   -- 0 manual, 1 album, 2 playlist, 3 artist, 4 search, 5 library
  origin_id    INTEGER
) STRICT;
CREATE UNIQUE INDEX ux_queue_shuffle ON queue_items(shuffle_key) WHERE shuffle_key IS NOT NULL;

CREATE TABLE playback_state (
  id               INTEGER PRIMARY KEY CHECK (id = 1),
  current_item_id  INTEGER REFERENCES queue_items(id) ON DELETE SET NULL,
  position_ms      INTEGER NOT NULL DEFAULT 0,
  shuffle          INTEGER NOT NULL DEFAULT 0 CHECK (shuffle IN (0,1)),
  repeat_mode      INTEGER NOT NULL DEFAULT 0 CHECK (repeat_mode IN (0,1,2)), -- off, all, one
  volume           REAL    NOT NULL DEFAULT 1.0 CHECK (volume BETWEEN 0.0 AND 1.0),
  output_device    TEXT,
  queue_version    INTEGER NOT NULL DEFAULT 0,
  updated_at       INTEGER NOT NULL
) STRICT;
INSERT INTO playback_state (id, updated_at) VALUES (1, 0);

CREATE TABLE download_jobs (
  id               INTEGER PRIMARY KEY,
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  resolver         INTEGER NOT NULL,
  candidate        TEXT    NOT NULL,              -- JSON AudioCandidate: стабильный дескриптор, без подписанных URL
  state            INTEGER NOT NULL CHECK (state BETWEEN 0 AND 7), -- 0 queued,1 resolving,2 downloading,3 verifying,4 done,5 failed,6 paused,7 cancelled
  priority         INTEGER NOT NULL DEFAULT 0,
  bytes_total      INTEGER,
  bytes_done       INTEGER NOT NULL DEFAULT 0,
  part_path        TEXT,                          -- относительно cache_dir
  attempts         INTEGER NOT NULL DEFAULT 0,
  next_attempt_at  INTEGER,
  last_error       TEXT,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX ux_download_active ON download_jobs(track_id) WHERE state IN (0,1,2,3,6);
CREATE INDEX ix_download_queue         ON download_jobs(state, priority DESC, created_at);

CREATE TABLE cache_entries (
  id              INTEGER PRIMARY KEY,
  kind            INTEGER NOT NULL CHECK (kind IN (0,1,2)), -- 0 audio, 1 artwork, 2 stem
  media_file_id   INTEGER REFERENCES media_files(id) ON DELETE CASCADE,
  artwork_id      INTEGER REFERENCES artworks(id)    ON DELETE CASCADE,
  path            TEXT    NOT NULL UNIQUE,                  -- относительно cache_dir
  size_bytes      INTEGER NOT NULL,
  pinned          INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0,1)), -- 1 = трек в медиатеке, не вытесняется
  last_access_at  INTEGER NOT NULL,
  created_at      INTEGER NOT NULL,
  CHECK ((kind = 0 AND media_file_id IS NOT NULL) OR (kind = 1 AND artwork_id IS NOT NULL) OR kind = 2)
) STRICT;
CREATE INDEX ix_cache_lru ON cache_entries(pinned, last_access_at);

CREATE TABLE play_history (
  id          INTEGER PRIMARY KEY,
  track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  started_at  INTEGER NOT NULL,
  played_ms   INTEGER NOT NULL,
  completed   INTEGER NOT NULL CHECK (completed IN (0,1))
) STRICT;
CREATE INDEX ix_play_history_track ON play_history(track_id, started_at DESC);

CREATE TABLE settings (
  key    TEXT PRIMARY KEY,
  value  TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Звуковая лаборатория (раздел 7). Глобальная цепочка эффектов хранится в settings под ключом 'sound.global' (JSON FxParams).
CREATE TABLE sound_presets (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL UNIQUE,
  builtin     INTEGER NOT NULL DEFAULT 0 CHECK (builtin IN (0,1)),
  params      TEXT    NOT NULL,                 -- JSON FxParams, поле version внутри
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE track_sound (
  track_id      INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  speed         REAL    NOT NULL DEFAULT 1.0 CHECK (speed BETWEEN 0.5 AND 2.0),
  pitch_cents   INTEGER NOT NULL DEFAULT 0   CHECK (pitch_cents BETWEEN -1200 AND 1200),
  speed_mode    INTEGER NOT NULL DEFAULT 0   CHECK (speed_mode IN (0,1)),  -- 0 независимо, 1 varispeed (как пластинка)
  gain_db       REAL    NOT NULL DEFAULT 0   CHECK (gain_db BETWEEN -24.0 AND 12.0),
  loop_a_ms     INTEGER,
  loop_b_ms     INTEGER,
  loop_enabled  INTEGER NOT NULL DEFAULT 0   CHECK (loop_enabled IN (0,1)),
  fx_override   TEXT,                           -- JSON FxParams, если у трека своя цепочка; NULL = глобальная
  stem_mix      TEXT,                           -- JSON StemMix
  updated_at    INTEGER NOT NULL,
  CHECK (loop_a_ms IS NULL OR loop_b_ms IS NULL OR loop_b_ms > loop_a_ms)
) STRICT;

CREATE TABLE stem_sets (
  id             INTEGER PRIMARY KEY,
  media_file_id  INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
  model          TEXT    NOT NULL,              -- идентификатор модели + blake3 файла весов
  state          INTEGER NOT NULL CHECK (state BETWEEN 0 AND 4), -- 0 queued, 1 running, 2 done, 3 failed, 4 cancelled
  progress       REAL    NOT NULL DEFAULT 0,
  last_error     TEXT,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  UNIQUE (media_file_id, model)
) STRICT;

CREATE TABLE stem_files (
  stem_set_id     INTEGER NOT NULL REFERENCES stem_sets(id) ON DELETE CASCADE,
  stem            INTEGER NOT NULL CHECK (stem BETWEEN 0 AND 3), -- 0 vocals, 1 drums, 2 bass, 3 other
  cache_entry_id  INTEGER NOT NULL REFERENCES cache_entries(id) ON DELETE CASCADE,
  PRIMARY KEY (stem_set_id, stem)
) STRICT, WITHOUT ROWID;

-- Полнотекстовый поиск. rowid = tracks.id. Обновляется репозиторием в той же транзакции,
-- что и tracks/track_artists (тексты заранее прогнаны через normalize::for_search).
CREATE VIRTUAL TABLE track_fts USING fts5(
  title, artists, album,
  content = '',
  contentless_delete = 1,
  tokenize = 'unicode61 remove_diacritics 2',
  prefix = '2 3'
);
```
Проверить на Этапе 1 тестом: bundled-SQLite из `libsqlite3-sys` собран с FTS5 и его версия ≥ 3.43 (нужна для `contentless_delete`).
Удалённые результаты поиска в БД **не пишутся** — только в LRU-кэш ядра в памяти; в БД они попадают при добавлении в медиатеку или при импорте плейлиста (`in_library = 0`).

---

## 4. Структура проекта

```
Aether/
├── Cargo.toml                    # [workspace], общие версии в [workspace.dependencies], profile.release: lto="thin", codegen-units=1, panic="unwind"
├── Cargo.lock
├── rust-toolchain.toml           # stable; targets: x86_64-pc-windows-msvc (позже aarch64-apple-darwin, aarch64-apple-ios, aarch64-linux-android)
├── .cargo/config.toml            # алиасы: cargo xtest, cargo bench-db
├── deny.toml                     # cargo-deny: лицензии (запрет GPL для App Store), дубликаты, advisories
├── clippy.toml
├── README.md
├── HANDOFF.md                    # состояние работ между сессиями/исполнителями
├── docs/
│   ├── ARCHITECTURE.md           # этот документ
│   ├── PERF_BUDGET.md            # бюджеты и реальные замеры по этапам
│   └── adr/
│       ├── 0001-stack.md
│       ├── 0002-threading-model.md
│       └── 0003-free-online-and-flac-priority.md
├── crates/
│   ├── aether-domain/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── ids.rs                # ньютайпы ID
│   │       ├── enums.rs              # Origin, Availability, ProviderId, ResolverId, RepeatMode ...
│   │       ├── format.rs             # AudioFormat, QualityTier, FormatPreference, FormatBadge, расчёт quality_rank
│   │       ├── track.rs              # TrackRow, TrackDetails
│   │       ├── album.rs
│   │       ├── artist.rs
│   │       ├── playlist.rs
│   │       ├── queue.rs              # QueueWindow, QueueOrigin, EnqueuePos
│   │       ├── remote.rs             # RemoteTrack, RemoteKey, RemoteSearchPage
│   │       ├── paging.rs             # TrackQuery, ListHandle, ListInfo
│   │       ├── events.rs             # CoreEvent и вложенные события
│   │       ├── error.rs              # CoreError
│   │       ├── normalize.rs          # нормализация строк для поиска (+ юнит-тесты)
│   │       └── fractional_index.rs   # ключи порядка (+ юнит-тесты)
│   ├── aether-db/
│   │   ├── Cargo.toml
│   │   ├── migrations/
│   │   │   └── 0001_init.sql
│   │   ├── src/
│   │   │   ├── lib.rs                # Db: open(path) → (DbWriter, DbReaders)
│   │   │   ├── connection.rs         # PRAGMA, регистрация функций
│   │   │   ├── migrate.rs            # user_version
│   │   │   ├── writer.rs             # поток писателя, пакетные транзакции, команды WriteOp
│   │   │   ├── readers.rs            # пул читателей, interrupt handle
│   │   │   ├── fts.rs                # построение MATCH-запроса, экранирование
│   │   │   └── repo/
│   │   │       ├── mod.rs
│   │   │       ├── tracks.rs
│   │   │       ├── albums.rs
│   │   │       ├── artists.rs
│   │   │       ├── media_files.rs
│   │   │       ├── artworks.rs
│   │   │       ├── roots.rs
│   │   │       ├── external_refs.rs
│   │   │       ├── playlists.rs
│   │   │       ├── queue.rs
│   │   │       ├── playback_state.rs
│   │   │       ├── downloads.rs
│   │   │       ├── cache.rs
│   │   │       ├── history.rs
│   │   │       └── settings.rs
│   │   ├── tests/
│   │   │   ├── migrations.rs
│   │   │   ├── fts.rs
│   │   │   └── bulk_insert.rs
│   │   └── benches/
│   │       └── search.rs             # criterion: 50k синтетических треков
│   ├── aether-audio/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   ├── engine.rs             # AudioEngine, управляющий поток
│   │   │   ├── command.rs
│   │   │   ├── event.rs
│   │   │   ├── source.rs             # MediaSource, SourceOpener, GrowingFileSource
│   │   │   ├── pipeline.rs           # цикл потока декодера, gapless-переход
│   │   │   ├── session.rs            # PlaybackSession (RAII)
│   │   │   ├── decode/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── symphonia.rs
│   │   │   │   └── opus.rs
│   │   │   ├── dsp/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── chain.rs          # FxChain: порядок блоков, bypass, применение DspParams
│   │   │   │   ├── smooth.rs         # сглаживание параметров (без щелчков)
│   │   │   │   ├── resample.rs
│   │   │   │   ├── stretch.rs        # signalsmith-stretch: темп и тон; varispeed через rubato
│   │   │   │   ├── eq.rs             # 10-полосный параметрический + предусиление
│   │   │   │   ├── dynamics.rs       # компрессор
│   │   │   │   ├── delay.rs
│   │   │   │   ├── reverb.rs         # Freeverb-подобный, буферы выделяются при открытии сессии
│   │   │   │   ├── stereo.rs         # баланс, ширина, моно, смена каналов
│   │   │   │   ├── gain.rs           # гейн + ReplayGain
│   │   │   │   ├── limiter.rs        # true-peak защита от клиппинга
│   │   │   │   ├── meter.rs          # пиковые уровни для UI
│   │   │   │   └── fade.rs
│   │   │   ├── loop_region.rs        # A-B луп с кроссфейдом в точке стыка
│   │   │   ├── stem_mix.rs           # синхронное декодирование и сведение 4 стемов
│   │   │   ├── render.rs             # офлайн-рендер цепочки в файл (экспорт)
│   │   │   ├── output/
│   │   │   │   ├── mod.rs            # трейт AudioOutput
│   │   │   │   ├── cpal_out.rs
│   │   │   │   ├── capture.rs        # для тестов
│   │   │   │   └── device.rs         # перечисление устройств
│   │   │   ├── ring.rs               # протокол flush поверх rtrb
│   │   │   ├── shared.rs             # RtShared: атомики RT ↔ декодер
│   │   │   └── stats.rs
│   │   └── tests/
│   │       ├── decode_fixtures.rs
│   │       ├── gapless.rs
│   │       ├── seek.rs
│   │       ├── dsp_neutral.rs        # нейтральные параметры = бит-в-бит выход
│   │       ├── dsp_response.rs       # АЧХ эквалайзера, точность тона и темпа
│   │       ├── loop_region.rs
│   │       └── soak.rs               # #[ignore], запускается явно
│   ├── aether-library/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── scanner.rs            # оркестрация фаз: walk → diff → probe → ingest
│   │       ├── walk.rs               # jwalk + фильтр расширений
│   │       ├── diff.rs               # (path,size,mtime) + распознавание переносов
│   │       ├── probe.rs              # lofty → ScannedFile
│   │       ├── artwork.rs            # извлечение, дедупликация, миниатюры 96/512
│   │       ├── ingest.rs             # пачки в DbWriter
│   │       └── watcher.rs            # notify + debounce 2 с
│   ├── aether-providers/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── traits.rs             # CatalogProvider, AudioResolver, ProviderAuth
│   │       ├── registry.rs           # каскадный опрос резолверов и фоллбэк каталогов
│   │       ├── quality.rs            # ранжирование кандидатов (FLAC-first) и канонические file_ext
│   │       ├── http.rs               # общий reqwest-клиент, rate limit, Retry-After, таймауты
│   │       ├── deezer/               # бесключевой поиск треков/альбомов/плейлистов + ISRC
│   │       ├── itunes/               # бесключевой резервный поиск каталога
│   │       ├── musicbrainz/          # открытые метаданные + Cover Art Archive
│   │       ├── soundcloud/           # Web v2: динамический client_id из JS-бандла, поиск и потоки (отсев Go+ snipped)
│   │       ├── audius/               # открытый поиск + прямой поток /v1/tracks/{id}/stream
│   │       ├── piped/                # пул публичных инстансов с health-check → WebM/Opus и M4A/AAC
│   │       ├── opensubsonic/         # свой Navidrome/Gonic сервер (стриминг и кэш родного FLAC)
│   │       ├── cobalt.rs             # self-hosted Cobalt API v10+ (Api-Key, audioFormat="best")
│   │       ├── ytdlp.rs              # #[cfg(feature="desktop")] опциональный локальный sidecar yt-dlp
│   │       ├── spotify/              # опциональный импорт плейлистов (PKCE), не требуется для базовой работы
│   │       ├── auth/                 # PKCE/loopback/SecretStore для опциональных аккаунтов и серверов
│   │       ├── local_resolver.rs     # совпадение с уже имеющимися локальными файлами (приоритет FLAC)
│   │       └── matcher.rs            # скоринг ISRC / название+исполнитель+длительность
│   ├── aether-downloads/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── manager.rs            # планировщик, лимит параллельности
│   │       ├── job.rs                # машина состояний
│   │       ├── fetch.rs              # Range-докачка, HLS-сегменты
│   │       ├── verify.rs             # probe + размер + хэш
│   │       ├── store.rs              # раскладка cache/audio/ab/cd/<hash>.<ext>, атомарный rename
│   │       ├── cache.rs              # квота, LRU-вытеснение
│   │       ├── progress.rs           # DownloadProgressCell (для SourceSpec::Growing)
│   │       └── recovery.rs           # восстановление после падения
│   ├── aether-core/
│   │   ├── Cargo.toml                # features: desktop (по умолчанию), mobile
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── core.rs               # AetherCore::start / shutdown
│   │       ├── config.rs
│   │       ├── host.rs               # PlatformHost, SecretStore, MediaSessionBridge
│   │       ├── desktop_host.rs       # #[cfg(feature="desktop")]: dirs + keyring + souvlaki
│   │       ├── events.rs             # EventBus, коалесцирование, Snapshot для новых подписчиков
│   │       ├── lists.rs              # реестр ListHandle (снимки Vec<TrackId>, TTL)
│   │       ├── api/
│   │       │   ├── library.rs
│   │       │   ├── search.rs
│   │       │   ├── playback.rs
│   │       │   ├── queue.rs
│   │       │   ├── playlists.rs
│   │       │   ├── offline.rs
│   │       │   ├── sound.rs
│   │       │   └── auth.rs
│   │       └── services/
│   │           ├── playback_controller.rs  # связка очередь ↔ движок, предзагрузка следующего
│   │           ├── queue_model.rs          # порядок, shuffle, repeat
│   │           ├── source_opener.rs        # TrackId → SourceSpec (local / cached / growing)
│   │           ├── scan_service.rs
│   │           ├── download_service.rs
│   │           ├── import_service.rs
│   │           ├── sound_service.rs        # слияние глобальных/потрековых настроек → DspParams
│   │           ├── stem_service.rs
│   │           ├── export_service.rs
│   │           └── persistence.rs          # отложенное сохранение состояния
│   ├── aether-ffi/
│   │   ├── Cargo.toml                # crate-type = ["cdylib", "staticlib"]
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── frb_generated.rs      # генерируется
│   │       ├── dto.rs                # domain ↔ DTO
│   │       └── api/
│   │           ├── mod.rs
│   │           ├── core.rs           # start, shutdown, events(StreamSink)
│   │           ├── library.rs
│   │           ├── search.rs
│   │           ├── playback.rs
│   │           ├── queue.rs
│   │           ├── playlists.rs
│   │           ├── offline.rs
│   │           ├── sound.rs          # SoundApi (раздел 7)
│   │           ├── auth.rs
│   │           └── host.rs           # host_* — вход для мобильных реализаций PlatformHost
│   ├── aether-stems/
│   │   ├── Cargo.toml                # feature-gated в aether-core (feature "stems")
│   │   └── src/
│   │       ├── lib.rs                # StemSeparator, StemJob
│   │       ├── model.rs              # загрузка, проверка blake3, версия модели
│   │       ├── stft.rs               # rustfft: STFT/iSTFT вне ONNX-графа
│   │       ├── infer.rs              # ort-сессия, чанки с перекрытием
│   │       └── encode.rs             # запись стемов в кэш (FLAC)
│   └── aether-cli/
│       ├── Cargo.toml
│       └── src/
│           └── main.rs               # scan | search | play | download | bench — стенд без UI
├── app/                              # Flutter
│   ├── pubspec.yaml
│   ├── analysis_options.yaml
│   ├── flutter_rust_bridge.yaml      # rust_input: crates/aether-ffi/src/api, dart_output: lib/src/rust
│   ├── rust_builder/                 # glue сборки Rust (генерируется flutter_rust_bridge)
│   ├── lib/
│   │   ├── main.dart
│   │   ├── bootstrap.dart            # RustLib.init, AetherCore.start, лимиты imageCache
│   │   ├── src/rust/                 # сгенерированные биндинги — не редактировать
│   │   ├── core/
│   │   │   ├── providers.dart        # Riverpod: ядро, поток событий
│   │   │   ├── event_router.dart     # CoreEvent → нужные контроллеры
│   │   │   ├── router.dart
│   │   │   ├── formatting.dart
│   │   │   └── theme/
│   │   │       ├── app_theme.dart
│   │   │       └── tokens.dart
│   │   ├── data/
│   │   │   ├── windowed_list_source.dart  # окна по 100 строк, LRU ~10 окон
│   │   │   └── queue_source.dart
│   │   ├── features/
│   │   │   ├── shell/
│   │   │   │   ├── app_shell.dart    # сайдбар + контент + плеер-бар
│   │   │   │   └── sidebar.dart
│   │   │   ├── library/
│   │   │   │   ├── library_page.dart
│   │   │   │   ├── track_list_view.dart
│   │   │   │   ├── track_row.dart
│   │   │   │   ├── albums_grid.dart
│   │   │   │   ├── artists_page.dart
│   │   │   │   └── library_controller.dart
│   │   │   ├── player/
│   │   │   │   ├── player_bar.dart
│   │   │   │   ├── now_playing_page.dart
│   │   │   │   ├── seek_bar.dart     # интерполяция позиции
│   │   │   │   └── player_controller.dart
│   │   │   ├── queue/
│   │   │   │   ├── queue_panel.dart
│   │   │   │   └── queue_controller.dart
│   │   │   ├── search/
│   │   │   │   ├── search_page.dart
│   │   │   │   ├── remote_results.dart
│   │   │   │   └── search_controller.dart   # дебаунс 150 мс
│   │   │   ├── playlists/
│   │   │   │   ├── playlists_page.dart
│   │   │   │   ├── playlist_page.dart
│   │   │   │   └── playlists_controller.dart
│   │   │   ├── downloads/
│   │   │   │   ├── downloads_page.dart
│   │   │   │   └── downloads_controller.dart
│   │   │   ├── sound_lab/
│   │   │   │   ├── sound_lab_panel.dart   # боковая панель / нижний лист на мобильных
│   │   │   │   ├── speed_pitch_card.dart
│   │   │   │   ├── eq_editor.dart         # кривая АЧХ (CustomPainter) + пресеты
│   │   │   │   ├── fx_cards.dart          # компрессор, дилей, реверб, стерео
│   │   │   │   ├── loop_waveform.dart     # волна + маркеры A/B
│   │   │   │   ├── stems_mixer.dart
│   │   │   │   ├── level_meter.dart
│   │   │   │   └── sound_controller.dart
│   │   │   └── settings/
│   │   │       ├── settings_page.dart
│   │   │       ├── roots_section.dart
│   │   │       ├── accounts_section.dart
│   │   │       ├── audio_section.dart
│   │   │       └── cache_section.dart
│   │   └── shared/widgets/
│   │       ├── artwork.dart          # Image.file + cacheWidth
│   │       ├── context_menu.dart
│   │       └── empty_state.dart
│   ├── test/
│   ├── windows/
│   ├── macos/
│   ├── ios/
│   └── android/
├── tools/
│   ├── gen-bindings.ps1              # flutter_rust_bridge_codegen generate
│   ├── make-fixtures.ps1             # генерирует короткие тестовые файлы всех форматов (ffmpeg)
│   ├── bench-startup.ps1             # замер холодного старта и RSS
│   └── synth-library.ps1             # БД на N синтетических треков
└── fixtures/
    └── README.md                     # как сгенерировать; сами аудиофайлы в git не хранятся
```

---

## 5. Roadmap MVP (6 этапов)

Каждый этап — самостоятельный пакет задач для отдельной модели. Шаблон передачи:
> **Контекст:** приложить `docs/ARCHITECTURE.md` (разделы 2.4, 2.6, 3 + раздел этапа), `HANDOFF.md`.
> **Нельзя:** менять сигнатуры из раздела 2.4 без ADR; добавлять зависимости вне списка 1.4–1.5 без обоснования; оставлять `unwrap()` на границах (файлы, сеть, FFI, БД).
> **Готово, когда:** все команды DoD выполнены с кодом 0, цифры записаны в `docs/PERF_BUDGET.md`, обновлён `HANDOFF.md`.
> Общие команды для всех этапов: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

### Этап 1 — Фундамент: workspace, домен, БД, спайк UI
- Workspace, `rust-toolchain.toml`, `deny.toml`, закрепление версий.
- `aether-domain` полностью (ID, перечисления, DTO, ошибки, `normalize`, `fractional_index` с юнит-тестами).
- `aether-db`: миграция 0001, PRAGMA, поток писателя с пакетными транзакциями, пул читателей, все репозитории, FTS-построитель запросов с прерыванием.
- `aether-cli bench-db`: генерация 50k синтетических треков, замеры.
- **Спайк 1b (параллельно):** Flutter + flutter_rust_bridge, окно со списком 50k строк из Rust через `ListHandle` → замер idle RSS и времени до первого кадра на Windows.
- **DoD:** тесты миграции и FTS зелёные; проверены FTS5 и версия SQLite ≥ 3.43; вставка 50k ≤ 5 с; префиксный поиск p95 ≤ 10 мс; цифры спайка записаны. Решение «Flutter остаётся» фиксируется в ADR 0001.

### Этап 2 — Медиатека: сканер, теги, обложки, приоритет форматов, наблюдение
- `aether-library`: walk (регистронезависимый фильтр расширений `flac`, `mp3`, `wav`, `aiff`, `ogg`, `opus`, `m4a`, `aac`, `webm`, `mka`) → diff → probe (определение реального контейнера/кодека и `quality_rank` с приоритетом FLAC) → ingest, переносы по частичному хэшу, обложки с дедупликацией и миниатюрами, watcher.
- `aether-cli scan <dir>` с прогрессом.
- **DoD:** скан набора на 10k файлов завершается, битые файлы и файлы с неверным расширением не останавливают скан; при наличии дубля трека в `.mp3` и `.flac` лучшим файлом (`ix_media_files_track_best`) выбирается `.flac`, а `TrackRow.format_badge` отдаёт `FLAC`; повторный скан без изменений ≤ 1,5 с; отмена ≤ 200 мс; пиковый RSS ядра во время скана записан и ≤ бюджета (предварительно 60 МБ); дубли обложек альбома → одна запись в `artworks`.

### Этап 3 — Аудиодвижок
- `aether-audio` полностью: `symphonia` (FLAC 16/24-bit до 192 кГц, ALAC/AAC `.m4a`, MP3, WAV/AIFF, OGG Vorbis, MKV/WebM) + декодер `Opus` (`.opus` и `.webm`), `cpal`, `rubato`, кольцо с протоколом flush, gapless, предзагрузка, громкость/ReplayGain, fade, смена/потеря устройства, `CaptureOutput`.
- `aether-cli play <file...>` (с клавишами пауза/перемотка/следующий).
- Звуковая лаборатория, часть движка (раздел 7): `FxChain` со всеми блоками кроме стемов, сглаживание параметров, отзывчивый режим, A-B луп, метры; `aether-cli fx <file> --speed --pitch --eq ...`.
- **DoD:** все форматы и расширения из fixtures декодируются (включая `FLAC` 16/24-bit, `ALAC .m4a`, `AAC .m4a`, `MP3`, `WAV`, `OGG Vorbis`, `Ogg Opus .opus`, `WebM Opus .webm`); gapless-тест: рендер разрезанной синусоиды через `CaptureOutput` без разрыва (скачок между соседними сэмплами ниже порога); точность перемотки ±50 мс; `assert_no_alloc` не срабатывает; soak-тест 300 треков — дрейф RSS ≤ 2 МБ, 0 underrun; ручная проверка отключения наушников на реальном устройстве; при нейтральных параметрах выход бит-в-бит равен декодированному сигналу (при совпадении частот); точность тона ±1 цент на синусе 440 Гц, темпа ±0,5% по длительности; АЧХ эквалайзера совпадает с расчётной ±0,5 дБ; стык лупа без скачка; изменение параметра в отзывчивом режиме слышно ≤ 80 мс; загрузка CPU полной цепочки записана в `PERF_BUDGET.md`.

### Этап 4 — Ядро и UI MVP (локальный плеер)
- `aether-core`: фасад, EventBus с коалесцированием, реестр `ListHandle`, очередь (shuffle/repeat/«играть следующим»), playback controller с предзагрузкой, плейлисты, сохранение состояния, `desktop_host` (SMTC через souvlaki).
- `aether-ffi` + генерация биндингов.
- Flutter: оболочка, медиатека (треки/альбомы/исполнители), плеер-бар, экран «Сейчас играет», панель очереди, плейлисты (drag-and-drop), поиск по медиатеке, настройки корней.
- Звуковая лаборатория, часть ядра и UI: `SoundApi`, таблицы `sound_presets`/`track_sound`, встроенные пресеты, панель `sound_lab` (без стемов), волна для лупа, горячие клавиши.
- **DoD:** холодный старт до интерактивного окна на БД 20k треков ≤ 400 мс; прокрутка 50k строк без пропуска кадров (Flutter DevTools, profile-сборка); очередь и позиция восстанавливаются после перезапуска; медиаклавиши и SMTC работают; idle RSS всего процесса записан и ≤ бюджета из спайка.

### Этап 5 — Бесплатные онлайн-каталоги и каскад резолверов (0 API-ключей)
- `aether-providers`: общий HTTP-клиент с rate limit, бесключевые каталоги (`DeezerPublic` с ISRC, резерв `ItunesPublic` и `MusicBrainz`, `SoundCloud Web v2` с автоизвлечением `client_id`, `Audius`, `Piped`), каскад `AudioResolver` (`LocalMatch` → опц. `OpenSubsonic` → `Audius` / `Piped` / `SoundCloud Web v2` → опц. `Cobalt` v10 `Api-Key` и десктопный `yt-dlp` sidecar), `matcher.rs` + `quality.rs` (приоритет `FLAC`, отсев 30-секундных превью SoundCloud Go+). Опциональный импорт плейлистов по публичным ссылкам (и Spotify PKCE как необязательное дополнение).
- Ядро: `SearchApi::remote`, `PlaylistApi::import`, LRU удалённых результатов, настройки источников (свой сервер `OpenSubsonic` / домашний `Cobalt`).
- Flutter: вкладки онлайн-поиска (работают сразу без логина), плашки форматов (`FLAC`, `OPUS`, `MP3`), подключение своих серверов в настройках, импорт плейлистов по ссылке, ручное подтверждение совпадений `NeedsMatch`.
- **DoD:** тесты на `wiremock` (поиск, фоллбэк каталога при 429/5xx, автообновление `client_id` SoundCloud при 401, переключение инстансов Piped, отсев 30-секундных сниппетов, выбор `FLAC`-кандидата поверх `MP3`/`Opus` при `PreferFlacLossless`); секреты пользовательских серверов — только в Credential Manager; отмена удалённого поиска при новом вводе; живая проверка поиска и резолвинга через `aether-cli search --remote` без единого API-ключа.

### Этап 6 — Офлайн, потоковое прослушивание из кэша, загрузки, упаковка
- `aether-downloads`: менеджер, машина состояний, Range-докачка, HLS, верификация контейнера через `symphonia` с присвоением честного расширения (`flac`, `m4a`, `webm`, `opus`, `mp3`, `ogg`, `wav`) без перекодирования lossy → FLAC, атомарная публикация, квота/LRU, восстановление после падения.
- Ядро: `PlaybackApi::play_remote` (мгновенное прослушивание растущего `.part` через `SourceSpec::Growing` с `pinned = 0`), `OfflineApi::add_remote_to_library` (закрепление `pinned = 1` без перекачки и апгрейд при появлении `.flac`-файла), офлайн-режим по `network_state`.
- Flutter: прослушивание онлайн-трека в один клик, кнопка «В медиатеку», экран загрузок, индикаторы доступности и плашки форматов (`FLAC 24/96`, `MP3 320`, `OPUS`) в строках и плеер-баре, раздел кэша и выбора приоритета формата в настройках.
- Упаковка Windows (MSIX или Inno Setup), сбор логов, регрессионные замеры производительности.
- **DoD:** убийство процесса во время загрузки → после перезапуска докачка с места остановки; файл без расширения в URL после `verify.rs` получает точное расширение своего реального кодека (проверка на FLAC, WebM/Opus, M4A/AAC, MP3); при добавлении локального `.flac` для уже закэшированного lossy-трека воспроизведение переключается на `.flac`; лимит кэша соблюдается, закреплённые (`pinned = 1`) файлы не вытесняются; с отключённой сетью воспроизводится вся офлайн-медиатека; UI не теряет кадры при 3 параллельных загрузках и идущем скане.

### Этап 7 (после MVP) — Стемы и экспорт
- `aether-stems`: загрузка и проверка модели, STFT вне графа, инференс чанками, запись стемов в кэш; `aether-cli stems <file>`.
- Движок: `SourceSpec::Stems` + `stem_mix.rs`; ядро: задания стемов, переключение источника на лету без смены позиции.
- Экспорт «сохранить с эффектами» (офлайн-рендер в FLAC/WAV).
- Flutter: микшер стемов, прогресс разделения, диалог экспорта.
- **DoD:** разделение идёт в фоне без underrun воспроизведения и потери кадров UI; отмена ≤ 1 с; пиковая память и время на 3-минутный трек записаны; после завершения инференса память модели освобождается (RSS возвращается к исходному ±10 МБ); сумма стемов при громкости 100% близка к оригиналу (порог SNR фиксируется после первого замера); экспорт бит-в-бит совпадает с `CaptureOutput` для тех же параметров.

```mermaid
flowchart LR
    S1["1. Домен + БД + спайк UI"] --> S2["2. Медиатека"]
    S1 --> S3["3. Аудиодвижок"]
    S2 --> S4["4. Ядро + UI MVP"]
    S3 --> S4
    S4 --> S5["5. Онлайн-каталоги"]
    S5 --> S6["6. Офлайн и загрузки"]
    S4 --> S7["7. Стемы и экспорт (после MVP)"]
```
Этапы 2 и 3 независимы и могут идти параллельно у разных исполнителей. Этап 7 не зависит от 5–6.

---

## 6. Открытые вопросы и недостающие входные данные

| Что | Почему важно | Как закрыть |
|---|---|---|
| Пул живых публичных инстансов Piped / Invidious | Публичные узлы периодически уходят в офлайн или включают лимиты | Держать обновляемый список URL в настройках + автопереключение по health-check; на десктопе резервировать локальным `yt-dlp`, для дома/мобильных — локальным Docker `cobalt` |
| Парсинг публичного `client_id` SoundCloud Web v2 | SoundCloud иногда меняет имена стартовых JS-бандлов; зашифрованные или платные Go+ потоки (`snipped`) не годятся для полного офлайна | Регулярка по бандлам + кэш `client_id` с автосбросом на 401/403; треки с `snipped` отсеивать в `matcher.rs` и передавать следующему резолверу каскада |
| Реальный idle RSS Flutter на Windows | Определяет бюджет памяти и окончательность выбора UI | Спайк 1b |
| Сборка `libopus` и демультиплексирование `WebM/Opus` в `symphonia` | Онлайн-потоки из Piped/`yt-dlp`/`cobalt` чаще всего приходят в `WebM/Opus`; нужна чистая сборка под Windows (и позже под macOS/iOS/Android) | Проверить и закрепить на Этапе 3 на реальных стримовых файлах |
| Лицензия весов модели стемов (Demucs/HT-Demucs) | Код Demucs — MIT, но условия коммерческого распространения весов неоднозначны; влияет на то, можно ли класть модель в сборку | Проверить перед Этапом 7; до тех пор модель только скачивается по запросу пользователя |
| Размер модели стемов, пиковая RAM и время инференса на CPU | Определяет размер чанка и выбор модели (полная/облегчённая) | Замер в начале Этапа 7 через `aether-cli stems` |
| Актуальный API крейта `signalsmith-stretch` (задержка, пресеты качества, форманты) | От этого зависит точный вид `stretch.rs` и компенсация задержки в позиции | Прочитать docs.rs и протестировать на Этапе 3; при нехватке функций — прямой FFI к C++-библиотеке (MIT) |

---

## 7. Звуковая лаборатория (Sound Lab) — настройки звука по мотивам [untitled]

### 7.1 Что умеет [untitled] (исследование)
Сайт untitled.stream на прямой запрос вернул HTTP 403, поэтому сведения собраны из вторичных источников: описания в App Store и Google Play, обзоры (MusicTech, Upsound), Reddit. Сам я приложение не запускал.

| Функция [untitled] | Насколько подтверждено | Что берём в Aether |
|---|---|---|
| Скорость воспроизведения (speed) | Несколько источников, включая описание в сторе | Да |
| Сдвиг тона (pitch) | Несколько источников | Да, независимо от скорости, плюс режим varispeed |
| Гейн трека | Описание в сторе | Да |
| Зацикливание фрагмента (A-B loop) | Обзоры, Reddit | Да |
| ИИ-разделение на стемы (вокал, ударные, бас, прочее) с соло/мьютом | Описание в сторе (функция подписки) | Да, этап 7, опционально |
| EQ, компрессия, реверб, дилей | **Источники противоречат друг другу**: одни перечисляют эти эффекты, другие пишут, что встроенного эквалайзера нет и пользователи его просят | Да, независимо от того, есть ли это у [untitled] |
| Настройки стерео-воспроизведения | Один источник (список изменений Edit Suite) | Да: баланс, ширина, моно, смена каналов |
| Обрезка и сохранение отредактированной версии | Обзоры | Да, в виде экспорта «с эффектами» (этап 7) |
| Запись с микрофона, комментарии по таймкодам, приватные ссылки, версии треков | Несколько источников | **Нет**: это функции совместной работы, а не настройки звука |

Что не удалось установить: точные диапазоны скорости и тона в [untitled], есть ли сохранение формант, работают ли эффекты в реальном времени или применяются рендером. Поэтому диапазоны ниже — мои решения для Aether, а не копия [untitled].

### 7.2 Функции и диапазоны в Aether

| Блок | Параметры | Диапазон / шаг | По умолчанию |
|---|---|---|---|
| Скорость | `speed` | 0,50–2,00×, шаг 0,01 | 1,00 |
| Тон | `pitch_cents` | −12…+12 полутонов, точная подстройка ±100 центов | 0 |
| Режим скорости | `SpeedMode::Independent` (темп и тон раздельно) / `SpeedMode::Varispeed` (как пластинка: тон меняется вместе со скоростью, без артефактов растяжения — для «slowed/sped up») | — | Independent |
| Гейн | `gain_db` | −24…+12 дБ | 0 |
| A-B луп | `loop_a_ms`, `loop_b_ms` | минимум 100 мс; кроссфейд на стыке 5 мс | выкл |
| Эквалайзер | 10 полос (31 Гц–16 кГц), у каждой тип (пик, НЧ/ВЧ-полка, ФНЧ/ФВЧ), частота, усиление ±12 дБ, добротность 0,3–8; предусиление −12…+6 дБ | — | выкл |
| Компрессор | порог, ratio 1–20, атака 0,1–100 мс, восстановление 10–1000 мс, компенсация усиления, микс | — | выкл |
| Дилей | время 1–2000 мс или в долях такта (при известном BPM), feedback 0–90%, ФНЧ в петле, микс | — | выкл |
| Реверб | размер комнаты, затухание, предзадержка 0–200 мс, демпфирование, ширина, микс | — | выкл |
| Стерео | баланс ±100, ширина 0–200% (mid/side), моно, смена L/R | — | нейтрально |
| Лимитер | true-peak потолок −1 дБTP, включается автоматически при положительном суммарном усилении | — | авто |
| Стемы | для каждого из 4 стемов: громкость 0–150%, мьют, соло | — | 100% |
| Пресеты | встроенные: Flat, Bass Boost, Vocal, Slowed + Reverb, Nightcore, Lo-Fi, Mono Check; пользовательские | — | Flat |

**Области действия:** *глобальная* цепочка (`settings['sound.global']`) применяется ко всем трекам. *Потрековые* настройки (`track_sound`) хранят скорость, тон, гейн, луп, микс стемов и при желании собственную цепочку эффектов, которая заменяет глобальную. Скорость и тон по умолчанию потрековые: замедлил один трек — следующий играет нормально. Это переключается в настройках.

### 7.3 Цепочка обработки

```mermaid
flowchart LR
    SRC["Декодер symphonia (или 4 стема → микшер стемов)"] --> LOOP["A-B луп (в координатах исходника)"]
    LOOP --> ST["Темп/тон: signalsmith-stretch или varispeed (rubato)"]
    ST --> EQ["Эквалайзер (biquad)"]
    EQ --> CMP["Компрессор"]
    CMP --> DLY["Дилей"]
    DLY --> REV["Реверб"]
    REV --> STEREO["Стерео"]
    STEREO --> GAIN["Гейн + ReplayGain"]
    GAIN --> LIM["Лимитер"]
    LIM --> RS["Ресемплер под устройство"]
    RS --> RING["Кольцо rtrb"]
    RING --> CB["Колбэк: громкость + fade"]
```

- **Вся цепочка выполняется в потоке декодера**, а не в аудиоколбэке. Колбэк остаётся прежним: кольцо → громкость → fade.
- **Bypass по блокам:** выключенный блок не вызывается. Если все параметры нейтральны, сигнал проходит бит-в-бит (это проверяется тестом `dsp_neutral.rs`), а CPU-нагрузка такая же, как без лаборатории.
- **Луп стоит до растяжения**, поэтому точки A/B заданы во времени исходника и не уплывают при смене скорости.
- **Тон через signalsmith-stretch**, а не через смену частоты дискретизации: так скорость и тон независимы. Режим varispeed просто ресемплирует (rubato) — дешевле и звучит «как пластинка».
- **Хвосты эффектов:** при паузе или смене трека хвосты реверба и дилея гасятся коротким fade. При gapless-переходе хвост предыдущего трека звучит поверх начала следующего (цепочка общая для сессий).

### 7.4 Контракты

```rust
// aether-domain/src/sound.rs
pub enum SpeedMode { Independent, Varispeed }

pub struct DspParams {                 // то, что получает движок: уже слитые глобальные + потрековые
    pub speed: f32,                    // 0.5..=2.0
    pub pitch_cents: i16,              // -1200..=1200
    pub speed_mode: SpeedMode,
    pub gain_db: f32,
    pub replaygain_db: f32,
    pub fx: FxParams,
    pub stems: Option<StemMix>,
}

pub struct FxParams {
    pub version: u16,                  // для миграций JSON пресетов
    pub eq: Option<EqParams>,          // None = блок выключен
    pub compressor: Option<CompressorParams>,
    pub delay: Option<DelayParams>,
    pub reverb: Option<ReverbParams>,
    pub stereo: StereoParams,
    pub limiter: LimiterMode,          // Auto | On | Off
}
pub struct EqParams { pub preamp_db: f32, pub bands: [EqBand; 10] }
pub struct EqBand { pub enabled: bool, pub kind: FilterKind, pub freq_hz: f32, pub gain_db: f32, pub q: f32 }
pub struct StemMix { pub gain: [f32; 4], pub mute: [bool; 4], pub solo: [bool; 4] } // vocals, drums, bass, other
pub struct LoopRegion { pub a_ms: u64, pub b_ms: u64 }

pub struct SoundState {                // для UI: что применено сейчас и откуда
    pub track: Option<TrackId>,
    pub effective: DspParams,
    pub fx_source: FxSource,           // Global | Track | Preset(id)
    pub loop_region: Option<LoopRegion>,
    pub stems_available: StemAvailability, // None | Processing(progress) | Ready | Unsupported
}
```

```rust
// aether-core: SoundApi — все методы мгновенные, подтверждение приходит событием CoreEvent::Sound
impl SoundApi {
    pub fn state(&self) -> SoundState;
    pub fn set_speed(&self, speed: f32, scope: SoundScope);            // CurrentTrack | Global
    pub fn set_pitch(&self, cents: i16, scope: SoundScope);
    pub fn set_speed_mode(&self, mode: SpeedMode, scope: SoundScope);
    pub fn set_gain(&self, db: f32, scope: SoundScope);
    pub fn set_fx(&self, fx: FxParams, scope: SoundScope);             // целиком; UI шлёт с троттлингом 30 Гц
    pub fn set_loop(&self, region: Option<LoopRegion>);                // всегда для текущего трека
    pub fn reset(&self, scope: SoundScope);
    pub fn set_responsive(&self, on: bool);                            // UI открыл/закрыл панель
    pub async fn presets(&self) -> Result<Vec<PresetRow>, CoreError>;
    pub async fn save_preset(&self, name: String, fx: FxParams) -> Result<PresetId, CoreError>;
    pub async fn delete_preset(&self, id: PresetId) -> Result<(), CoreError>;
    pub fn apply_preset(&self, id: PresetId, scope: SoundScope);
    pub async fn waveform(&self, id: TrackId, buckets: u16) -> Result<Vec<(i8, i8)>, CoreError>; // min/max пиков, кэш на диске
    pub fn separate_stems(&self, id: TrackId) -> StemTicket;           // feature "stems"
    pub fn set_stem_mix(&self, mix: StemMix);
    pub fn export(&self, id: TrackId, req: ExportRequest) -> ExportTicket; // FLAC/WAV, с текущими DspParams
}
```

```rust
// aether-stems
pub trait StemSeparator: Send + Sync {
    fn model_info(&self) -> ModelInfo;                 // имя, версия, blake3, размер, частота (обычно 44,1 кГц)
    /// Работает в выделенном потоке с пониженным приоритетом. Модель загружается при старте задания
    /// и освобождается по его завершении — в простое память не держится.
    fn separate(&self, input: &Path, out_dir: &Path, progress: &dyn Fn(f32), cancel: &CancellationToken)
        -> Result<[PathBuf; 4], StemError>;
}
```

### 7.5 Узкие места лаборатории и решения

| Риск | Решение |
|---|---|
| **Задержка реакции на ползунок.** Цепочка стоит до кольца на 300 мс, поэтому изменение было бы слышно с опозданием до 300 мс | Отзывчивый режим (`SetResponsive(true)`, пока открыта панель): декодер держит заполнение кольца ≤ 60 мс. Кроме того, при `SetDsp` декодер сбрасывает кольцо по протоколу flush и заново рендерит с позиции, которая реально звучит (`frames_played`). Цель: изменение слышно ≤ 80 мс |
| **Щелчки и «молния» при движении ползунка** | Каждый параметр сглаживается (`smooth.rs`, 20 мс). Коэффициенты biquad пересчитываются раз в блок (64 сэмпла), а не на каждый сэмпл. Для тона и скорости используются встроенные механизмы растяжителя |
| **Аллокации при включении эффектов** | Буферы реверба, дилея (максимум 2 с), растяжителя и эквалайзера выделяются при открытии сессии под максимальные параметры. Изменение параметров не аллоцирует. Блок, который включили впервые за сессию, инициализируется на управляющем потоке и передаётся декодеру готовым |
| **Позиция и длительность при скорости ≠ 1** | Движок считает позицию в исходном времени (`source_ms`) с учётом задержки растяжителя. UI показывает оба значения: время трека и реальное оставшееся время (`(длительность − позиция) / speed`) |
| **Клиппинг от EQ и гейна** | Внутренний формат f32 с запасом; авто-лимитер −1 дБTP в конце цепочки; в отзывчивом режиме показывается индикатор снижения усиления |
| **Шторм событий от метров** | `Levels` отправляются только в отзывчивом режиме и не чаще 20 Гц; EventBus сохраняет только последнее значение |
| **CPU при полной цепочке** | Бюджет на этапе 3 фиксируется замером в `PERF_BUDGET.md`. Растяжитель включается, только если speed ≠ 1 или pitch ≠ 0. На мобильных при энергосбережении (`host.power_state()`) выбирается облегчённый пресет качества растяжителя |
| **Память и время разделения на стемы** | Отдельный крейт под feature-флагом; модель не входит в установщик, скачивается по запросу и проверяется по blake3. Инференс идёт чанками с перекрытием в одном потоке с пониженным приоритетом и не трогает аудиопоток. После задания модель выгружается. Стемы сохраняются в кэш как FLAC (`cache_entries.kind = 2`), повторное разделение не нужно |
| **Воспроизведение 4 стемов** | 4 декодера в одном потоке, синхронные по номеру фрейма; суммарная память ≈ 4 сессии без кольцевых буферов (кольцо общее). Переключение «оригинал ↔ стемы» идёт без сдвига позиции, через кроссфейд 20 мс |
| **Волна для лупа** | Пики считаются один раз в фоне (rayon) по декодированному сигналу, хранятся в `cache/waveforms/<hash>.bin` (2 байта на бакет); UI получает уже уменьшенный массив под ширину экрана |
