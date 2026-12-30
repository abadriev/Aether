import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../../core/theme/tokens.dart';

/// Disk-backed album/track artwork thumbnail with bounded `cacheWidth` decoding.
class ArtworkThumb extends StatelessWidget {
  final String? filePath;
  final double size;
  final double radius;

  const ArtworkThumb({
    super.key,
    required this.filePath,
    this.size = 40,
    this.radius = 6,
  });

  @override
  Widget build(BuildContext context) {
    final path = filePath;
    final hasFile = path != null && path.isNotEmpty && File(path).existsSync();
    final cachePx = (size * 2).round().clamp(64, 512);

    return ClipRRect(
      borderRadius: BorderRadius.circular(radius),
      child: Container(
        width: size,
        height: size,
        color: AetherColors.surfaceElevated,
        child: hasFile
            ? Image.file(
                File(path),
                width: size,
                height: size,
                fit: BoxFit.cover,
                cacheWidth: cachePx,
                errorBuilder: (_, _, _) => _placeholder(),
              )
            : _placeholder(),
      ),
    );
  }

  Widget _placeholder() {
    return Center(
      child: Icon(
        Icons.music_note_rounded,
        size: size * 0.45,
        color: AetherColors.textMuted,
      ),
    );
  }
}
