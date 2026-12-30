import 'package:material_ui/material_ui.dart';

import '../../core/theme/tokens.dart';

class FormatBadgePill extends StatelessWidget {
  final String? label;
  final bool isLossless;

  const FormatBadgePill({
    super.key,
    required this.label,
    required this.isLossless,
  });

  @override
  Widget build(BuildContext context) {
    final text = label;
    if (text == null || text.isEmpty) return const SizedBox.shrink();

    final fg = isLossless ? AetherColors.lossless : AetherColors.textSecondary;
    final bg = isLossless
        ? AetherColors.losslessSoft
        : AetherColors.surfaceElevated;

    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(4),
        border: Border.all(
          color: isLossless
              ? AetherColors.lossless.withValues(alpha: 0.35)
              : AetherColors.border,
          width: 0.8,
        ),
      ),
      child: Text(
        text,
        style: TextStyle(
          fontSize: 10.5,
          fontWeight: FontWeight.w600,
          letterSpacing: 0.2,
          color: fg,
        ),
      ),
    );
  }
}
