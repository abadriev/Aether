import 'dart:collection';

import 'package:flutter/foundation.dart';

import '../src/rust/api/spike.dart';

/// Windowed LRU row source backed by a Rust `ListHandle`.
/// Fetches 100-row pages on demand and retains at most 10 pages (~1,000 rows) in RAM.
class WindowedListSource extends ChangeNotifier {
  WindowedListSource({
    required this.handle,
    required this.length,
    this.windowSize = 100,
    this.maxCachedWindows = 10,
  });

  final BigInt handle;
  final int length;
  final int windowSize;
  final int maxCachedWindows;

  final LinkedHashMap<int, List<SpikeTrackRow>> _cache = LinkedHashMap();
  final Set<int> _inFlight = {};
  bool _disposed = false;

  SpikeTrackRow? rowAt(int index) {
    if (index < 0 || index >= length) return null;
    final page = index ~/ windowSize;
    final cached = _cache.remove(page);
    if (cached != null) {
      // Refresh LRU recency.
      _cache[page] = cached;
      final offset = index - page * windowSize;
      return offset < cached.length ? cached[offset] : null;
    }
    _requestPage(page);
    return null;
  }

  void _requestPage(int page) {
    if (_disposed || _inFlight.contains(page)) return;
    _inFlight.add(page);
    final start = page * windowSize;
    fetchSpikeRows(handle: handle, start: start, count: windowSize)
        .then((rows) {
          _inFlight.remove(page);
          if (_disposed) return;
          _cache[page] = rows;
          while (_cache.length > maxCachedWindows) {
            _cache.remove(_cache.keys.first);
          }
          notifyListeners();
        })
        .catchError((Object _) {
          _inFlight.remove(page);
        });
  }

  @override
  void dispose() {
    _disposed = true;
    _cache.clear();
    _inFlight.clear();
    super.dispose();
  }
}
