-- migrations/0001_init.sql

CREATE TABLE library_roots (
  id            INTEGER PRIMARY KEY,
  path          TEXT    NOT NULL UNIQUE,
  bookmark      BLOB,
  enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  watch         INTEGER NOT NULL DEFAULT 1 CHECK (watch IN (0,1)),
  last_scan_at  INTEGER
) STRICT;

CREATE TABLE artworks (
  id                INTEGER PRIMARY KEY,
  hash              BLOB    NOT NULL UNIQUE,
  mime              TEXT    NOT NULL,
  width             INTEGER,
  height            INTEGER,
  original_path     TEXT    NOT NULL,
  thumb_small_path  TEXT,
  thumb_large_path  TEXT,
  size_bytes        INTEGER NOT NULL
) STRICT;

CREATE TABLE artists (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL,
  name_norm   TEXT    NOT NULL UNIQUE,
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
  artist_display       TEXT    NOT NULL,
  album_id             INTEGER REFERENCES albums(id) ON DELETE SET NULL,
  track_no             INTEGER,
  disc_no              INTEGER,
  year                 INTEGER,
  genre                TEXT,
  duration_ms          INTEGER NOT NULL DEFAULT 0,
  isrc                 TEXT,
  origin               INTEGER NOT NULL CHECK (origin BETWEEN 0 AND 9),
  availability         INTEGER NOT NULL CHECK (availability BETWEEN 0 AND 4),
  in_library           INTEGER NOT NULL DEFAULT 1 CHECK (in_library IN (0,1)),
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
  role       INTEGER NOT NULL DEFAULT 0 CHECK (role BETWEEN 0 AND 3),
  position   INTEGER NOT NULL,
  PRIMARY KEY (track_id, artist_id, role)
) STRICT, WITHOUT ROWID;
CREATE INDEX ix_track_artists_artist ON track_artists(artist_id);

CREATE TABLE media_files (
  id             INTEGER PRIMARY KEY,
  track_id       INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind           INTEGER NOT NULL CHECK (kind IN (0,1)),
  root_id        INTEGER REFERENCES library_roots(id) ON DELETE CASCADE,
  path           TEXT    NOT NULL,
  size_bytes     INTEGER NOT NULL,
  mtime_ns       INTEGER NOT NULL,
  partial_hash   BLOB,
  file_ext       TEXT    NOT NULL,
  codec          TEXT    NOT NULL,
  container      TEXT,
  is_lossless    INTEGER NOT NULL DEFAULT 0 CHECK (is_lossless IN (0,1)),
  quality_rank   INTEGER NOT NULL DEFAULT 0,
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

CREATE TABLE external_refs (
  provider     INTEGER NOT NULL CHECK (provider BETWEEN 1 AND 9),
  entity_kind  INTEGER NOT NULL CHECK (entity_kind BETWEEN 0 AND 3),
  external_id  TEXT    NOT NULL,
  entity_id    INTEGER NOT NULL,
  url          TEXT,
  payload      TEXT,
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
  kind         INTEGER NOT NULL DEFAULT 0 CHECK (kind IN (0,1,2)),
  smart_rule   TEXT,
  artwork_id   INTEGER REFERENCES artworks(id) ON DELETE SET NULL,
  track_count  INTEGER NOT NULL DEFAULT 0,
  duration_ms  INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
) STRICT;

CREATE TRIGGER trg_playlists_del_refs AFTER DELETE ON playlists BEGIN
  DELETE FROM external_refs WHERE entity_kind = 3 AND entity_id = OLD.id;
END;

CREATE TABLE playlist_items (
  id           INTEGER PRIMARY KEY,
  playlist_id  INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  track_id     INTEGER NOT NULL REFERENCES tracks(id)    ON DELETE CASCADE,
  sort_key     TEXT    NOT NULL,
  added_at     INTEGER NOT NULL,
  UNIQUE (playlist_id, sort_key)
) STRICT;
CREATE INDEX ix_playlist_items_track ON playlist_items(track_id);

CREATE TABLE queue_items (
  id           INTEGER PRIMARY KEY,
  track_id     INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  sort_key     TEXT    NOT NULL UNIQUE,
  shuffle_key  TEXT,
  is_priority  INTEGER NOT NULL DEFAULT 0 CHECK (is_priority IN (0,1)),
  origin_kind  INTEGER NOT NULL CHECK (origin_kind BETWEEN 0 AND 5),
  origin_id    INTEGER
) STRICT;
CREATE UNIQUE INDEX ux_queue_shuffle ON queue_items(shuffle_key) WHERE shuffle_key IS NOT NULL;

CREATE TABLE playback_state (
  id               INTEGER PRIMARY KEY CHECK (id = 1),
  current_item_id  INTEGER REFERENCES queue_items(id) ON DELETE SET NULL,
  position_ms      INTEGER NOT NULL DEFAULT 0,
  shuffle          INTEGER NOT NULL DEFAULT 0 CHECK (shuffle IN (0,1)),
  repeat_mode      INTEGER NOT NULL DEFAULT 0 CHECK (repeat_mode IN (0,1,2)),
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
  candidate        TEXT    NOT NULL,
  state            INTEGER NOT NULL CHECK (state BETWEEN 0 AND 7),
  priority         INTEGER NOT NULL DEFAULT 0,
  bytes_total      INTEGER,
  bytes_done       INTEGER NOT NULL DEFAULT 0,
  part_path        TEXT,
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
  kind            INTEGER NOT NULL CHECK (kind IN (0,1,2)),
  media_file_id   INTEGER REFERENCES media_files(id) ON DELETE CASCADE,
  artwork_id      INTEGER REFERENCES artworks(id)    ON DELETE CASCADE,
  path            TEXT    NOT NULL UNIQUE,
  size_bytes      INTEGER NOT NULL,
  pinned          INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0,1)),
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

