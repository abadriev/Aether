import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../shared/widgets/format_badge.dart';
import '../../src/rust/api/core_api.dart';

/// Fixed-height (`56 px`) track row for O(1) virtualized `ListView.builder`.
class TrackRowTile extends StatelessWidget {
  final int index;
  final FfiTrackRow row;
  final AetherAppState state;
  final bool isActive;
  final VoidCallback onTap;
  final Widget? trailingExtra;

  const TrackRowTile({
    super.key,
    required this.index,
    required this.row,
    required this.state,
    required this.isActive,
    required this.onTap,
    this.trailingExtra,
  });

  @override
  Widget build(BuildContext context) {
    final thumbPath = state.resolveCachePath(row.artworkThumb);

    return Material(
      color: isActive ? AetherColors.accentSoft : Colors.transparent,
      child: InkWell(
        onTap: onTap,
        hoverColor: AetherColors.surfaceElevated.withValues(alpha: 0.6),
        child: Container(
          height: 56,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: const BoxDecoration(
            border: Border(
              bottom: BorderSide(color: AetherColors.border, width: 0.5),
            ),
          ),
          child: Row(
            children: [
              SizedBox(
                width: 34,
                child: isActive
                    ? const Icon(
                        Icons.graphic_eq_rounded,
                        size: 16,
                        color: AetherColors.accent,
                      )
                    : Text(
                        '${index + 1}',
                        style: const TextStyle(
                          fontSize: 12,
                          color: AetherColors.textMuted,
                        ),
                      ),
              ),
              ArtworkThumb(filePath: thumbPath, size: 38, radius: 5),
              const SizedBox(width: 12),
              Expanded(
                flex: 5,
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      row.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 13.5,
                        fontWeight: isActive
                            ? FontWeight.w600
                            : FontWeight.w500,
                        color: isActive
                            ? AetherColors.accent
                            : AetherColors.textPrimary,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      row.artistDisplay,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 12,
                        color: AetherColors.textSecondary,
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                flex: 3,
                child: Text(
                  row.albumTitle ?? '',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 12.5,
                    color: AetherColors.textSecondary,
                  ),
                ),
              ),
              const SizedBox(width: 10),
              FormatBadgePill(
                label: row.formatLabel,
                isLossless: row.isLossless,
              ),
              const SizedBox(width: 12),
              SizedBox(
                width: 46,
                child: Text(
                  formatDurationMs(row.durationMs),
                  textAlign: TextAlign.right,
                  style: const TextStyle(
                    fontSize: 12,
                    color: AetherColors.textSecondary,
                  ),
                ),
              ),
              if (trailingExtra != null) ...[
                const SizedBox(width: 4),
                trailingExtra!,
              ],
              _TrackContextMenu(row: row, state: state),
            ],
          ),
        ),
      ),
    );
  }
}

class _TrackContextMenu extends StatelessWidget {
  final FfiTrackRow row;
  final AetherAppState state;

  const _TrackContextMenu({required this.row, required this.state});

  @override
  Widget build(BuildContext context) {
    return PopupMenuButton<String>(
      icon: const Icon(
        Icons.more_horiz_rounded,
        size: 18,
        color: AetherColors.textMuted,
      ),
      tooltip: 'Действия',
      color: AetherColors.surfaceElevated,
      onSelected: (value) async {
        if (value == 'next') {
          await state.enqueue([row.id], playNext: true);
        } else if (value == 'end') {
          await state.enqueue([row.id], playNext: false);
        } else if (value == 'details') {
          if (context.mounted) {
            await _showDetailsDialog(context, row.id);
          }
        } else if (value.startsWith('pl:')) {
          final plId = int.parse(value.substring(3));
          await addTracksToPlaylist(
            playlistId: plId,
            trackIds: Int64List.fromList([row.id]),
          );
          await state.refreshPlaylists();
        }
      },
      itemBuilder: (context) {
        final items = <PopupMenuEntry<String>>[
          const PopupMenuItem(
            value: 'next',
            child: Row(
              children: [
                Icon(Icons.playlist_play_rounded, size: 18),
                SizedBox(width: 8),
                Text('Играть следующим'),
              ],
            ),
          ),
          const PopupMenuItem(
            value: 'end',
            child: Row(
              children: [
                Icon(Icons.queue_music_rounded, size: 18),
                SizedBox(width: 8),
                Text('В конец очереди'),
              ],
            ),
          ),
          const PopupMenuItem(
            value: 'details',
            child: Row(
              children: [
                Icon(Icons.info_outline_rounded, size: 18),
                SizedBox(width: 8),
                Text('Информация о файле'),
              ],
            ),
          ),
        ];

        if (state.playlists.isNotEmpty) {
          items.add(const PopupMenuDivider());
          for (final pl in state.playlists) {
            items.add(
              PopupMenuItem(
                value: 'pl:${pl.id}',
                child: Row(
                  children: [
                    const Icon(Icons.playlist_add_rounded, size: 18),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        'В «${pl.name}»',
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                  ],
                ),
              ),
            );
          }
        }
        return items;
      },
    );
  }

  Future<void> _showDetailsDialog(BuildContext context, int trackId) async {
    try {
      final d = await getTrackDetails(trackId: trackId);
      if (!context.mounted) return;
      await showDialog<void>(
        context: context,
        builder: (ctx) => AlertDialog(
          backgroundColor: AetherColors.surface,
          title: Text(d.row.title),
          content: SizedBox(
            width: 460,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Исполнитель: ${d.row.artistDisplay}'),
                if (d.row.albumTitle != null)
                  Text('Альбом: ${d.row.albumTitle}'),
                if (d.year != null) Text('Год: ${d.year}'),
                Text('Длительность: ${formatDurationMs(d.row.durationMs)}'),
                Text('Прослушиваний: ${d.playCount}'),
                const SizedBox(height: 12),
                const Text(
                  'Файлы (приоритет FLAC сверху):',
                  style: TextStyle(fontWeight: FontWeight.w600),
                ),
                const SizedBox(height: 6),
                for (final mf in d.mediaFiles)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 4),
                    child: Text(
                      '• ${mf.codec.toUpperCase()} (.${mf.fileExt}) | '
                      '${mf.sampleRate != null ? '${mf.sampleRate} Hz' : '?'} '
                      '${mf.bitDepth != null ? '${mf.bitDepth}-bit' : ''} '
                      '${mf.bitrateKbps != null ? '${mf.bitrateKbps} kbps' : ''} | '
                      '${formatBytes(mf.sizeBytes.toInt())}\n  ${mf.path}',
                      style: const TextStyle(
                        fontSize: 12,
                        color: AetherColors.textSecondary,
                      ),
                    ),
                  ),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(),
              child: const Text('Закрыть'),
            ),
          ],
        ),
      );
    } catch (_) {}
  }
}
