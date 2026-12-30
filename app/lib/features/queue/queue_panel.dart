import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../src/rust/api/core_api.dart';

class QueuePanel extends StatelessWidget {
  final AetherAppState state;
  final VoidCallback onClose;

  const QueuePanel({
    super.key,
    required this.state,
    required this.onClose,
  });

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final qw = state.queueWindow;
        final items = qw?.items ?? const <FfiQueueItemRow>[];
        final curItemId = state.playback.currentItemId;

        return Container(
          width: 340,
          decoration: const BoxDecoration(
            color: AetherColors.sidebar,
            border: Border(left: BorderSide(color: AetherColors.border)),
          ),
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 14, 10, 10),
                child: Row(
                  children: [
                    const Icon(Icons.queue_music_rounded, size: 18),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        'Очередь (${qw?.totalLen ?? 0})',
                        style: Theme.of(context).textTheme.titleMedium,
                      ),
                    ),
                    if (items.isNotEmpty)
                      TextButton(
                        onPressed: clearQueue,
                        child: const Text('Очистить', style: TextStyle(fontSize: 12)),
                      ),
                    IconButton(
                      onPressed: onClose,
                      icon: const Icon(Icons.close_rounded, size: 18),
                    ),
                  ],
                ),
              ),
              const Divider(height: 1),
              Expanded(
                child: items.isEmpty
                    ? const Center(
                        child: Text(
                          'Очередь пуста',
                          style: TextStyle(color: AetherColors.textSecondary),
                        ),
                      )
                    : ReorderableListView.builder(
                        buildDefaultDragHandles: false,
                        itemCount: items.length,
                        onReorderItem: (oldIdx, newIdx) async {
                          if (oldIdx == newIdx) return;
                          final moved = items[oldIdx];
                          final remaining = items
                              .where((e) => e.id != moved.id)
                              .toList();
                          final beforeId =
                              newIdx < remaining.length ? remaining[newIdx].id : null;
                          await moveQueueItem(
                            itemId: moved.id,
                            beforeItemId: beforeId,
                          );
                        },
                        itemBuilder: (context, index) {
                          final item = items[index];
                          final isCurrent = item.id == curItemId;
                          return Container(
                            key: ValueKey(item.id),
                            color: isCurrent
                                ? AetherColors.accentSoft
                                : Colors.transparent,
                            child: ListTile(
                              dense: true,
                              contentPadding: const EdgeInsets.symmetric(
                                horizontal: 10,
                                vertical: 2,
                              ),
                              leading: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  ReorderableDragStartListener(
                                    index: index,
                                    child: const Icon(
                                      Icons.drag_handle_rounded,
                                      size: 16,
                                      color: AetherColors.textMuted,
                                    ),
                                  ),
                                  const SizedBox(width: 6),
                                  ArtworkThumb(
                                    filePath: state.resolveCachePath(
                                      item.track.artworkThumb,
                                    ),
                                    size: 34,
                                    radius: 4,
                                  ),
                                ],
                              ),
                              title: Text(
                                item.track.title,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: TextStyle(
                                  fontSize: 13,
                                  fontWeight: isCurrent
                                      ? FontWeight.w600
                                      : FontWeight.w400,
                                  color: isCurrent
                                      ? AetherColors.accent
                                      : AetherColors.textPrimary,
                                ),
                              ),
                              subtitle: Text(
                                '${item.track.artistDisplay} • ${formatDurationMs(item.track.durationMs)}',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  fontSize: 11.5,
                                  color: AetherColors.textSecondary,
                                ),
                              ),
                              trailing: IconButton(
                                icon: const Icon(
                                  Icons.close_rounded,
                                  size: 15,
                                  color: AetherColors.textMuted,
                                ),
                                onPressed: () => removeQueueItems(
                                  itemIds: Int64List.fromList([item.id]),
                                ),
                              ),
                              onTap: () => playQueueItem(itemId: item.id),
                            ),
                          );
                        },
                      ),
              ),
            ],
          ),
        );
      },
    );
  }
}
