import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../shared/widgets/format_badge.dart';
import 'seek_bar.dart';

class PlayerBar extends StatelessWidget {
  final AetherAppState state;
  final bool soundLabOpen;
  final bool queueOpen;
  final VoidCallback onToggleSoundLab;
  final VoidCallback onToggleQueue;
  final VoidCallback onOpenNowPlaying;

  const PlayerBar({
    super.key,
    required this.state,
    required this.soundLabOpen,
    required this.queueOpen,
    required this.onToggleSoundLab,
    required this.onToggleQueue,
    required this.onOpenNowPlaying,
  });

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final pb = state.playback;
        final tr = pb.currentTrack;
        final isPlaying = pb.status == 2 || pb.status == 1;
        final fx = state.sound.effective;
        final fxActive = (fx.speed - 1.0).abs() > 0.01 ||
            fx.pitchCents != 0 ||
            fx.gainDb.abs() > 0.05 ||
            fx.fx.eq != null ||
            fx.fx.compressor != null ||
            fx.fx.delay != null ||
            fx.fx.reverb != null ||
            state.sound.loopAMs != null;

        return Container(
          height: 82,
          padding: const EdgeInsets.symmetric(horizontal: 16),
          decoration: const BoxDecoration(
            color: AetherColors.sidebar,
            border: Border(top: BorderSide(color: AetherColors.border)),
          ),
          child: Row(
            children: [
              // Left: Now Playing summary
              Flexible(
                flex: 3,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 280),
                  child: InkWell(
                  borderRadius: BorderRadius.circular(8),
                  onTap: tr != null ? onOpenNowPlaying : null,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 4),
                    child: Row(
                      children: [
                        ArtworkThumb(
                          filePath: state.resolveCachePath(tr?.artworkThumb),
                          size: 50,
                          radius: 6,
                        ),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Column(
                            mainAxisAlignment: MainAxisAlignment.center,
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                tr?.title ?? 'Ничего не играет',
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  fontSize: 13.5,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                              const SizedBox(height: 3),
                              Row(
                                children: [
                                  Flexible(
                                    child: Text(
                                      tr?.artistDisplay ?? 'Выбери трек из медиатеки',
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: const TextStyle(
                                        fontSize: 12,
                                        color: AetherColors.textSecondary,
                                      ),
                                    ),
                                  ),
                                  if (tr?.formatLabel != null) ...[
                                    const SizedBox(width: 6),
                                    FormatBadgePill(
                                      label: tr!.formatLabel,
                                      isLossless: tr.isLossless,
                                    ),
                                  ],
                                ],
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
                ),
              ),
              const SizedBox(width: 12),

              // Center: Transport + SeekBar
              Expanded(
                flex: 5,
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Row(
                      mainAxisAlignment: MainAxisAlignment.center,
                      children: [
                        IconButton(
                          tooltip: 'Перемешать',
                          visualDensity: VisualDensity.compact,
                          iconSize: 18,
                          color: pb.shuffle
                              ? AetherColors.accent
                              : AetherColors.textSecondary,
                          onPressed: state.toggleShuffle,
                          icon: const Icon(Icons.shuffle_rounded),
                        ),
                        IconButton(
                          tooltip: 'Предыдущий (Ctrl+Left)',
                          visualDensity: VisualDensity.compact,
                          iconSize: 22,
                          onPressed: state.previous,
                          icon: const Icon(Icons.skip_previous_rounded),
                        ),
                        const SizedBox(width: 4),
                        FilledButton(
                          style: FilledButton.styleFrom(
                            shape: const CircleBorder(),
                            padding: const EdgeInsets.all(8),
                            minimumSize: const Size(38, 38),
                          ),
                          onPressed: state.togglePlay,
                          child: Icon(
                            isPlaying
                                ? Icons.pause_rounded
                                : Icons.play_arrow_rounded,
                            size: 20,
                          ),
                        ),
                        const SizedBox(width: 4),
                        IconButton(
                          tooltip: 'Следующий (Ctrl+Right)',
                          visualDensity: VisualDensity.compact,
                          iconSize: 22,
                          onPressed: state.next,
                          icon: const Icon(Icons.skip_next_rounded),
                        ),
                        IconButton(
                          tooltip: switch (pb.repeatMode) {
                            1 => 'Повтор: Все',
                            2 => 'Повтор: Один трек',
                            _ => 'Повтор: Выкл',
                          },
                          visualDensity: VisualDensity.compact,
                          iconSize: 18,
                          color: pb.repeatMode != 0
                              ? AetherColors.accent
                              : AetherColors.textSecondary,
                          onPressed: state.cycleRepeat,
                          icon: Icon(
                            pb.repeatMode == 2
                                ? Icons.repeat_one_rounded
                                : Icons.repeat_rounded,
                          ),
                        ),
                      ],
                    ),
                    SizedBox(height: 22, child: SeekBar(state: state)),
                  ],
                ),
              ),
              const SizedBox(width: 12),

              // Right: Volume + Sound Lab + Queue
              Flexible(
                flex: 3,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 260),
                  child: Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      IconButton(
                        tooltip: pb.volume > 0 ? 'Выключить звук' : 'Включить звук',
                        visualDensity: VisualDensity.compact,
                        iconSize: 18,
                        color: AetherColors.textSecondary,
                        onPressed: () =>
                            state.updateVolume(pb.volume > 0.01 ? 0.0 : 0.8),
                        icon: Icon(
                          pb.volume <= 0.01
                              ? Icons.volume_off_rounded
                              : pb.volume < 0.5
                                  ? Icons.volume_down_rounded
                                  : Icons.volume_up_rounded,
                        ),
                      ),
                      Flexible(
                        child: ConstrainedBox(
                          constraints: const BoxConstraints(maxWidth: 96),
                          child: Slider(
                            value: pb.volume.clamp(0.0, 1.0),
                            onChanged: state.updateVolume,
                          ),
                        ),
                      ),
                      const SizedBox(width: 2),
                      IconButton(
                        tooltip: 'Звуковая лаборатория (Ctrl+L)',
                        visualDensity: VisualDensity.compact,
                        isSelected: soundLabOpen,
                        color: soundLabOpen || fxActive
                            ? AetherColors.accent
                            : AetherColors.textSecondary,
                        onPressed: onToggleSoundLab,
                        icon: const Icon(Icons.tune_rounded, size: 20),
                      ),
                      IconButton(
                        tooltip: 'Очередь (Ctrl+Q)',
                        visualDensity: VisualDensity.compact,
                        isSelected: queueOpen,
                        color: queueOpen
                            ? AetherColors.accent
                            : AetherColors.textSecondary,
                        onPressed: onToggleQueue,
                        icon: const Icon(Icons.queue_music_rounded, size: 20),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}