CREATE TABLE sound_presets (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL UNIQUE,
  builtin     INTEGER NOT NULL DEFAULT 0 CHECK (builtin IN (0,1)),
  params      TEXT    NOT NULL,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE track_sound (
  track_id      INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  speed         REAL    NOT NULL DEFAULT 1.0 CHECK (speed BETWEEN 0.5 AND 2.0),
  pitch_cents   INTEGER NOT NULL DEFAULT 0   CHECK (pitch_cents BETWEEN -1200 AND 1200),
  speed_mode    INTEGER NOT NULL DEFAULT 0   CHECK (speed_mode IN (0,1)),
  gain_db       REAL    NOT NULL DEFAULT 0   CHECK (gain_db BETWEEN -24.0 AND 12.0),
  loop_a_ms     INTEGER,
  loop_b_ms     INTEGER,
  loop_enabled  INTEGER NOT NULL DEFAULT 0   CHECK (loop_enabled IN (0,1)),
  fx_override   TEXT,
  stem_mix      TEXT,
  updated_at    INTEGER NOT NULL,
  CHECK (loop_a_ms IS NULL OR loop_b_ms IS NULL OR loop_b_ms > loop_a_ms)
) STRICT;

CREATE TABLE stem_sets (
  id             INTEGER PRIMARY KEY,
  media_file_id  INTEGER NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
  model          TEXT    NOT NULL,
  state          INTEGER NOT NULL CHECK (state BETWEEN 0 AND 4),
  progress       REAL    NOT NULL DEFAULT 0,
  last_error     TEXT,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  UNIQUE (media_file_id, model)
) STRICT;

CREATE TABLE stem_files (
  stem_set_id     INTEGER NOT NULL REFERENCES stem_sets(id) ON DELETE CASCADE,
  stem            INTEGER NOT NULL CHECK (stem BETWEEN 0 AND 3),
  cache_entry_id  INTEGER NOT NULL REFERENCES cache_entries(id) ON DELETE CASCADE,
  PRIMARY KEY (stem_set_id, stem)
) STRICT, WITHOUT ROWID;

CREATE VIRTUAL TABLE track_fts USING fts5(
  title, artists, album,
  content = '',
  contentless_delete = 1,
  tokenize = 'unicode61 remove_diacritics 2',
  prefix = '2 3'
);
