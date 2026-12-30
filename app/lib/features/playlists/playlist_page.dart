import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';
import '../library/track_row.dart';

class PlaylistPage extends StatefulWidget {
  final AetherAppState state;
  final FfiPlaylistRow playlist;
  final VoidCallback onDeleted;

  const PlaylistPage({
    super.key,
    required this.state,
    required this.playlist,
    required this.onDeleted,
  });

  @override
  State<PlaylistPage> createState() => _PlaylistPageState();
}

class _PlaylistPageState extends State<PlaylistPage> {
  List<FfiPlaylistItemRow> _items = [];
  int _lastLibVer = -1;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_onState);
    _load();
  }

  @override
  void didUpdateWidget(covariant PlaylistPage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.playlist.id != widget.playlist.id) {
      _lastLibVer = -1;
      _load();
    }
  }

  void _onState() {
    if (widget.state.libraryVersion != _lastLibVer) {
      _load();
    }
  }

  Future<void> _load() async {
    _lastLibVer = widget.state.libraryVersion;
    try {
      final rows = await listPlaylistItems(
        playlistId: widget.playlist.id,
        start: 0,
        count: 256,
      );
      if (mounted) {
        setState(() {
          _items = rows;
          _loading = false;
        });
      }
    } catch (_) {
      if (mounted) setState(() => _loading = false);
    }
  }

  Future<void> _rename() async {
    final ctrl = TextEditingController(text: widget.playlist.name);
    final newName = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: AetherColors.surface,
        title: const Text('Переименовать плейлист'),
        content: TextField(controller: ctrl, autofocus: true),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: const Text('Отмена'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(ctrl.text.trim()),
            child: const Text('Сохранить'),
          ),
        ],
      ),
    );
    if (newName != null && newName.isNotEmpty) {
      await renamePlaylist(id: widget.playlist.id, name: newName);
      await widget.state.refreshPlaylists();
    }
  }

  Future<void> _delete() async {
    await deletePlaylist(id: widget.playlist.id);
    await widget.state.refreshPlaylists();
    widget.onDeleted();
  }

  Future<void> _onReorderItem(int oldIndex, int newIndex) async {
    if (oldIndex == newIndex) return;
    final moved = _items.removeAt(oldIndex);
    _items.insert(newIndex, moved);
    final beforeItemId =
        newIndex + 1 < _items.length ? _items[newIndex + 1].itemId : null;
    setState(() {});
    await movePlaylistItems(
      playlistId: widget.playlist.id,
      itemIds: Int64List.fromList([moved.itemId]),
      beforeItemId: beforeItemId,
    );
  }

  @override
  void dispose() {
    widget.state.removeListener(_onState);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final pl = widget.state.playlists
            .where((p) => p.id == widget.playlist.id)
            .firstOrNull ??
        widget.playlist;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(pl.name, style: Theme.of(context).textTheme.titleLarge),
                    const SizedBox(height: 2),
                    Text(
                      '${_items.length} треков • ${formatDurationMs(pl.durationMs.toInt())}',
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                  ],
                ),
              ),
              if (_items.isNotEmpty)
                FilledButton.icon(
                  onPressed: () => widget.state.playTrackIds(
                    _items.map((e) => e.track.id).toList(),
                    0,
                    originKind: 2,
                    originId: pl.id,
                  ),
                  icon: const Icon(Icons.play_arrow_rounded, size: 18),
                  label: const Text('Играть'),
                ),
              const SizedBox(width: 8),
              IconButton(
                tooltip: 'Переименовать',
                onPressed: _rename,
                icon: const Icon(Icons.edit_outlined, size: 18),
              ),
              IconButton(
                tooltip: 'Удалить плейлист',
                onPressed: _delete,
                icon: const Icon(
                  Icons.delete_outline_rounded,
                  size: 18,
                  color: AetherColors.danger,
                ),
              ),
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: _loading
              ? const Center(child: CircularProgressIndicator())
              : _items.isEmpty
                  ? const Center(
                      child: Text(
                        'Плейлист пуст. Добавляй треки через меню ⋯ в Медиатеке.',
                        style: TextStyle(color: AetherColors.textSecondary),
                      ),
                    )
                  : ListenableBuilder(
                      listenable: widget.state,
                      builder: (context, _) {
                        final playingId = widget.state.playback.currentTrack?.id;
                        final ids = _items.map((e) => e.track.id).toList();
                        return ReorderableListView.builder(
                          buildDefaultDragHandles: false,
                          itemCount: _items.length,
                          onReorderItem: _onReorderItem,
                          itemBuilder: (context, index) {
                            final item = _items[index];
                            return Row(
                              key: ValueKey(item.itemId),
                              children: [
                                ReorderableDragStartListener(
                                  index: index,
                                  child: const Padding(
                                    padding: EdgeInsets.only(left: 8),
                                    child: Icon(
                                      Icons.drag_indicator_rounded,
                                      size: 18,
                                      color: AetherColors.textMuted,
                                    ),
                                  ),
                                ),
                                Expanded(
                                  child: TrackRowTile(
                                    index: index,
                                    row: item.track,
                                    state: widget.state,
                                    isActive: playingId == item.track.id,
                                    onTap: () => widget.state.playTrackIds(
                                      ids,
                                      index,
                                      originKind: 2,
                                      originId: pl.id,
                                    ),
                                    trailingExtra: IconButton(
                                      tooltip: 'Убрать из плейлиста',
                                      icon: const Icon(
                                        Icons.remove_circle_outline_rounded,
                                        size: 16,
                                        color: AetherColors.textMuted,
                                      ),
                                      onPressed: () async {
                                        await removePlaylistItems(
                                          playlistId: pl.id,
                                          itemIds: Int64List.fromList([item.itemId]),
                                        );
                                        await _load();
                                      },
                                    ),
                                  ),
                                ),
                              ],
                            );
                          },
                        );
                      },
                    ),
        ),
      ],
    );
  }
}
