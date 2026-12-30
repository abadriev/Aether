import 'package:material_ui/material_ui.dart';

import 'tokens.dart';

ThemeData buildAetherTheme() {
  const scheme = ColorScheme.dark(
    primary: AetherColors.accent,
    secondary: AetherColors.lossless,
    surface: AetherColors.surface,
    error: AetherColors.danger,
    onPrimary: Color(0xFF090B10),
    onSecondary: Color(0xFF081410),
    onSurface: AetherColors.textPrimary,
  );

  return ThemeData(
    useMaterial3: true,
    brightness: Brightness.dark,
    colorScheme: scheme,
    scaffoldBackgroundColor: AetherColors.canvas,
    dividerColor: AetherColors.border,
    cardColor: AetherColors.surface,
    fontFamily: 'Segoe UI',
    textTheme: const TextTheme(
      titleLarge: TextStyle(
        fontSize: 22,
        fontWeight: FontWeight.w600,
        letterSpacing: -0.3,
        color: AetherColors.textPrimary,
      ),
      titleMedium: TextStyle(
        fontSize: 15,
        fontWeight: FontWeight.w600,
        color: AetherColors.textPrimary,
      ),
      bodyMedium: TextStyle(
        fontSize: 13.5,
        color: AetherColors.textPrimary,
      ),
      bodySmall: TextStyle(
        fontSize: 12,
        color: AetherColors.textSecondary,
      ),
    ),
    sliderTheme: SliderThemeData(
      activeTrackColor: AetherColors.accent,
      inactiveTrackColor: AetherColors.border,
      thumbColor: AetherColors.textPrimary,
      overlayColor: AetherColors.accentSoft,
      trackHeight: 3,
      thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
      overlayShape: const RoundSliderOverlayShape(overlayRadius: 12),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: AetherColors.surfaceElevated,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(8),
        borderSide: const BorderSide(color: AetherColors.border),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(8),
        borderSide: const BorderSide(color: AetherColors.border),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(8),
        borderSide: const BorderSide(color: AetherColors.accent, width: 1.5),
      ),
      contentPadding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
    ),
  );
}
