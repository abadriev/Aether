import 'dart:collection';

import 'package:flutter/foundation.dart';

import '../src/rust/api/core_api.dart';

/// Windowed virtual list over a Rust `ListHandle` (Architecture 2.6B):
/// fetches 100-row windows on demand and retains an LRU cache of 10 windows (~1000 rows).
class WindowedListSource extends ChangeNotifier {
  static const int windowSize = 100;
  static const int maxCachedWindows = 10;

  BigInt? _handle;
  int _length = 0;
  final LinkedHashMap<int, List<FfiTrackRow>> _cache = LinkedHashMap();
  final Set<int> _inFlight = <int>{};
  bool _disposed = false;

  BigInt? get handle => _handle;
  int get length => _length;

  Future<void> open({
    required int scopeKind,
    int? scopeId,
    required int sort,
    String? filter,
  }) async {
    final oldHandle = _handle;
    _cache.clear();
    _inFlight.clear();

    final info = await openTrackList(
      scopeKind: scopeKind,
      scopeId: scopeId,
      sort: sort,
      filter: filter,
    );
    if (_disposed) {
      closeTrackList(handle: info.handle);
      return;
    }

    _handle = info.handle;
    _length = info.len;
    if (oldHandle != null) {
      closeTrackList(handle: oldHandle);
    }
    if (_length > 0) {
      await _loadWindow(0);
    }
    notifyListeners();
  }

  FfiTrackRow? rowAt(int index) {
    if (index < 0 || index >= _length) return null;
    final win = index ~/ windowSize;
    final cached = _cache.remove(win);
    if (cached != null) {
      _cache[win] = cached; // LRU touch
      final localIdx = index - win * windowSize;
      return localIdx < cached.length ? cached[localIdx] : null;
    }
    _scheduleLoad(win);
    return null;
  }

  void _scheduleLoad(int win) {
    if (_handle == null || _inFlight.contains(win)) return;
    _loadWindow(win);
  }

  Future<void> _loadWindow(int win) async {
    final h = _handle;
    if (h == null || _inFlight.contains(win)) return;
    _inFlight.add(win);
    try {
      final rows = await fetchTrackRows(
        handle: h,
        start: win * windowSize,
        count: windowSize,
      );
      if (_disposed || _handle != h) return;
      _cache[win] = rows;
      while (_cache.length > maxCachedWindows) {
        _cache.remove(_cache.keys.first);
      }
      notifyListeners();
    } catch (_) {
      // Ignored on stale handle transition.
    } finally {
      _inFlight.remove(win);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    final h = _handle;
    _handle = null;
    _cache.clear();
    if (h != null) {
      closeTrackList(handle: h);
    }
    super.dispose();
  }
}
