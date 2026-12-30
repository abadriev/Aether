import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';
import '../library/track_row.dart';

class SearchPage extends StatefulWidget {
  final AetherAppState state;
  final FocusNode? searchFocusNode;

  const SearchPage({
    super.key,
    required this.state,
    this.searchFocusNode,
  });

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  final TextEditingController _ctrl = TextEditingController();
  Timer? _debounce;
  FfiLocalSearchResult? _result;
  bool _searching = false;
  double? _lastSearchMs;

  void _onChanged(String text) {
    _debounce?.cancel();
    if (text.trim().isEmpty) {
      setState(() {
        _result = null;
        _searching = false;
        _lastSearchMs = null;
      });
      return;
    }
    _debounce = Timer(const Duration(milliseconds: 150), () => _runSearch(text));
  }

  Future<void> _runSearch(String text) async {
    if (!widget.state.isReady) return;
    setState(() => _searching = true);
    final sw = Stopwatch()..start();
    try {
      final res = await searchLocal(text: text.trim(), limit: 100);
      sw.stop();
      if (mounted && _ctrl.text.trim() == text.trim()) {
        setState(() {
          _result = res;
          _searching = false;
          _lastSearchMs = sw.elapsedMicroseconds / 1000.0;
        });
      }
    } catch (_) {
      if (mounted) setState(() => _searching = false);
    }
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final res = _result;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 14),
          child: Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _ctrl,
                  focusNode: widget.searchFocusNode,
                  onChanged: _onChanged,
                  autofocus: true,
                  decoration: InputDecoration(
                    hintText: 'Мгновенный FTS5-поиск по трекам, альбомам, исполнителям...',
                    prefixIcon: const Icon(Icons.search_rounded),
                    suffixIcon: _ctrl.text.isNotEmpty
                        ? IconButton(
                            icon: const Icon(Icons.close_rounded, size: 18),
                            onPressed: () {
                              _ctrl.clear();
                              _onChanged('');
                            },
                          )
                        : null,
                  ),
                ),
              ),
              if (_lastSearchMs != null) ...[
                const SizedBox(width: 12),
                Text(
                  '${_lastSearchMs!.toStringAsFixed(1)} ms',
                  style: const TextStyle(
                    fontSize: 12,
                    color: AetherColors.lossless,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ],
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: _searching && res == null
              ? const Center(child: CircularProgressIndicator())
              : res == null
                  ? const Center(
                      child: Text(
                        'Начни вводить название трека, исполнителя или альбома',
                        style: TextStyle(color: AetherColors.textSecondary),
                      ),
                    )
                  : ListenableBuilder(
                      listenable: widget.state,
                      builder: (context, _) {
                        final playingId = widget.state.playback.currentTrack?.id;
                        final trackIds = res.tracks.map((t) => t.id).toList();
                        return ListView(
                          padding: const EdgeInsets.only(bottom: 24),
                          children: [
                            if (res.artists.isNotEmpty) ...[
                              _sectionHeader('Исполнители (${res.artists.length})'),
                              Padding(
                                padding: const EdgeInsets.symmetric(horizontal: 20),
                                child: Wrap(
                                  spacing: 8,
                                  runSpacing: 8,
                                  children: [
                                    for (final ar in res.artists)
                                      Chip(
                                        avatar: const Icon(Icons.person_rounded, size: 16),
                                        label: Text('${ar.name} (${ar.trackCount})'),
                                      ),
                                  ],
                                ),
                              ),
                            ],
                            if (res.albums.isNotEmpty) ...[
                              _sectionHeader('Альбомы (${res.albums.length})'),
                              Padding(
                                padding: const EdgeInsets.symmetric(horizontal: 20),
                                child: Wrap(
                                  spacing: 8,
                                  runSpacing: 8,
                                  children: [
                                    for (final al in res.albums)
                                      Chip(
                                        avatar: const Icon(Icons.album_rounded, size: 16),
                                        label: Text(al.title),
                                      ),
                                  ],
                                ),
                              ),
                            ],
                            _sectionHeader('Треки (${res.tracks.length})'),
                            if (res.tracks.isEmpty)
                              const Padding(
                                padding: EdgeInsets.all(20),
                                child: Text(
                                  'Совпадений не найдено',
                                  style: TextStyle(color: AetherColors.textSecondary),
                                ),
                              )
                            else
                              for (var i = 0; i < res.tracks.length; i++)
                                TrackRowTile(
                                  index: i,
                                  row: res.tracks[i],
                                  state: widget.state,
                                  isActive: playingId == res.tracks[i].id,
                                  onTap: () => widget.state.playTrackIds(
                                    trackIds,
                                    i,
                                    originKind: 4,
                                  ),
                                ),
                          ],
                        );
                      },
                    ),
        ),
      ],
    );
  }

  Widget _sectionHeader(String title) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
      child: Text(
        title,
        style: const TextStyle(
          fontSize: 13,
          fontWeight: FontWeight.w600,
          color: AetherColors.textSecondary,
        ),
      ),
    );
  }
}
