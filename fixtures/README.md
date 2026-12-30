# Тестовые аудиофайлы (fixtures)

Аудиофайлы в Git не хранятся. Перед прогоном тестов Этапа 3 сгенерируйте локальный набор с помощью скрипта `tools/make-fixtures.ps1` (требуется `ffmpeg` в `PATH`), который создаёт короткие синтетические дорожки во всех поддерживаемых форматах:

- `sine_16_44.flac` и `sine_24_96.flac` (FLAC 16-bit/44.1 kHz и Hi-Res 24-bit/96 kHz)
- `sine_alac.m4a` (ALAC в MP4)
- `sine_aac.m4a` (AAC в MP4)
- `sine.mp3` (MP3 320 kbps + LAME gapless)
- `sine.wav` (PCM 16-bit WAV)
- `sine.ogg` (Ogg Vorbis)
- `sine.opus` (Ogg Opus)
- `sine.webm` (WebM/Matroska Opus — формат онлайн-потоков)
- `gapless_part1.flac` / `gapless_part2.flac` (разрезанная синусоида для проверки бесшовного перехода)
