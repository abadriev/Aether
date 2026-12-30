import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';

/// 10-band parametric EQ editor with live frequency-response curve CustomPainter.
class EqEditorCard extends StatelessWidget {
  final FfiEqParams? eq;
  final ValueChanged<FfiEqParams?> onChanged;

  const EqEditorCard({
    super.key,
    required this.eq,
    required this.onChanged,
  });

  @override
  Widget build(BuildContext context) {
    final enabled = eq != null;
    final activeEq = eq ?? FfiEqParams(preampDb: 0.0, bands: defaultEqBands());
    final bands = activeEq.bands.length == 10 ? activeEq.bands : defaultEqBands();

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
              const Icon(Icons.equalizer_rounded, size: 16, color: AetherColors.accent),
              const SizedBox(width: 6),
              const Expanded(
                child: Text(
                  'Эквалайзер (10 полос)',
                  style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                ),
              ),
              Switch(
                value: enabled,
                onChanged: (v) => onChanged(
                  v ? FfiEqParams(preampDb: 0.0, bands: defaultEqBands()) : null,
                ),
              ),
            ],
          ),
          if (enabled) ...[
            const SizedBox(height: 8),
            SizedBox(
              height: 86,
              child: CustomPaint(
                painter: _EqCurvePainter(
                  preampDb: activeEq.preampDb,
                  bands: bands,
                ),
              ),
            ),
            const SizedBox(height: 8),
            Row(
              children: [
                const Text(
                  'Preamp',
                  style: TextStyle(fontSize: 11.5, color: AetherColors.textSecondary),
                ),
                Expanded(
                  child: Slider(
                    value: activeEq.preampDb.clamp(-12.0, 6.0),
                    min: -12.0,
                    max: 6.0,
                    onChanged: (v) => onChanged(
                      FfiEqParams(preampDb: v, bands: bands),
                    ),
                  ),
                ),
                SizedBox(
                  width: 54,
                  child: Text(
                    formatDb(activeEq.preampDb),
                    textAlign: TextAlign.right,
                    style: const TextStyle(fontSize: 11),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 4),
            SizedBox(
              height: 122,
              child: Row(
                children: [
                  for (var i = 0; i < bands.length; i++)
                    Expanded(
                      child: Column(
                        children: [
                          Text(
                            bands[i].gainDb.toStringAsFixed(0),
                            style: const TextStyle(
                              fontSize: 9.5,
                              color: AetherColors.textMuted,
                            ),
                          ),
                          Expanded(
                            child: RotatedBox(
                              quarterTurns: 3,
                              child: Slider(
                                value: bands[i].gainDb.clamp(-12.0, 12.0),
                                min: -12.0,
                                max: 12.0,
                                onChanged: (v) {
                                  final next = List<FfiEqBand>.from(bands);
                                  final old = next[i];
                                  next[i] = FfiEqBand(
                                    enabled: true,
                                    kind: old.kind,
                                    freqHz: old.freqHz,
                                    gainDb: v,
                                    q: old.q,
                                  );
                                  onChanged(
                                    FfiEqParams(
                                      preampDb: activeEq.preampDb,
                                      bands: next,
                                    ),
                                  );
                                },
                              ),
                            ),
                          ),
                          Text(
                            _shortFreq(bands[i].freqHz),
                            style: const TextStyle(
                              fontSize: 9.5,
                              color: AetherColors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }

  String _shortFreq(double hz) {
    if (hz >= 1000) {
      final k = hz / 1000.0;
      return '${k == k.roundToDouble() ? k.toInt() : k.toStringAsFixed(1)}k';
    }
    return '${hz.round()}';
  }
}

class _EqCurvePainter extends CustomPainter {
  final double preampDb;
  final List<FfiEqBand> bands;

  const _EqCurvePainter({required this.preampDb, required this.bands});

  @override
  void paint(Canvas canvas, Size size) {
    final bg = Paint()..color = AetherColors.surfaceElevated;
    canvas.drawRRect(
      RRect.fromRectAndRadius(Offset.zero & size, const Radius.circular(6)),
      bg,
    );

    final midY = size.height / 2;
    final gridPaint = Paint()
      ..color = AetherColors.border
      ..strokeWidth = 0.8;
    canvas.drawLine(Offset(0, midY), Offset(size.width, midY), gridPaint);
    canvas.drawLine(
      Offset(0, size.height * 0.25),
      Offset(size.width, size.height * 0.25),
      gridPaint,
    );
    canvas.drawLine(
      Offset(0, size.height * 0.75),
      Offset(size.width, size.height * 0.75),
      gridPaint,
    );

    const minLog = 1.30103; // log10(20)
    const maxLog = 4.30103; // log10(20000)
    final path = Path();
    final fill = Path();
    const steps = 96;

    for (var s = 0; s <= steps; s++) {
      final frac = s / steps;
      final freq = math.pow(10.0, minLog + frac * (maxLog - minLog)).toDouble();
      var totalDb = preampDb;
      for (final b in bands) {
        if (!b.enabled || b.gainDb.abs() < 0.01) continue;
        final logDist = (math.log(freq / b.freqHz) / math.ln2);
        if (b.kind == 1) {
          // Low shelf smooth sigmoid
          final w = 1.0 / (1.0 + math.exp(logDist * 2.2));
          totalDb += b.gainDb * w;
        } else if (b.kind == 2) {
          // High shelf smooth sigmoid
          final w = 1.0 / (1.0 + math.exp(-logDist * 2.2));
          totalDb += b.gainDb * w;
        } else {
          // Bell / peaking approximation in log-frequency space
          final bw = 1.0 / b.q.clamp(0.3, 8.0);
          totalDb += b.gainDb * math.exp(-(logDist * logDist) / (bw * bw * 0.85));
        }
      }
      final x = frac * size.width;
      final y = (midY - (totalDb.clamp(-14.0, 14.0) / 14.0) * (midY - 6))
          .clamp(3.0, size.height - 3.0);
      if (s == 0) {
        path.moveTo(x, y);
        fill.moveTo(x, midY);
        fill.lineTo(x, y);
      } else {
        path.lineTo(x, y);
        fill.lineTo(x, y);
      }
    }
    fill.lineTo(size.width, midY);
    fill.close();

    canvas.drawPath(
      fill,
      Paint()..color = AetherColors.accent.withValues(alpha: 0.16),
    );
    canvas.drawPath(
      path,
      Paint()
        ..color = AetherColors.accent
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.0,
    );
  }

  @override
  bool shouldRepaint(covariant _EqCurvePainter old) => true;
}
