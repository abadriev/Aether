import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';

import 'bootstrap.dart';
import 'data/windowed_list_source.dart';
import 'src/rust/api/spike.dart';

final Stopwatch _appStopwatch = Stopwatch()..start();

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const AetherSpikeApp());
}

class AetherSpikeApp extends StatelessWidget {
  const AetherSpikeApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Aether — Stage 1b Spike',
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        scaffoldBackgroundColor: const Color(0xFF0E1014),
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF5B8CFF),
          brightness: Brightness.dark,
        ),
      ),
      home: const SpikeLibraryScreen(),
    );
  }
}

class SpikeLibraryScreen extends StatefulWidget {
  const SpikeLibraryScreen({super.key});

  @override
  State<SpikeLibraryScreen> createState() => _SpikeLibraryScreenState();
}

class _SpikeLibraryScreenState extends State<SpikeLibraryScreen> {
  WindowedListSource? _source;
  SpikeListInfo? _info;
  String? _error;
  double? _firstFrameMs;
  bool _rustReady = false;

  final TextEditingController _searchCtrl = TextEditingController();
  Timer? _debounce;
  List<SpikeTrackRow>? _searchResults;
  double? _lastSearchMs;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      setState(() {
        _firstFrameMs = _appStopwatch.elapsedMicroseconds / 1000.0;
      });
    });
    _initCore();
  }

  Future<void> _initCore() async {
    try {
      await bootstrapRust();
      _rustReady = true;
      final dbPath =
          '${Directory.systemTemp.path}${Platform.pathSeparator}aether_spike_50k.db';
      final info = await openSpikeList(dbPath: dbPath, seedCount: 50000);
      if (!mounted) return;
      final source = WindowedListSource(handle: info.handle, length: info.len);
      // Pre-warm first visible window immediately.
      source.rowAt(0);
      setState(() {
        _info = info;
        _source = source;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = e.toString());
    }
  }

  void _onSearchChanged(String text) {
    _debounce?.cancel();
    final trimmed = text.trim();
    if (trimmed.isEmpty) {
      setState(() {
        _searchResults = null;
        _lastSearchMs = null;
      });
      return;
    }
    _debounce = Timer(const Duration(milliseconds: 150), () async {
      final sw = Stopwatch()..start();
      try {
        final rows = await searchSpikeTracks(query: trimmed, limit: 100);
        if (!mounted || _searchCtrl.text.trim() != trimmed) return;
        setState(() {
          _searchResults = rows;
          _lastSearchMs = sw.elapsedMicroseconds / 1000.0;
        });
      } catch (_) {}
    });
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _searchCtrl.dispose();
    final h = _info?.handle;
    _source?.dispose();
    if (_rustReady) {
      if (h != null) {
        unawaited(closeSpikeList(handle: h));
      }
      unawaited(shutdownSpike());
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final info = _info;
    final source = _source;
    final searchResults = _searchResults;

    return Scaffold(
      appBar: AppBar(
        title: const Text('Aether — 50k Windowed List Spike'),
        actions: [
          if (_firstFrameMs != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              child: Center(
                child: Text(
                  '1st frame: ${_firstFrameMs!.toStringAsFixed(1)} ms',
                  style: const TextStyle(fontSize: 12, color: Colors.white70),
                ),
              ),
            ),
          if (info != null)
            Padding(
              padding: const EdgeInsets.only(right: 16),
              child: Center(
                child: Text(
                  'SQLite ${info.sqliteVersion} • ${info.len} tracks • open ${info.openMs.toStringAsFixed(1)} ms',
                  style: const TextStyle(fontSize: 12, color: Colors.white70),
                ),
              ),
            ),
        ],
      ),
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
            child: TextField(
              controller: _searchCtrl,
              onChanged: _onSearchChanged,
              decoration: InputDecoration(
                prefixIcon: const Icon(Icons.search),
                hintText: 'FTS5 prefix search (e.g. "lin mid", "елк пров")...',
                suffixText: _lastSearchMs != null
                    ? '${searchResults?.length ?? 0} hits (${_lastSearchMs!.toStringAsFixed(1)} ms)'
                    : null,
                border: const OutlineInputBorder(),
                isDense: true,
              ),
            ),
          ),
          Expanded(
            child: _error != null
                ? Center(child: Text('Error: $_error'))
                : searchResults != null
                ? ListView.builder(
                    itemExtent: 56,
                    itemCount: searchResults.length,
                    itemBuilder: (_, i) => _TrackTile(row: searchResults[i]),
                  )
                : source == null
                ? const Center(child: CircularProgressIndicator())
                : ListenableBuilder(
                    listenable: source,
                    builder: (_, _) => ListView.builder(
                      itemExtent: 56,
                      itemCount: source.length,
                      itemBuilder: (_, i) {
                        final row = source.rowAt(i);
                        if (row == null) {
                          return const _TrackPlaceholder();
                        }
                        return _TrackTile(row: row);
                      },
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

class _TrackTile extends StatelessWidget {
  const _TrackTile({required this.row});

  final SpikeTrackRow row;

  @override
  Widget build(BuildContext context) {
    final secs = row.durationMs ~/ 1000;
    final dur = '${secs ~/ 60}:${(secs % 60).toString().padLeft(2, '0')}';

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16),
      child: Row(
        children: [
          Expanded(
            flex: 3,
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  row.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontWeight: FontWeight.w500),
                ),
                Text(
                  row.artistDisplay,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontSize: 12, color: Colors.white60),
                ),
              ],
            ),
          ),
          if (row.formatLabel != null)
            Container(
              margin: const EdgeInsets.only(right: 12),
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
              decoration: BoxDecoration(
                color: row.isLossless
                    ? const Color(0xFF1B3B2B)
                    : const Color(0xFF232730),
                borderRadius: BorderRadius.circular(4),
              ),
              child: Text(
                row.formatLabel!,
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w600,
                  color: row.isLossless
                      ? const Color(0xFF66E3A6)
                      : Colors.white70,
                ),
              ),
            ),
          SizedBox(
            width: 48,
            child: Text(
              dur,
              textAlign: TextAlign.right,
              style: const TextStyle(fontSize: 12, color: Colors.white60),
            ),
          ),
        ],
      ),
    );
  }
}

class _TrackPlaceholder extends StatelessWidget {
  const _TrackPlaceholder();

  @override
  Widget build(BuildContext context) {
    return const Padding(
      padding: EdgeInsets.symmetric(horizontal: 16, vertical: 12),
      child: ColoredBox(color: Color(0xFF181C24)),
    );
  }
}
