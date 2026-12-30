import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../bootstrap.dart';
import '../src/rust/api/core_api.dart';

FfiFxParams defaultFxParams() {
  return const FfiFxParams(
    version: 1,
    stereo: FfiStereoParams(
      balance: 0.0,
      width: 1.0,
      mono: false,
      swapLr: false,
    ),
    limiter: 0,
  );
}

List<FfiEqBand> defaultEqBands() {
  const freqs = [
    31.0,
    62.0,
    125.0,
    250.0,
    500.0,
    1000.0,
    2000.0,
    4000.0,
    8000.0,
    16000.0,
  ];
  return List.generate(
    10,
    (i) => FfiEqBand(
      enabled: true,
      kind: i == 0
          ? 1
          : i == 9
              ? 2
              : 0,
      freqHz: freqs[i],
      gainDb: 0.0,
      q: 1.414,
    ),
  );
}

FfiSoundState emptySoundState() {
  return FfiSoundState(
    effective: FfiDspParams(
      speed: 1.0,
      pitchCents: 0,
      varispeed: false,
      gainDb: 0.0,
      replaygainDb: 0.0,
      fx: defaultFxParams(),
    ),
    fxSourceKind: 0,
  );
}

FfiPlaybackSnapshot emptyPlaybackSnapshot() {
  return FfiPlaybackSnapshot(
    status: 0,
    positionMs: BigInt.zero,
    durationMs: BigInt.zero,
    volume: 1.0,
    shuffle: false,
    repeatMode: 0,
  );
}

/// Central reactive application state bridged to `AetherCore` over FFI.
class AetherAppState extends ChangeNotifier {
  final String? dbPathOverride;

  AetherAppState({this.dbPathOverride});

  bool isReady = false;
  String? startupError;
  double openMs = 0.0;
  String cacheDir = '';

  int libraryVersion = 1;
  int queueVersion = 0;

  FfiPlaybackSnapshot playback = emptyPlaybackSnapshot();
  FfiSoundState sound = emptySoundState();

  /// Anchor for 60fps UI seek-bar interpolation between <=4Hz core position ticks.
  int anchorPositionMs = 0;
  DateTime anchorTime = DateTime.now();

  FfiScanProgress? scanProgress;
  double peakLDb = -60.0;
  double peakRDb = -60.0;
  double gainReductionDb = 0.0;
  String? lastNotice;

  List<FfiPresetRow> presets = [];
  List<FfiPlaylistRow> playlists = [];
  List<FfiLibraryRoot> roots = [];
  List<FfiOutputDevice> outputDevices = [];
  FfiQueueWindow? queueWindow;

  StreamSubscription<FfiCoreEvent>? _eventSub;
  Timer? _bgTimer;
  Timer? _fxThrottleTimer;
  FfiFxParams? _pendingFx;
  bool _pendingFxGlobal = false;
  bool _disposed = false;

  /// Resolves a relative cache path (such as `artworks/small/...`) into an absolute disk path.
  String? resolveCachePath(String? rel) {
    if (rel == null || rel.isEmpty || cacheDir.isEmpty) return null;
    if (File(rel).isAbsolute) return rel;
    return '$cacheDir${Platform.pathSeparator}$rel';
  }

  /// Current interpolated playback position in milliseconds.
  int currentPositionMs() {
    final dur = playback.durationMs.toInt();
    if (playback.status != 2) {
      return anchorPositionMs.clamp(0, dur > 0 ? dur : 1 << 30);
    }
    final elapsed = DateTime.now().difference(anchorTime).inMilliseconds;
    final speed = sound.effective.speed.clamp(0.5, 2.0);
    var pos = anchorPositionMs + (elapsed * speed).round();
    if (sound.loopAMs != null && sound.loopBMs != null) {
      final a = sound.loopAMs!.toInt();
      final b = sound.loopBMs!.toInt();
      if (b > a && pos >= b) {
        pos = a + ((pos - a) % (b - a));
      }
    }
    if (dur > 0 && pos > dur) pos = dur;
    return pos < 0 ? 0 : pos;
  }

  Future<void> initialize() async {
    try {
      await bootstrapRust();
      final startInfo = await startCore(dbPath: dbPathOverride);
      if (_disposed) return;

      cacheDir = startInfo.cacheDir;
      openMs = startInfo.openMs;
      playback = startInfo.snapshot.playback;
      sound = startInfo.snapshot.sound;
      anchorPositionMs = playback.positionMs.toInt();
      anchorTime = DateTime.now();
      isReady = true;
      notifyListeners();

      _eventSub = subscribeEvents().listen(_onEvent, onError: (Object err) {
        lastNotice = err.toString();
        notifyListeners();
      });

      await Future.wait([
        refreshPlaylists(),
        refreshPresets(),
        refreshRoots(),
        refreshOutputDevices(),
        refreshQueue(),
      ]);

      // Architecture 2.5: start watchers & incremental scan ~2s after first frame renders.
      _bgTimer = Timer(const Duration(seconds: 2), () {
        if (!_disposed && isReady) {
          startBackgroundServices();
        }
      });
    } catch (e) {
      startupError = e.toString();
      notifyListeners();
    }
  }

