import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';

/// Smooth 60fps interpolated seek bar (Architecture 2.6A & 7.5):
/// shows source track time AND real remaining time when speed != 1.0x.
class SeekBar extends StatefulWidget {
  final AetherAppState state;

  const SeekBar({super.key, required this.state});

  @override
  State<SeekBar> createState() => _SeekBarState();
}

class _SeekBarState extends State<SeekBar> with SingleTickerProviderStateMixin {
  late final Ticker _ticker;
  double? _draggingMs;

  @override
  void initState() {
    super.initState();
    _ticker = createTicker((_) {
      if (widget.state.playback.status == 2 && _draggingMs == null && mounted) {
        setState(() {});
      }
    });
    _ticker.start();
  }

  @override
  void dispose() {
    _ticker.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final durMs = widget.state.playback.durationMs.toInt();
    final posMs = _draggingMs?.round() ?? widget.state.currentPositionMs();
    final maxVal = durMs > 0 ? durMs.toDouble() : 1.0;
    final val = posMs.toDouble().clamp(0.0, maxVal);
    final speed = widget.state.sound.effective.speed;
    final showSpeedRem = (speed - 1.0).abs() > 0.01 && durMs > 0;
    final realRemMs = showSpeedRem
        ? ((durMs - posMs).clamp(0, durMs) / speed).round()
        : 0;

    return Row(
      children: [
        SizedBox(
          width: 42,
          child: Text(
            formatDurationMs(posMs),
            textAlign: TextAlign.right,
            style: const TextStyle(fontSize: 11.5, color: AetherColors.textSecondary),
          ),
        ),
        const SizedBox(width: 6),
        Expanded(
          child: Slider(
            value: val,
            min: 0.0,
            max: maxVal,
            onChanged: durMs > 0
                ? (v) => setState(() => _draggingMs = v)
                : null,
            onChangeEnd: durMs > 0
                ? (v) {
                    setState(() => _draggingMs = null);
                    widget.state.seekMs(v.round());
                  }
                : null,
          ),
        ),
        const SizedBox(width: 6),
        SizedBox(
          width: showSpeedRem ? 92 : 44,
          child: Text(
            showSpeedRem
                ? '${formatDurationMs(durMs)} (-${formatDurationMs(realRemMs)})'
                : formatDurationMs(durMs),
            style: const TextStyle(fontSize: 11.5, color: AetherColors.textSecondary),
            overflow: TextOverflow.ellipsis,
          ),
        ),
      ],
    );
  }
}
