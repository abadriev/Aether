import 'dart:io';

import 'package:flutter/painting.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import 'src/rust/frb_generated.dart';

Future<void> bootstrapRust() async {
  // Architecture section 2.6B: cap Flutter image cache (~30 MB / 300 images).
  PaintingBinding.instance.imageCache.maximumSize = 300;
  PaintingBinding.instance.imageCache.maximumSizeBytes = 30 * 1024 * 1024;

  if (Platform.isWindows) {
    final exeDir = File(Platform.resolvedExecutable).parent.path;
    final dllPath = '$exeDir${Platform.pathSeparator}aether_ffi.dll';
    if (File(dllPath).existsSync()) {
      await RustLib.init(externalLibrary: ExternalLibrary.open(dllPath));
      return;
    }
  }
  await RustLib.init();
}
