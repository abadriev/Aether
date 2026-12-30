import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../data/windowed_list_source.dart';
import 'track_row.dart';

class LibraryPage extends StatefulWidget {
  final AetherAppState state;
  final int scopeKind;
  final int? scopeId;
  final String title;
  final VoidCallback? onOpenSettings;
  final VoidCallback? onBack;

  const LibraryPage({
    super.key,
    required this.state,
    this.scopeKind = 0,
    this.scopeId,
    this.title = 'Медиатека',
    this.onOpenSettings,
    this.onBack,
  });

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> {
  final WindowedListSource _source = WindowedListSource();
  final TextEditingController _filterCtrl = TextEditingController();
  Timer? _debounce;
  int _sort = 0; // 0=AddedDesc, 1=Title, 2=Artist, 3=Album, 4=Duration
  int _lastLibVer = -1;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_onStateChanged);
    _source.addListener(_onSourceChanged);
    _reloadIfReady();
  }

  @override
  void didUpdateWidget(covariant LibraryPage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.scopeKind != widget.scopeKind ||
        oldWidget.scopeId != widget.scopeId) {
      _lastLibVer = -1;
      _reloadIfReady();
    }
  }

  void _onStateChanged() {
    if (widget.state.isReady && widget.state.libraryVersion != _lastLibVer) {
      _reloadIfReady();
    }
  }

  void _onSourceChanged() {
    if (mounted) setState(() {});
  }

  Future<void> _reloadIfReady() async {
    if (!widget.state.isReady) return;
    _lastLibVer = widget.state.libraryVersion;
    setState(() => _loading = true);
    try {
      await _source.open(
        scopeKind: widget.scopeKind,
        scopeId: widget.scopeId,
        sort: _sort,
        filter: _filterCtrl.text.trim().isEmpty ? null : _filterCtrl.text.trim(),
      );
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  void _onFilterChanged(String value) {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 150), _reloadIfReady);
  }

  @override
  void dispose() {
    _debounce?.cancel();
    widget.state.removeListener(_onStateChanged);
    _source.removeListener(_onSourceChanged);
    _source.dispose();
    _filterCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    const sortLabels = [
      (0, 'Новые'),
      (1, 'Название'),
      (2, 'Исполнитель'),
      (3, 'Альбом'),
      (4, 'Длительность'),
    ];
    final originKind = switch (widget.scopeKind) {
      2 => 1,
      3 => 3,
      4 => 2,
      _ => 5,
    };

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
          child: Row(
            children: [
              if (widget.onBack != null) ...[
                IconButton(
                  onPressed: widget.onBack,
                  icon: const Icon(Icons.arrow_back_rounded),
                ),
                const SizedBox(width: 6),
              ],
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      widget.title,
                      style: Theme.of(context).textTheme.titleLarge,
                    ),
                    const SizedBox(height: 2),
                    Text(
                      '${_source.length} треков',
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                  ],
                ),
              ),
              if (_source.length > 0 && _source.handle != null)
                FilledButton.icon(
                  onPressed: () => widget.state.playFromList(
                    _source.handle!,
                    0,
                    originKind: originKind,
                    originId: widget.scopeId,
                  ),
                  icon: const Icon(Icons.play_arrow_rounded, size: 18),
                  label: const Text('Играть всё'),
                ),
              const SizedBox(width: 12),
              SizedBox(
                width: 240,
                height: 36,
                child: TextField(
                  controller: _filterCtrl,
                  onChanged: _onFilterChanged,
                  style: const TextStyle(fontSize: 13),
                  decoration: const InputDecoration(
                    hintText: 'Фильтр (FTS5)...',
                    prefixIcon: Icon(Icons.filter_list_rounded, size: 18),
                    contentPadding: EdgeInsets.symmetric(vertical: 0),
                  ),
                ),
              ),
            ],
          ),
        ),
        if (widget.scopeKind == 0)
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 10),
            child: Wrap(
              spacing: 8,
              children: [
                for (final (code, label) in sortLabels)
                  ChoiceChip(
                    label: Text(label, style: const TextStyle(fontSize: 12)),
                    selected: _sort == code,
                    onSelected: (sel) {
                      if (sel && _sort != code) {
                        _sort = code;
                        _reloadIfReady();
                      }
                    },
                  ),
              ],
            ),
          ),
        const Divider(height: 1),
        Expanded(
          child: _buildBody(originKind),
        ),
      ],
    );
  }

  Widget _buildBody(int originKind) {
    if (!widget.state.isReady || (_loading && _source.length == 0)) {
      return const Center(child: CircularProgressIndicator());
    }
    if (_source.length == 0) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Icon(
              Icons.library_music_outlined,
              size: 48,
              color: AetherColors.textMuted,
            ),
            const SizedBox(height: 12),
            const Text(
              'Медиатека пока пуста',
              style: TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 6),
            const Text(
              'Добавь папку с FLAC / MP3 / WAV / Opus в Настройках и запусти скан',
              style: TextStyle(color: AetherColors.textSecondary),
            ),
            if (widget.onOpenSettings != null) ...[
              const SizedBox(height: 16),
              FilledButton.icon(
                onPressed: widget.onOpenSettings,
                icon: const Icon(Icons.folder_open_rounded, size: 18),
                label: const Text('Открыть Настройки'),
              ),
            ],
          ],
        ),
      );
    }

    return ListenableBuilder(
      listenable: widget.state,
      builder: (context, _) {
        final playingTrackId = widget.state.playback.currentTrack?.id;
        return ListView.builder(
          itemCount: _source.length,
          itemExtent: 56,
          itemBuilder: (context, index) {
            final row = _source.rowAt(index);
            if (row == null) {
              return Container(
                height: 56,
                padding: const EdgeInsets.symmetric(horizontal: 14),
                alignment: Alignment.centerLeft,
                child: Container(
                  height: 12,
                  width: 220,
                  decoration: BoxDecoration(
                    color: AetherColors.surfaceElevated,
                    borderRadius: BorderRadius.circular(4),
                  ),
                ),
              );
            }
            return TrackRowTile(
              index: index,
              row: row,
              state: widget.state,
              isActive: playingTrackId == row.id,
              onTap: () {
                final h = _source.handle;
                if (h != null) {
                  widget.state.playFromList(
                    h,
                    index,
                    originKind: originKind,
                    originId: widget.scopeId,
                  );
                }
              },
            );
          },
        );
      },
    );
  }
}
