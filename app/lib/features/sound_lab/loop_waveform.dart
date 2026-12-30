import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';

/// Displays cached min/max peak waveform for the current track with interactive A-B loop markers.
class LoopWaveformCard extends StatefulWidget {
  final AetherAppState state;

  const LoopWaveformCard({super.key, required this.state});

  @override
  State<LoopWaveformCard> createState() => _LoopWaveformCardState();
}

class _LoopWaveformCardState extends State<LoopWaveformCard> {
  int? _loadedTrackId;
  List<FfiWaveformPeak> _peaks = [];
  bool _loading = false;
  int? _pendingAMs;

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_syncTrack);
    _syncTrack();
  }

  void _syncTrack() {
    final tid = widget.state.playback.currentTrack?.id;
    if (tid != _loadedTrackId) {
      _loadedTrackId = tid;
      _pendingAMs = null;
      _loadWaveform(tid);
    }
  }

  Future<void> _loadWaveform(int? trackId) async {
    if (trackId == null || !widget.state.isReady) {
      if (mounted) setState(() => _peaks = []);
      return;
    }
    setState(() => _loading = true);
    try {
      final peaks = await getTrackWaveform(trackId: trackId, buckets: 160);
      if (mounted && _loadedTrackId == trackId) {
        setState(() {
          _peaks = peaks;
          _loading = false;
        });
      }
    } catch (_) {
      if (mounted) setState(() => _loading = false);
    }
  }

  @override
  void dispose() {
    widget.state.removeListener(_syncTrack);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final durMs = widget.state.playback.durationMs.toInt();
    final posMs = widget.state.currentPositionMs();
    final loopA = widget.state.sound.loopAMs?.toInt() ?? _pendingAMs;
    final loopB = widget.state.sound.loopBMs?.toInt();

    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: AetherColors.surface,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: AetherColors.border, width: 0.8),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const Icon(Icons.loop_rounded, size: 16, color: AetherColors.accent),
              const SizedBox(width: 6),
              const Text(
                'A–B Луп',
                style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
              ),
              const Spacer(),
              if (loopA != null)
                Text(
                  'A: ${formatDurationMs(loopA)}'
                  '${loopB != null ? ' → B: ${formatDurationMs(loopB)}' : ''}',
                  style: const TextStyle(
                    fontSize: 11.5,
                    color: AetherColors.warn,
                    fontWeight: FontWeight.w600,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 10),
          SizedBox(
            height: 54,
            child: _loading
                ? const Center(
                    child: SizedBox(
                      width: 18,
                      height: 18,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    ),
                  )
                : LayoutBuilder(
                    builder: (context, constraints) {
                      return GestureDetector(
                        onTapDown: durMs > 0
                            ? (details) {
                                final frac = (details.localPosition.dx /
                                        constraints.maxWidth)
                                    .clamp(0.0, 1.0);
                                widget.state.seekMs((frac * durMs).round());
                              }
                            : null,
                        child: CustomPaint(
                          size: Size(constraints.maxWidth, 54),
                          painter: _WaveformPainter(
                            peaks: _peaks,
                            progress: durMs > 0 ? (posMs / durMs).clamp(0.0, 1.0) : 0.0,
                            loopAFrac: (durMs > 0 && loopA != null)
                                ? (loopA / durMs).clamp(0.0, 1.0)
                                : null,
                            loopBFrac: (durMs > 0 && loopB != null)
                                ? (loopB / durMs).clamp(0.0, 1.0)
                                : null,
                          ),
                        ),
                      );
                    },
                  ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: OutlinedButton(
                  onPressed: durMs > 100
                      ? () {
                          final a = widget.state.currentPositionMs();
                          setState(() => _pendingAMs = a);
                          final b = widget.state.sound.loopBMs?.toInt();
                          if (b != null && b >= a + 100) {
                            setSoundLoop(aMs: BigInt.from(a), bMs: BigInt.from(b));
                          }
                        }
                      : null,
                  child: const Text('Точка A', style: TextStyle(fontSize: 12)),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: OutlinedButton(
                  onPressed: durMs > 100
                      ? () {
                          final b = widget.state.currentPositionMs();
                          final a = _pendingAMs ??
                              widget.state.sound.loopAMs?.toInt() ??
                              0;
                          if (b >= a + 100) {
                            setSoundLoop(aMs: BigInt.from(a), bMs: BigInt.from(b));
                          }
                        }
                      : null,
                  child: const Text('Точка B', style: TextStyle(fontSize: 12)),
                ),
              ),
              const SizedBox(width: 6),
              IconButton(
                tooltip: 'Сбросить луп',
                onPressed: (loopA != null || loopB != null)
                    ? () {
                        setState(() => _pendingAMs = null);
                        setSoundLoop(aMs: null, bMs: null);
                      }
                    : null,
                icon: const Icon(Icons.close_rounded, size: 18),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _WaveformPainter extends CustomPainter {
  final List<FfiWaveformPeak> peaks;
  final double progress;
  final double? loopAFrac;
  final double? loopBFrac;

  const _WaveformPainter({
    required this.peaks,
    required this.progress,
    this.loopAFrac,
    this.loopBFrac,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final bg = Paint()..color = AetherColors.surfaceElevated;
    canvas.drawRRect(
      RRect.fromRectAndRadius(Offset.zero & size, const Radius.circular(6)),
      bg,
    );

    if (loopAFrac != null && loopBFrac != null && loopBFrac! > loopAFrac!) {
      final lx = loopAFrac! * size.width;
      final rx = loopBFrac! * size.width;
      canvas.drawRect(
        Rect.fromLTRB(lx, 0, rx, size.height),
        Paint()..color = AetherColors.warn.withValues(alpha: 0.18),
      );
      final edge = Paint()
        ..color = AetherColors.warn
        ..strokeWidth = 1.5;
      canvas.drawLine(Offset(lx, 0), Offset(lx, size.height), edge);
      canvas.drawLine(Offset(rx, 0), Offset(rx, size.height), edge);
    }

    final midY = size.height / 2;
    if (peaks.isEmpty) {
      canvas.drawLine(
        Offset(4, midY),
        Offset(size.width - 4, midY),
        Paint()
          ..color = AetherColors.border
          ..strokeWidth = 1.5,
      );
      return;
    }

    final playedPaint = Paint()
      ..color = AetherColors.accent
      ..strokeWidth = 1.6
      ..strokeCap = StrokeCap.round;
    final unplayedPaint = Paint()
      ..color = AetherColors.textMuted.withValues(alpha: 0.65)
      ..strokeWidth = 1.6
      ..strokeCap = StrokeCap.round;

    final step = size.width / peaks.length;
    for (var i = 0; i < peaks.length; i++) {
      final x = (i + 0.5) * step;
      final p = peaks[i];
      final top = midY - (p.max / 127.0) * (midY - 4);
      final bot = midY - (p.min / 127.0) * (midY - 4);
      final paint = (i / peaks.length) <= progress ? playedPaint : unplayedPaint;
      canvas.drawLine(Offset(x, top), Offset(x, bot), paint);
    }

    final playX = progress * size.width;
    canvas.drawLine(
      Offset(playX, 0),
      Offset(playX, size.height),
      Paint()
        ..color = AetherColors.textPrimary
        ..strokeWidth = 1.4,
    );
  }

  @override
  bool shouldRepaint(covariant _WaveformPainter old) =>
      old.peaks != peaks ||
      (old.progress - progress).abs() > 0.002 ||
      old.loopAFrac != loopAFrac ||
      old.loopBFrac != loopBFrac;
}
