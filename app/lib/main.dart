import 'package:material_ui/material_ui.dart';

import 'core/aether_state.dart';
import 'core/theme/app_theme.dart';
import 'features/shell/app_shell.dart';

void main(List<String> args) {
  WidgetsFlutterBinding.ensureInitialized();

  String? dbOverride;
  for (final arg in args) {
    if (arg.startsWith('--db=')) {
      dbOverride = arg.substring('--db='.length);
    }
  }

  runApp(AetherApp(dbPathOverride: dbOverride));
}

class AetherApp extends StatefulWidget {
  final String? dbPathOverride;
  final bool autoInitialize;

  const AetherApp({
    super.key,
    this.dbPathOverride,
    this.autoInitialize = true,
  });

  @override
  State<AetherApp> createState() => _AetherAppState();
}

class _AetherAppState extends State<AetherApp> {
  late final AetherAppState _state;

  @override
  void initState() {
    super.initState();
    _state = AetherAppState(dbPathOverride: widget.dbPathOverride);
    if (widget.autoInitialize) {
      // First frame renders immediately; core initializes asynchronously (Architecture 2.5).
      _state.initialize();
    }
  }

  @override
  void dispose() {
    _state.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Aether',
      debugShowCheckedModeBanner: false,
      theme: buildAetherTheme(),
      home: AppShell(state: _state),
    );
  }
}
