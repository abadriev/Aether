import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../shared/widgets/artwork.dart';
import '../../shared/widgets/format_badge.dart';
import '../sound_lab/loop_waveform.dart';

class NowPlayingPage extends StatelessWidget {
  final AetherAppState state;
  final VoidCallback onBack;
  final VoidCallback onOpenSoundLab;

  const NowPlayingPage({
    super.key,
    required this.state,
    required this.onBack,
    required this.onOpenSoundLab,
  });

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final tr = state.playback.currentTrack;
        if (tr == null) {
          return Center(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Text('Сейчас ничего не играет'),
                const SizedBox(height: 12),
                TextButton(onPressed: onBack, child: const Text('Назад')),
              ],
            ),
          );
        }

        final eff = state.sound.effective;
        return SingleChildScrollView(
          padding: const EdgeInsets.all(28),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  IconButton(
                    onPressed: onBack,
                    icon: const Icon(Icons.arrow_back_rounded),
                  ),
                  const SizedBox(width: 8),
                  Text('Сейчас играет', style: Theme.of(context).textTheme.titleLarge),
                  const Spacer(),
                  OutlinedButton.icon(
                    onPressed: onOpenSoundLab,
                    icon: const Icon(Icons.tune_rounded, size: 18),
                    label: const Text('Звуковая лаборатория'),
                  ),
                ],
              ),
              const SizedBox(height: 28),
              Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 720),
                  child: Column(
                    children: [
                      ArtworkThumb(
                        filePath: state.resolveCachePath(tr.artworkThumb),
                        size: 280,
                        radius: 14,
                      ),
                      const SizedBox(height: 22),
                      Text(
                        tr.title,
                        textAlign: TextAlign.center,
                        style: const TextStyle(
                          fontSize: 24,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 6),
                      Text(
                        '${tr.artistDisplay}${tr.albumTitle != null ? ' • ${tr.albumTitle}' : ''}',
                        textAlign: TextAlign.center,
                        style: const TextStyle(
                          fontSize: 15,
                          color: AetherColors.textSecondary,
                        ),
                      ),
                      const SizedBox(height: 12),
                      Wrap(
                        spacing: 8,
                        alignment: WrapAlignment.center,
                        children: [
                          FormatBadgePill(
                            label: tr.formatLabel,
                            isLossless: tr.isLossless,
                          ),
                          if ((eff.speed - 1.0).abs() > 0.01)
                            Chip(
                              label: Text(
                                '${eff.speed.toStringAsFixed(2)}× '
                                '${eff.varispeed ? 'Varispeed' : 'Tempo'}',
                                style: const TextStyle(fontSize: 11.5),
                              ),
                            ),
                          if (eff.pitchCents != 0)
                            Chip(
                              label: Text(
                                formatPitchCents(eff.pitchCents),
                                style: const TextStyle(fontSize: 11.5),
                              ),
                            ),
                        ],
                      ),
                      const SizedBox(height: 24),
                      LoopWaveformCard(state: state),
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
