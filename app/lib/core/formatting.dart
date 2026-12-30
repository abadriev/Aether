String formatDurationMs(int ms) {
  if (ms <= 0) return '0:00';
  final totalSec = ms ~/ 1000;
  final hours = totalSec ~/ 3600;
  final mins = (totalSec % 3600) ~/ 60;
  final secs = totalSec % 60;
  final ss = secs.toString().padLeft(2, '0');
  if (hours > 0) {
    final mm = mins.toString().padLeft(2, '0');
    return '$hours:$mm:$ss';
  }
  return '$mins:$ss';
}

String formatDb(double db) {
  final sign = db > 0.05 ? '+' : '';
  return '$sign${db.toStringAsFixed(1)} dB';
}

String formatPitchCents(int cents) {
  final semis = cents / 100.0;
  final sign = cents > 0 ? '+' : '';
  return '$sign${semis.toStringAsFixed(2)} st ($sign$cents c)';
}

String formatBytes(int bytes) {
  if (bytes < 1024) return '$bytes B';
  if (bytes < 1024 * 1024) return '${(bytes / 1024).toStringAsFixed(1)} KB';
  if (bytes < 1024 * 1024 * 1024) {
    return '${(bytes / (1024 * 1024)).toStringAsFixed(1)} MB';
  }
  return '${(bytes / (1024 * 1024 * 1024)).toStringAsFixed(2)} GB';
}