  void _onEvent(FfiCoreEvent ev) {
    if (_disposed) return;
    switch (ev.kind) {
      case 0: // Snapshot
        final s = ev.snapshot;
        if (s != null) {
          libraryVersion = s.libraryVersion.toInt();
          queueVersion = s.queueVersion.toInt();
          playback = s.playback;
          sound = s.sound;
          anchorPositionMs = playback.positionMs.toInt();
          anchorTime = DateTime.now();
          notifyListeners();
        }
      case 1: // PlaybackSnapshot
        final p = ev.playback;
        if (p != null) {
          playback = p;
          anchorPositionMs = p.positionMs.toInt();
          anchorTime = DateTime.now();
          notifyListeners();
        }
      case 2: // Position
        if (ev.positionMs != null) {
          anchorPositionMs = ev.positionMs!.toInt();
          anchorTime = DateTime.now();
          notifyListeners();
        }
      case 3: // QueueChanged
        if (ev.version != null) {
          queueVersion = ev.version!.toInt();
        }
        refreshQueue();
      case 4: // LibraryChanged
        if (ev.version != null) {
          libraryVersion = ev.version!.toInt();
        }
        refreshPlaylists();
        refreshRoots();
        notifyListeners();
      case 5: // Scan
        final p = ev.scan;
        if (p != null) {
          scanProgress = p.done ? null : p;
          if (p.done) {
            libraryVersion += 1;
            refreshRoots();
          }
          notifyListeners();
        }
      case 6: // Sound
        if (ev.sound != null) {
          sound = ev.sound!;
          notifyListeners();
        }
      case 7: // Levels
        peakLDb = ev.peakLDb ?? -60.0;
        peakRDb = ev.peakRDb ?? -60.0;
        gainReductionDb = ev.gainReductionDb ?? 0.0;
        notifyListeners();
      case 8: // Notice
        lastNotice = ev.notice;
        notifyListeners();
    }
  }

  void clearNotice() {
    lastNotice = null;
    notifyListeners();
  }

  Future<void> refreshPlaylists() async {
    if (!isReady) return;
    try {
      playlists = await listPlaylists();
      notifyListeners();
    } catch (_) {}
  }

  Future<void> refreshPresets() async {
    if (!isReady) return;
    try {
      presets = await listSoundPresets();
      notifyListeners();
    } catch (_) {}
  }

  Future<void> refreshRoots() async {
    if (!isReady) return;
    try {
      roots = await listRoots();
      notifyListeners();
    } catch (_) {}
  }

  Future<void> refreshOutputDevices() async {
    if (!isReady) return;
    try {
      outputDevices = await listOutputDevices();
      notifyListeners();
    } catch (_) {}
  }

  Future<void> refreshQueue() async {
    if (!isReady) return;
    try {
      queueWindow = await getQueueWindow(start: 0, count: 256);
      notifyListeners();
    } catch (_) {}
  }

  // ---- Playback helpers ----
  Future<void> togglePlay() async => togglePlayback();
  Future<void> next() async => nextTrack();
  Future<void> previous() async => previousTrack();

  Future<void> seekMs(int ms) async {
    anchorPositionMs = ms;
    anchorTime = DateTime.now();
    notifyListeners();
    await seekTo(ms: BigInt.from(ms < 0 ? 0 : ms));
  }

  Future<void> updateVolume(double v) async {
    await setVolume(v: v.clamp(0.0, 1.0));
  }

  Future<void> toggleShuffle() async {
    await setShuffle(on_: !playback.shuffle);
  }

  Future<void> cycleRepeat() async {
    final nextMode = (playback.repeatMode + 1) % 3;
    await setRepeat(mode: nextMode);
  }

  Future<void> playFromList(
    BigInt handle,
    int index, {
    int originKind = 5,
    int? originId,
  }) async {
    await playList(
      handle: handle,
      startIndex: index,
      originKind: originKind,
      originId: originId,
    );
  }

  Future<void> playTrackIds(
    List<int> ids,
    int startIndex, {
    int originKind = 0,
    int? originId,
  }) async {
    await playTracks(
      trackIds: Int64List.fromList(ids),
      startIndex: startIndex,
      originKind: originKind,
      originId: originId,
    );
  }

  Future<void> enqueue(List<int> ids, {required bool playNext}) async {
    await enqueueTracks(
      trackIds: Int64List.fromList(ids),
      playNext: playNext,
    );
  }

  // ---- Sound Lab helpers (throttled ~30 Hz for smooth slider dragging) ----
  void pushSoundFxThrottled(FfiFxParams fx, {required bool globalScope}) {
    _pendingFx = fx;
    _pendingFxGlobal = globalScope;
    // Optimistically reflect in UI immediately for 60fps slider feel.
    sound = FfiSoundState(
      trackId: sound.trackId,
      effective: FfiDspParams(
        speed: sound.effective.speed,
        pitchCents: sound.effective.pitchCents,
        varispeed: sound.effective.varispeed,
        gainDb: sound.effective.gainDb,
        replaygainDb: sound.effective.replaygainDb,
        fx: fx,
      ),
      fxSourceKind: globalScope ? 0 : 1,
      loopAMs: sound.loopAMs,
      loopBMs: sound.loopBMs,
    );
    notifyListeners();

    if (_fxThrottleTimer?.isActive ?? false) return;
    _fxThrottleTimer = Timer(const Duration(milliseconds: 33), () {
      final p = _pendingFx;
      if (p != null && !_disposed && isReady) {
        _pendingFx = null;
        setSoundFx(fx: p, globalScope: _pendingFxGlobal);
      }
    });
  }

  @override
  void dispose() {
    _disposed = true;
    _bgTimer?.cancel();
    _fxThrottleTimer?.cancel();
    _eventSub?.cancel();
    if (isReady) {
      shutdownCore();
    }
    super.dispose();
  }
}
