import 'package:material_ui/material_ui.dart';

import '../../core/theme/tokens.dart';

/// Live stereo peak meter (dBFS) and limiter/compressor gain-reduction indicator.
class LevelMeterBar extends StatelessWidget {
  final double peakLDb;
  final double peakRDb;
  final double gainReductionDb;

  const LevelMeterBar({
    super.key,
    required this.peakLDb,
    required this.peakRDb,
    required this.gainReductionDb,
  });

  double _normDb(double db) => ((db + 60.0) / 60.0).clamp(0.0, 1.0);

  @override
  Widget build(BuildContext context) {
    final l = _normDb(peakLDb);
    final r = _normDb(peakRDb);
    final gr = (gainReductionDb / 18.0).clamp(0.0, 1.0);

    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: AetherColors.surface,
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: AetherColors.border, width: 0.8),
      ),
      child: Column(
        children: [
          _meterRow('L', l, '${peakLDb.toStringAsFixed(1)} dB', false),
          const SizedBox(height: 5),
          _meterRow('R', r, '${peakRDb.toStringAsFixed(1)} dB', false),
          const SizedBox(height: 5),
          _meterRow(
            'GR',
            gr,
            '-${gainReductionDb.toStringAsFixed(1)} dB',
            true,
          ),
        ],
      ),
    );
  }

  Widget _meterRow(String label, double value, String readout, bool isGr) {
    return Row(
      children: [
        SizedBox(
          width: 22,
          child: Text(
            label,
            style: const TextStyle(
              fontSize: 10.5,
              fontWeight: FontWeight.w600,
              color: AetherColors.textSecondary,
            ),
          ),
        ),
        Expanded(
          child: ClipRRect(
            borderRadius: BorderRadius.circular(3),
            child: SizedBox(
              height: 7,
              child: CustomPaint(
                painter: _MeterStripPainter(value: value, isGr: isGr),
              ),
            ),
          ),
        ),
        const SizedBox(width: 8),
        SizedBox(
          width: 56,
          child: Text(
            readout,
            textAlign: TextAlign.right,
            style: const TextStyle(
              fontSize: 10.5,
              color: AetherColors.textMuted,
            ),
          ),
        ),
      ],
    );
  }
}

class _MeterStripPainter extends CustomPainter {
  final double value;
  final bool isGr;

  const _MeterStripPainter({required this.value, required this.isGr});

  @override
  void paint(Canvas canvas, Size size) {
    final bgPaint = Paint()..color = AetherColors.surfaceElevated;
    canvas.drawRect(Offset.zero & size, bgPaint);

    final w = (size.width * value).clamp(0.0, size.width);
    if (w <= 0.5) return;

    final paint = Paint();
    if (isGr) {
      paint.color = AetherColors.warn;
      canvas.drawRect(Rect.fromLTWH(size.width - w, 0, w, size.height), paint);
    } else {
      paint.shader = const LinearGradient(
        colors: [
          AetherColors.lossless,
          AetherColors.accent,
          AetherColors.warn,
          AetherColors.danger,
        ],
        stops: [0.0, 0.72, 0.90, 1.0],
      ).createShader(Offset.zero & size);
      canvas.drawRect(Rect.fromLTWH(0, 0, w, size.height), paint);
    }
  }

  @override
  bool shouldRepaint(covariant _MeterStripPainter oldDelegate) =>
      (oldDelegate.value - value).abs() > 0.005 || oldDelegate.isGr != isGr;
}
